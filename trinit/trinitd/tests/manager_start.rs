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
    let ms = output
        .split_once("Time: group startup ")
        .and_then(|(_, tail)| tail.split_whitespace().next())
        .and_then(|value| value.parse::<f64>().ok())
        .unwrap_or_else(|| panic!("Brak czasu startu: {output}"));
    assert!(ms < 500.0, "start fal = {ms} ms, długie: {output}");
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
    assert!(output.contains("[ DONE ] getty-tty1.service"), "{output}");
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
    assert!(
        output.contains("[ SKIP ] foo@.service: template @.service requires an instance"),
        "{output}"
    );
    assert!(
        output.contains("Summary: 0 started, 0 failed, 1 skipped"),
        "{output}"
    );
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
    write_service(
        &dir,
        "client.service",
        "[Unit]\nAfter=notify.service\n[Service]\nExecStart=/bin/true\n",
    );

    let (ok, output) = run_manager(&dir);
    assert!(ok, "exit != 0: {output}");
    assert!(output.contains("[START ] notify.service"), "{output}");
    assert!(output.contains("[ READY ] notify.service"), "{output}");
    assert!(output.contains("[ DONE ] notify.service"), "{output}");
    assert!(
        output.find("[ READY ] notify.service").unwrap()
            < output.find("[START ] client.service").unwrap(),
        "{output}"
    );
}

#[test]
fn logowanie_czeka_na_zakonczenie_montowania() {
    let dir = test_dir("montowanie");
    write_service(&dir, "mount.service",
        "[Unit]\nBefore=login.service\n[Service]\nType=oneshot\nRemainAfterExit=yes\nExecStart=/bin/sleep 0.12\n");
    write_service(&dir, "login.service", "[Service]\nExecStart=/bin/true\n");
    let (ok, output) = run_manager(&dir);
    assert!(ok, "{output}");
    assert!(
        output.find("[ DONE ] mount.service").unwrap()
            < output.find("[START ] login.service").unwrap(),
        "{output}"
    );
}

#[test]
fn po_awarii_oneshot_tylko_requires_blokuje_start() {
    let dir = test_dir("requires");
    write_service(
        &dir,
        "a.service",
        "[Service]\nType=oneshot\nExecStart=/bin/false\n",
    );
    write_service(
        &dir,
        "b.service",
        "[Unit]\nAfter=a.service\nRequires=a.service\n[Service]\nExecStart=/bin/true\n",
    );
    write_service(
        &dir,
        "c.service",
        "[Unit]\nAfter=a.service\nWants=a.service\n[Service]\nExecStart=/bin/true\n",
    );
    let (ok, output) = run_manager(&dir);
    assert!(!ok && !output.contains("[START ] b.service"), "{output}");
    assert!(output.contains("[START ] c.service"), "{output}");
}

#[test]
fn komunikaty_startu_i_bledy_konfiguracji_sa_po_angielsku() {
    let dir = test_dir("boot-language");
    write_service(
        &dir,
        "example.service",
        "[Unit]\nAfter=example.service\n[Service]\nExecStart=/bin/true\n",
    );
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_trinitd"))
            .arg(&dir)
            .arg("--no-control-sock")
            .env("LANG", "pl_PL.UTF-8")
            .output()
            .expect("nie można uruchomić trinitd")
    };
    let result = run();
    let output = String::from_utf8_lossy(&result.stdout);
    assert!(result.status.success(), "{output}");
    for message in [
        "[ WARN ] ignoring self-reference",
        "[START ] example.service",
        "[  OK  ] Startup complete: 1 started, 0 skipped",
        "[ DONE ] example.service: exit code 0",
        "Summary: 1 started, 0 failed",
    ] {
        assert!(output.contains(message), "{output}");
    }

    write_service(&dir, "example.service", "[Service]\ninvalid\n");
    let result = run();
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(!result.status.success());
    assert!(
        error.contains("loading services: line 2: expected `key=value`"),
        "{error}"
    );
}
