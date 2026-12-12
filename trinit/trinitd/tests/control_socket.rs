//! Testy gniazda sterowania (etap 5c): protokół tekstowy, status/start/stop/
//! restart/poweroff przez surowe połączenie oraz end-to-end przez `trictl`,
//! gdy binarka jest dostępna obok (pełny `cargo test` workspace).

use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("trinitd-ctrl-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(dir: &Path, file: &str, body: &str) {
    fs::write(dir.join(file), body).unwrap();
}

fn spawn_manager(dir: &Path, sock: &Path, out_file: &Path) -> Child {
    spawn_manager_extra(dir, sock, out_file, &[])
}

fn spawn_manager_extra(dir: &Path, sock: &Path, out_file: &Path, extra: &[&str]) -> Child {
    let out = fs::File::create(out_file).unwrap();
    Command::new(env!("CARGO_BIN_EXE_trinitd"))
        .arg(dir)
        .args(["--control-sock", sock.to_str().unwrap()])
        .arg("--log-dir")
        .arg(dir.join("logs"))
        .arg("--target")
        .arg("multi-user.target")
        .args(extra)
        .stdout(Stdio::from(out))
        .stderr(Stdio::null())
        .spawn()
        .expect("nie mogę uruchomić trinitd")
}

fn send(sock: &Path, line: &str) -> String {
    let start = Instant::now();
    loop {
        match UnixStream::connect(sock) {
            Ok(mut stream) => {
                writeln!(stream, "{line}").unwrap();
                let _ = stream.shutdown(std::net::Shutdown::Write);
                let mut response = String::new();
                stream.read_to_string(&mut response).unwrap();
                return response;
            }
            Err(error) => {
                if start.elapsed() > Duration::from_secs(5) {
                    panic!("nie mogę połączyć się z {sock:?}: {error}");
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

fn wait_status(sock: &Path, needle: &str, timeout: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        let status = send(sock, "status");
        if status.contains(needle) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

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

fn kill_manager(child: &mut Child) {
    let pid = child.id().to_string();
    let _ = Command::new("kill").args(["-TERM", &pid]).status();
    let _ = wait_child(child, Duration::from_secs(7));
}

#[test]
fn sterowanie_status_start_stop_restart_poweroff() {
    let dir = test_dir("pelny");
    write(
        &dir,
        "sleeper.toml",
        "[Service]\nExecStart = \"/bin/sleep 30\"\n\n[Install]\nWantedBy = [\"multi-user.target\"]\n",
    );
    write(
        &dir,
        "other.toml",
        "[Service]\nExecStart = \"/bin/sleep 30\"\n\n[Install]\nWantedBy = [\"graphical.target\"]\n",
    );
    write(
        &dir,
        "quick.toml",
        "[Service]\nExecStart = \"/bin/true\"\n\n[Install]\nWantedBy = [\"multi-user.target\"]\n",
    );
    let sock = dir.join("control.sock");
    let out_file = dir.join("manager.out");
    let mut child = spawn_manager(&dir, &sock, &out_file);

    let pong = send(&sock, "ping");
    assert!(pong.contains("pong"), "ping: {pong}");
    assert!(pong.trim_end().ends_with("OK"), "ping: {pong}");

    assert!(
        wait_status(&sock, "sleeper.service running", Duration::from_secs(5)),
        "sleeper nie ruszył"
    );
    assert!(
        wait_status(&sock, "quick.service inactive", Duration::from_secs(5)),
        "quick powinien być inactive"
    );
    let other = send(&sock, "status other.service");
    assert!(other.contains("not-started"), "other: {other}");
    let other_short = send(&sock, "status other");
    assert!(
        other_short.contains("not-started"),
        "other (skrót): {other_short}"
    );

    let stop_other = send(&sock, "stop other.service");
    assert!(stop_other.contains("ERR"), "stop niezaczętej: {stop_other}");

    let unknown = send(&sock, "start nie-istnieje.service");
    assert!(unknown.contains("ERR"), "nieznana: {unknown}");

    let start = send(&sock, "start other.service");
    assert!(
        start.contains("uruchomiono other.service"),
        "start: {start}"
    );
    assert!(
        wait_status(&sock, "other.service running", Duration::from_secs(5)),
        "other nie running po starcie"
    );

    let restart = send(&sock, "restart other.service");
    assert!(
        restart.contains("restartuję other.service"),
        "restart: {restart}"
    );
    assert!(
        wait_status(&sock, "other.service running", Duration::from_secs(5)),
        "other nie running po restarcie"
    );

    let stop = send(&sock, "stop other.service");
    // Między stopem a restartem odpowiedź może być o anulowanym restarcie.
    assert!(stop.contains("zatrzym"), "stop: {stop}");
    assert!(
        wait_status(&sock, "other.service stopped", Duration::from_secs(5)),
        "other nie stopped po stopie"
    );

    let poweroff = send(&sock, "poweroff");
    assert!(poweroff.contains("OK"), "poweroff: {poweroff}");
    let code = wait_child(&mut child, Duration::from_secs(7));
    let output = fs::read_to_string(&out_file).unwrap_or_default();
    assert_eq!(code, Some(0), "manager po poweroff: {output}");
    assert!(
        output.contains("[ ZATRZYMANY] sleeper.service"),
        "sleeper zatrzymany przez poweroff: {output}"
    );
}

#[test]
fn sterowanie_bledy_protokolu() {
    let dir = test_dir("bledy");
    write(
        &dir,
        "sleeper.toml",
        "[Service]\nExecStart = \"/bin/sleep 30\"\n\n[Install]\nWantedBy = [\"multi-user.target\"]\n",
    );
    let sock = dir.join("control.sock");
    let out_file = dir.join("manager.out");
    let mut child = spawn_manager(&dir, &sock, &out_file);
    let _ = send(&sock, "ping");

    let unknown_cmd = send(&sock, "frobnicate");
    assert!(
        unknown_cmd.contains("ERR"),
        "nieznana komenda: {unknown_cmd}"
    );
    let no_arg = send(&sock, "start");
    assert!(no_arg.contains("ERR"), "start bez nazwy: {no_arg}");
    let reload = send(&sock, "reload");
    assert!(reload.contains("ERR"), "reload bez notify-reload: {reload}");

    kill_manager(&mut child);
}

fn locate_trictl() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    // target/debug/build/trinitd/<hash>/out/<test> -> target/debug/trictl
    let debug_dir = exe.ancestors().nth(4)?;
    let candidate = debug_dir.join("trictl");
    if candidate.is_file() {
        Some(candidate)
    } else {
        None
    }
}

#[test]
fn trictl_status_i_stop_e2e() {
    let Some(trictl) = locate_trictl() else {
        eprintln!("pomijam: brak binarki trictl obok testu (pełny cargo test ją buduje)");
        return;
    };
    let dir = test_dir("trictl");
    write(
        &dir,
        "sleeper.toml",
        "[Service]\nExecStart = \"/bin/sleep 30\"\n\n[Install]\nWantedBy = [\"multi-user.target\"]\n",
    );
    let sock = dir.join("control.sock");
    let out_file = dir.join("manager.out");
    let mut child = spawn_manager(&dir, &sock, &out_file);
    assert!(
        wait_status(&sock, "sleeper.service running", Duration::from_secs(5)),
        "sleeper nie ruszył"
    );

    let status = Command::new(&trictl)
        .arg("status")
        .env("TRINIT_CONTROL_SOCK", &sock)
        .output()
        .expect("trictl status");
    let text = String::from_utf8_lossy(&status.stdout).into_owned();
    assert!(status.status.success(), "trictl status: {text}");
    assert!(
        text.contains("sleeper.service running"),
        "trictl status: {text}"
    );

    let stop = Command::new(&trictl)
        .args(["stop", "sleeper.service"])
        .env("TRINIT_CONTROL_SOCK", &sock)
        .output()
        .expect("trictl stop");
    assert!(stop.status.success(), "trictl stop: {:?}", stop.status);

    assert!(
        wait_status(&sock, "sleeper.service stopped", Duration::from_secs(5)),
        "sleeper nie stopped po trictl stop"
    );
    kill_manager(&mut child);
}

#[test]
fn stay_alive_czeka_po_zakonczonych_uslugach() {
    // Pod PID 1 menedżer nie kończy pracy, gdy usługi się skończą —
    // czeka na komendy (tu: poweroff).
    let dir = test_dir("stayalive");
    write(
        &dir,
        "quick.toml",
        "[Service]\nExecStart = \"/bin/true\"\n\n[Install]\nWantedBy = [\"multi-user.target\"]\n",
    );
    let sock = dir.join("control.sock");
    let out_file = dir.join("manager.out");
    let mut child = spawn_manager_extra(&dir, &sock, &out_file, &["--stay-alive"]);
    assert!(
        wait_status(&sock, "quick.service inactive", Duration::from_secs(5)),
        "quick nie inactive"
    );
    std::thread::sleep(Duration::from_millis(300));
    let pong = send(&sock, "ping");
    assert!(pong.contains("pong"), "manager powinien żyć dalej: {pong}");
    let poweroff = send(&sock, "poweroff");
    assert!(poweroff.contains("OK"), "poweroff: {poweroff}");
    let code = wait_child(&mut child, Duration::from_secs(7));
    assert_eq!(code, Some(0), "stay-alive manager po poweroff");
}

#[test]
fn sigusr2_od_pid1_wylacza_menedzera() {
    // PID 1 przekazuje reboot jako SIGUSR2; menedżer ma się wyłączyć
    // jak przy poweroff (rodzaj wyłączenia pamięta do powiadomienia PID 1).
    let dir = test_dir("usr2");
    write(
        &dir,
        "sleeper.toml",
        "[Service]\nExecStart = \"/bin/sleep 30\"\n\n[Install]\nWantedBy = [\"multi-user.target\"]\n",
    );
    let sock = dir.join("control.sock");
    let out_file = dir.join("manager.out");
    let mut child = spawn_manager(&dir, &sock, &out_file);
    assert!(
        wait_status(&sock, "sleeper.service running", Duration::from_secs(5)),
        "sleeper nie ruszył"
    );
    let pid = child.id().to_string();
    let _ = Command::new("kill").args(["-USR2", &pid]).status();
    let code = wait_child(&mut child, Duration::from_secs(7));
    let output = fs::read_to_string(&out_file).unwrap_or_default();
    assert_eq!(code, Some(0), "SIGUSR2 wyłącza menedżera: {output}");
    assert!(output.contains("[STOP  ]"), "log stopu: {output}");
}
