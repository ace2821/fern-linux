//! Testy precedencji katalogów usług: katalog bazowy + katalogi nadpisań.
//!
//! Semantyka: nadpisanie to zamiana całej jednostki o tej samej nazwie
//! (nazwie pliku), nie scalanie pól. Brak katalogu nadpisań nie jest błędem.

use std::fs;
use std::path::{Path, PathBuf};

use trinit_core::unit::load_units_in_dirs;
use trinit_core::unit::service::Unit;

/// Świeży katalog testowy w /tmp (unikalny per test i proces).
fn test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "trinit-core-load-dirs-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_unit(dir: &Path, file: &str, body: &str) {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join(file), body).unwrap();
}

fn find<'a>(units: &'a [Unit], name: &str) -> &'a Unit {
    units
        .iter()
        .find(|unit| unit.name == name)
        .unwrap_or_else(|| panic!("brak jednostki {name} w {units:?}"))
}

#[test]
fn ta_sama_nazwa_z_nadpisania_wygrywa_i_nie_scala_pol() {
    let base = test_dir("baza");
    let override_dir = test_dir("nadpisanie");
    write_unit(
        &base,
        "demo.toml",
        "[Unit]\nDescription = \"baza\"\nAfter = [\"baza.service\"]\n\n[Service]\nExecStart = \"/bin/false\"\n",
    );
    write_unit(
        &override_dir,
        "demo.toml",
        "[Unit]\nDescription = \"nadpisanie\"\n\n[Service]\nExecStart = \"/bin/true\"\n",
    );

    let units = load_units_in_dirs(&base, &[&override_dir]).unwrap();

    assert_eq!(units.len(), 1, "jedna jednostka, nie dwie: {units:?}");
    let demo = find(&units, "demo.service");
    // Cała jednostka z /etc: opis z nadpisania…
    assert_eq!(demo.description.as_deref(), Some("nadpisanie"));
    // …a pola tylko z bazy nie przechodzą (to nie merge).
    assert!(
        demo.after.is_empty(),
        "After z bazy nie może zostać: {demo:?}"
    );
    let exec = demo.service.exec_start.as_ref().expect("ExecStart");
    assert_eq!(exec.program, "/bin/true");
}

#[test]
fn rozne_nazwy_z_obu_katalogow_zostaja() {
    let base = test_dir("rozne-baza");
    let override_dir = test_dir("rozne-nadpisanie");
    write_unit(&base, "a.toml", "[Service]\nExecStart = \"/bin/true\"\n");
    write_unit(
        &override_dir,
        "b.toml",
        "[Service]\nExecStart = \"/bin/true\"\n",
    );

    let units = load_units_in_dirs(&base, &[&override_dir]).unwrap();

    let names: Vec<&str> = units.iter().map(|unit| unit.name.as_str()).collect();
    assert_eq!(names, ["a.service", "b.service"]);
}

#[test]
fn brak_katalogu_nadpisan_nie_jest_bledem() {
    let base = test_dir("brak-baza");
    write_unit(&base, "a.toml", "[Service]\nExecStart = \"/bin/true\"\n");
    let missing = base.join("nie-ma-takiego-katalogu");

    let units = load_units_in_dirs(&base, &[&missing]).unwrap();

    assert_eq!(units.len(), 1);
    assert_eq!(units[0].name, "a.service");
}

#[test]
fn pozniejszy_katalog_nadpisan_wygrywa_wczesniejszy() {
    let base = test_dir("kolejno-baza");
    let first = test_dir("kolejno-pierwszy");
    let second = test_dir("kolejno-drugi");
    write_unit(
        &base,
        "demo.toml",
        "[Unit]\nDescription = \"baza\"\n\n[Service]\nExecStart = \"/bin/false\"\n",
    );
    write_unit(
        &first,
        "demo.toml",
        "[Unit]\nDescription = \"pierwszy\"\n\n[Service]\nExecStart = \"/bin/false\"\n",
    );
    write_unit(
        &second,
        "demo.toml",
        "[Unit]\nDescription = \"drugi\"\n\n[Service]\nExecStart = \"/bin/true\"\n",
    );

    let units = load_units_in_dirs(&base, &[&first, &second]).unwrap();

    assert_eq!(units.len(), 1);
    assert_eq!(
        find(&units, "demo.service").description.as_deref(),
        Some("drugi")
    );
}

#[test]
fn katalog_bazowy_musi_istniec() {
    let missing = test_dir("brak-bazy").join("nie-ma");

    let result = load_units_in_dirs(&missing, &[] as &[PathBuf]);

    assert!(result.is_err(), "brak katalogu bazowego to błąd");
}
