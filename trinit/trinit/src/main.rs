//! PID 1 Fern Linux (etap 6).
//!
//! Zadania PID 1 (i tylko one):
//!
//! 1. montuje systemy plików wirtualne (`/proc`, `/sys`, `/dev`, `/run`),
//! 2. tworzy katalogi startowe i `/etc/machine-id`, jeśli brakuje,
//! 3. zbiera zombie (`SIGCHLD` + `waitpid(-1, WNOHANG)` w pętli zdarzeń),
//! 4. uruchamia `trinitd` i restartuje go po awarii (z narastającym
//!    opóźnieniem), przekazując mu sygnały wyłączenia,
//! 5. po zakończeniu menedżera w trybie wyłączenia robi
//!    `reboot(RB_POWER_OFF)`.
//!
//! Twarde zasady tego pliku:
//!
//! - **żadnych `unwrap()`/`panic!`** — błąd PID 1 oznacza kernel panic
//!   ("Attempted to kill init"), więc wszystko jest logowane i program
//!   jedzie dalej albo parkuje w pętli zdarzeń,
//! - żadnych zależności poza `nix`/`signal-hook` (bezpieczne wrappery;
//!   własnego `unsafe` tu nie ma),
//! - żadnego odpytywania: budzi nas kanał z wątku sygnałów albo termin
//!   restartu menedżera.

use std::io::Write;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use signal_hook::consts::{SIGCHLD, SIGINT, SIGTERM, SIGUSR1};
use signal_hook::iterator::Signals;

/// Katalog usług Fern Linux w docelowym systemie.
const SERVICES_DIR: &str = "/usr/lib/fern/services";
const MANAGER_BIN: &str = "/usr/bin/trinitd";
const LOG_DIR: &str = "/run/trinit/log";
const CONTROL_SOCK: &str = "/run/trinit/control.sock";

/// Zdarzenie dla głównej pętli PID 1.
enum Event {
    /// Sygnał wyłączenia (poweroff): SIGTERM/SIGINT do PID 1.
    Shutdown,
    /// Żądanie rebootu: SIGUSR1 do PID 1 (wysyła menedżer po `trictl reboot`).
    RebootRequest,
    /// Przyszło SIGCHLD — trzeba zebrać zombie.
    ChildChanged,
}

fn log_line(text: &str) {
    // Bez panic przy problemach z konsolą: ignorujemy wynik zapisu.
    // Prefiks czasu (od startu PID 1) służy późniejszym pomiarom bootu.
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let elapsed = START.get_or_init(Instant::now).elapsed().as_secs_f64();
    let stdout = std::io::stdout();
    let mut handle = stdout.lock();
    let _ = writeln!(handle, "[{elapsed:8.3}s] {text}");
    let _ = handle.flush();
}

// ---------------------------------------------------------------- mounts

fn already_mounted(target: &str) -> bool {
    let Ok(mounts) = std::fs::read_to_string("/proc/self/mounts") else {
        return false;
    };
    mounts.lines().any(|line| {
        let mut fields = line.split_whitespace();
        let _device = fields.next();
        fields.next() == Some(target)
    })
}

fn mount(source: &str, target: &str, fstype: &str, flags: nix::mount::MsFlags, data: &str) {
    // Initramfs mógł już zamontować ten system (wtedy mount daje EBUSY) —
    // traktujemy to jako sukces, nie błąd.
    if already_mounted(target) {
        log_line(&format!("[  OK  ] mount {target} (już zamontowany)"));
        return;
    }
    match nix::mount::mount(Some(source), target, Some(fstype), flags, Some(data)) {
        Ok(()) => log_line(&format!("[  OK  ] mount {target} ({fstype})")),
        Err(error) => log_line(&format!("[ UWAGA] mount {target} nieudany: {error}")),
    }
}

fn mount_virtual_filesystems() {
    use nix::mount::MsFlags;
    mount(
        "proc",
        "/proc",
        "proc",
        MsFlags::MS_NOSUID | MsFlags::MS_NODEV | MsFlags::MS_NOEXEC,
        "",
    );
    mount(
        "sysfs",
        "/sys",
        "sysfs",
        MsFlags::MS_NOSUID | MsFlags::MS_NODEV | MsFlags::MS_NOEXEC | MsFlags::MS_RDONLY,
        "",
    );
    mount(
        "devtmpfs",
        "/dev",
        "devtmpfs",
        MsFlags::MS_NOSUID | MsFlags::MS_NOEXEC,
        "mode=755",
    );
    // devtmpfs z initramfs nie zawsze tworzy katalog /dev/pts.
    let _ = std::fs::create_dir_all("/dev/pts");
    mount(
        "devpts",
        "/dev/pts",
        "devpts",
        MsFlags::MS_NOSUID | MsFlags::MS_NOEXEC,
        "mode=620,ptmxmode=666",
    );
    mount(
        "tmpfs",
        "/run",
        "tmpfs",
        MsFlags::MS_NOSUID | MsFlags::MS_NODEV,
        "mode=755,size=10%",
    );
}

/// Tworzy katalogi potrzebne menedżerowi i usługom od zaraz.
fn create_directories() {
    for dir in [
        LOG_DIR,
        "/run/trinit",
        "/run/dbus",
        "/var/log",
        "/var/tmp",
        "/tmp",
    ] {
        if let Err(error) = std::fs::create_dir_all(dir) {
            log_line(&format!("[ UWAGA] katalog {dir}: {error}"));
        }
    }
}

/// `/etc/machine-id` musi istnieć przed startem D-Bus (pułapka z AGENTS.md).
fn ensure_machine_id() {
    let path = Path::new("/etc/machine-id");
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let trimmed = existing.trim();
    let looks_valid = trimmed.len() == 32 && trimmed.chars().all(|ch| ch.is_ascii_hexdigit());
    if looks_valid {
        return;
    }

    use std::io::Read;
    let mut bytes = [0u8; 16];
    let filled = std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .is_ok();
    if !filled {
        log_line("[ UWAGA] /dev/urandom niedostępny — machine-id z czasu i pid");
        let seed = format!(
            "{}-{}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
            std::process::id(),
            std::process::id() * 2654435761u32
        );
        for (index, byte) in bytes.iter_mut().enumerate() {
            *byte = seed.as_bytes().get(index).copied().unwrap_or(0x5a) ^ index as u8;
        }
    }
    let mut hex = String::with_capacity(32);
    for byte in bytes {
        hex.push_str(&format!("{byte:02x}"));
    }
    match std::fs::write(path, format!("{hex}\n")) {
        Ok(()) => log_line("[  OK  ] /etc/machine-id wygenerowany"),
        Err(error) => log_line(&format!("[ UWAGA] /etc/machine-id: {error}")),
    }
}

// ---------------------------------------------------------------- manager

/// Uruchamia menedżera usług. Zwraca PID albo komunikat błędu.
fn spawn_manager() -> Result<u32, String> {
    let mut command = Command::new(MANAGER_BIN);
    command
        .args([
            SERVICES_DIR,
            "--target",
            "multi-user.target",
            "--log-dir",
            LOG_DIR,
            "--control-sock",
            CONTROL_SOCK,
            "--stay-alive",
        ])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", "/root");
    match command.spawn() {
        Ok(child) => Ok(child.id()),
        Err(error) => Err(format!("nie mogę uruchomić {MANAGER_BIN}: {error}")),
    }
}

fn signal_manager(pid: u32, signal: nix::sys::signal::Signal) -> Result<(), String> {
    let Ok(raw) = i32::try_from(pid) else {
        return Err(format!("PID menedżera {pid} nie mieści się w i32"));
    };
    match nix::sys::signal::kill(nix::unistd::Pid::from_raw(raw), signal) {
        Ok(()) => Ok(()),
        Err(nix::errno::Errno::ESRCH) => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

/// Zebrane zombie (w tym osierocone wnuki). Zwraca opis końca menedżera,
/// jeśli to menedżer się zakończył.
fn reap_children(manager_pid: Option<u32>) -> Option<String> {
    use nix::sys::wait::{waitpid, WaitPidFlag, WaitStatus};

    loop {
        let status = match waitpid(nix::unistd::Pid::from_raw(-1), Some(WaitPidFlag::WNOHANG)) {
            Ok(status) => status,
            Err(nix::errno::Errno::ECHILD) => return None,
            Err(error) => {
                log_line(&format!("[ UWAGA] waitpid: {error}"));
                return None;
            }
        };

        let Some(pid) = status.pid() else {
            // StillAlive — nie ma więcej zombie.
            return None;
        };
        let pid_raw = pid.as_raw();
        let description = match status {
            WaitStatus::Exited(_, code) => format!("kod {code}"),
            WaitStatus::Signaled(_, signal, _) => format!("sygnał {signal}"),
            WaitStatus::Stopped(_, signal) => format!("zatrzymany sygnałem {signal}"),
            WaitStatus::Continued(_) => "kontynuowany".to_string(),
            WaitStatus::StillAlive => unreachable!("pid() zwrócił Some dla StillAlive"),
            _ => "nieznany stan".to_string(),
        };

        if Some(pid_raw as u32) == manager_pid {
            return Some(description);
        }
        log_line(&format!(
            "[ZBIER] {pid_raw}: {description} (osierocony potomek)"
        ));
    }
}

/// Rodzaj końcowego wyłączenia maszyny.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShutdownKind {
    PowerOff,
    Reboot,
}

/// Wyłącza maszynę. Sukces = proces już się nie wykona; porażka jest
/// logowana i PID 1 parkuje (nigdy nie wraca do jądra z błędem).
fn reboot_forever(kind: ShutdownKind) {
    let (mode, label) = match kind {
        ShutdownKind::PowerOff => (nix::sys::reboot::RebootMode::RB_POWER_OFF, "RB_POWER_OFF"),
        ShutdownKind::Reboot => (nix::sys::reboot::RebootMode::RB_AUTOBOOT, "RB_AUTOBOOT"),
    };
    log_line(&format!("[STOP  ] wyłączam maszynę (reboot {label})"));
    let _ = std::io::stdout().flush();
    match nix::sys::reboot::reboot(mode) {
        Ok(never) => match never {},
        Err(error) => {
            log_line(&format!("[ FAIL ] reboot({label}) nieudany: {error}"));
            // Jądro wciąż żyje — parkujemy na zawsze, zamiast wyjść.
            loop {
                thread::sleep(Duration::from_secs(3600));
            }
        }
    }
}

fn main() {
    log_line("Trinit 0.1 — PID 1 (Fern Linux, etap 6)");

    mount_virtual_filesystems();
    create_directories();
    ensure_machine_id();

    // Wątek sygnałów: zdarzenia przez kanał (bez odpytywania w pętli).
    let (tx, rx) = mpsc::channel::<Event>();
    let signal_tx = tx.clone();
    match Signals::new([SIGTERM, SIGINT, SIGCHLD, SIGUSR1]) {
        Ok(mut signals) => {
            if let Err(error) = thread::Builder::new()
                .name("trinit-sygnaly".to_string())
                .spawn(move || {
                    for signal in signals.forever() {
                        let event = if signal == SIGCHLD {
                            Event::ChildChanged
                        } else if signal == SIGUSR1 {
                            Event::RebootRequest
                        } else {
                            Event::Shutdown
                        };
                        if signal_tx.send(event).is_err() {
                            break;
                        }
                    }
                })
            {
                log_line(&format!("[ UWAGA] wątek sygnałów niedostępny: {error}"));
            }
        }
        Err(error) => {
            // Bez obsługi sygnałów PID 1 i tak nie może zginąć od nich
            // (jądro je ignoruje), a reap/self-shutdown tracimy —
            // logujemy i jedziemy dalej tylko z waitpid w pętli terminów.
            log_line(&format!("[ UWAGA] obsługa sygnałów niedostępna: {error}"));
        }
    }

    let mut manager_pid: Option<u32> = None;
    let mut shutdown: Option<ShutdownKind> = None;
    let mut restart_at: Option<Instant> = Some(Instant::now());
    let mut restart_attempt: u32 = 0;

    loop {
        // Termin restartu menedżera (po awarii albo nieudanym starcie).
        let event = match restart_at {
            Some(_deadline) if manager_pid.is_some() || shutdown.is_some() => {
                // Menedżer działa (albo wyłączamy) — czekamy bez terminu.
                rx.recv().ok()
            }
            Some(deadline) => {
                let timeout = deadline.saturating_duration_since(Instant::now());
                match rx.recv_timeout(timeout) {
                    Ok(event) => Some(event),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(mpsc::RecvTimeoutError::Disconnected) => None,
                }
            }
            None => rx.recv().ok(),
        };

        match event {
            None => {
                // Minął termin: (ponownie) uruchamiamy menedżera.
                if let Some(kind) = shutdown {
                    reboot_forever(kind);
                }
                if manager_pid.is_none() {
                    match spawn_manager() {
                        Ok(pid) => {
                            manager_pid = Some(pid);
                            restart_attempt = 0;
                            restart_at = None;
                            log_line(&format!("[START ] trinitd (pid {pid})"));
                        }
                        Err(message) => {
                            restart_attempt += 1;
                            let delay = backoff(restart_attempt);
                            log_line(&format!("[ FAIL ] {message} (ponawiam za {delay:?})"));
                            restart_at = Some(Instant::now() + delay);
                        }
                    }
                }
            }
            Some(Event::Shutdown) => {
                if shutdown.is_some() {
                    continue;
                }
                shutdown = Some(ShutdownKind::PowerOff);
                log_line("[STOP  ] sygnał wyłączenia (poweroff) — przekazuję do trinitd");
                restart_at = None;
                match manager_pid {
                    Some(pid) => {
                        if let Err(error) = signal_manager(pid, nix::sys::signal::Signal::SIGTERM) {
                            log_line(&format!("[ UWAGA] SIGTERM do menedżera: {error}"));
                        }
                    }
                    None => reboot_forever(ShutdownKind::PowerOff),
                }
            }
            Some(Event::RebootRequest) => {
                if shutdown.is_some() {
                    continue;
                }
                shutdown = Some(ShutdownKind::Reboot);
                log_line("[STOP  ] żądanie rebootu — przekazuję do trinitd");
                restart_at = None;
                match manager_pid {
                    Some(pid) => {
                        // Reboot przekazujemy jako SIGUSR2, żeby menedżer
                        // znał właściwy rodzaj wyłączenia (SIGTERM = poweroff).
                        if let Err(error) = signal_manager(pid, nix::sys::signal::Signal::SIGUSR2) {
                            log_line(&format!("[ UWAGA] SIGUSR2 do menedżera: {error}"));
                        }
                    }
                    None => reboot_forever(ShutdownKind::Reboot),
                }
            }
            Some(Event::ChildChanged) => {
                if let Some(description) = reap_children(manager_pid) {
                    let was_manager = manager_pid.take();
                    let _ = was_manager;
                    if let Some(kind) = shutdown {
                        log_line(&format!("[STOP  ] trinitd zakończył pracę ({description})"));
                        reboot_forever(kind);
                    }
                    restart_attempt += 1;
                    let delay = backoff(restart_attempt);
                    log_line(&format!(
                        "[ FAIL ] trinitd zakończył się ({description}); ponawiam za {delay:?}"
                    ));
                    restart_at = Some(Instant::now() + delay);
                }
            }
        }
    }
}

/// Narastające opóźnienie restartu: 1 s, 2 s, 4 s ... maks. 10 s.
fn backoff(attempt: u32) -> Duration {
    let secs = 1u64.checked_shl(attempt.saturating_sub(1)).unwrap_or(10);
    Duration::from_secs(secs.clamp(1, 10))
}
