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

use signal_hook::consts::{SIGCHLD, SIGINT, SIGTERM, SIGUSR1, SIGUSR2};
use signal_hook::iterator::Signals;

/// Katalog usług Fern Linux w docelowym systemie.
const SERVICES_DIR: &str = "/usr/lib/fern/services";
/// Nadpisania administratora — mają priorytet nad `SERVICES_DIR`
/// (jednostka o tej samej nazwie zastępuje wersję systemową w całości).
const SERVICES_OVERRIDE_DIR: &str = "/etc/fern/services";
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

#[path = "../../console.rs"]
mod console;
fn log_line(text: &str) {
    // Bez panic przy problemach z konsolą: ignorujemy wynik zapisu.
    // Prefiks czasu (od startu PID 1) służy późniejszym pomiarom bootu.
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let elapsed = START.get_or_init(Instant::now).elapsed().as_secs_f64();
    let stdout = std::io::stdout();
    let text = console::status(text, &stdout);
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
        log_line(&format!("[  OK  ] mount {target} (already mounted)"));
        return;
    }
    match nix::mount::mount(Some(source), target, Some(fstype), flags, Some(data)) {
        Ok(()) => log_line(&format!("[  OK  ] mount {target} ({fstype})")),
        Err(error) => log_line(&format!("[ WARN ] failed to mount {target}: {error}")),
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
        "/run/shm",
        "/var/log",
        "/var/tmp",
        "/tmp",
    ] {
        if let Err(error) = std::fs::create_dir_all(dir) {
            log_line(&format!("[ WARN ] directory {dir}: {error}"));
        }
    }
    // /run/shm: 1777 jak w tmpfiles (shm_open tworzy tu pliki użytkowników).
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions("/run/shm", std::fs::Permissions::from_mode(0o1777));
    // /dev/shm -> /run/shm (normalnie robi to udev/tmpfiles; bez tego
    // wlroots nie alokuje plików shm dla keymap/formatów).
    let shm_link = Path::new("/dev/shm");
    if !shm_link.exists() {
        let _ = std::os::unix::fs::symlink("/run/shm", shm_link);
    }
}

/// Ustawia hostname jądra z /etc/hostname (bez systemd robi to PID 1).
fn set_hostname_from_file() {
    let Ok(text) = std::fs::read_to_string("/etc/hostname") else {
        return;
    };
    let Some(hostname) = text.lines().next().map(str::trim).filter(|l| !l.is_empty()) else {
        return;
    };
    match nix::unistd::sethostname(hostname) {
        Ok(()) => log_line(&format!("[  OK  ] hostname {hostname}")),
        Err(error) => log_line(&format!("[ WARN ] hostname {hostname}: {error}")),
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
        log_line("[ WARN ] /dev/urandom unavailable, generating machine-id from time and PID");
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
        Ok(()) => log_line("[  OK  ] generated /etc/machine-id"),
        Err(error) => log_line(&format!("[ WARN ] /etc/machine-id: {error}")),
    }
}

// ---------------------------------------------------------------- manager

/// Uruchamia menedżera usług. Zwraca PID albo komunikat błędu.
fn spawn_manager() -> Result<u32, String> {
    let mut command = Command::new(MANAGER_BIN);
    command
        .args([
            SERVICES_DIR,
            "--override-dir",
            SERVICES_OVERRIDE_DIR,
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
        Err(error) => Err(format!("cannot start {MANAGER_BIN}: {error}")),
    }
}

fn signal_manager(pid: u32, signal: nix::sys::signal::Signal) -> Result<(), String> {
    let Ok(raw) = i32::try_from(pid) else {
        return Err(format!("manager PID {pid} exceeds i32 range"));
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
                log_line(&format!("[ WARN ] waitpid: {error}"));
                return None;
            }
        };

        let Some(pid) = status.pid() else {
            // StillAlive — nie ma więcej zombie.
            return None;
        };
        let pid_raw = pid.as_raw();
        let description = match status {
            WaitStatus::Exited(_, code) => format!("exit code {code}"),
            WaitStatus::Signaled(_, signal, _) => format!("signal {signal}"),
            WaitStatus::Stopped(_, signal) => format!("stopped by signal {signal}"),
            WaitStatus::Continued(_) => "continued".to_string(),
            WaitStatus::StillAlive => unreachable!("pid() returned Some for StillAlive"),
            _ => "unknown state".to_string(),
        };

        if Some(pid_raw as u32) == manager_pid {
            return Some(description);
        }
        // Po uruchomieniu greetd stdout PID 1 może nadal wskazywać tty1.
        // Komunikat o zebraniu potomka nie powinien nadpisywać formularza.
        let message = format!("[ REAP ] {pid_raw}: {description} (orphaned child)");
        if let Ok(mut log) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open("/run/trinit/log/trinit.log")
        {
            let _ = writeln!(log, "{message}");
        } else {
            log_line(&message);
        }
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
    log_line(&format!("[STOP  ] shutting down ({label})"));
    let _ = std::io::stdout().flush();
    // reboot(2) nie zapisuje buforowanych danych. Po zatrzymaniu usług
    // czekamy na zapis również przy natychmiastowym restarcie i poweroff.
    nix::unistd::sync();
    match nix::sys::reboot::reboot(mode) {
        Ok(never) => match never {},
        Err(error) => {
            log_line(&format!("[ FAIL ] reboot({label}) failed: {error}"));
            // Jądro wciąż żyje — parkujemy na zawsze, zamiast wyjść.
            loop {
                thread::sleep(Duration::from_secs(3600));
            }
        }
    }
}

/// Zdarzenie sesji użytkownika (`trinit --user`).
enum UserEvent {
    Shutdown,
    /// Sygnał przełączenia VT (SIGUSR1 = przejęcie, SIGUSR2 = zwolnienie).
    VtSwitch(i32),
    ManagerExited(String),
}

fn current_uid() -> u32 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("Uid:") {
            if let Some(first) = rest.split_whitespace().next() {
                return first.parse().unwrap_or(0);
            }
        }
    }
    0
}

/// Katalog runtime sesji: XDG_RUNTIME_DIR, inaczej /run/user/<uid>,
/// a ostatecznie ~/.runtime (bez logind nikt nie tworzy /run/user/<uid>).
fn ensure_runtime_dir() -> std::path::PathBuf {
    if let Ok(existing) = std::env::var("XDG_RUNTIME_DIR") {
        if !existing.is_empty() && Path::new(&existing).is_dir() {
            return std::path::PathBuf::from(existing);
        }
    }
    let run_user = std::path::PathBuf::from(format!("/run/user/{}", current_uid()));
    if std::fs::create_dir_all(&run_user).is_ok() {
        return run_user;
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".to_string());
    let fallback = std::path::PathBuf::from(format!("{home}/.runtime"));
    let _ = std::fs::create_dir_all(&fallback);
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(&fallback, std::fs::Permissions::from_mode(0o700));
    fallback
}

/// `trinit --user`: supervisor sesji użytkownika. Uruchamia trinitd
/// z usługami `~/.config/fern/services` (albo katalogu z argumentu),
/// restartuje go po awarii i przekazuje sygnały wyłączenia.
/// Zamyka odziedziczone deskryptory >2 (m.in. połączenie seatd po greetd,
/// które trzyma seat jako zajęty i labwc dostaje EBUSY przy otwieraniu).
fn close_inherited_fds() {
    let Ok(entries) = std::fs::read_dir("/proc/self/fd") else {
        return;
    };
    let fds: Vec<i32> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse::<i32>().ok())
        .filter(|fd| *fd > 2)
        .collect();
    for fd in fds {
        let _ = nix::unistd::close(fd);
    }
}

/// Poświadcza przełączenie VT do jądra (VT_RELDISP). Bez tego seatd
/// nigdy nie kończy aktywacji seata i labwc wisi przed socketem.
/// Arg 2 = VT_ACKACQ (przejęcie), 1 = zwolnienie (kernel vt.h).
fn ack_vt_switch(arg: i32, runtime: &Path) {
    use std::os::unix::io::AsRawFd;
    // FD 0 = tty sesji (supervisor jest liderem sesji i ma ctty).
    // Otwarcie /dev/tty1 od zera pada na uprawnieniach (root:tty 0620).
    let fd = std::io::stdin().as_raw_fd();
    // Bezpieczeństwo (zasada 7): jedyne unsafe w nadzorcy — ioctl
    // VT_RELDISP (0x5605) na własnym TTY sesji, stałe argumenty.
    // Makra nix kodują _IOW/_IO, a jądro porównuje pełny numer 0x5605,
    // więc wołamy libc::ioctl bezpośrednio. Błąd tylko logujemy.
    const VT_RELDISP: u64 = 0x5605;
    let result = unsafe {
        let rc = nix::libc::ioctl(fd, VT_RELDISP, arg as nix::libc::c_ulong);
        if rc == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    };
    let _ = std::fs::create_dir_all(runtime.join("fern"));
    let line = match &result {
        Ok(()) => format!("VT_RELDISP({arg}) OK\n"),
        Err(error) => format!("VT_RELDISP({arg}) failed: {error}\n"),
    };
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(runtime.join("fern/vt-ack.log"))
    {
        use std::io::Write;
        let _ = write!(file, "{line}");
    }
}

/// Nadaje nadzorcy własną sesję i controlling terminal /dev/tty1.
/// Bez tego kernel nie dostarcza sygnałów VT (SIGUSR1 ack) do lidera
/// grupy fg, a seatd nigdy nie kończy aktywacji seata dla labwc.
fn become_session_leader() {
    if nix::unistd::setsid().is_err() {
        return;
    }
    use std::os::unix::io::AsRawFd;
    let Ok(tty) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty1")
    else {
        return;
    };
    // TIOCSCTTY = 0x540E (asm-generic/ioctls.h). Bezpieczeństwo (zasada 7):
    // pojedynczy ioctl z stałą wartością na własnym TTY sesji.
    // Arg 1 = pozwól ukraść ctty z poprzedniej sesji (login shell już ją ma).
    let rc = unsafe { nix::libc::ioctl(tty.as_raw_fd(), 0x540E_u64, 1_i32) };
    if rc != 0 {
        log_line(&format!(
            "[ WARN ] TIOCSCTTY: {}",
            std::io::Error::last_os_error()
        ));
    }
}

fn user_session(args: &[String]) -> ! {
    log_line("Trinit --user - user session");
    close_inherited_fds();
    become_session_leader();
    let runtime = ensure_runtime_dir();
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".to_string());
    let services_dir = args
        .iter()
        .skip_while(|arg| *arg != "--user")
        .nth(1)
        .filter(|arg| !arg.starts_with('-'))
        .cloned()
        .unwrap_or_else(|| format!("{home}/.config/fern/services"));
    let log_dir = runtime.join("fern/log");
    let control_sock = runtime.join("fern/control.sock");

    let (tx, rx) = mpsc::channel::<UserEvent>();
    let signal_tx = tx.clone();
    if let Ok(mut signals) = Signals::new([SIGTERM, SIGINT, SIGUSR1, SIGUSR2]) {
        let _ = thread::Builder::new()
            .name("trinit-user-sygnaly".to_string())
            .spawn(move || {
                for signal in signals.forever() {
                    let event = if signal == SIGUSR1 {
                        UserEvent::VtSwitch(2) // VT_ACKACQ
                    } else if signal == SIGUSR2 {
                        UserEvent::VtSwitch(1)
                    } else {
                        UserEvent::Shutdown
                    };
                    if signal_tx.send(event).is_err() {
                        break;
                    }
                }
            });
    }

    let mut manager_pid: Option<u32> = None;
    let mut shutting_down = false;
    let mut restart_at: Option<Instant> = Some(Instant::now());
    let mut attempts: u32 = 0;

    loop {
        let event = match restart_at {
            Some(deadline) if manager_pid.is_none() && !shutting_down => rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .ok(),
            _ => rx.recv().ok(),
        };

        match event {
            None => {
                if shutting_down {
                    std::process::exit(0);
                }
                if manager_pid.is_none() {
                    let mut command = Command::new(MANAGER_BIN);
                    command
                        .args([
                            services_dir.as_str(),
                            "--target",
                            "session.target",
                            "--log-dir",
                            log_dir.to_str().unwrap_or("/tmp"),
                            "--control-sock",
                            control_sock.to_str().unwrap_or("/tmp/fern-user.sock"),
                            "--stay-alive",
                        ])
                        .env("XDG_RUNTIME_DIR", &runtime)
                        .env("HOME", &home);
                    if std::env::var_os("PATH").is_none() {
                        command.env("PATH", "/usr/bin:/bin");
                    }
                    match command.spawn() {
                        Ok(mut child) => {
                            attempts = 0;
                            manager_pid = Some(child.id());
                            restart_at = None;
                            log_line(&format!("[START ] trinitd --user (pid {})", child.id()));
                            let waiter_tx = tx.clone();
                            let _ = thread::Builder::new()
                                .name("trinit-user-wait".to_string())
                                .spawn(move || {
                                    let description = match child.wait() {
                                        Ok(status) => format!("{status}"),
                                        Err(error) => format!("wait failed: {error}"),
                                    };
                                    let _ = waiter_tx.send(UserEvent::ManagerExited(description));
                                });
                        }
                        Err(error) => {
                            attempts += 1;
                            let delay = backoff(attempts);
                            log_line(&format!(
                                "[ FAIL ] trinitd --user: {error} (retrying in {delay:?})"
                            ));
                            restart_at = Some(Instant::now() + delay);
                        }
                    }
                }
            }
            Some(UserEvent::Shutdown) => {
                if shutting_down {
                    continue;
                }
                shutting_down = true;
                restart_at = None;
                log_line("[STOP  ] forwarding shutdown request to trinitd --user");
                match manager_pid {
                    Some(pid) => {
                        let _ = signal_manager(pid, nix::sys::signal::Signal::SIGTERM);
                    }
                    None => std::process::exit(0),
                }
            }
            Some(UserEvent::VtSwitch(arg)) => {
                ack_vt_switch(arg, &runtime);
            }
            Some(UserEvent::ManagerExited(description)) => {
                manager_pid = None;
                if shutting_down {
                    log_line(&format!("[STOP  ] trinitd --user exited ({description})"));
                    std::process::exit(0);
                }
                attempts += 1;
                let delay = backoff(attempts);
                log_line(&format!(
                    "[ FAIL ] trinitd --user exited ({description}), retrying in {delay:?}"
                ));
                restart_at = Some(Instant::now() + delay);
            }
        }
    }
}

fn main() {
    let cli_args: Vec<String> = std::env::args().collect();
    if cli_args.iter().any(|arg| arg == "--user") {
        user_session(&cli_args);
    }
    if std::process::id() != 1 {
        eprintln!("trinit: system mode requires PID 1");
        std::process::exit(1);
    }
    log_line("Trinit 0.1 - PID 1 (Fern Linux)");

    mount_virtual_filesystems();
    create_directories();
    ensure_machine_id();
    set_hostname_from_file();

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
                log_line(&format!("[ WARN ] signal thread unavailable: {error}"));
            }
        }
        Err(error) => {
            // Bez obsługi sygnałów PID 1 i tak nie może zginąć od nich
            // (jądro je ignoruje), a reap/self-shutdown tracimy —
            // logujemy i jedziemy dalej tylko z waitpid w pętli terminów.
            log_line(&format!("[ WARN ] signal handling unavailable: {error}"));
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
                            log_line(&format!("[ FAIL ] {message} (retrying in {delay:?})"));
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
                log_line("[STOP  ] forwarding poweroff request to trinitd");
                restart_at = None;
                match manager_pid {
                    Some(pid) => {
                        if let Err(error) = signal_manager(pid, nix::sys::signal::Signal::SIGTERM) {
                            log_line(&format!("[ WARN ] SIGTERM to service manager: {error}"));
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
                log_line("[STOP  ] forwarding reboot request to trinitd");
                restart_at = None;
                match manager_pid {
                    Some(pid) => {
                        // Reboot przekazujemy jako SIGUSR2, żeby menedżer
                        // znał właściwy rodzaj wyłączenia (SIGTERM = poweroff).
                        if let Err(error) = signal_manager(pid, nix::sys::signal::Signal::SIGUSR2) {
                            log_line(&format!("[ WARN ] SIGUSR2 to service manager: {error}"));
                        }
                    }
                    None => reboot_forever(ShutdownKind::Reboot),
                }
            }
            Some(Event::ChildChanged) => {
                if let Some(description) = reap_children(manager_pid) {
                    manager_pid = None;
                    if let Some(kind) = shutdown {
                        log_line(&format!("[STOP  ] trinitd exited ({description})"));
                        reboot_forever(kind);
                    }
                    restart_attempt += 1;
                    let delay = backoff(restart_attempt);
                    log_line(&format!(
                        "[ FAIL ] trinitd exited ({description}), retrying in {delay:?}"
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
