//! Test integracyjny: parser musi czytać prawdziwe pliki `.service` z Archa
//! bez błędu. Kopie plików leżą w `tests/fixtures/` — nie czytamy
//! `/usr/lib/systemd/system` w testach, bo to zależy od tego, co jest
//! zainstalowane na maszynie.
//!
//! Fixtures pochodzą z pakietów Archa (systemd, NetworkManager, bluez).
//! Są tylko do odczytu i nigdy ich nie modyfikujemy.

use std::path::PathBuf;

use trinit_core::unit::ini;

/// Katalog z fixtures obok pliku testu.
fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

#[test]
fn kazdy_fixture_parsuje_sie_bez_bledu() {
    let dir = fixtures_dir();
    let mut sprawdzone = 0;

    for entry in std::fs::read_dir(&dir).expect("brak katalogu tests/fixtures") {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("service") {
            continue;
        }

        let ini = ini::load_file(&path)
            .unwrap_or_else(|e| panic!("nie udało się sparsować {}: {e}", path.display()));

        assert!(
            !ini.sections.is_empty(),
            "{} nie ma żadnej sekcji",
            path.display()
        );
        assert!(
            ini.section("Unit").is_some() || ini.section("Service").is_some(),
            "{} nie ma sekcji [Unit] ani [Service]",
            path.display()
        );

        sprawdzone += 1;
    }

    assert!(
        sprawdzone >= 3,
        "oczekiwano min. 3 fixtures, jest {sprawdzone}"
    );
}

#[test]
fn dbus_service_ma_oczekiwane_pola() {
    let path = fixtures_dir().join("dbus.service");
    let ini = ini::load_file(&path).expect("dbus.service powinien się sparsować");

    let service = ini.section("Service").expect("sekcja [Service]");
    let exec = service.get("ExecStart").expect("pole ExecStart");
    assert!(
        exec.contains("dbus-broker") || exec.contains("dbus-daemon"),
        "ExecStart powinien wskazywać brokera D-Bus, jest: {exec}"
    );

    // dbus.service z Archa używa aktywacji gniazdem (`Requires=dbus.socket`
    // + `Type=notify-reload`) — to znana pułapka opisana w AGENTS.md.
    // Test pilnuje, że parser to widzi, żeby dokumentacja nie odjechała
    // od rzeczywistości.
    let unit = ini.section("Unit").expect("sekcja [Unit]");
    assert_eq!(unit.get("Requires"), Some("dbus.socket"));
    assert_eq!(service.get("Type"), Some("notify-reload"));
}
