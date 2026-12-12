//! Plan startu na prawdziwych usługach z Archa — sprawdzenie, że graf
//! nie ma cykli i że plan ma sens.
//!
//! Test opcjonalny: jeśli nie ma `/usr/lib/systemd/system`, jest pomijany.

use std::path::Path;

use trinit_core::graph;
use trinit_core::unit::service::Unit;

#[test]
fn plan_dla_wszystkich_uslug_z_archa_jest_budowany_mimo_cykli() {
    let dir = Path::new("/usr/lib/systemd/system");
    if !dir.is_dir() {
        eprintln!("pomijam: brak {dir:?} (to nie Arch?)");
        return;
    }

    let mut units = Vec::new();
    for entry in std::fs::read_dir(dir).expect("czytanie katalogu usług") {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("service") {
            continue;
        }
        units.push(Unit::load(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())));
    }

    let plan = graph::build_plan(&units).expect("plan dla wszystkich usług z Archa");

    assert!(
        plan.unit_count() >= 300,
        "oczekiwano min. 300 usług, jest {}",
        plan.unit_count()
    );
    assert!(
        plan.waves.len() > 1,
        "wszystko w jednej fali? to podejrzane"
    );
}

#[test]
fn nasze_uslugi_planuja_sie_w_dobrej_kolejnosci() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../services");
    let mut units = Vec::new();

    for subdir in ["system", "user"] {
        let dir = base.join(subdir);
        if !dir.is_dir() {
            continue;
        }
        for entry in std::fs::read_dir(&dir).expect("czytanie services/") {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) == Some("toml") {
                units.push(
                    Unit::load_any(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())),
                );
            }
        }
    }

    let plan = graph::build_plan(&units).expect("nasze usługi powinny się planować");
    let flat: Vec<&str> = plan.flat();

    let dbus = flat.iter().position(|name| *name == "dbus.service");
    let network = flat
        .iter()
        .position(|name| *name == "network-manager.service");

    assert!(dbus.is_some(), "brak dbus.service w planie: {flat:?}");
    assert!(network.is_some(), "brak network-manager.service: {flat:?}");
    assert!(
        dbus < network,
        "dbus musi być przed NetworkManagerem: {flat:?}"
    );
}
