//! Sprawdza, że przykładowe usługi z `services/` (nasz format TOML)
//! faktycznie się walidują. Dzięki temu dokumentacja nie odjedzie od kodu.

use std::path::PathBuf;

use trinit_core::unit::service::Unit;

fn repo_services() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../services")
}

#[test]
fn przykladowe_uslugi_toml_sa_poprawne() {
    let mut checked = 0;

    for subdir in ["system", "user"] {
        let dir = repo_services().join(subdir);
        if !dir.is_dir() {
            continue;
        }

        for entry in std::fs::read_dir(&dir).expect("nie mogę czytać katalogu usług") {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("toml") {
                continue;
            }

            let unit = Unit::load_any(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));

            assert!(
                unit.service.exec_start.is_some(),
                "{}: brak ExecStart",
                path.display()
            );
            assert!(
                unit.description.is_some(),
                "{}: brak Description",
                path.display()
            );

            checked += 1;
        }
    }

    assert!(
        checked >= 3,
        "oczekiwano min. 3 plików TOML, jest {checked}"
    );
}

#[test]
fn dispatching_po_rozszerzeniu_dziala() {
    let toml = repo_services().join("system/dbus.toml");
    let service = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/dbus.service");

    let z_toml = Unit::load_any(&toml).expect("TOML");
    let z_service = Unit::load_any(&service).expect(".service");

    // Nasz dbus.toml używa dbus-daemon (broker wymaga aktywacji gniazdem — etap 7).
    assert_eq!(
        z_toml.service.exec_start.unwrap().program,
        "/usr/bin/dbus-daemon"
    );
    assert_eq!(
        z_service.service.exec_start.unwrap().program,
        "/usr/bin/dbus-broker-launch"
    );
}
