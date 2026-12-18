//! Testy menedżera `trinitd` — etap 5a. Uruchamiamy prawdziwy binarka,
//! ale w katalogu z małymi plikami `.toml` (nasz format) lub `.service`.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

/// Katalog testowy w /tmp. Nie usuwamy — to nie mamy prawa, ale plików
/// to tylko kilka i każdy test ma swój katalog (bez kolizji).
fn test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("trinitd-test-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_service(dir: &std::path::Path, file: &str, body: &str) {
    fs::write(dir.join(file), body).unwrap();
}

fn run_manager(dir: &std::path::Path) -> (bool, String) {
    run_manager_with_overrides(dir, &[])
}

/// Uruchamia prawdziwy `trinitd` z dodatkowymi katalogami nadpisań.
fn run_manager_with_overrides(
    dir: &std::path::Path,
    overrides: &[&std::path::Path],
) -> (bool, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_trinitd"));
    command.arg(dir).arg("--no-control-sock");
    for override_dir in overrides {
        command.arg("--override-dir").arg(override_dir);
    }
    let output = command.output().expect("nie mogę uruchomić trinitd");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

#[test]
fn trzy_uslugi_startuja_w_falach() {
    let dir = test_dir("falowy");
    write_service(
        &dir,
        "a.toml",
        "[Service]\nExecStart = \"/bin/sleep 0.2\"\n",
    );
    write_service(
        &dir,
        "b.toml",
        "[Service]\nExecStart = \"/bin/sleep 0.2\"\n",
    );
    write_service(
        &dir,
        "c.toml",
        "[Unit]\nAfter = [\"a.service\", \"b.service\"]\n\n[Service]\nExecStart = \"/bin/sleep 0.2\"\n",
    );

    let (ok, output) = run_manager(&dir);
    assert!(ok, "exit != 0: {output}");
    assert!(output.contains("[START ] a.service"));
    assert!(output.contains("[START ] b.service"));
    assert!(output.contains("[START ] c.service"));

    // c zaczyna się tuż po starcie fal 1, więc całość nie może być
    // sumą 3 × 0,2 s (= 0,6 s). Równolegność daje ~0,2 s + niedokładność.
    if let Some(pos) = output.find("start fal ") {
        let after = &output[pos..];
        let value = after
            .split_whitespace()
            .nth(2)
            .unwrap_or("")
            .trim_end_matches("ms");
        let parsed = value.parse::<f64>();
        if let Ok(ms) = parsed {
            assert!(ms < 500.0, "start fal = {ms} ms, długie: {output}");
        }
    }
}

#[test]
fn usluga_z_badanym_poleceniem_daje_fail() {
    let dir = test_dir("failowy");
    write_service(&dir, "bad.toml", "[Service]\nExecStart = \"/bin/false\"\n");

    let (ok, output) = run_manager(&dir);
    assert!(!ok, "exit != 0 dla /bin/false: {output}");
    assert!(output.contains("[START ] bad.service"));
    assert!(output.contains("[ FAIL ] bad.service"));
}

#[test]
fn nadpisanie_z_etc_wygrywa_przy_starcie() {
    let base = test_dir("nadpisanie-baza");
    let override_dir = test_dir("nadpisanie-etc");
    // Wersja systemowa by padła; nadpisanie administratora ma wygrać.
    write_service(
        &base,
        "getty-tty1.toml",
        "[Unit]\nDescription = \"baza\"\n\n[Service]\nExecStart = \"/bin/false\"\n",
    );
    write_service(
        &override_dir,
        "getty-tty1.toml",
        "[Unit]\nDescription = \"nadpisanie\"\n\n[Service]\nExecStart = \"/bin/true\"\n",
    );

    let (ok, output) = run_manager_with_overrides(&base, &[&override_dir]);
    assert!(ok, "exit != 0: {output}");
    assert!(output.contains("[START ] getty-tty1.service"), "{output}");
    assert!(output.contains("[ KONIEC] getty-tty1.service"), "{output}");
    assert!(
        !output.contains("[ FAIL ] getty-tty1.service"),
        "wersja z bazy nie może wystartować: {output}"
    );
}

#[test]
fn brak_katalogu_nadpisan_przy_starcie_nie_przeszkadza() {
    let dir = test_dir("brak-nadpisania");
    write_service(&dir, "a.toml", "[Service]\nExecStart = \"/bin/true\"\n");
    let missing = dir.join("nie-ma-takiego-katalogu");

    let (ok, output) = run_manager_with_overrides(&dir, &[&missing]);
    assert!(ok, "exit != 0: {output}");
    assert!(output.contains("[START ] a.service"), "{output}");
}

#[test]
fn szablon_z_ogon_ma_plik_jako_pominany() {
    let dir = test_dir("szablon");
    write_service(&dir, "foo@.service", "[Service]\nExecStart=/bin/true\n");

    let (ok, output) = run_manager(&dir);
    assert!(ok, "szablon to pominięcie, nie błąd: {output}");
    assert!(output.contains("pominięty"));
}

#[test]
fn notify_startuje_po_ready() {
    let dir = test_dir("notify");
    // Skrypt wysyłający READY=1 do NOTIFY_SOCKET (jak robią prawdziwe usługi).
    let script = dir.join("ready.py");
    fs::write(
        &script,
        "import os, socket, time\ns = socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM)\ns.sendto(b'READY=1', os.environ['NOTIFY_SOCKET'])\ntime.sleep(0.2)\n",
    )
    .unwrap();
    let body = format!(
        "[Service]\nType = \"notify\"\nExecStart = \"/usr/bin/python3 {}\"\n",
        script.display()
    );
    write_service(&dir, "notify.toml", &body);

    let (ok, output) = run_manager(&dir);
    assert!(ok, "exit != 0: {output}");
    assert!(output.contains("[START ] notify.service"), "{output}");
    assert!(output.contains("[ READY ] notify.service"), "{output}");
    assert!(output.contains("[ KONIEC] notify.service"), "{output}");
}
