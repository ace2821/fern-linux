//! Jedna definicja rozmiaru migawki: parsowanie wyjścia
//! `btrfs subvolume show` oraz całkowitego rozmiaru partycji
//! z `btrfs filesystem usage -b`.
//!
//! `size_gib` migawki (pole w `info.toml`, patrz `model`) to rozmiar
//! **exclusive** subwoluminu: extentów współdzielonych z innymi
//! subwoluminami (np. bieżącym `@` tuż po zrobieniu migawki) nie liczymy
//! drugi raz, więc suma po wszystkich migawkach przybliża faktyczne
//! unikalne zużycie dysku przez migawki.
//!
//! Format zależy od wersji btrfs-progs (zweryfikowano na prawdziwym
//! wyjściu btrfs-progs v7.3 — patrz fixture'y w testach):
//! - **v7.x z quotą włączoną** (`btrfs quota enable`): jedno pole
//!   `Usage exclusive`, które jest **już sumą** exclusive danych
//!   użytkownika i metadanych dla tego subwoluminu (qgroup).
//!   Preferowana postać z `-b`: dokładne bajty bez jednostki
//!   (bez zaokrągleń `5.02MiB`).
//! - **starsze wersje**: para pól `Userdata exclusive` +
//!   `Metadata bytes exclusive` — wynik to ich suma (legacy).
//! - **quota wyłączona**: `show` nie ma żadnego pola exclusive
//!   (tylko `Quota group: n/a`) i parser zwraca błąd — executor/
//!   instalator musi włączyć quotę, inaczej definicji nie da się policzyć.
//!
//! Uwaga na pułapkę v7.3: flaga `-u` przy `subvolume show` znaczy tam
//! `--uuid UUID` (bierze argument!), a nie „exclusive” — nie używać `-u`.
//!
//! Executor (przyszły `fern-snap`) **nie liczy rozmiaru sam**: wywołuje
//! `btrfs` (z `LC_ALL=C`; na v7.3 wyjście pl_PL.UTF-8 było identyczne,
//! ale nie polegamy na tym), a tekst przekazany funkcjom w tym module
//! daje jedną, testowaną definicję — dla migawki i dla mianownika
//! procentu retencji (`RetentionContext::btrfs_partition_total_gib`).

use super::{invalid, SnapshotError};

/// Etykieta pola danych użytkownika w wyjściu starszych wersji
/// `btrfs subvolume show` (en, format legacy).
const USERDATA_LABEL: &str = "Userdata exclusive";
/// Etykieta pola metadanych w tym samym wyjściu legacy (en).
const METADATA_LABEL: &str = "Metadata bytes exclusive";
/// Etykieta pola exclusive w wyjściu btrfs-progs v7.x (en; wymaga quoty).
/// To pole jest już sumą exclusive userdata + metadata.
const USAGE_EXCLUSIVE_LABEL: &str = "Usage exclusive";
/// Nazwa narzędzia w komunikatach błędów parsowania `show`.
const SHOW_SOURCE: &str = "`btrfs subvolume show`";

/// Parsuje wyjście `btrfs subvolume show <ścieżka>` (format angielski —
/// executor powinien wołać `btrfs` z `LC_ALL=C`; preferowane wywołanie
/// to `show -b`, czyli dokładne bajty) i zwraca rozmiar exclusive
/// subwoluminu w GiB.
///
/// Obsługiwane formaty (priorytet w tej kolejności):
/// 1. btrfs-progs v7.x: pole `Usage exclusive` — już suma exclusive
///    userdata + metadata (prezent tylko przy włączonej quocie);
/// 2. starsze wersje: para `Userdata exclusive` + `Metadata bytes
///    exclusive` — zwracana jest ich suma.
///
/// Akceptowane wartości: `B`, `KiB`, `MiB`, `GiB`, `TiB`, `PiB`, `EiB`
/// (zapis `1.23 GiB`, `5.02MiB`) oraz sama liczba bajtów z `-b`
/// (np. `5259264`).
///
/// Uwaga: w btrfs-progs v7.3 flaga `-u` znaczy `--uuid` i bierze
/// argument — **nie** używać `show -u` do rozmiaru.
///
/// Błędy (po polsku, z nazwą pola): brak pól exclusive (m.in. quota
/// wyłączona), zduplikowane pole, zła liczba, ujemna/nie skończona
/// wartość albo nieznana jednostka.
pub fn parse_btrfs_subvolume_show_size_gib(show_output: &str) -> Result<f64, SnapshotError> {
    let mut userdata: Option<f64> = None;
    let mut metadata: Option<f64> = None;
    let mut usage_exclusive: Option<f64> = None;

    for line in show_output.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix(USAGE_EXCLUSIVE_LABEL) {
            let rest = rest.trim_start_matches(':');
            if usage_exclusive.is_some() {
                return Err(invalid(format!(
                    "wyjście {SHOW_SOURCE} ma dwa pola `{USAGE_EXCLUSIVE_LABEL}` — \
                     oczekiwano dokładnie jednego subwoluminu"
                )));
            }
            usage_exclusive = Some(parse_size_value(rest, USAGE_EXCLUSIVE_LABEL, SHOW_SOURCE)?);
        } else if let Some(rest) = trimmed.strip_prefix(USERDATA_LABEL) {
            let rest = rest.trim_start_matches(':');
            if userdata.is_some() {
                return Err(invalid(format!(
                    "wyjście {SHOW_SOURCE} ma dwa pola `{USERDATA_LABEL}` — \
                     oczekiwano dokładnie jednego subwoluminu"
                )));
            }
            userdata = Some(parse_size_value(rest, USERDATA_LABEL, SHOW_SOURCE)?);
        } else if let Some(rest) = trimmed.strip_prefix(METADATA_LABEL) {
            let rest = rest.trim_start_matches(':');
            if metadata.is_some() {
                return Err(invalid(format!(
                    "wyjście {SHOW_SOURCE} ma dwa pola `{METADATA_LABEL}` — \
                     oczekiwano dokładnie jednego subwoluminu"
                )));
            }
            metadata = Some(parse_size_value(rest, METADATA_LABEL, SHOW_SOURCE)?);
        }
    }

    // Format v7.x jest pierwszy w kolejności: jego `Usage exclusive`
    // jest już sumą, której w legacy liczyliśmy z dwóch pól osobno.
    if let Some(exclusive_gib) = usage_exclusive {
        return Ok(exclusive_gib);
    }

    match (userdata, metadata) {
        (Some(userdata_gib), Some(metadata_gib)) => {
            let total = userdata_gib + metadata_gib;
            if !total.is_finite() {
                return Err(invalid(format!(
                    "suma pól exclusive z wyjścia {SHOW_SOURCE} nie jest skończoną \
                     liczbą — coś jest nie tak z wyjściem narzędzia"
                )));
            }
            Ok(total)
        }
        (None, None) => Err(invalid(format!(
            "w wyjściu {SHOW_SOURCE} brakuje pól exclusive (`{USAGE_EXCLUSIVE_LABEL}` \
             w btrfs-progs v7.x albo para `{USERDATA_LABEL}` + `{METADATA_LABEL}` \
             w starszych wersjach) — czy quota jest włączona \
             (`btrfs quota enable <montowanie>`)? Bez quoty pola exclusive nie występują"
        ))),
        (None, Some(_)) => Err(invalid(format!(
            "w wyjściu {SHOW_SOURCE} brakuje pola `{USERDATA_LABEL}` \
             (i pola `{USAGE_EXCLUSIVE_LABEL}`)"
        ))),
        (Some(_), None) => Err(invalid(format!(
            "w wyjściu {SHOW_SOURCE} brakuje pola `{METADATA_LABEL}` \
             (i pola `{USAGE_EXCLUSIVE_LABEL}`)"
        ))),
    }
}

/// Etykieta sekcji `Overall` w wyjściu `btrfs filesystem usage` (en).
const OVERALL_LABEL: &str = "Overall:";
/// Etykieta pola rozmiaru urządzeń w tym wyjściu (en).
const DEVICE_SIZE_LABEL: &str = "Device size";
/// Nazwa narzędzia w komunikatach błędów parsowania `usage`.
const USAGE_SOURCE: &str = "`btrfs filesystem usage`";

/// Parsuje wyjście `btrfs filesystem usage -b <montowanie>` (format en,
/// executor woła z `LC_ALL=C`) i zwraca całkowity rozmiar partycji
/// btrfs w GiB — mianownik procentu retencji
/// (`RetentionContext::btrfs_partition_total_gib`).
///
/// Źródłem jest wyłącznie pole `Device size` z sekcji `Overall:`.
/// Z `-b` wartość jest dokładną liczbą bajtów (np. `268435456`);
/// akceptujemy też postać ludzką bez `-b` (np. `256.00MiB`).
/// Linii per-device (`<ścieżka> Device size: ...`) celowo nie czytamy:
/// `Overall` jest już sumą po wszystkich urządzeniach btrfs.
///
/// Błędy (po polsku, z nazwą pola): brak sekcji `Overall`, brak pola
/// `Device size` w `Overall`, duplikat tego pola, zła liczba,
/// nieznana jednostka albo zerowa/nieskończona wartość.
pub fn parse_btrfs_usage_total_gib(usage_output: &str) -> Result<f64, SnapshotError> {
    let mut in_overall = false;
    let mut found: Option<f64> = None;

    for line in usage_output.lines() {
        let trimmed = line.trim();
        if trimmed == OVERALL_LABEL {
            in_overall = true;
            continue;
        }
        if !in_overall {
            continue;
        }
        if trimmed == "Per-device size:" {
            break;
        }
        if let Some(rest) = trimmed.strip_prefix(DEVICE_SIZE_LABEL) {
            let rest = rest.trim_start_matches(':').trim();
            if found.is_some() {
                return Err(invalid(format!(
                    "wyjście {USAGE_SOURCE} ma dwa pola `{DEVICE_SIZE_LABEL}` \
                     w sekcji `Overall:` — oczekiwano dokładnie jednego"
                )));
            }
            found = Some(parse_usage_total_value(rest)?);
        }
    }

    match found {
        Some(total_gib) => Ok(total_gib),
        None => Err(invalid(format!(
            "w wyjściu {USAGE_SOURCE} brakuje pola `{DEVICE_SIZE_LABEL}` \
             w sekcji `Overall:` — czy to na pewno wyjście \
             `btrfs filesystem usage -b <montowanie>` po angielsku (LC_ALL=C)?"
        ))),
    }
}

/// Parsuje wartość pola `Device size`: surowe bajty z `-b` (sama liczba)
/// albo postać ludzką znaną z `parse_size_value`. Wynik musi być > 0.
fn parse_usage_total_value(text: &str) -> Result<f64, SnapshotError> {
    let gib = parse_size_value(text, DEVICE_SIZE_LABEL, USAGE_SOURCE)?;
    if gib <= 0.0 {
        return Err(invalid(format!(
            "pole `{DEVICE_SIZE_LABEL}` w sekcji `Overall:` wyjścia {USAGE_SOURCE} \
             musi być dodatnie, jest: `{text}`"
        )));
    }
    Ok(gib)
}

/// Parsuje jedną wartość rozmiaru, np. `1.23 GiB`, `456.00 KiB`, `512 B`,
/// `5.02MiB` albo surowe bajty z `-b` (`5259264`). Zwraca GiB.
/// `field_label` i `source_label` trafiają do komunikatów błędów.
fn parse_size_value(
    text: &str,
    field_label: &str,
    source_label: &str,
) -> Result<f64, SnapshotError> {
    let tokens: Vec<&str> = text.split_whitespace().collect();

    // Surowe bajty z `-b`: jedna sama liczba całkowita (bez jednostki).
    if let [joined] = tokens.as_slice() {
        let unsigned = joined.strip_prefix('-').unwrap_or(joined);
        if !unsigned.is_empty() && unsigned.chars().all(|c| c.is_ascii_digit()) {
            if joined.starts_with('-') {
                return Err(invalid(format!(
                    "pole `{field_label}` w wyjściu {source_label} \
                     ma wartość ujemną: `{text}`"
                )));
            }
            let bytes: f64 = match joined.parse() {
                Ok(bytes) => bytes,
                Err(_) => {
                    return Err(invalid(format!(
                        "pole `{field_label}` w wyjściu {source_label} \
                         ma niepoprawną liczbę bajtów `{joined}`"
                    )));
                }
            };
            let gib = bytes / 1_073_741_824.0;
            if !gib.is_finite() {
                return Err(invalid(format!(
                    "pole `{field_label}` w wyjściu {source_label} \
                     po przeliczeniu na GiB nie jest skończoną liczbą: `{text}`"
                )));
            }
            return Ok(gib);
        }
    }

    let (number_text, unit_text): (&str, &str) = match tokens.as_slice() {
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
                        "pole `{field_label}` w wyjściu {source_label} \
                         ma wartość `{text}`, a oczekiwano postaci `1.23 GiB` \
                         (liczba i jednostka B/KiB/MiB/GiB/TiB/PiB/EiB) \
                         albo samych bajtów z `-b`"
                    )));
                }
            }
        }
        _ => {
            return Err(invalid(format!(
                "pole `{field_label}` w wyjściu {source_label} \
                 ma wartość `{text}`, a oczekiwano postaci `1.23 GiB` \
                 (liczba i jednostka B/KiB/MiB/GiB/TiB/PiB/EiB) \
                 albo samych bajtów z `-b`"
            )));
        }
    };

    let value: f64 = match number_text.parse() {
        Ok(value) => value,
        Err(_) => {
            return Err(invalid(format!(
                "pole `{field_label}` w wyjściu {source_label} \
                 ma niepoprawną liczbę `{number_text}` (oczekiwano np. `1.23`)"
            )));
        }
    };
    if !value.is_finite() || value < 0.0 {
        return Err(invalid(format!(
            "pole `{field_label}` w wyjściu {source_label} \
             ma wartość spoza zakresu (ujemna albo nieskończona): {number_text} {unit_text}"
        )));
    }

    let factor = match unit_factor_gib(unit_text) {
        Some(factor) => factor,
        None => {
            return Err(invalid(format!(
                "pole `{field_label}` w wyjściu {source_label} \
                 ma nieznaną jednostkę `{unit_text}`; dozwolone: B, KiB, MiB, GiB, TiB, PiB, EiB"
            )));
        }
    };

    let gib = value * factor;
    if !gib.is_finite() {
        return Err(invalid(format!(
            "pole `{field_label}` w wyjściu {source_label} \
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

    /// Składniowy fixture **legacy** (starsze btrfs-progs): para pól
    /// exclusive. Prawdziwe wyjście v7.3 jest w fixture'ach `PRAWDZIWE_*`
    /// poniżej.
    fn legacy_show(userdata: &str, metadata: &str) -> String {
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
        let gib = parsuje(&legacy_show("456.00 KiB", "512 B"));
        let oczekiwane = 456.00 / 1_048_576.0 + 512.0 / 1_073_741_824.0;
        assert!(
            blisko(gib, oczekiwane),
            "jest {gib}, oczekiwano {oczekiwane}"
        );
    }

    #[test]
    fn duza_migawka_gib_i_metadane_osobno() {
        let gib = parsuje(&legacy_show("1.23 GiB", "120.50 MiB"));
        let oczekiwane = 1.23 + 120.50 / 1_024.0;
        assert!(
            blisko(gib, oczekiwane),
            "jest {gib}, oczekiwano {oczekiwane}"
        );
    }

    #[test]
    fn progi_tib() {
        let gib = parsuje(&legacy_show("1.50 TiB", "0.50 TiB"));
        assert!(blisko(gib, 2048.0), "jest {gib}, oczekiwano 2048");
    }

    #[test]
    fn miks_jednostek_daje_sumę_w_gib() {
        // 1024 MiB = dokładnie 1 GiB, więc suma to dokładnie 15 GiB.
        let gib = parsuje(&legacy_show("14.00 GiB", "1024.00 MiB"));
        assert_eq!(gib, 15.0);
    }

    #[test]
    fn zapis_bez_spacji_też_dziala() {
        let gib = parsuje(&legacy_show("2.50GiB", "512.00MiB"));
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
        let message = blad(&legacy_show("1.23 XB", "120.50 MiB"));
        assert!(
            message.contains("Userdata exclusive"),
            "komunikat: {message}"
        );
        assert!(message.contains("XB"), "komunikat: {message}");
        assert!(message.contains("jednostkę"), "komunikat: {message}");
    }

    #[test]
    fn zla_liczba_to_blad_z_polem() {
        let message = blad(&legacy_show("duzo GiB", "120.50 MiB"));
        assert!(
            message.contains("Userdata exclusive"),
            "komunikat: {message}"
        );
    }

    #[test]
    fn ujemna_wartosc_to_blad() {
        let message = blad(&legacy_show("-1.00 GiB", "120.50 MiB"));
        assert!(
            message.contains("Userdata exclusive"),
            "komunikat: {message}"
        );
    }

    // -----------------------------------------------------------------------
    // Prawdziwe wyjścia z hosta: btrfs-progs v7.3, obraz 256 MiB przez loop,
    // plik 5 MiB w `@`, migawka readonly `@snapshots/test1`
    // (procedura i wnioski: `docs/fern-toml.md`). Wartości i etykiety 1:1
    // z przechwyconego wyjścia; separator pól to tabulatory.
    // -----------------------------------------------------------------------

    /// `btrfs subvolume show` migawki test1 zaraz po utworzeniu, quota
    /// włączona, plik jeszcze współdzielony z `@`: exclusive to sama
    /// metadata (16 KiB), userdata jest współdzielone.
    const PRAWDZIWE_SHOW_TEST1_QUOTA: &str = concat!(
        "@snapshots/test1\n",
        "\tName: \t\t\ttest1\n",
        "\tUUID: \t\t\td2378d8b-ff10-534b-ad43-5fa00f7ba061\n",
        "\tParent UUID: \t\teefc0cda-3fac-6847-8f45-492009cd8889\n",
        "\tReceived UUID: \t\t-\n",
        "\tCreation time: \t\t2026-12-14 19:32:15 +0100\n",
        "\tSubvolume ID: \t\t257\n",
        "\tGeneration: \t\t10\n",
        "\tGen at creation: \t10\n",
        "\tParent ID: \t\t5\n",
        "\tTop level ID: \t\t5\n",
        "\tFlags: \t\t\treadonly\n",
        "\tSend transid: \t\t0\n",
        "\tSend time: \t\t-\n",
        "\tReceive transid: \t0\n",
        "\tReceive time: \t\t-\n",
        "\tSnapshot(s):\n",
        "\tQuota group:\t\t0/257\n",
        "\t  Limit referenced:\t-\n",
        "\t  Limit exclusive:\t-\n",
        "\t  Usage referenced:\t5.02MiB\n",
        "\t  Usage exclusive:\t16.00KiB\n",
    );

    /// To samo po usunięciu pliku 5 MiB z `@` i z `-b` (surowe bajty):
    /// exclusive migawki to dokładnie plik + metadata (5259264 B).
    const PRAWDZIWE_SHOW_TEST1_B_PO_USUNIECIU: &str = concat!(
        "@snapshots/test1\n",
        "\tName: \t\t\ttest1\n",
        "\tUUID: \t\t\td2378d8b-ff10-534b-ad43-5fa00f7ba061\n",
        "\tParent UUID: \t\teefc0cda-3fac-6847-8f45-492009cd8889\n",
        "\tReceived UUID: \t\t-\n",
        "\tCreation time: \t\t2026-12-14 19:32:15 +0100\n",
        "\tSubvolume ID: \t\t257\n",
        "\tGeneration: \t\t10\n",
        "\tGen at creation: \t10\n",
        "\tParent ID: \t\t5\n",
        "\tTop level ID: \t\t5\n",
        "\tFlags: \t\t\treadonly\n",
        "\tSend transid: \t\t0\n",
        "\tSend time: \t\t-\n",
        "\tReceive transid: \t0\n",
        "\tReceive time: \t\t-\n",
        "\tSnapshot(s):\n",
        "\tQuota group:\t\t0/257\n",
        "\t  Limit referenced:\t-\n",
        "\t  Limit exclusive:\t-\n",
        "\t  Usage referenced:\t5259264\n",
        "\t  Usage exclusive:\t5259264\n",
    );

    /// Prawdziwe wyjście bez quoty: brak pól exclusive (`Quota group: n/a`)
    /// — parser musi odmówić, nie zgadywać rozmiaru.
    const PRAWDZIWE_SHOW_TEST1_BEZ_QUOTY: &str = concat!(
        "@snapshots/test1\n",
        "\tName: \t\t\ttest1\n",
        "\tUUID: \t\t\td2378d8b-ff10-534b-ad43-5fa00f7ba061\n",
        "\tParent UUID: \t\teefc0cda-3fac-6847-8f45-492009cd8889\n",
        "\tFlags: \t\t\treadonly\n",
        "\tSnapshot(s):\n",
        "\tQuota group:\t\tn/a\n",
    );

    /// Prawdziwe `btrfs filesystem usage -b` (kluczowa sekcja Overall;
    /// obraz ma 256 MiB = 268435456 B).
    const PRAWDZIWE_USAGE_B: &str = concat!(
        "Overall:\n",
        "    Device size:\t\t 268435456\n",
        "    Device allocated:\t\t  92274688\n",
        "    Device unallocated:\t\t 176160768\n",
        "    Device missing:\t                 0\n",
        "    Device slack:\t\t                 0\n",
        "    Used:\t\t\t           5668864\n",
        "    Free (estimated):\t\t 179306496\t(min: 91226112)\n",
        "    Free (statfs, df):\t\t 178257920\n",
        "    Data ratio:\t\t\t              1.00\n",
        "    Metadata ratio:\t\t              2.00\n",
        "\n",
        "Data,single: Size:8388608, Used:5242880 (62.50%)\n",
        "   /dev/loop0\t   8388608\n",
    );

    /// Prawdziwe `btrfs filesystem usage` bez `-b`: ta sama wartość
    /// w postaci ludzkiej (`256.00MiB`).
    const PRAWDZIWE_USAGE_HUMAN: &str = concat!(
        "Overall:\n",
        "    Device size:\t\t 256.00MiB\n",
        "    Device allocated:\t\t  88.00MiB\n",
        "    Device unallocated:\t\t 168.00MiB\n",
        "    Device missing:\t\t     0.00B\n",
        "    Used:\t\t\t   5.41MiB\n",
        "\n",
        "Data,single: Size:8.00MiB, Used:5.00MiB (62.50%)\n",
        "   /dev/loop0\t   8.00MiB\n",
    );

    fn parsuje_total(text: &str) -> f64 {
        match parse_btrfs_usage_total_gib(text) {
            Ok(gib) => gib,
            Err(error) => panic!("prawdziwe usage powinno się parsować: {error}"),
        }
    }

    fn blad_total(text: &str) -> String {
        match parse_btrfs_usage_total_gib(text) {
            Ok(gib) => panic!("oczekiwano błędu, a jest total: {gib}"),
            Err(error) => error.to_string(),
        }
    }

    #[test]
    fn prawdziwe_show_quota_daje_exclusive_tylko_metadata() {
        // Migawka tuż po utworzeniu: plik jest współdzielony z `@`,
        // więc exclusive to wyłącznie metadata subwoluminu (16 KiB).
        let gib = parsuje(PRAWDZIWE_SHOW_TEST1_QUOTA);
        let oczekiwane = 16.0 / 1_048_576.0;
        assert!(
            blisko(gib, oczekiwane),
            "jest {gib} GiB, oczekiwano {oczekiwane} GiB (16 KiB)"
        );
    }

    #[test]
    fn prawdziwe_show_b_po_usunieciu_pliku_daje_pliki_plus_metadata() {
        // Po usunięciu pliku wyłącznie z `@` jego extenty stają się
        // exclusive migawki: 5 MiB pliku (5242880 B) + 16 KiB metadata
        // (16384 B) = 5259264 B. Wyjście `-b` jest dokładne co do bajta.
        let gib = parsuje(PRAWDZIWE_SHOW_TEST1_B_PO_USUNIECIU);
        assert!(
            blisko(gib * 1_073_741_824.0, 5_259_264.0),
            "jest {gib} GiB, oczekiwano 5259264 B (5 MiB pliku + metadata)"
        );
    }

    #[test]
    fn prawdziwe_show_bez_quoti_to_blad_o_polach_exclusive() {
        let message = blad(PRAWDZIWE_SHOW_TEST1_BEZ_QUOTY);
        assert!(message.contains("Usage exclusive"), "komunikat: {message}");
        assert!(message.contains("quota"), "komunikat: {message}");
    }

    #[test]
    fn prawdziwe_usage_b_daje_total_partycji() {
        let gib = parsuje_total(PRAWDZIWE_USAGE_B);
        assert!(blisko(gib, 0.25), "jest {gib} GiB, oczekiwano 0.25 GiB");
    }

    #[test]
    fn prawdziwe_usage_bez_b_daje_ten_sam_total() {
        let gib = parsuje_total(PRAWDZIWE_USAGE_HUMAN);
        assert!(blisko(gib, 0.25), "jest {gib} GiB, oczekiwano 0.25 GiB");
    }

    #[test]
    fn usage_brak_device_size_w_overall_to_blad() {
        // Pole tylko w linii per-device nie może zostać użyte jako total.
        let text = "Overall:\n    Device allocated:\t\t  92274688\n\nPer-device size:\n      /dev/loop0    Device size:   268435456\n";
        let message = blad_total(text);
        assert!(message.contains("Device size"), "komunikat: {message}");
        assert!(message.contains("Overall"), "komunikat: {message}");
    }

    #[test]
    fn usage_duplikat_device_size_w_overall_to_blad() {
        let text = "Overall:\n    Device size:\t 268435456\n    Device size:\t 268435456\n";
        let message = blad_total(text);
        assert!(message.contains("Device size"), "komunikat: {message}");
    }
}
