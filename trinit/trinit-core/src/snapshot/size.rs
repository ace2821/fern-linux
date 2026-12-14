//! Jedna definicja rozmiaru migawki: parsowanie wyjścia
//! `btrfs subvolume show -u`.
//!
//! `size_gib` migawki (pole w `info.toml`, patrz `model`) to **suma pól
//! exclusive**: `Userdata exclusive` + `Metadata bytes exclusive`
//! z wyjścia `btrfs subvolume show -u <ścieżka>`. Tylko exclusive —
//! extentów współdzielonych z innymi subwoluminami (np. bieżącym `@`)
//! nie liczymy drugi raz, więc suma po wszystkich migawkach przybliża
//! faktyczne unikalne zużycie dysku przez migawki.
//!
//! Executor (przyszły `fern-snap`) **nie liczy rozmiaru sam**: wywołuje
//! `btrfs` (z `LC_ALL=C`, żeby etykiety pól były po angielsku niezależnie
//! od locale), a tekst przekazany tej funkcji daje jedną, testowaną
//! definicję. Dzięki temu limit `max_disk_percent` w polityce retencji
//! (`retention`) liczy dokładnie to, co tu jest zdefiniowane.
//!
//! Mianownik procentu retencji to natomiast całkowity rozmiar partycji
//! btrfs — patrz `RetentionContext::btrfs_partition_total_gib`.

use super::{invalid, SnapshotError};

/// Etykieta pola danych użytkownika w wyjściu `btrfs subvolume show -u` (en).
const USERDATA_LABEL: &str = "Userdata exclusive";
/// Etykieta pola metadanych w tym samym wyjściu (en).
const METADATA_LABEL: &str = "Metadata bytes exclusive";

/// Parsuje wyjście `btrfs subvolume show -u <ścieżka>` (format angielski,
/// niezależnie od locale systemu — executor powinien wołać `btrfs`
/// z `LC_ALL=C`) i zwraca rozmiar subwoluminu w GiB jako sumę pól
/// `Userdata exclusive` + `Metadata bytes exclusive`.
///
/// Akceptowane jednostki wartości: `B`, `KiB`, `MiB`, `GiB`, `TiB`,
/// `PiB`, `EiB` (zapis `1.23 GiB` albo `1.23GiB`).
///
/// Błędy (po polsku, z nazwą pola): brak któregoś pola exclusive,
/// zduplikowane pole, zła liczba, ujemna/nie skończona wartość
/// albo nieznana jednostka.
pub fn parse_btrfs_subvolume_show_size_gib(show_output: &str) -> Result<f64, SnapshotError> {
    let mut userdata: Option<f64> = None;
    let mut metadata: Option<f64> = None;

    for line in show_output.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix(USERDATA_LABEL) {
            let rest = rest.trim_start_matches(':');
            if userdata.is_some() {
                return Err(invalid(format!(
                    "wyjście `btrfs subvolume show -u` ma dwa pola `{USERDATA_LABEL}` — \
                     oczekiwano dokładnie jednego subwoluminu"
                )));
            }
            userdata = Some(parse_size_value(rest, USERDATA_LABEL)?);
        } else if let Some(rest) = trimmed.strip_prefix(METADATA_LABEL) {
            let rest = rest.trim_start_matches(':');
            if metadata.is_some() {
                return Err(invalid(format!(
                    "wyjście `btrfs subvolume show -u` ma dwa pola `{METADATA_LABEL}` — \
                     oczekiwano dokładnie jednego subwoluminu"
                )));
            }
            metadata = Some(parse_size_value(rest, METADATA_LABEL)?);
        }
    }

    match (userdata, metadata) {
        (Some(userdata_gib), Some(metadata_gib)) => {
            let total = userdata_gib + metadata_gib;
            if !total.is_finite() {
                return Err(invalid(
                    "suma pól exclusive z `btrfs subvolume show -u` nie jest skończoną \
                     liczbą — coś jest nie tak z wyjściem narzędzia"
                        .to_string(),
                ));
            }
            Ok(total)
        }
        (None, None) => Err(invalid(format!(
            "w wyjściu `btrfs subvolume show -u` brakuje pól `{USERDATA_LABEL}` \
             i `{METADATA_LABEL}` — czy to na pewno wyjście z `-u` po angielsku (LC_ALL=C)?"
        ))),
        (None, Some(_)) => Err(invalid(format!(
            "w wyjściu `btrfs subvolume show -u` brakuje pola `{USERDATA_LABEL}`"
        ))),
        (Some(_), None) => Err(invalid(format!(
            "w wyjściu `btrfs subvolume show -u` brakuje pola `{METADATA_LABEL}`"
        ))),
    }
}

/// Parsuje jedną wartość rozmiaru, np. `1.23 GiB`, `456.00 KiB`, `512 B`.
/// Zwraca GiB. `field_label` trafia do komunikatów błędów.
fn parse_size_value(text: &str, field_label: &str) -> Result<f64, SnapshotError> {
    let (number_text, unit_text): (&str, &str) =
        match text.split_whitespace().collect::<Vec<_>>().as_slice() {
            [number, unit] => (*number, *unit),
            [joined] => {
                // Zapis bez spacji, np. `1.23GiB`: liczba to cyfry i kropka
                // na początku, reszta to jednostka.
                let split_at = joined
                    .char_indices()
                    .find(|(_, c)| !(c.is_ascii_digit() || *c == '.'))
                    .map(|(index, _)| index);
                match split_at {
                    Some(index) if index > 0 && index < joined.len() => joined.split_at(index),
                    _ => {
                        return Err(invalid(format!(
                            "pole `{field_label}` w wyjściu `btrfs subvolume show -u` \
                         ma wartość `{text}`, a oczekiwano postaci `1.23 GiB` \
                         (liczba i jednostka B/KiB/MiB/GiB/TiB/PiB/EiB)"
                        )));
                    }
                }
            }
            _ => {
                return Err(invalid(format!(
                    "pole `{field_label}` w wyjściu `btrfs subvolume show -u` \
                 ma wartość `{text}`, a oczekiwano postaci `1.23 GiB` \
                 (liczba i jednostka B/KiB/MiB/GiB/TiB/PiB/EiB)"
                )));
            }
        };

    let value: f64 = match number_text.parse() {
        Ok(value) => value,
        Err(_) => {
            return Err(invalid(format!(
                "pole `{field_label}` w wyjściu `btrfs subvolume show -u` \
                 ma niepoprawną liczbę `{number_text}` (oczekiwano np. `1.23`)"
            )));
        }
    };
    if !value.is_finite() || value < 0.0 {
        return Err(invalid(format!(
            "pole `{field_label}` w wyjściu `btrfs subvolume show -u` \
             ma wartość spoza zakresu (ujemna albo nieskończona): {number_text} {unit_text}"
        )));
    }

    let factor = match unit_factor_gib(unit_text) {
        Some(factor) => factor,
        None => {
            return Err(invalid(format!(
                "pole `{field_label}` w wyjściu `btrfs subvolume show -u` \
                 ma nieznaną jednostkę `{unit_text}`; dozwolone: B, KiB, MiB, GiB, TiB, PiB, EiB"
            )));
        }
    };

    let gib = value * factor;
    if !gib.is_finite() {
        return Err(invalid(format!(
            "pole `{field_label}` w wyjściu `btrfs subvolume show -u` \
             po przeliczeniu na GiB nie jest skończoną liczbą: {number_text} {unit_text}"
        )));
    }
    Ok(gib)
}

/// Ile GiB ma jedna jednostka z wyjścia `btrfs` (potęgi 1024).
fn unit_factor_gib(unit: &str) -> Option<f64> {
    match unit {
        "B" => Some(1.0 / 1_073_741_824.0),
        "KiB" => Some(1.0 / 1_048_576.0),
        "MiB" => Some(1.0 / 1_024.0),
        "GiB" => Some(1.0),
        "TiB" => Some(1_024.0),
        "PiB" => Some(1_048_576.0),
        "EiB" => Some(1_073_741_824.0),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Typowe wyjście `btrfs subvolume show -u` (format en).
    fn show(userdata: &str, metadata: &str) -> String {
        format!(
            "Name:                 @snapshots/20261214-183000\n\
             UUID:                 11111111-2222-3333-4444-555555555555\n\
             Parent UUID:          -\n\
             Received UUID:        -\n\
             Creation time:        2026-12-14 18:30:00 +0100\n\
             Subvolume ID:         300\n\
             Generation:           42\n\
             Gen at creation:      40\n\
             Parent ID:            5\n\
             Top level ID:         5\n\
             Flags:                -\n\
             Send/receive allowed: no\n\
             Usage:                1.50GiB\n\
             Disk usage:           3.12GiB\n\
             Userdata exclusive:   {userdata}\n\
             Metadata bytes exclusive: {metadata}\n\
             Qgroups:              -\n"
        )
    }

    fn parsuje(text: &str) -> f64 {
        match parse_btrfs_subvolume_show_size_gib(text) {
            Ok(gib) => gib,
            Err(error) => panic!("wyjście show powinno się parsować: {error}"),
        }
    }

    fn blad(text: &str) -> String {
        match parse_btrfs_subvolume_show_size_gib(text) {
            Ok(gib) => panic!("oczekiwano błędu, a jest rozmiar: {gib}"),
            Err(error) => error.to_string(),
        }
    }

    fn blisko(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn mala_migawka_kib_plus_bajty() {
        let gib = parsuje(&show("456.00 KiB", "512 B"));
        let oczekiwane = 456.00 / 1_048_576.0 + 512.0 / 1_073_741_824.0;
        assert!(
            blisko(gib, oczekiwane),
            "jest {gib}, oczekiwano {oczekiwane}"
        );
    }

    #[test]
    fn duza_migawka_gib_i_metadane_osobno() {
        let gib = parsuje(&show("1.23 GiB", "120.50 MiB"));
        let oczekiwane = 1.23 + 120.50 / 1_024.0;
        assert!(
            blisko(gib, oczekiwane),
            "jest {gib}, oczekiwano {oczekiwane}"
        );
    }

    #[test]
    fn progi_tib() {
        let gib = parsuje(&show("1.50 TiB", "0.50 TiB"));
        assert!(blisko(gib, 2048.0), "jest {gib}, oczekiwano 2048");
    }

    #[test]
    fn miks_jednostek_daje_sumę_w_gib() {
        // 1024 MiB = dokładnie 1 GiB, więc suma to dokładnie 15 GiB.
        let gib = parsuje(&show("14.00 GiB", "1024.00 MiB"));
        assert_eq!(gib, 15.0);
    }

    #[test]
    fn zapis_bez_spacji_też_dziala() {
        let gib = parsuje(&show("2.50GiB", "512.00MiB"));
        assert!(blisko(gib, 3.0), "jest {gib}, oczekiwano 3");
    }

    #[test]
    fn brak_pol_exclusive_to_blad_z_nazwami_pol() {
        let text = "Name: @snapshots/x\nUsage: 1.50GiB\nDisk usage: 3.12GiB\n";
        let message = blad(text);
        assert!(
            message.contains("Userdata exclusive"),
            "komunikat: {message}"
        );
        assert!(
            message.contains("Metadata bytes exclusive"),
            "komunikat: {message}"
        );
    }

    #[test]
    fn brak_jednego_pola_to_blad() {
        let text = "Userdata exclusive:   1.23 GiB\nQgroups:              -\n";
        let message = blad(text);
        assert!(
            message.contains("Metadata bytes exclusive"),
            "komunikat: {message}"
        );
    }

    #[test]
    fn zla_jednostka_to_blad_z_jednostka_i_polem() {
        let message = blad(&show("1.23 XB", "120.50 MiB"));
        assert!(
            message.contains("Userdata exclusive"),
            "komunikat: {message}"
        );
        assert!(message.contains("XB"), "komunikat: {message}");
        assert!(message.contains("jednostkę"), "komunikat: {message}");
    }

    #[test]
    fn zla_liczba_to_blad_z_polem() {
        let message = blad(&show("duzo GiB", "120.50 MiB"));
        assert!(
            message.contains("Userdata exclusive"),
            "komunikat: {message}"
        );
    }

    #[test]
    fn ujemna_wartosc_to_blad() {
        let message = blad(&show("-1.00 GiB", "120.50 MiB"));
        assert!(
            message.contains("Userdata exclusive"),
            "komunikat: {message}"
        );
    }
}
