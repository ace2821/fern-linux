//! Model jednej migawki systemowej.
//!
//! Migawka obejmuje **tylko system** (subwolumin `@`); `/home` nigdy nie
//! jest migawkowane (osobny `@home`). Migawki mieszkają jako
//! `@snapshots/<id>` na poziomie top-level partycji btrfs, a ich metadane
//! trzymamy **poza** migawką w `@snapshots/.meta/<id>.toml`, żeby lista
//! migawki nie wymagała montowania każdej z nich.
//!
//! Ten plik trzyma czyste dane i walidację. Serializacja TOML jest
//! w `metadata`, polityka usuwania w `retention`, a generatory wpisów
//! bootloadera w `entries`.

use serde::{Deserialize, Serialize};

use super::{invalid, SnapshotError};

/// Powód powstania migawki. Dokładnie te cztery wartości zapisujemy
/// w `info.toml` — executor nie może wymyślić własnych.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SnapshotReason {
    /// Migawka przed aktualizacją pakietów (`pre-update`).
    PreUpdate,
    /// Migawka zrobiona ręcznie przez użytkownika (`manual`).
    Manual,
    /// Pierwsza migawka z instalacji systemu (`install`).
    Install,
    /// Migawka przed instalacją pakietu jądra — rezerwowe oznaczenie
    /// dla przyszłych ścieżek instalatora (`pre-install`).
    PreInstall,
}

impl SnapshotReason {
    /// Nazwa zapisywana w TOML (np. `pre-update`).
    pub fn as_str(&self) -> &'static str {
        match self {
            SnapshotReason::PreUpdate => "pre-update",
            SnapshotReason::Manual => "manual",
            SnapshotReason::Install => "install",
            SnapshotReason::PreInstall => "pre-install",
        }
    }
}

/// Bootloader, dla którego migawka ma (albo będzie miała) wpis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Bootloader {
    /// GRUB — czyta kernel z subwoluminu migawki.
    Grub,
    /// Triboot (fork systemd-boot) — kernel musi leżeć na ESP.
    Triboot,
}

impl Bootloader {
    /// Nazwa zapisywana w TOML (`grub` albo `triboot`).
    pub fn as_str(&self) -> &'static str {
        match self {
            Bootloader::Grub => "grub",
            Bootloader::Triboot => "triboot",
        }
    }
}

/// Jedna zmiana pakietu zapisana w migawce: stara wersja → nowa wersja.
///
/// `old_version = None` znaczy „pakietu wcześniej nie było" (instalacja),
/// `new_version = None` znaczy „pakietu już nie ma" (usunięcie).
/// Przynajmniej jedna z wersji musi istnieć — walidacja to sprawdza.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageChange {
    /// Nazwa pakietu, np. `linux-zen`.
    pub name: String,
    /// Wersja sprzed zmiany albo brak, jeśli pakietu nie było.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_version: Option<String>,
    /// Wersja po zmianie albo brak, jeśli pakiet usunięto.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_version: Option<String>,
}

/// Składowa ścieżka subwoluminu migawki dla danego `id`.
pub fn subvolume_path_for(id: &str) -> String {
    format!("@snapshots/{id}")
}

/// Metadane migawki (plik `info.toml` poza migawką, w `@snapshots/.meta/`).
///
/// Rozmiar (`size_gib`) ma jedną definicję: rozmiar exclusive
/// subwoluminu z wyjścia `btrfs subvolume show` (btrfs-progs v7.x:
/// pole `Usage exclusive`, które jest już sumą exclusive danych
/// użytkownika i metadanych; starsze wersje: suma pól
/// `Userdata exclusive` i `Metadata bytes exclusive`), policzony
/// parserem `size::parse_btrfs_subvolume_show_size_gib`. Wymaga włączonej
/// quoty (`btrfs quota enable`), executor woła preferowaną postać
/// `show -b` (dokładne bajty) i tylko przepisuje wynik parsera —
/// nie ma własnego wzoru na rozmiar. Ten moduł sam niczego nie
/// mierzy na dysku, tylko parsuje tekst.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotMeta {
    /// Id migawki — znacznik czasu, np. `20261214-183000`.
    /// Jednocześnie nazwa katalogu `@snapshots/<id>`.
    pub id: String,
    /// Data utworzenia w ISO 8601, np. `2026-12-14T18:30:00+01:00`.
    /// Akceptujemy też samą datę `2026-12-14` (patrz walidacja).
    pub created_at: String,
    /// Powód powstania migawki.
    pub reason: SnapshotReason,
    /// Bootloader, pod który generujemy wpis tej migawki.
    pub bootloader: Bootloader,
    /// Wersja kernela, np. wartość `uname -r` (`6.12.4-1-zen`).
    pub kernel: String,
    /// Rozmiar migawki w GiB: rozmiar exclusive z `btrfs subvolume show`
    /// (v7.x: `Usage exclusive`; legacy: userdata + metadata exclusive)
    /// wg parsera z `size` — jedyna definicja, patrz opis struktury.
    pub size_gib: f64,
    /// Ścieżka subwoluminu: zawsze `@snapshots/<id>`.
    pub subvolume_path: String,
    /// Zmiany pakietów związane z powstaniem migawki (może być pusta,
    /// np. przy migawce ręcznej bez transakcji pacmana).
    #[serde(default)]
    pub package_changes: Vec<PackageChange>,
}

impl SnapshotMeta {
    /// Sprawdza wszystkie pola modelu. Błąd nazywa pole po polsku.
    pub fn validate(&self) -> Result<(), SnapshotError> {
        validate_id(&self.id)?;

        if !is_valid_iso8601(&self.created_at) {
            return Err(invalid(format!(
                "pole `created_at` migawki `{}` musi być poprawną datą ISO 8601 \
                 (np. `2026-12-14T18:30:00+01:00`), jest: `{}`",
                self.id, self.created_at
            )));
        }

        if self.kernel.is_empty()
            || self
                .kernel
                .chars()
                .any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(invalid(format!(
                "pole `kernel` migawki `{}` musi być niepustą wersją kernela \
                 bez spacji (np. `uname -r`), jest: `{}`",
                self.id, self.kernel
            )));
        }

        if !self.size_gib.is_finite() || self.size_gib < 0.0 {
            return Err(invalid(format!(
                "pole `size_gib` migawki `{}` musi być skończoną liczbą nieujemną, jest: {}",
                self.id, self.size_gib
            )));
        }

        let expected_path = subvolume_path_for(&self.id);
        if self.subvolume_path != expected_path {
            return Err(invalid(format!(
                "pole `subvolume_path` migawki `{}` musi być `{expected_path}` \
                 (migawka obejmuje tylko system `@`, nigdy `/home`), jest: `{}`",
                self.id, self.subvolume_path
            )));
        }

        let mut seen_names: Vec<&str> = Vec::new();
        for change in &self.package_changes {
            validate_package_change(change)?;
            if seen_names.contains(&change.name.as_str()) {
                return Err(invalid(format!(
                    "migawka `{}` ma dwie zmiany pakietu `{}` — każda nazwa może wystąpić raz",
                    self.id, change.name
                )));
            }
            seen_names.push(change.name.as_str());
        }

        Ok(())
    }
}

/// Walidacja id migawki: krótki znacznik czasu z liter, cyfr, `-` i `_`.
fn validate_id(id: &str) -> Result<(), SnapshotError> {
    let valid = !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !valid {
        return Err(invalid(format!(
            "pole `id` migawki musi być znacznikiem czasu (litery, cyfry, `-`, `_`, maks. 64 znaki), \
             jest: `{id}`"
        )));
    }
    Ok(())
}

/// Walidacja jednej zmiany pakietu.
fn validate_package_change(change: &PackageChange) -> Result<(), SnapshotError> {
    if change.name.is_empty()
        || change
            .name
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(invalid(format!(
            "nazwa pakietu w `package_changes` musi być niepusta i bez spacji, jest: `{}`",
            change.name
        )));
    }
    let old_ok = change
        .old_version
        .as_deref()
        .is_none_or(|v| !v.is_empty() && !v.chars().any(|c| c.is_whitespace()));
    let new_ok = change
        .new_version
        .as_deref()
        .is_none_or(|v| !v.is_empty() && !v.chars().any(|c| c.is_whitespace()));
    if !old_ok || !new_ok {
        return Err(invalid(format!(
            "wersje pakietu `{}` w `package_changes` muszą być niepuste i bez spacji \
             (stara: {:?}, nowa: {:?})",
            change.name, change.old_version, change.new_version
        )));
    }
    if change.old_version.is_none() && change.new_version.is_none() {
        return Err(invalid(format!(
            "zmiana pakietu `{}` nie ma ani starej, ani nowej wersji — \
             taki wpis nic nie znaczy",
            change.name
        )));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Pomocnicze funkcje dat (bez zewnętrznej biblioteki dat — tylko kalendarz
// gregoriański). Dzielimy je tutaj, bo potrzebują ich i walidacja powyżej,
// i polityka retencji.
// ---------------------------------------------------------------------------

/// Liczba dni w miesiącu (rok potrzebny tylko do lutego).
fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Czyta `len` cyfr dziesiętnych od pozycji `start`. Brak/niecyfra → `None`.
fn fixed_digits(bytes: &[u8], start: usize, len: usize) -> Option<i64> {
    let mut value: i64 = 0;
    for offset in 0..len {
        let byte = bytes.get(start + offset)?;
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value * 10 + i64::from(byte - b'0');
    }
    Some(value)
}

/// Zamienia datę `RRRR-MM-DD` na liczbę dni od cywilnej epoki
/// (algorytm dni od epoki — różnice dwóch takich liczb to odstępy w dniach).
/// Zwraca `None` dla niepoprawnej daty (np. 30 lutego).
pub(crate) fn date_ordinal(date: &str) -> Option<i64> {
    let bytes = date.as_bytes();
    if bytes.len() != 10 || bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return None;
    }
    let year = fixed_digits(bytes, 0, 4)?;
    let month = fixed_digits(bytes, 5, 2)?;
    let day = fixed_digits(bytes, 8, 2)?;
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    Some(days_from_civil(year, month, day))
}

/// Dni od cywilnej epoki dla poprawnej daty (Hinnant, domena publiczna).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let adjusted_year = if month <= 2 { year - 1 } else { year };
    let era = if adjusted_year >= 0 {
        adjusted_year
    } else {
        adjusted_year - 399
    } / 400;
    let year_of_era = adjusted_year - era * 400;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era
}

/// Czy tekst jest akceptowaną przez nas datą ISO 8601?
///
/// Formy: sama data `2026-12-14`, data z czasem
/// `2026-12-14T18:30:00` oraz opcjonalnie sufiks `Z` albo przesunięcie
/// `+01:00` / `-05:00`. Innych wariantów ISO celowo nie przyjmujemy —
/// generator w executorze pisze dokładnie tę jedną formę.
pub(crate) fn is_valid_iso8601(value: &str) -> bool {
    if date_ordinal(value).is_some() {
        return true;
    }
    let bytes = value.as_bytes();
    if bytes.len() < 19 {
        return false;
    }
    if date_ordinal(match value.get(..10) {
        Some(part) => part,
        None => return false,
    })
    .is_none()
    {
        return false;
    }
    if bytes.get(10) != Some(&b'T') || bytes.get(13) != Some(&b':') || bytes.get(16) != Some(&b':')
    {
        return false;
    }
    let hour = match fixed_digits(bytes, 11, 2) {
        Some(v) => v,
        None => return false,
    };
    let minute = match fixed_digits(bytes, 14, 2) {
        Some(v) => v,
        None => return false,
    };
    let second = match fixed_digits(bytes, 17, 2) {
        Some(v) => v,
        None => return false,
    };
    if hour > 23 || minute > 59 || second > 59 {
        return false;
    }
    let suffix = match value.get(19..) {
        Some(s) => s,
        None => return false,
    };
    if suffix.is_empty() || suffix == "Z" {
        return true;
    }
    let suffix_bytes = suffix.as_bytes();
    let sign_ok = matches!(suffix_bytes.first(), Some(b'+') | Some(b'-'));
    if suffix_bytes.len() != 6 || !sign_ok || suffix_bytes.get(3) != Some(&b':') {
        return false;
    }
    let offset_hour = match fixed_digits(suffix_bytes, 1, 2) {
        Some(v) => v,
        None => return false,
    };
    let offset_minute = match fixed_digits(suffix_bytes, 4, 2) {
        Some(v) => v,
        None => return false,
    };
    offset_hour <= 23 && offset_minute <= 59
}

/// Numer dnia dla daty z `created_at` (bierzemy część daty).
/// Zwraca `None`, gdy data jest niepoprawna — retencja traktuje taką
/// migawkę jako uszkodzoną.
pub(crate) fn ordinal_from_created_at(created_at: &str) -> Option<i64> {
    let date_part = created_at.get(..10)?;
    // Po dacie może być koniec tekstu albo separator `T`.
    match created_at.get(10..11) {
        None => date_ordinal(date_part),
        Some("T") => date_ordinal(date_part),
        Some(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn przykladowa() -> SnapshotMeta {
        SnapshotMeta {
            id: "20261214-183000".to_string(),
            created_at: "2026-12-14T18:30:00+01:00".to_string(),
            reason: SnapshotReason::PreUpdate,
            bootloader: Bootloader::Grub,
            kernel: "6.12.4-1-zen".to_string(),
            size_gib: 1.5,
            subvolume_path: "20261214-183000".to_string(),
            package_changes: vec![PackageChange {
                name: "linux-zen".to_string(),
                old_version: Some("6.12.3-1".to_string()),
                new_version: Some("6.12.4-1".to_string()),
            }],
        }
    }

    #[test]
    fn poprawne_metadane_przechodza_walidacje() {
        let mut meta = przykladowa();
        meta.subvolume_path = subvolume_path_for(&meta.id);
        assert!(meta.validate().is_ok());
    }

    #[test]
    fn sciezka_home_odrzucana() {
        let mut meta = przykladowa();
        meta.subvolume_path = "@home".to_string();
        let blad = match meta.validate() {
            Ok(()) => panic!("migawka @home powinna zostać odrzucona"),
            Err(error) => error.to_string(),
        };
        assert!(blad.contains("subvolume_path"), "komunikat: {blad}");
        assert!(blad.contains("/home"), "komunikat: {blad}");
    }

    #[test]
    fn zla_data_odrzucana() {
        let mut meta = przykladowa();
        meta.subvolume_path = subvolume_path_for(&meta.id);
        meta.created_at = "2026-02-30T10:00:00Z".to_string();
        assert!(meta.validate().is_err());
        meta.created_at = "14.12.2026".to_string();
        assert!(meta.validate().is_err());
        meta.created_at = "2026-12-14".to_string();
        assert!(meta.validate().is_ok());
    }

    #[test]
    fn ujemny_rozmiar_odrzucany() {
        let mut meta = przykladowa();
        meta.subvolume_path = subvolume_path_for(&meta.id);
        meta.size_gib = -1.0;
        assert!(meta.validate().is_err());
        meta.size_gib = f64::NAN;
        assert!(meta.validate().is_err());
    }

    #[test]
    fn nazwy_powodow() {
        assert_eq!(SnapshotReason::PreUpdate.as_str(), "pre-update");
        assert_eq!(SnapshotReason::PreInstall.as_str(), "pre-install");
        assert_eq!(Bootloader::Grub.as_str(), "grub");
        assert_eq!(Bootloader::Triboot.as_str(), "triboot");
    }

    #[test]
    fn roznice_dat() {
        let start = match date_ordinal("2026-12-01") {
            Some(v) => v,
            None => panic!("data powinna być poprawna"),
        };
        let koniec = match date_ordinal("2026-12-15") {
            Some(v) => v,
            None => panic!("data powinna być poprawna"),
        };
        assert_eq!(koniec - start, 14);
        assert!(date_ordinal("2026-02-29").is_none());
        assert!(date_ordinal("2024-02-29").is_some());
    }
}
