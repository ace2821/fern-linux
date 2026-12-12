//! Test „na żywym organizmie”: parser modelu musi przejść przez **wszystkie**
//! pliki `.service` zainstalowane w systemie, bez paniki i bez błędu.
//!
//! To test opcjonalny — jeśli katalogu nie ma (np. inne distro), test jest
//! pomijany, a nie czerwony. Twarde wymagania sprawdzają fixtures w repo.

use std::path::Path;

use trinit_core::unit::service::Unit;

const SYSTEMD_UNITS: &str = "/usr/lib/systemd/system";

#[test]
fn wszystkie_uslugi_z_archa_parsuja_sie() {
    let dir = Path::new(SYSTEMD_UNITS);
    if !dir.is_dir() {
        eprintln!("pomijam: brak {SYSTEMD_UNITS} (to nie Arch?)");
        return;
    }

    let mut parsed = 0;
    let mut problems = Vec::new();

    for entry in std::fs::read_dir(dir).expect("nie mogę czytać katalogu usług") {
        let path = entry.expect("błąd katalogu").path();
        if path.extension().and_then(|e| e.to_str()) != Some("service") {
            continue;
        }

        match Unit::load(&path) {
            Ok(unit) => {
                parsed += 1;
                // Usługa, która nie ma żadnego polecenia, powinna nas
                // o tym ostrzec — inaczej menedżer „wisi” bez powodu.
                if unit.service.exec_start.is_none()
                    && unit.service.exec_stop.is_none()
                    && unit.warnings.is_empty()
                {
                    problems.push(format!(
                        "{}: brak ExecStart/ExecStop i brak ostrzeżeń",
                        unit.name
                    ));
                }
            }
            Err(error) => problems.push(format!("{}: {error}", path.display())),
        }
    }

    assert!(
        parsed > 300,
        "sparsowano tylko {parsed} plików — coś nie tak"
    );
    assert!(
        problems.is_empty(),
        "problemy z {} plikami:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

#[test]
fn usluga_z_samym_execstop_jest_obslugiwana() {
    // Prawdziwy przypadek z Archa: usługa ma tylko ExecStop + RemainAfterExit.
    let unit = Unit::load("/usr/lib/systemd/system/systemd-homed-activate.service")
        .expect("parsowanie systemd-homed-activate");
    assert!(unit.service.exec_start.is_none());
    assert_eq!(unit.service.exec_stop.as_ref().unwrap().program, "homectl");
    assert!(unit.service.remain_after_exit);
    assert!(!unit
        .warnings
        .iter()
        .any(|w| w.contains("nie ma czego uruchomić")));
}

#[test]
fn networkmanager_ma_sensowny_model() {
    let unit = Unit::load("tests/fixtures/NetworkManager.service").expect("parsowanie NM");

    assert_eq!(unit.name, "NetworkManager.service");
    assert_eq!(
        unit.service.exec_start.as_ref().unwrap().program,
        "/usr/bin/NetworkManager"
    );
    assert_eq!(
        unit.service.exec_start.as_ref().unwrap().args,
        vec!["--no-daemon"]
    );
    assert!(unit.after.iter().any(|dep| dep == "dbus.service"));
    assert_eq!(unit.install.wanted_by, vec!["multi-user.target"]);
    // Sandbox i inne nieobsługiwane klucze nie mogą wywalić usługi.
    assert!(unit.warnings.iter().all(|w| !w.contains("ProtectSystem")));
}

#[test]
fn dbus_broker_jest_rozpoznany() {
    let unit = Unit::load("tests/fixtures/dbus.service").expect("parsowanie dbus");

    let exec = unit.service.exec_start.as_ref().expect("ExecStart");
    assert_eq!(exec.program, "/usr/bin/dbus-broker-launch");
    assert_eq!(exec.args, vec!["--scope", "system", "--audit"]);
    assert_eq!(
        unit.service.service_type.as_str(),
        "notify",
        "notify-reload ma być potraktowany jak notify"
    );
}

#[test]
fn bluetooth_jest_rozpoznany_mimo_type_dbus() {
    let unit = Unit::load("tests/fixtures/bluetooth.service").expect("parsowanie bluetooth");

    assert_eq!(unit.service.service_type.as_str(), "dbus");
    assert_eq!(unit.service.bus_name.as_deref(), Some("org.bluez"));
    assert!(
        unit.warnings.iter().any(|w| w.contains("busie")),
        "brak ostrzeżenia o Type=dbus"
    );
}
