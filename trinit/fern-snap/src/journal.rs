//! Trwały dziennik intencji promocji (recenzja K-1).
//!
//! Promocja `@` → migawka ma punkt bez powrotu: po `mv @ @failed-<ts>`
//! i zabiciu procesu (kill -9, utrata zasilania) zostaje brak `@` —
//! system niebootowalny bez ręcznego `mv` z live. Dziennik w top-level
//! (`.fern-snap-promote.toml`) zapisujemy **atomowo i z sync PRZED**
//! rename, aktualizujemy po utworzeniu nowego `@` i kasujemy na końcu.
//!
//! Każda operacja mutująca na starcie wykrywa niedokończoną promocję
//! i raportuje dokładny stan (co istnieje) oraz komendy naprawcze.
//! `fern-snap promote <id>` może niedokończoną promocję **dokończyć**
//! (bezpieczne dokończenie: te same kroki, ten sam dziennik), a pozostałe
//! operacje odmawiają do czasu naprawy.
//!
//! Format (nasz własny, pisany ręcznie, trzy pola):
//! ```toml
//! id = "20261214T185332-manual"
//! failed_name = "@failed-20261214T190613"
//! stage = "prepared"   # prepared | renamed | created
//! ```

use std::path::{Path, PathBuf};

use super::{is_valid_snapshot_id, ExecError, ExecResult};

/// Nazwa pliku dziennika w top-level.
pub const JOURNAL_FILE: &str = ".fern-snap-promote.toml";

/// Etap promocji zapisany w dzienniku.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromoteStage {
    /// Dziennik zapisany, `@` jeszcze nie przeniesiony.
    Prepared,
    /// `@` przeniesiony do `@failed-...`, nowy `@` jeszcze nie istnieje.
    Renamed,
    /// Nowy `@` utworzony z migawki (dalej: ESP, wpisy, rejestracja @failed).
    Created,
}

impl PromoteStage {
    pub fn as_str(&self) -> &'static str {
        match self {
            PromoteStage::Prepared => "prepared",
            PromoteStage::Renamed => "renamed",
            PromoteStage::Created => "created",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "prepared" => Some(PromoteStage::Prepared),
            "renamed" => Some(PromoteStage::Renamed),
            "created" => Some(PromoteStage::Created),
            _ => None,
        }
    }
}

/// Zawartość dziennika intencji promocji.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromotionJournal {
    /// Id promowanej migawki.
    pub id: String,
    /// Nazwa katalogu, do którego przeniesiono stary `@`.
    pub failed_name: String,
    /// Etap, na którym przerwano.
    pub stage: PromoteStage,
}

impl PromotionJournal {
    /// Ścieżka dziennika w top-level.
    pub fn path(top: &Path) -> PathBuf {
        top.join(JOURNAL_FILE)
    }

    /// Serializacja do TOML (trzy pola, wartości bez znaków wymagających escapowania
    /// — id i failed_name są walidowane).
    pub fn to_toml(&self) -> String {
        format!(
            "id = \"{}\"\nfailed_name = \"{}\"\nstage = \"{}\"\n",
            self.id,
            self.failed_name,
            self.stage.as_str()
        )
    }

    /// Parsowanie ręcznie zapisanego TOML (prostych `klucz = "wartość"`).
    pub fn from_toml(text: &str) -> Result<Self, String> {
        let mut id = None;
        let mut failed_name = None;
        let mut stage = None;
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                return Err(format!(
                    "dziennik promocji: nie umiem sparsować linii `{line}`"
                ));
            };
            let value = value.trim().trim_matches('"').to_string();
            match key.trim() {
                "id" => id = Some(value),
                "failed_name" => failed_name = Some(value),
                "stage" => {
                    stage = Some(
                        PromoteStage::parse(&value)
                            .ok_or_else(|| format!("dziennik promocji: nieznany etap `{value}`"))?,
                    )
                }
                other => {
                    return Err(format!(
                    "dziennik promocji: nieznane pole `{other}` (oczekuję id, failed_name, stage)"
                ))
                }
            }
        }
        let id = id.ok_or_else(|| "dziennik promocji: brak pola id".to_string())?;
        let failed_name =
            failed_name.ok_or_else(|| "dziennik promocji: brak pola failed_name".to_string())?;
        let stage = stage.ok_or_else(|| "dziennik promocji: brak pola stage".to_string())?;
        if !is_valid_snapshot_id(&id) {
            return Err(format!("dziennik promocji: niepoprawne id `{id}`"));
        }
        if !failed_name.starts_with("@failed-")
            || !failed_name
                .trim_start_matches("@failed-")
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return Err(format!(
                "dziennik promocji: niepoprawna nazwa @failed `{failed_name}`"
            ));
        }
        Ok(PromotionJournal {
            id,
            failed_name,
            stage,
        })
    }

    /// Zapisuje dziennik atomowo z sync (przed rename!). Metadane 0600.
    pub fn write(&self, top: &Path) -> ExecResult<()> {
        let path = Self::path(top);
        super::atomic_write(&path, self.to_toml().as_bytes(), 0o600)
            .map_err(|error| error.with_stage("dziennik promocji"))?;
        // S-10: dziennik leży na btrfs top-level — syncfs tego systemu plików
        // wystarcza, żeby rename był trwały przed rename @ → @failed.
        super::btrfs::sync_filesystem(top)
            .map_err(|error| error.with_stage("dziennik promocji"))?;
        Ok(())
    }

    /// Odczytuje dziennik, jeśli istnieje (`None`, gdy brak pliku).
    pub fn read(top: &Path) -> ExecResult<Option<Self>> {
        let path = Self::path(top);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(ExecError::new(
                    "dziennik promocji",
                    format!("nie udało się wczytać {}: {error}", path.display()),
                ))
            }
        };
        PromotionJournal::from_toml(&text)
            .map(Some)
            .map_err(|message| {
                ExecError::new(
                    "dziennik promocji",
                    format!("{}: {message}", path.display()),
                )
            })
    }

    /// Usuwa dziennik (po zakończeniu promocji).
    pub fn remove(top: &Path) -> ExecResult<()> {
        let path = Self::path(top);
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(ExecError::new(
                "dziennik promocji",
                format!("nie udało się usunąć {}: {error}", path.display()),
            )),
        }
    }
}

/// Opis zastanego stanu po przerwanej promocji (co istnieje na dysku).
#[derive(Debug, Clone)]
pub struct PromotionState {
    pub at_exists: bool,
    pub failed_exists: bool,
    pub snapshot_exists: bool,
    pub failed_snapshot_exists: bool,
}

impl PromotionState {
    /// Bada stan top-level dla dziennika.
    pub fn inspect(top: &Path, journal: &PromotionJournal) -> Self {
        PromotionState {
            at_exists: top.join("@").exists(),
            failed_exists: top.join(&journal.failed_name).exists(),
            snapshot_exists: top.join("@snapshots").join(&journal.id).exists(),
            failed_snapshot_exists: top
                .join("@snapshots")
                .join(format!("{}-failed", journal.id))
                .exists(),
        }
    }

    /// Krótki opis stanu po polsku.
    pub fn describe(&self) -> String {
        format!(
            "@: {}, @failed: {}, migawka źródłowa: {}, migawka @failed: {}",
            if self.at_exists { "jest" } else { "BRAK" },
            if self.failed_exists { "jest" } else { "BRAK" },
            if self.snapshot_exists { "jest" } else { "BRAK" },
            if self.failed_snapshot_exists {
                "jest"
            } else {
                "BRAK"
            },
        )
    }

    /// Komendy naprawcze zależne od etapu i stanu (bez zgadywania).
    pub fn repair_commands(&self, journal: &PromotionJournal, top: &Path) -> Vec<String> {
        let mut commands = Vec::new();
        let journal_path = PromotionJournal::path(top);
        if !self.at_exists && self.failed_exists {
            commands.push(format!(
                "# przywróć poprzedni system (bez zmian migawki):\nmv {top}/{failed} {top}/@\nrm -f {journal}",
                top = top.display(),
                failed = journal.failed_name,
                journal = journal_path.display()
            ));
            if self.snapshot_exists {
                commands.push(format!(
                    "# albo dokończ promocję migawki {id}:\nfern-snap promote {id}",
                    id = journal.id
                ));
            }
        } else if !self.at_exists && !self.failed_exists {
            commands.push(format!(
                "# brak @ i @failed: nie ma czego przywrócić; sprawdź migawkę {id}:\nfern-snap list",
                id = journal.id
            ));
        } else if self.at_exists {
            commands.push(format!(
                "# @ istnieje (nowy system); dokończ porządki i usuń dziennik:\nfern-snap promote {id}\n# albo, jeśli @ jest już poprawny:\nrm -f {journal}",
                id = journal.id,
                journal = journal_path.display()
            ));
        } else {
            commands.push(format!(
                "# niejednoznaczny stan; usuń dziennik po ręcznym sprawdzeniu:\nrm -f {journal}",
                journal = journal_path.display()
            ));
        }
        commands
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_dziennika() {
        let journal = PromotionJournal {
            id: "20261214T185332-manual".to_string(),
            failed_name: "@failed-20261214T190613".to_string(),
            stage: PromoteStage::Renamed,
        };
        let text = journal.to_toml();
        let parsed = match PromotionJournal::from_toml(&text) {
            Ok(parsed) => parsed,
            Err(error) => panic!("dziennik powinien się sparsować: {error}"),
        };
        assert_eq!(parsed, journal);
    }

    #[test]
    fn zly_dziennik_odrzucany() {
        assert!(PromotionJournal::from_toml("id = \"x\"\n").is_err());
        assert!(PromotionJournal::from_toml(
            "id = \"../zle\"\nfailed_name = \"@failed-x\"\nstage = \"renamed\"\n"
        )
        .is_err());
        assert!(PromotionJournal::from_toml(
            "id = \"ok-1\"\nfailed_name = \"/etc\"\nstage = \"renamed\"\n"
        )
        .is_err());
        assert!(PromotionJournal::from_toml(
            "id = \"ok-1\"\nfailed_name = \"@failed-1\"\nstage = \"late\"\n"
        )
        .is_err());
    }

    #[test]
    fn komendy_naprawcze_dla_braku_at() {
        let journal = PromotionJournal {
            id: "20261214T185332-manual".to_string(),
            failed_name: "@failed-20261214T190613".to_string(),
            stage: PromoteStage::Renamed,
        };
        let state = PromotionState {
            at_exists: false,
            failed_exists: true,
            snapshot_exists: true,
            failed_snapshot_exists: false,
        };
        let commands = state.repair_commands(&journal, Path::new("/mnt/top"));
        assert_eq!(commands.len(), 2, "komendy: {commands:?}");
        assert!(commands[0].contains("mv /mnt/top/@failed-20261214T190613 /mnt/top/@"));
        assert!(commands[1].contains("fern-snap promote 20261214T185332-manual"));
        assert!(state.describe().contains("@: BRAK"));
    }
}
