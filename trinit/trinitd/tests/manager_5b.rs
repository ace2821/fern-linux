//! Testy integracyjne etapu 5b menedżera `trinitd`: typy usług, User/Group,
//! restart, watchdog, reload, BindsTo/OnFailure, warunki i transakcja targetu.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("trinitd-5b-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(dir: &Path, file: &str, body: &str) {
    fs::write(dir.join(file), body).unwrap();
}

fn run_manager(dir: &Path) -> (bool, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_trinitd"))
        .arg(dir)
        .arg("--no-control-sock")
        .output()
        .expect("nie mogę uruchomić trinitd");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

fn run_manager_args(dir: &Path, extra: &[&str]) -> (bool, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_trinitd"))
        .arg(dir)
        .arg("--no-control-sock")
        .args(extra)
        .output()
        .expect("nie mogę uruchomić trinitd");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

/// Uruchamia menedżera w tle, output do pliku. Zwraca (dziecko, plik outputu).
fn spawn_manager(dir: &Path, out_file: &Path) -> Child {
    let out = fs::File::create(out_file).unwrap();
    Command::new(env!("CARGO_BIN_EXE_trinitd"))
        .arg(dir)
        .arg("--no-control-sock")
        .stdout(Stdio::from(out))
        .stderr(Stdio::null())
        .spawn()
        .expect("nie mogę uruchomić trinitd w tle")
}

fn wait_for_file_content(path: &Path, needle: &str, timeout: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if let Ok(text) = fs::read_to_string(path) {
            if text.contains(needle) {
                return true;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

/// Czeka na zakończenie dziecka z timeoutem; zabija przy przekroczeniu.
fn wait_child(child: &mut Child, timeout: Duration) -> Option<i32> {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.code(),
            Ok(None) => {
                if start.elapsed() > timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => return None,
        }
    }
}

fn current_uid() -> u32 {
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("Uid:") {
            let fields: Vec<&str> = rest.split_whitespace().collect();
            if let Some(second) = fields.get(1) {
                return second.parse().unwrap_or(1000);
            }
        }
    }
    1000
}

fn count_occurrences(text: &str, needle: &str) -> usize {
    text.matches(needle).count()
}

#[test]
fn restart_on_failure_wstaje_po_awarii() {
    let dir = test_dir("restart");
    let counter = dir.join("count.txt");
    let script = dir.join("flaky.py").to_string_lossy().into_owned();
    fs::write(
        &script,
        format!(
            "import os, sys, time\np = r'{}'\nn = 0\nif os.path.exists(p):\n    n = int(open(p).read())\nopen(p, 'w').write(str(n + 1))\nif n < 2:\n    sys.exit(1)\ntime.sleep(0.1)\n",
            counter.display()
        ),
    )
    .unwrap();
    write(
        &dir,
        "flaky.toml",
        &format!(
            "[Service]\nType = \"simple\"\nExecStart = \"/usr/bin/python3 {script}\"\nRestart = \"on-failure\"\nRestartSec = 0\n"
        ),
    );

    let (ok, output) = run_manager(&dir);
    assert!(ok, "exit != 0: {output}");
    assert!(
        count_occurrences(&output, "[RESTART] flaky.service") >= 2,
        "oczekiwano 2 restartów: {output}"
    );
    assert!(output.contains("[ KONIEC] flaky.service"), "{output}");
}

#[test]
fn limit_restartow_nie_zapetla() {
    let dir = test_dir("limit");
    write(
        &dir,
        "bad.toml",
        "[Service]\nExecStart = \"/bin/false\"\nRestart = \"on-failure\"\nRestartSec = 0\n",
    );

    let (ok, output) = run_manager(&dir);
    assert!(!ok, "exit == 0 dla zawsze padającej usługi: {output}");
    assert!(output.contains("przekroczono limit restartów"), "{output}");
    // Start początkowy + 5 restartów = 6 uruchomień.
    assert_eq!(
        count_occurrences(&output, "[START ] bad.service"),
        6,
        "{output}"
    );
}

#[test]
fn oneshot_wykonuje_polecenia_po_kolei() {
    let dir = test_dir("oneshot");
    let marker = dir.join("marker.txt");
    let script = dir.join("append.py").to_string_lossy().into_owned();
    fs::write(
        &script,
        format!(
            "import sys\nopen(r'{}', 'a').write(sys.argv[1])\n",
            marker.display()
        ),
    )
    .unwrap();
    write(
        &dir,
        "seq.service",
        &format!(
            "[Service]\nType=oneshot\nRemainAfterExit=yes\nExecStart=/usr/bin/python3 {script} 1\nExecStart=/usr/bin/python3 {script} 2\n"
        ),
    );

    let (ok, output) = run_manager(&dir);
    assert!(ok, "exit != 0: {output}");
    let content = fs::read_to_string(&marker).unwrap_or_default();
    assert_eq!(content, "12", "kolejność oneshot: {content}");
    assert!(output.contains("[ KONIEC] seq.service"), "{output}");
}

#[test]
fn forking_czeka_na_pidfile() {
    let dir = test_dir("forking");
    let pid_file = dir.join("daemon.pid");
    let script = dir.join("daemon.py").to_string_lossy().into_owned();
    fs::write(
        &script,
        format!(
            "import os, sys, time\nif os.fork() > 0:\n    sys.exit(0)\nopen(r'{}', 'w').write(str(os.getpid()))\ntime.sleep(0.3)\n",
            pid_file.display()
        ),
    )
    .unwrap();
    write(
        &dir,
        "fork.toml",
        &format!(
            "[Service]\nType = \"forking\"\nPIDFile = \"{}\"\nExecStart = \"/usr/bin/python3 {script}\"\n",
            pid_file.display()
        ),
    );

    let (ok, output) = run_manager(&dir);
    assert!(ok, "exit != 0: {output}");
    assert!(output.contains("[ READY ] fork.service"), "{output}");
    assert!(output.contains("[ KONIEC] fork.service"), "{output}");
}

#[test]
fn warunek_niespelniony_pomija_a_asercja_failluje() {
    let dir = test_dir("warunek");
    write(
        &dir,
        "cond.service",
        "[Unit]\nConditionPathExists=/nie-istnieje-trinit-xyz\n[Service]\nExecStart=/bin/true\n",
    );
    let (ok, output) = run_manager(&dir);
    assert!(ok, "warunek to pominięcie, nie błąd: {output}");
    assert!(output.contains("[ POMIN] cond.service"), "{output}");
    assert!(output.contains("warunek niespełniony"), "{output}");

    let dir2 = test_dir("asercja");
    write(
        &dir2,
        "assert.service",
        "[Unit]\nAssertPathExists=/nie-istnieje-trinit-xyz\n[Service]\nExecStart=/bin/true\n",
    );
    let (ok, output) = run_manager(&dir2);
    assert!(!ok, "asercja powinna failować: {output}");
    assert!(output.contains("[ FAIL ] assert.service"), "{output}");
    assert!(output.contains("asercja niespełniona"), "{output}");
}

#[test]
fn user_root_jako_zwykly_uzytkownik_jest_odrzucany() {
    if current_uid() == 0 {
        // Pod rootem User=root jest legalny — test bramki pomijamy.
        return;
    }
    let dir = test_dir("userroot");
    write(
        &dir,
        "rooted.toml",
        "[Service]\nUser = \"root\"\nExecStart = \"/bin/true\"\n",
    );
    let (ok, output) = run_manager(&dir);
    assert!(!ok, "User=root bez roota powinien failować: {output}");
    assert!(output.contains("wymaga roota"), "{output}");
}

#[test]
fn user_biezacego_uzytkownika_dziala() {
    let dir = test_dir("usersame");
    let uid = current_uid();
    write(
        &dir,
        "whoami.toml",
        &format!("[Service]\nUser = \"{uid}\"\nExecStart = \"/usr/bin/id\"\n",),
    );
    let logs = dir.join("logs");
    let (ok, output) = run_manager_args(&dir, &["--log-dir", logs.to_str().unwrap()]);
    assert!(ok, "exit != 0: {output}");
    let log = fs::read_to_string(logs.join("whoami.service.log")).unwrap_or_default();
    assert!(log.contains(&format!("uid={uid}")), "log id: {log}");
}

#[test]
fn success_exit_status_liczy_jako_sukces() {
    let dir = test_dir("success3");
    let script = dir.join("exit3.py").to_string_lossy().into_owned();
    fs::write(&script, "import sys\nsys.exit(3)\n").unwrap();
    write(
        &dir,
        "code3.service",
        &format!("[Service]\nExecStart=/usr/bin/python3 {script}\nSuccessExitStatus=3\n"),
    );
    let (ok, output) = run_manager(&dir);
    assert!(ok, "kod 3 z SuccessExitStatus to sukces: {output}");
    assert!(output.contains("[ KONIEC] code3.service"), "{output}");
}

#[test]
fn exec_stop_post_wykonuje_sie_po_stop() {
    let dir = test_dir("stoppost");
    let marker = dir.join("post.txt");
    let script = dir.join("post.py").to_string_lossy().into_owned();
    fs::write(
        &script,
        format!("open(r'{}', 'w').write('post')\n", marker.display()),
    )
    .unwrap();
    write(
        &dir,
        "poster.service",
        &format!("[Service]\nExecStart=/bin/true\nExecStopPost=/usr/bin/python3 {script}\n"),
    );
    let (ok, output) = run_manager(&dir);
    assert!(ok, "exit != 0: {output}");
    assert!(marker.exists(), "ExecStopPost nie wykonał się: {output}");
}

#[test]
fn binds_to_zatrzymuje_zalezna_po_awarii() {
    let dir = test_dir("binds");
    write(&dir, "a.toml", "[Service]\nExecStart = \"/bin/false\"\n");
    write(
        &dir,
        "b.toml",
        "[Unit]\nBindsTo = [\"a.service\"]\n\n[Service]\nExecStart = \"/bin/sleep 5\"\n",
    );

    let (ok, output) = run_manager(&dir);
    assert!(!ok, "awaria a.service to fail: {output}");
    assert!(output.contains("BindsTo a.service padła"), "{output}");
    assert!(output.contains("[ ZATRZYMANY] b.service"), "{output}");
}

#[test]
fn on_failure_startuje_usluge_ratunkowa() {
    let dir = test_dir("onfailure");
    write(
        &dir,
        "bad.toml",
        "[Unit]\nOnFailure = [\"ratunkowa.service\"]\n\n[Service]\nExecStart = \"/bin/false\"\n\n[Install]\nWantedBy = [\"multi-user.target\"]\n",
    );
    write(
        &dir,
        "ratunkowa.toml",
        "[Service]\nExecStart = \"/bin/true\"\n",
    );

    // Przez target: ratunkowa NIE startuje przy boocie, tylko po awarii bad.
    let (ok, output) = run_manager_args(&dir, &["--target", "multi-user.target"]);
    assert!(!ok, "bad padła, więc exit != 0: {output}");
    assert!(output.contains("OnFailure ratunkowa.service"), "{output}");
    assert!(output.contains("[ KONIEC] ratunkowa.service"), "{output}");
}

#[test]
fn target_multi_user_startuje_tylko_transakcje() {
    let dir = test_dir("target");
    write(
        &dir,
        "a.toml",
        "[Unit]\nRequires = [\"dep.service\"]\n\n[Service]\nExecStart = \"/bin/sleep 0.1\"\n\n[Install]\nWantedBy = [\"multi-user.target\"]\n",
    );
    write(
        &dir,
        "dep.toml",
        "[Service]\nExecStart = \"/bin/sleep 0.1\"\n",
    );
    write(
        &dir,
        "other.toml",
        "[Service]\nExecStart = \"/bin/sleep 0.1\"\n\n[Install]\nWantedBy = [\"graphical.target\"]\n",
    );
    write(
        &dir,
        "plain.toml",
        "[Service]\nExecStart = \"/bin/sleep 0.1\"\n",
    );

    let (ok, output) = run_manager_args(&dir, &["--target", "multi-user.target"]);
    assert!(ok, "exit != 0: {output}");
    assert!(output.contains("[START ] a.service"), "{output}");
    assert!(output.contains("[START ] dep.service"), "{output}");
    assert!(!output.contains("[START ] other.service"), "{output}");
    assert!(!output.contains("[START ] plain.service"), "{output}");
}

#[test]
fn watchdog_timeout_failluje_usluge() {
    let dir = test_dir("watchdog");
    let script = dir
        .join("ready_no_watchdog.py")
        .to_string_lossy()
        .into_owned();
    fs::write(
        &script,
        "import os, socket, time\ns = socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM)\ns.sendto(b'READY=1', os.environ['NOTIFY_SOCKET'])\ntime.sleep(10)\n",
    )
    .unwrap();
    write(
        &dir,
        "wd.toml",
        &format!(
            "[Service]\nType = \"notify\"\nWatchdogSec = 1\nExecStart = \"/usr/bin/python3 {script}\"\n"
        ),
    );

    let (ok, output) = run_manager(&dir);
    assert!(!ok, "watchdog timeout to fail: {output}");
    assert!(output.contains("watchdog"), "{output}");
    assert!(output.contains("[ FAIL ] wd.service"), "{output}");
}

#[test]
fn sigterm_zatrzymanie_to_zatrzymany_nie_blad() {
    let dir = test_dir("sigterm");
    write(
        &dir,
        "sleeper.toml",
        "[Service]\nExecStart = \"/bin/sleep 30\"\n",
    );
    let out_file = dir.join("manager.out");
    let mut child = spawn_manager(&dir, &out_file);
    assert!(
        wait_for_file_content(
            &out_file,
            "[START ] sleeper.service",
            Duration::from_secs(5)
        ),
        "brak START"
    );
    let pid = child.id().to_string();
    let _ = Command::new("kill").args(["-TERM", &pid]).status();
    let code = wait_child(&mut child, Duration::from_secs(7));
    let output = fs::read_to_string(&out_file).unwrap_or_default();
    assert_eq!(code, Some(0), "SIGTERM-stop to sukces: {output}");
    assert!(output.contains("[ ZATRZYMANY] sleeper.service"), "{output}");
    assert!(output.contains("0 błędów"), "{output}");
}

#[test]
fn sigusr1_przeladowuje_notify_reload() {
    let dir = test_dir("reload");
    let done = dir.join("done.txt");
    let script = dir.join("reloadable.py").to_string_lossy().into_owned();
    fs::write(
        &script,
        format!(
            "import os, signal, socket, time\nstate = {{'reloaded': False}}\ndef handler(signum, frame):\n    state['reloaded'] = True\nsignal.signal(signal.SIGUSR1, handler)\ns = socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM)\ndef send():\n    s.sendto(b'READY=1', os.environ['NOTIFY_SOCKET'])\nsend()\nwhile not state['reloaded']:\n    time.sleep(0.05)\nsend()\nopen(r'{}', 'w').write('done')\ntime.sleep(0.1)\n",
            done.display()
        ),
    )
    .unwrap();
    write(
        &dir,
        "rel.toml",
        &format!(
            "[Service]\nType = \"notify-reload\"\nExecStart = \"/usr/bin/python3 {script}\"\n"
        ),
    );
    let out_file = dir.join("manager.out");
    let mut child = spawn_manager(&dir, &out_file);
    assert!(
        wait_for_file_content(&out_file, "[ READY ] rel.service", Duration::from_secs(5)),
        "brak READY"
    );
    let pid = child.id().to_string();
    let _ = Command::new("kill").args(["-USR1", &pid]).status();
    let code = wait_child(&mut child, Duration::from_secs(7));
    let output = fs::read_to_string(&out_file).unwrap_or_default();
    assert_eq!(code, Some(0), "reload kończy się sukcesem: {output}");
    assert!(done.exists(), "skrypt nie zobaczył SIGUSR1: {output}");
    assert!(output.contains("[RELOAD] rel.service"), "{output}");
}

#[test]
fn dbus_bezwbusname_startuje_jak_simple() {
    // Bez BusName nie ma na co czekać w busie — traktujemy jak simple
    // (z ostrzeżeniem). Pełne czekanie wymaga działającego busa.
    let dir = test_dir("dbusnobus");
    write(
        &dir,
        "dbusnobus.toml",
        "[Service]\nType = \"dbus\"\nExecStart = \"/bin/sleep 0.1\"\n",
    );
    let (ok, output) = run_manager(&dir);
    assert!(ok, "exit != 0: {output}");
    assert!(output.contains("[START ] dbusnobus.service"), "{output}");
}

#[test]
fn prawdziwy_setuid_jako_root() {
    // Prawdziwa zmiana tożsamości wymaga roota. Biegając jako zwykły
    // użytkownik test się pomija (odrzucenie bez uprawnień pokrywa
    // user_root_jako_zwykly_uzytkownik_jest_odrzucany). Uruchomienie
    // pakietu pod sudo pokazuje tu realny uid=... (nobody) w logu `id`.
    if current_uid() != 0 {
        return;
    }
    let nobody_uid = fs::read_to_string("/etc/passwd")
        .unwrap_or_default()
        .lines()
        .find_map(|line| {
            let fields: Vec<&str> = line.split(':').collect();
            if fields.first() == Some(&"nobody") {
                fields.get(2).and_then(|uid| uid.parse::<u32>().ok())
            } else {
                None
            }
        })
        .expect("/etc/passwd: brak użytkownika nobody");
    let dir = test_dir("rootuid");
    write(
        &dir,
        "whoami.toml",
        "[Service]\nUser = \"nobody\"\nExecStart = \"/usr/bin/id\"\n",
    );
    let logs = dir.join("logs");
    let (ok, output) = run_manager_args(&dir, &["--log-dir", logs.to_str().unwrap()]);
    assert!(ok, "exit != 0: {output}");
    let log = fs::read_to_string(logs.join("whoami.service.log")).unwrap_or_default();
    assert!(
        log.contains(&format!("uid={nobody_uid}(nobody)")),
        "log id: {log}"
    );
}
