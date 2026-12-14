//! Parser `fern.toml` — globalnego pliku konfiguracyjnego Fern Linux.
//!
//! Pełny projekt formatu jest w `docs/fern-toml.md`. Najważniejsza decyzja
//! parsera (świadomie przyjęta i udokumentowana):
//!
//! - **Ścisły dla sekcji `[snapshots]`** — to jedyna sekcja obsługiwana
//!   w tej wersji. Błędny typ, nieznane pole albo wartość spoza zakresu
//!   to błąd po polsku z nazwą pola, tak jak w `toml_unit.rs` dla usług.
//! - **Leniwy dla reszty pliku** — sekcje `[fpkg]`, `[kernels]`, `[aur]`
//!   oraz dowolne inne sekcje i klucze najwyższego poziomu są ignorowane
//!   (nie są błędem), ale dopisujemy dla nich ostrzeżenie do
//!   `FernConfig.warnings`. Wywołujący (executor/hook) wypisuje je
//!   w logu jako `[ UWAGA] ...`. Dzięki temu przyszłe sekcje można wpisać
//!   do pliku już dziś, a starszy parser ich nie wysypie.
//! - Brak sekcji `[snapshots]` (albo pusty plik) oznacza wartości domyślne.
//!
//! Plik żyje w `@/etc/fern.toml`, więc migawka `@` kopiuje go naturalnie
//! i po rollbacku wraca wersja sprzed aktualizacji.

use std::fmt;
use std::path::Path;

use super::{invalid, toml_error, SnapshotError};

/// Domyślny limit liczby migawki (`max_count`).
pub const DEFAULT_MAX_COUNT: u32 = 10;
/// Domyślny limit wieku migawki w dniach (`max_age_days`).
pub const DEFAULT_MAX_AGE_DAYS: u32 = 14;
/// Domyślny limit procentu dysku zajmowanego przez migawki (`max_disk_percent`).
pub const DEFAULT_MAX_DISK_PERCENT: u32 = 20;

/// Zakres `max_count`: od 1 do 100 migawki.
pub const MAX_COUNT_RANGE: (i64, i64) = (1, 100);
/// Zakres `max_age_days`: od 1 do 365 dni.
pub const MAX_AGE_DAYS_RANGE: (i64, i64) = (1, 365);
/// Zakres `max_disk_percent`: od 1 do 100 procent.
pub const MAX_DISK_PERCENT_RANGE: (i64, i64) = (1, 100);

/// Pola dozwolone w sekcji `[snapshots]`.
const SNAPSHOT_KEYS: &[&str] = &[
    "enabled",
    "max_count",
    "max_age_days",
    "max_disk_percent",
    "on_error",
];

/// Co robić, gdy utworzenie migawki się nie uda (np. przed aktualizacją).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnError {
    /// Przerywamy operację (np. transakcję pacmana) z czytelnym komunikatem.
    /// To wartość domyślna i rekomendowana: nie aktualizujemy bez zabezpieczenia.
    FailClosed,
    /// Logujemy głośno i kontynuujemy bez migawki.
    FailOpen,
}

impl OnError {
    /// Wartość zapisywana w TOML.
    pub fn as_str(&self) -> &'static str {
        match self {
            OnError::FailClosed => "fail-closed",
            OnError::FailOpen => "fail-open",
        }
    }
}

impl fmt::Display for OnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Sekcja `[snapshots]` z `fern.toml`.
///
/// Pola liczbowe trzymamy jako `u32`, ale sprawdzamy je na poziomie
/// `i64` z TOML, żeby ujemne i ułamkowe wartości dały czytelny błąd
/// z nazwą pola zamiast angielskiego komunikatu deserializacji.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotConfig {
    /// Czy migawki są włączone. `false` wstrzymuje tworzenie migawki
    /// i politykę retencji (executor nie może usunąć żadnej migawki).
    pub enabled: bool,
    /// Maks. liczba migawki (1–100, domyślnie 10).
    pub max_count: u32,
    /// Maks. wiek migawki w dniach (1–365, domyślnie 14).
    /// Starsza migawka (wiek ściśle większy niż limit) jest kandydatem
    /// do usunięcia, o ile nie jest chroniona (patrz `retention`).
    pub max_age_days: u32,
    /// Maks. procent dysku, jaki mogą zajmować wszystkie migawki razem
    /// (1–100, domyślnie 20). Procent liczymy jako
    /// `100 * suma(size_gib migawki) / btrfs_partition_total_gib`, gdzie
    /// `size_gib` to rozmiar exclusive wg parsera z `size` (v7.x:
    /// `Usage exclusive` z `btrfs subvolume show`, wymaga quoty),
    /// a mianownik to całkowity rozmiar partycji btrfs sparsowany
    /// `size::parse_btrfs_usage_total_gib` z `btrfs filesystem usage -b`
    /// (pole `Device size`, sekcja `Overall`) — patrz `docs/fern-toml.md`.
    pub max_disk_percent: u32,
    /// Zachowanie przy błędzie tworzenia migawki (domyślnie `fail-closed`).
    pub on_error: OnError,
}

impl Default for SnapshotConfig {
    fn default() -> Self {
        SnapshotConfig {
            enabled: true,
            max_count: DEFAULT_MAX_COUNT,
            max_age_days: DEFAULT_MAX_AGE_DAYS,
            max_disk_percent: DEFAULT_MAX_DISK_PERCENT,
            on_error: OnError::FailClosed,
        }
    }
}

impl SnapshotConfig {
    /// Sprawdza wartości zbudowane ręcznie w kodzie (parser robi to samo
    /// po drodze, z błędami nazywającymi pole w `fern.toml`).
    pub fn validate(&self) -> Result<(), SnapshotError> {
        check_range("max_count", i64::from(self.max_count), MAX_COUNT_RANGE)?;
        check_range(
            "max_age_days",
            i64::from(self.max_age_days),
            MAX_AGE_DAYS_RANGE,
        )?;
        check_range(
            "max_disk_percent",
            i64::from(self.max_disk_percent),
            MAX_DISK_PERCENT_RANGE,
        )?;
        Ok(())
    }
}

/// Sparsowany `fern.toml`: obsługiwana sekcja `[snapshots]` plus ostrzeżenia
/// o wszystkim, co parser świadomie zignorował.
///
/// Ostrzeżenia zwracamy jako dane, a nie wypisujemy — biblioteka
/// `trinit-core` nie loguje; wywołujący powinien pokazać każde ostrzeżenie
/// jako `[ UWAGA] ...`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FernConfig {
    /// Sekcja `[snapshots]` (albo wartości domyślne, gdy jej nie ma).
    pub snapshots: SnapshotConfig,
    /// Ostrzeżenia dla ignorowanych sekcji/kluczy (po polsku).
    pub warnings: Vec<String>,
}

impl FernConfig {
    /// Buduje konfigurację z tekstu TOML.
    ///
    /// Błędy składni TOML i błędy sekcji `[snapshots]` dostają komunikaty
    /// po polsku z nazwą pola. Pozostałe sekcje tylko generują ostrzeżenia.
    pub fn from_toml_str(text: &str) -> Result<Self, SnapshotError> {
        let value: toml::Value = toml::from_str(text)
            .map_err(|error| toml_error(format!("błąd składni TOML w fern.toml: {error}")))?;
        let table = match value.as_table() {
            Some(table) => table,
            None => {
                return Err(toml_error(
                    "fern.toml musi być tabelą TOML z sekcjami, np. `[snapshots]`".to_string(),
                ));
            }
        };

        let mut warnings = Vec::new();
        for (key, section_value) in table {
            if key == "snapshots" {
                continue;
            }
            if section_value.is_table() {
                warnings.push(format!(
                    "sekcja [{key}] jest ignorowana — ta wersja parsera obsługuje \
                     tylko [snapshots]; reszta formatu jest opisana w docs/fern-toml.md"
                ));
            } else {
                warnings.push(format!(
                    "klucz `{key}` na najwyższym poziomie fern.toml jest ignorowany — \
                     obsługiwana jest tylko sekcja [snapshots]"
                ));
            }
        }

        let snapshots = match table.get("snapshots") {
            None => SnapshotConfig::default(),
            Some(section) => parse_snapshots_section(section)?,
        };

        Ok(FernConfig {
            snapshots,
            warnings,
        })
    }

    /// Wczytuje konfigurację z pliku (zwykle `/etc/fern.toml` w `@`).
    pub fn load(path: impl AsRef<Path>) -> Result<Self, SnapshotError> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path).map_err(|error| {
            SnapshotError::Io(std::io::Error::new(
                error.kind(),
                format!("nie udało się wczytać {}: {error}", path.display()),
            ))
        })?;
        FernConfig::from_toml_str(&text)
    }
}

/// Ścisła walidacja i odczyt sekcji `[snapshots]`.
fn parse_snapshots_section(section: &toml::Value) -> Result<SnapshotConfig, SnapshotError> {
    let table = match section.as_table() {
        Some(table) => table,
        None => {
            return Err(toml_error(
                "[snapshots] musi być sekcją (tabelą), np. `[snapshots]` z kluczami enabled, max_count"
                    .to_string(),
            ));
        }
    };

    for key in table.keys() {
        if !SNAPSHOT_KEYS.contains(&key.as_str()) {
            return Err(toml_error(format!(
                "nieznane pole `{key}` w sekcji [snapshots]; dozwolone pola: {}",
                SNAPSHOT_KEYS.join(", ")
            )));
        }
    }

    let mut config = SnapshotConfig::default();

    if let Some(value) = table.get("enabled") {
        config.enabled = match value.as_bool() {
            Some(flag) => flag,
            None => {
                return Err(toml_error(format!(
                    "pole `enabled` w sekcji [snapshots] musi być bool (true/false), jest: {value}"
                )));
            }
        };
    }

    config.max_count = uint_field(table, "max_count", config.max_count, MAX_COUNT_RANGE)?;
    config.max_age_days = uint_field(
        table,
        "max_age_days",
        config.max_age_days,
        MAX_AGE_DAYS_RANGE,
    )?;
    config.max_disk_percent = uint_field(
        table,
        "max_disk_percent",
        config.max_disk_percent,
        MAX_DISK_PERCENT_RANGE,
    )?;

    if let Some(value) = table.get("on_error") {
        config.on_error = match value.as_str() {
            Some("fail-closed") => OnError::FailClosed,
            Some("fail-open") => OnError::FailOpen,
            Some(other) => {
                return Err(toml_error(format!(
                    "pole `on_error` w sekcji [snapshots] ma nieznaną wartość `{other}`; \
                     dozwolone: fail-closed, fail-open"
                )));
            }
            None => {
                return Err(toml_error(format!(
                    "pole `on_error` w sekcji [snapshots] musi być tekstem \
                     (\"fail-closed\" albo \"fail-open\"), jest: {value}"
                )));
            }
        };
    }

    // Kontrola zapasowa na wypadek późniejszych zmian powyższych pól.
    config.validate().map_err(|error| match error {
        SnapshotError::Invalid(message) => toml_error(format!(
            "nieprawidłowe pole w sekcji [snapshots]: {message}"
        )),
        other => other,
    })?;
    Ok(config)
}

/// Odczyt pola całkowitego z sekcji `[snapshots]`: typ i zakres pilnowane
/// ręcznie, żeby komunikat był po polsku i nazywał pole.
fn uint_field(
    table: &toml::value::Table,
    name: &str,
    default: u32,
    range: (i64, i64),
) -> Result<u32, SnapshotError> {
    let Some(value) = table.get(name) else {
        return Ok(default);
    };
    let number = match value.as_integer() {
        Some(number) => number,
        None => {
            return Err(toml_error(format!(
                "pole `{name}` w sekcji [snapshots] musi być liczbą całkowitą, jest: {value}"
            )));
        }
    };
    check_range(name, number, range)?;
    match u32::try_from(number) {
        Ok(parsed) => Ok(parsed),
        Err(_) => Err(toml_error(format!(
            "pole `{name}` w sekcji [snapshots] jest spoza zakresu {}–{}: {number}",
            range.0, range.1
        ))),
    }
}

/// Wspólna kontrola zakresu z komunikatem po polsku.
fn check_range(name: &str, value: i64, range: (i64, i64)) -> Result<(), SnapshotError> {
    if value < range.0 || value > range.1 {
        return Err(invalid(format!(
            "pole `{name}` musi być z zakresu {}–{}, jest: {value}",
            range.0, range.1
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsuje(text: &str) -> FernConfig {
        match FernConfig::from_toml_str(text) {
            Ok(config) => config,
            Err(error) => panic!("fern.toml powinien się sparsować: {error}"),
        }
    }

    fn blad(text: &str) -> String {
        match FernConfig::from_toml_str(text) {
            Ok(config) => panic!("oczekiwano błędu, a jest config: {config:?}"),
            Err(error) => error.to_string(),
        }
    }

    #[test]
    fn poprawny_fern_toml() {
        let config = parsuje(
            "# Fern Linux — konfiguracja\n\
             [snapshots]\n\
             enabled = true\n\
             max_count = 10\n\
             max_age_days = 14\n\
             max_disk_percent = 20\n\
             on_error = \"fail-closed\"\n",
        );
        assert!(config.snapshots.enabled);
        assert_eq!(config.snapshots.max_count, 10);
        assert_eq!(config.snapshots.max_age_days, 14);
        assert_eq!(config.snapshots.max_disk_percent, 20);
        assert_eq!(config.snapshots.on_error, OnError::FailClosed);
        assert!(config.warnings.is_empty());
    }

    #[test]
    fn domyslne_gdy_brak_sekcji() {
        let config = parsuje("");
        assert_eq!(config.snapshots, SnapshotConfig::default());
        assert!(config.warnings.is_empty());
    }

    #[test]
    fn czesciowa_sekcja_dostaje_domyslne() {
        let config = parsuje("[snapshots]\nenabled = false\n");
        assert!(!config.snapshots.enabled);
        assert_eq!(config.snapshots.max_count, DEFAULT_MAX_COUNT);
        assert_eq!(config.snapshots.on_error, OnError::FailClosed);
    }

    #[test]
    fn limit_poza_zakresem_to_blad_z_nazwa_pola() {
        let message = blad("[snapshots]\nmax_count = 0\n");
        assert!(message.contains("max_count"), "komunikat: {message}");
        assert!(message.contains("zakresu"), "komunikat: {message}");

        let message = blad("[snapshots]\nmax_age_days = 400\n");
        assert!(message.contains("max_age_days"), "komunikat: {message}");

        let message = blad("[snapshots]\nmax_disk_percent = 101\n");
        assert!(message.contains("max_disk_percent"), "komunikat: {message}");

        let message = blad("[snapshots]\nmax_count = -3\n");
        assert!(message.contains("max_count"), "komunikat: {message}");
    }

    #[test]
    fn enabled_nie_bool_to_blad() {
        let message = blad("[snapshots]\nenabled = \"tak\"\n");
        assert!(message.contains("enabled"), "komunikat: {message}");
        assert!(message.contains("true/false"), "komunikat: {message}");
    }

    #[test]
    fn limit_nie_calkowity_to_blad() {
        let message = blad("[snapshots]\nmax_count = 2.5\n");
        assert!(message.contains("max_count"), "komunikat: {message}");
        let message = blad("[snapshots]\nmax_disk_percent = \"20\"\n");
        assert!(message.contains("max_disk_percent"), "komunikat: {message}");
    }

    #[test]
    fn nieznane_pole_w_snapshots_to_blad() {
        let message = blad("[snapshots]\nmax_countt = 5\n");
        assert!(message.contains("max_countt"), "komunikat: {message}");
        assert!(message.contains("[snapshots]"), "komunikat: {message}");
    }

    #[test]
    fn zla_wartosc_on_error_to_blad() {
        let message = blad("[snapshots]\non_error = \"ignoruj\"\n");
        assert!(message.contains("on_error"), "komunikat: {message}");
        assert!(message.contains("fail-closed"), "komunikat: {message}");
    }

    #[test]
    fn przyszle_sekcje_sa_ignorowane_z_ostrzezeniem() {
        let config = parsuje(
            "[snapshots]\nenabled = true\n\n\
             [fpkg]\nsnapshot_before_update = true\n\n\
             [kernels]\npreferred = \"linux-zen\"\n\n\
             [aur]\nenabled = false\n",
        );
        assert!(config.snapshots.enabled);
        assert_eq!(
            config.warnings.len(),
            3,
            "ostrzeżenia: {:?}",
            config.warnings
        );
        let joined = config.warnings.join("\n");
        assert!(joined.contains("[fpkg]"), "ostrzeżenia: {joined}");
        assert!(joined.contains("[kernels]"), "ostrzeżenia: {joined}");
        assert!(joined.contains("[aur]"), "ostrzeżenia: {joined}");
    }

    #[test]
    fn nieznana_sekcja_też_jest_ignorowana() {
        let config = parsuje("[snapshots]\nenabled = true\n[cosnowego]\nklucz = 1\n");
        assert_eq!(config.warnings.len(), 1);
        assert!(
            config.warnings[0].contains("[cosnowego]"),
            "ostrzeżenie: {}",
            config.warnings[0]
        );
    }

    #[test]
    fn blad_skladni_toml_jest_czytelny() {
        let message = blad("[snapshots\nenabled = true\n");
        assert!(message.contains("TOML"), "komunikat: {message}");
    }
}
