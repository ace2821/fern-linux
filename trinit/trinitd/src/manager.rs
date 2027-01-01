//! Menedżer usług — etap 5b.
//!
//! Co robi:
//!
//! - wczytuje usługi z katalogu (`.service` i `.toml`), opcjonalnie tylko
//!   transakcję wybranego targetu (`--target`),
//! - buduje plan z `graph.rs` i startuje **falę po fali**, w fali równolegle,
//! - obsługuje typy `simple`, `exec`, `idle`, `oneshot` (wszystkie
//!   `ExecStart` po kolei), `forking` (`PIDFile`), `notify`
//!   (`NOTIFY_SOCKET` + `READY=1`, timeout), `notify-reload`
//!   (przekazywanie `SIGUSR1`), `dbus` (czekanie na nazwę w busie
//!   przez `busctl`, z fallbackiem),
//! - `User=`/`Group=` (patrz komentarz przy `pre_exec`),
//! - `WorkingDirectory`, `Environment`, `EnvironmentFile`,
//!   `SuccessExitStatus`, `WatchdogSec` (deadline `WATCHDOG=1`),
//! - `Restart=`/`RestartSec` z limitem restartów,
//! - `Condition*` (pomijanie) i `Assert*` (błąd), `BindsTo=` (stop
//!   zależnych po awarii), `OnFailure=` (start usługi po awarii),
//! - `ExecStop`/`ExecStopPost` przy zatrzymywaniu,
//! - logi `[START ]`, `[  OK  ]`, `[ FAIL ]`, `[ SKIP ]`, `[ READY ]`,
//!   `[RESTART]`, `[ ZATRZYMANY]`, `[ POST ]` + plik na usługę,
//! - na `SIGTERM`/`SIGINT` zatrzymuje usługi w odwrotnej kolejności
//!   startu: `SIGTERM`, po 5 s `SIGKILL`.
//!
//! Czego jeszcze nie robi (świadomie):
//!
//! - `ExecStartPre=`/`ExecStartPost=` (luka w pomiarze zgodności),
//! - aktywacji gniazdami (`.socket`) — etap 12,
//! - `PartOf=`/`Upholds=` propagacji (tylko zatrzymanie globalne),
//! - gniazda sterowania dla `trictl` (osobny krok 5c).
//!
//! Dlaczego wątki, a nie odpytywanie w pętli głównej: każdy proces
//! potomny dostaje własny wątek z `wait()`. Główna pętla śpi na kanale
//! i budzi się **tylko** na zdarzenie albo na najbliższy termin
//! (restart / timeout / watchdog). Wyjątki (udokumentowane):
//!
//! - monitor procesu-daemona (`forking`) sprawdza co 100 ms, czy PID
//!   jeszcze istnieje — daemon nie jest naszym dzieckiem, więc nie da
//!   się na niego czekać przez `waitpid`,
//! - oczekiwanie na `PIDFile` (maks. 5 s) w wątku startowym usługi.

macro_rules! boot_status {
    ($($arg:tt)*) => { println!("{}",crate::console::status(&format!($($arg)*), &std::io::stdout())) };
}
macro_rules! boot_error {
    ($($arg:tt)*) => { eprintln!("{}",crate::console::status(&format!($($arg)*), &std::io::stderr())) };
}

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::net::UnixDatagram;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

use signal_hook::consts::{SIGINT, SIGTERM, SIGUSR1, SIGUSR2};
use signal_hook::iterator::Signals;

use trinit_core::graph::{self, Plan};
use trinit_core::unit::conditions;
use trinit_core::unit::service::{
    is_restart_outcome, is_success_outcome, ExecCommand, RestartPolicy, ServiceType, Unit,
};
use trinit_core::unit::{self, UnitError};

/// Ile czekamy po `SIGTERM`, zanim wyślemy `SIGKILL`.
const STOP_GRACE: Duration = Duration::from_secs(5);
/// Ile czekamy na `READY=1` dla `Type=notify` (i na nazwę w busie dla dbus).
const NOTIFY_TIMEOUT: Duration = Duration::from_secs(10);
/// Maks. liczba restartów jednej usługi w tym uruchomieniu menedżera.
const MAX_RESTARTS: u32 = 5;
/// Ile czekamy na pojawienie się `PIDFile` (wątek startowy, nie główna pętla).
const PIDFILE_TIMEOUT: Duration = Duration::from_secs(5);

// ---------------------------------------------------------------- errors

/// Błąd menedżera.
#[derive(Debug)]
pub enum ManagerError {
    /// Nie udało się wczytać usług.
    Load(UnitError),
    /// Nie udało się zbudować planu.
    Plan(graph::PlanError),
    /// Błąd wejścia/wyjścia (logi, katalog).
    Io(std::io::Error),
    /// Nie udało się zainstalować obsługi sygnałów.
    Signals(std::io::Error),
    /// Wybrany target nie ma żadnych usług.
    NoUnitsForTarget(String),
}

impl fmt::Display for ManagerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ManagerError::Load(error) => write!(f, "loading services: {error}"),
            ManagerError::Plan(error) => write!(f, "startup plan: {error}"),
            ManagerError::Io(error) => write!(f, "I/O error: {error}"),
            ManagerError::Signals(error) => write!(f, "signal handling: {error}"),
            ManagerError::NoUnitsForTarget(target) => {
                write!(f, "no services configured for target `{target}`")
            }
        }
    }
}

impl std::error::Error for ManagerError {}

impl From<UnitError> for ManagerError {
    fn from(error: UnitError) -> Self {
        ManagerError::Load(error)
    }
}

impl From<graph::PlanError> for ManagerError {
    fn from(error: graph::PlanError) -> Self {
        ManagerError::Plan(error)
    }
}

impl From<std::io::Error> for ManagerError {
    fn from(error: std::io::Error) -> Self {
        ManagerError::Io(error)
    }
}

// ---------------------------------------------------------------- options

/// Opcje uruchomienia menedżera.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Katalogi nadpisań wczytane po katalogu bazowym. Jednostka o tej samej
    /// nazwie z późniejszego katalogu zastępuje wcześniejszą w całości.
    /// Brak katalogu nie jest błędem.
    pub override_dirs: Vec<PathBuf>,
    /// Gdzie zapisywać logi usług. `None` = katalog tymczasowy procesu.
    pub log_dir: Option<PathBuf>,
    /// Transakcja bootu: startuj tylko usługi podpięte pod ten target
    /// (plus ich Requires/Wants). `None` = wszystkie usługi z katalogu.
    pub target: Option<String>,
    /// Ścieżka gniazda sterowania. `None` = domyślna (/run/trinit/...).
    pub control_sock: Option<PathBuf>,
    /// Czy w ogóle wystawiać gniazdo sterowania.
    pub control_enabled: bool,
    /// Zostań przy życiu po zrealizowaniu planu (tryb pod PID 1):
    /// menedżer czeka na komendy/sygnały zamiast kończyć pracę.
    /// Domyślnie (testy hostowe) kończy, gdy usługi się zakończą.
    pub stay_alive: bool,
}

/// Domyślna ścieżka gniazda sterowania (docelowo w systemie).
pub const DEFAULT_CONTROL_SOCK: &str = "/run/trinit/control.sock";

/// Co udało się zrobić — do podsumowania i kodu wyjścia.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    pub started: usize,
    pub failed: usize,
    pub skipped: usize,
    /// Ile razy usługi restartowano.
    pub restarts: usize,
    /// Ile procesów zatrzymano celowo (SIGTERM/SIGKILL po sygnale).
    pub stopped: usize,
    pub started_ms: u128,
    pub total_ms: u128,
}

impl Summary {
    pub fn is_success(&self) -> bool {
        self.failed == 0
    }
}

// ---------------------------------------------------------------- events

/// Wynik zakończenia procesu (przenieśny między wątkami).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExitOutcome {
    code: Option<i32>,
    signal: Option<i32>,
    error: Option<String>,
}

impl ExitOutcome {
    fn from_wait(result: std::io::Result<std::process::ExitStatus>) -> Self {
        match result {
            Ok(status) => ExitOutcome {
                code: status.code(),
                signal: status.signal(),
                error: None,
            },
            Err(error) => ExitOutcome {
                code: None,
                signal: None,
                error: Some(error.to_string()),
            },
        }
    }

    fn success_code() -> Self {
        ExitOutcome {
            code: Some(0),
            signal: None,
            error: None,
        }
    }

    fn is_success_for(&self, unit: &Unit) -> bool {
        if self.error.is_some() {
            return false;
        }
        is_success_outcome(&unit.service, self.code, self.signal)
    }

    fn describe(&self) -> String {
        if let Some(error) = &self.error {
            format!("wait failed: {error}")
        } else if let Some(signal) = self.signal {
            format!("terminated by signal {signal}")
        } else if let Some(code) = self.code {
            format!("exit code {code}")
        } else {
            "unknown status".to_string()
        }
    }
}

/// Zdarzenie z wątku procesu, wątku notify albo z obsługi sygnałów.
pub(crate) enum Event {
    Exited {
        name: String,
        outcome: ExitOutcome,
    },
    /// Proces (oneshot) właśnie uruchomił kolejne polecenie.
    MainPid {
        name: String,
        pid: u32,
    },
    /// Daemon z `PIDFile` jest znany (tylko forking).
    ForkedReady {
        name: String,
        pid: u32,
    },
    /// Daemon (forking) zniknął; kod wyjścia nieznany.
    DaemonGone {
        name: String,
    },
    Ready {
        name: String,
    },
    WatchdogTick {
        name: String,
    },
    Reloading {
        name: String,
    },
    /// Zakończył się wątek ExecStop/ExecStopPost.
    PostDone {
        name: String,
    },
    Shutdown,
    /// SIGUSR2 od PID 1: wyłączenie z rebootem na końcu.
    ShutdownReboot,
    Reload,
    /// Żądanie z gniazda sterowania; odpowiedź wraca kanałem.
    Control {
        line: String,
        reply: mpsc::Sender<String>,
    },
}

/// Stan usługi znany gniazdu sterowania (`status`).
#[derive(Debug, Clone, PartialEq, Eq)]
enum UnitStatus {
    NotStarted,
    Running,
    PendingRestart,
    ActiveExited,
    Inactive,
    Failed,
    Skipped,
    Stopped,
}

impl UnitStatus {
    fn label(&self) -> &'static str {
        match self {
            UnitStatus::NotStarted => "not-started",
            UnitStatus::Running => "running",
            UnitStatus::PendingRestart => "pending-restart",
            UnitStatus::ActiveExited => "active-exited",
            UnitStatus::Inactive => "inactive",
            UnitStatus::Failed => "failed",
            UnitStatus::Skipped => "skipped",
            UnitStatus::Stopped => "stopped",
        }
    }
}

/// Rodzaj wyłączenia zainicjowanego przez komendę/sygnał.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShutdownKind {
    PowerOff,
    Reboot,
}

/// Werdykt próby startu (do odpowiedzi gniazda).
#[derive(Debug, Clone, PartialEq, Eq)]
enum StartVerdict {
    Started,
    Skipped(String),
    Failed(String),
}

// ---------------------------------------------------------------- identity

/// Mapy użytkowników/grup wczytane raz z `/etc/passwd` i `/etc/group`.
#[derive(Debug, Clone, Default)]
struct IdMaps {
    /// nazwa -> (uid, gid główna)
    passwd: BTreeMap<String, (u32, u32)>,
    /// nazwa grupy -> gid
    groups_by_name: BTreeMap<String, u32>,
    /// nazwa użytkownika -> gid-y supplementary z /etc/group
    groups_by_user: BTreeMap<String, Vec<u32>>,
}

fn load_id_maps() -> IdMaps {
    let passwd_text = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    let group_text = std::fs::read_to_string("/etc/group").unwrap_or_default();
    let passwd = parse_passwd(&passwd_text);
    let (groups_by_name, groups_by_user) = parse_group_file(&group_text);
    IdMaps {
        passwd,
        groups_by_name,
        groups_by_user,
    }
}

fn parse_passwd(text: &str) -> BTreeMap<String, (u32, u32)> {
    let mut map = BTreeMap::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.split(':').collect();
        if fields.len() >= 4 {
            if let (Ok(uid), Ok(gid)) = (fields[2].parse::<u32>(), fields[3].parse::<u32>()) {
                map.insert(fields[0].to_string(), (uid, gid));
            }
        }
    }
    map
}

fn parse_group_file(text: &str) -> (BTreeMap<String, u32>, BTreeMap<String, Vec<u32>>) {
    let mut by_name = BTreeMap::new();
    let mut by_user: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.split(':').collect();
        if fields.len() < 4 {
            continue;
        }
        let Ok(gid) = fields[2].parse::<u32>() else {
            continue;
        };
        by_name.insert(fields[0].to_string(), gid);
        for member in fields[3].split(',') {
            let member = member.trim();
            if !member.is_empty() {
                by_user.entry(member.to_string()).or_default().push(gid);
            }
        }
    }
    (by_name, by_user)
}

/// Tożsamość, jaką ma przyjąć proces potomny.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Identity {
    uid: u32,
    gid: u32,
    groups: Vec<u32>,
}

/// Rozstrzyga User=/Group= usługi. Czysta funkcja (mapy + euid/egid
/// jako parametry) — testowalna bez roota.
///
/// Zwraca `Ok(None)`, gdy nie ma czego zmieniać (brak User=/Group=,
/// prefiks `+`/`!`, albo żądana tożsamość == bieżąca).
/// Zwraca błąd po polsku, gdy żądana tożsamość wymaga roota,
/// a menedżer nim nie jest — **nie** uruchamiamy wtedy usługi
/// po cichu jako inny użytkownik.
fn resolve_identity(
    user_spec: Option<&str>,
    group_spec: Option<&str>,
    full_privileges: bool,
    maps: &IdMaps,
    euid: u32,
    egid: u32,
) -> Result<Option<Identity>, String> {
    if full_privileges {
        // Prefiks +/! w ExecStart: pełne uprawnienia, User=/Group= pomijane.
        return Ok(None);
    }
    if user_spec.is_none() && group_spec.is_none() {
        return Ok(None);
    }

    let mut user_name: Option<String> = None;
    let mut target_uid: Option<u32> = None;
    let mut primary_gid: Option<u32> = None;
    if let Some(spec) = user_spec {
        if let Ok(uid) = spec.parse::<u32>() {
            target_uid = Some(uid);
            // Nazwa do grup supplementary (jeśli istnieje w passwd).
            for (name, (entry_uid, entry_gid)) in &maps.passwd {
                if *entry_uid == uid {
                    user_name = Some(name.clone());
                    primary_gid = Some(*entry_gid);
                    break;
                }
            }
        } else {
            let Some(&(uid, gid)) = maps.passwd.get(spec) else {
                return Err(format!("unknown user `{spec}`"));
            };
            user_name = Some(spec.to_string());
            target_uid = Some(uid);
            primary_gid = Some(gid);
        }
    }

    let mut target_gid: Option<u32> = None;
    if let Some(spec) = group_spec {
        if let Ok(gid) = spec.parse::<u32>() {
            target_gid = Some(gid);
        } else {
            let Some(&gid) = maps.groups_by_name.get(spec) else {
                return Err(format!("unknown group `{spec}`"));
            };
            target_gid = Some(gid);
        }
    }

    let uid = target_uid.unwrap_or(euid);
    let gid = target_gid.or(primary_gid).unwrap_or(egid);

    if uid == euid && gid == egid {
        return Ok(None);
    }
    if euid != 0 {
        return Err(format!(
            "User=/Group= requires root (manager uid={euid}, requested uid={uid} gid={gid})"
        ));
    }

    let mut groups = user_name
        .as_ref()
        .and_then(|name| maps.groups_by_user.get(name))
        .cloned()
        .unwrap_or_default();
    if !groups.contains(&gid) {
        groups.push(gid);
    }
    Ok(Some(Identity { uid, gid, groups }))
}

// ---------------------------------------------------------------- spawn

/// Kontekst spawnów współdzielony z wątkami.
#[derive(Clone)]
struct SpawnCtx {
    log_dir: PathBuf,
    maps: Arc<IdMaps>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LogMode {
    Truncate,
    Append,
}

/// Tworzy proces: argumenty, środowisko (pliki, jawne, NOTIFY_SOCKET),
/// katalog roboczy, tożsamość (User/Group) i log do pliku.
fn spawn_command(
    unit: &Unit,
    command: &ExecCommand,
    ctx: &SpawnCtx,
    log_mode: LogMode,
    extra_env: &[(String, String)],
) -> std::io::Result<Child> {
    let mut process = Command::new(&command.program);

    if command.argv0_from_first_arg {
        if let Some(first) = command.args.first() {
            process.arg0(first);
            process.args(&command.args[1..]);
        }
    } else {
        process.args(&command.args);
    }

    // Tożsamość (User/Group). Rozstrzygana w rodzicu; w dziecku tylko
    // wywołania systemowe.
    let euid = nix::unistd::Uid::effective().as_raw();
    let egid = nix::unistd::Gid::effective().as_raw();
    let identity = resolve_identity(
        unit.service.user.as_deref(),
        unit.service.group.as_deref(),
        command.full_privileges,
        &ctx.maps,
        euid,
        egid,
    )
    .map_err(|message| std::io::Error::new(std::io::ErrorKind::PermissionDenied, message))?;

    if let Some(identity) = identity {
        let gids: Vec<nix::unistd::Gid> = identity
            .groups
            .iter()
            .map(|gid| nix::unistd::Gid::from_raw(*gid))
            .collect();
        let gid = nix::unistd::Gid::from_raw(identity.gid);
        let uid = nix::unistd::Uid::from_raw(identity.uid);
        // BEZPIECZEŃSTWO (zasada 7 z AGENTS.md): jedyne `unsafe` w trinitd.
        //
        // Dlaczego: `CommandExt::groups()` jest niestabilne (E0658,
        // zweryfikowane rustc), a samo `uid()`/`gid()` nie ustawi grup
        // supplementary. Kolejność jest krytyczna: setgroups musi
        // nastąpić PRZED setuid (po dropie uprawnień setgroups się nie uda).
        //
        // Co w closure: WYŁĄCZNIE wywołania systemowe przez nix
        // (setgroups/setgid/setuid) na danych policzonych w rodzicu —
        // bez I/O, bez alokacji, bez NSS w dziecku po fork().
        //
        // Co może pójść źle: jeśli setgroups/setgid się nie uda,
        // pre_exec zwróci błąd, spawn się nie powiedzie i usługa
        // dostanie [ FAIL ] — zamiast ruszyć z złymi uprawnieniami.
        //
        // Jak sprawdzić: test integracyjny z User=<bieżący użytkownik>
        // (log `id`) oraz w QEMU jako root (etap 6).
        #[allow(unsafe_code)]
        unsafe {
            process.pre_exec(move || {
                nix::unistd::setgroups(&gids)
                    .and_then(|()| nix::unistd::setgid(gid))
                    .and_then(|()| nix::unistd::setuid(uid))
                    .map_err(|error| {
                        std::io::Error::new(
                            std::io::ErrorKind::PermissionDenied,
                            format!("failed to change identity: {error}"),
                        )
                    })
            });
        }
    }

    // Środowisko: najpierw pliki, potem jawne Environment=, na końcu
    // zmienne menedżera (NOTIFY_SOCKET) — menedżer wygrywa.
    let mut environment: Vec<(String, String)> = Vec::new();
    for file in &unit.service.environment_files {
        match read_environment_file(&file.path) {
            Ok(pairs) => environment.extend(pairs),
            Err(error) if file.optional => {
                boot_status!(
                    "[ WARN ] {}: optional environment file {}: {error}",
                    unit.name,
                    file.path.display()
                );
            }
            Err(error) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    format!("{}: {error}", file.path.display()),
                ));
            }
        }
    }
    environment.extend(unit.service.environment.iter().cloned());
    environment.extend(extra_env.iter().cloned());
    process.envs(environment);

    if let Some(directory) = &unit.service.working_directory {
        process.current_dir(directory);
    }

    let log_path = ctx.log_dir.join(log_file_name(&unit.name));
    let mut options = OpenOptions::new();
    options.create(true).write(true);
    match log_mode {
        LogMode::Truncate => {
            options.truncate(true);
        }
        LogMode::Append => {
            options.append(true);
        }
    }
    let mut log = options.open(&log_path)?;
    if log_mode == LogMode::Truncate {
        writeln!(log, "# {} — start", unit.name)?;
        writeln!(log, "# polecenie: {}", command.as_line())?;
        if let Some(directory) = &unit.service.working_directory {
            writeln!(log, "# katalog roboczy: {}", directory.display())?;
        }
        writeln!(log, "---")?;
    } else {
        writeln!(log, "# --- kolejny start: {} ---", command.as_line())?;
    }

    // Usługi z polem Tty (np. greetd na /dev/tty1) dostają prawdziwą
    // konsolę zamiast pliku logu — ich stdio musi być terminalem VT.
    if let Some(tty_path) = &unit.service.tty {
        let mut tty_options = OpenOptions::new();
        let tty_file = tty_options
            .read(true)
            .write(true)
            .open(tty_path)
            .map_err(|error| {
                std::io::Error::new(
                    error.kind(),
                    format!("cannot open console {}: {error}", tty_path.display()),
                )
            })?;
        process.stdin(Stdio::from(tty_file.try_clone()?));
        process.stdout(Stdio::from(tty_file.try_clone()?));
        process.stderr(Stdio::from(tty_file));
    } else {
        let stderr = log.try_clone()?;
        process.stdout(Stdio::from(log));
        process.stderr(Stdio::from(stderr));
    }

    process.spawn()
}

/// Czyta plik `EnvironmentFile=` (prosty format systemd).
fn read_environment_file(path: &Path) -> std::io::Result<Vec<(String, String)>> {
    let text = std::fs::read_to_string(path)?;
    let mut pairs = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            if !key.is_empty() {
                pairs.push((key.to_string(), value.trim().to_string()));
            }
        }
    }
    Ok(pairs)
}

fn log_file_name(unit_name: &str) -> String {
    let safe: String = unit_name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    format!("{safe}.log")
}

fn sanitize(unit_name: &str) -> String {
    unit_name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
                ch
            } else {
                '_'
            }
        })
        .collect()
}

// ---------------------------------------------------------------- signals

#[derive(Debug, Clone, Copy)]
enum Signal {
    Term,
    Kill,
    User1,
}

fn signal_process(pid: u32, signal: Signal) -> Result<(), String> {
    if pid == 0 {
        return Err("no PID (process has not started yet)".to_string());
    }
    let Ok(pid) = i32::try_from(pid) else {
        return Err(format!("PID {pid} exceeds i32 range"));
    };
    let signal = match signal {
        Signal::Term => nix::sys::signal::Signal::SIGTERM,
        Signal::Kill => nix::sys::signal::Signal::SIGKILL,
        Signal::User1 => nix::sys::signal::Signal::SIGUSR1,
    };
    match nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), signal) {
        Ok(()) => Ok(()),
        Err(nix::errno::Errno::ESRCH) => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

fn should_restart(policy: &RestartPolicy, success: bool) -> bool {
    match policy {
        RestartPolicy::No | RestartPolicy::Other(_) => false,
        RestartPolicy::Always => true,
        RestartPolicy::OnFailure => !success,
        RestartPolicy::OnSuccess => success,
    }
}

// ---------------------------------------------------------------- runner

#[derive(Debug, Clone)]
struct RunningState {
    pid: u32,
    seq: usize,
    attempts: u32,
    ready: bool,
    ready_deadline: Option<Instant>,
    last_watchdog: Option<Instant>,
    watchdog_sec: Option<Duration>,
    /// Wysłałmy SIGTERM/SIGKILL celowo (shutdown albo BindsTo).
    /// Jego zakończenie to [ ZATRZYMANY], nie błąd.
    stopped_by_us: bool,
    started_at: Instant,
    /// Po tym terminie wyślij SIGKILL (stop pojedynczej usługi).
    stop_kill_at: Option<Instant>,
    /// Po zakończeniu wystartuj ponownie (ręczny restart).
    restart_after_stop: bool,
}

#[derive(Debug, Clone)]
struct PendingRestart {
    deadline: Instant,
    attempts: u32,
}

enum StartOutcome {
    Started {
        pid: u32,
        ready: bool,
        ready_deadline: Option<Instant>,
    },
    Skipped(String),
    Failed(String),
}

struct Runner<'a> {
    by_name: BTreeMap<String, &'a Unit>,
    ctx: SpawnCtx,
    tx: mpsc::Sender<Event>,
    summary: Summary,
    running: BTreeMap<String, RunningState>,
    pending_restart: BTreeMap<String, PendingRestart>,
    /// oneshot z RemainAfterExit, które już się wykonały (aktywne).
    remained: Vec<String>,
    /// Liczba oczekujących wątków ExecStop/ExecStopPost per usługa.
    pending_posts: BTreeMap<String, usize>,
    ever_started: BTreeSet<String>,
    /// Usługi niedostępne (fail/pominięte) — do BindsTo.
    unavailable: BTreeSet<String>,
    /// bound -> [zależne przez BindsTo]
    bind_dependents: BTreeMap<String, Vec<String>>,
    notify_stops: BTreeMap<String, Arc<AtomicBool>>,
    notify_paths: BTreeMap<String, PathBuf>,
    status_map: BTreeMap<String, UnitStatus>,
    next_seq: usize,
    stopping: bool,
    shutdown_kind: Option<ShutdownKind>,
    stop_deadline: Option<Instant>,
}

impl<'a> Runner<'a> {
    fn predecessors_ready(&self, plan: &Plan, name: &str) -> bool {
        plan.predecessors
            .get(name)
            .into_iter()
            .flatten()
            .all(|dep| {
                match self.status_map.get(dep) {
                    // Wirtualne cele przekazują kolejność między usługami.
                    None => self.predecessors_ready(plan, dep),
                    Some(UnitStatus::NotStarted | UnitStatus::PendingRestart) => false,
                    Some(UnitStatus::Running) => self.running.get(dep).is_some_and(|state| {
                        state.ready
                            && !matches!(
                                self.by_name[dep].service.service_type,
                                ServiceType::Oneshot
                            )
                    }),
                    // Samo After nie wymaga sukcesu. Requires oceni try_start_unit.
                    _ => true,
                }
            })
    }

    fn start_by_name(&mut self, name: &str, attempts: u32) -> StartVerdict {
        let Some(unit) = self.by_name.get(name).copied() else {
            self.summary.skipped += 1;
            boot_status!("[ SKIP ] {name}: service not found in directory");
            return StartVerdict::Skipped("service not found".to_string());
        };
        match self.try_start_unit(unit, attempts) {
            StartOutcome::Started {
                pid,
                ready,
                ready_deadline,
            } => {
                self.unavailable.remove(name);
                self.summary.started += 1;
                self.ever_started.insert(name.to_string());
                self.next_seq += 1;
                let seq = self.next_seq;
                let now = Instant::now();
                self.running.insert(
                    name.to_string(),
                    RunningState {
                        pid,
                        seq,
                        attempts,
                        ready,
                        ready_deadline,
                        last_watchdog: if unit.service.watchdog_sec.is_some() {
                            Some(now)
                        } else {
                            None
                        },
                        watchdog_sec: unit.service.watchdog_sec,
                        stopped_by_us: false,
                        started_at: Instant::now(),
                        stop_kill_at: None,
                        restart_after_stop: false,
                    },
                );
                self.status_map
                    .insert(name.to_string(), UnitStatus::Running);
                StartVerdict::Started
            }
            StartOutcome::Skipped(reason) => {
                self.summary.skipped += 1;
                boot_status!("[ SKIP ] {}: {reason}", unit.name);
                self.unavailable.insert(name.to_string());
                self.status_map
                    .insert(name.to_string(), UnitStatus::Skipped);
                StartVerdict::Skipped(reason)
            }
            StartOutcome::Failed(reason) => {
                self.summary.failed += 1;
                boot_status!("[ FAIL ] {}: {reason}", unit.name);
                self.unavailable.insert(name.to_string());
                self.status_map.insert(name.to_string(), UnitStatus::Failed);
                self.after_terminal_failure(name);
                StartVerdict::Failed(reason)
            }
        }
    }

    fn try_start_unit(&mut self, unit: &Unit, attempts: u32) -> StartOutcome {
        let name = unit.name.clone();

        if name.ends_with("@.service") {
            return StartOutcome::Skipped("template @.service requires an instance".to_string());
        }

        if let Some(missing) = unit
            .requires
            .iter()
            .find(|dep| self.unavailable.contains(*dep))
        {
            return StartOutcome::Skipped(format!("Requires={missing} unavailable"));
        }

        // BindsTo: zależna usługa bez dostępnej wymaganej nie startuje.
        if let Some(missing) = unit
            .binds_to
            .iter()
            .find(|dependency| self.unavailable.contains(*dependency))
        {
            return StartOutcome::Skipped(format!(
                "BindsTo={missing} unavailable (failed or skipped)"
            ));
        }

        // Condition* / Assert*
        let verdict = conditions::evaluate_conditions(&unit.conditions);
        for unknown in &verdict.unknown {
            boot_status!("[ WARN ] {name}: unknown condition {unknown}, assuming true");
        }
        if !verdict.satisfied {
            let reason = verdict
                .failed
                .unwrap_or_else(|| "unspecified condition".to_string());
            return StartOutcome::Skipped(format!("condition not met: {reason}"));
        }
        if let Some(failed) = conditions::evaluate_asserts(&unit.asserts) {
            return StartOutcome::Failed(format!("assertion failed: {failed}"));
        }

        let Some(command) = unit.service.exec_start.clone() else {
            return StartOutcome::Skipped("missing ExecStart".to_string());
        };

        match unit.service.service_type {
            ServiceType::Oneshot => self.start_oneshot(unit, attempts),
            ServiceType::Forking if unit.service.pid_file.is_some() => {
                self.start_forking(unit, &command, attempts)
            }
            ServiceType::Notify => self.start_simple_like(unit, &command, true),
            ServiceType::Dbus => self.start_dbus(unit, &command),
            ServiceType::Idle => {
                boot_status!("[ WARN ] {name}: treating Type=idle as simple (no job queue)");
                self.start_simple_like(unit, &command, false)
            }
            ServiceType::Other(ref other) => {
                boot_status!("[ WARN ] {name}: unknown Type={other}, treating as simple");
                self.start_simple_like(unit, &command, false)
            }
            _ => self.start_simple_like(unit, &command, false),
        }
    }

    /// Wspólny start: spawn + wątek wait. `needs_ready` ustawia deadline READY.
    fn start_simple_like(
        &mut self,
        unit: &Unit,
        command: &ExecCommand,
        needs_ready: bool,
    ) -> StartOutcome {
        let mut extra_env: Vec<(String, String)> = Vec::new();
        let wants_socket = needs_ready || unit.service.watchdog_sec.is_some();
        if wants_socket {
            if let Some(path) = self.create_notify_listener(&unit.name) {
                extra_env.push((
                    "NOTIFY_SOCKET".to_string(),
                    path.to_string_lossy().into_owned(),
                ));
            } else if needs_ready {
                boot_status!(
                    "[ WARN ] {}: cannot create NOTIFY_SOCKET, starting without waiting for READY",
                    unit.name
                );
            }
        }

        match spawn_command(unit, command, &self.ctx, LogMode::Truncate, &extra_env) {
            Ok(child) => {
                let pid = child.id();
                boot_status!("[START ] {} (pid {pid})", unit.name);
                if spawn_waiter(&unit.name, child, self.tx.clone()).is_err() {
                    self.stop_notify(&unit.name);
                    let _ = signal_process(pid, Signal::Term);
                    return StartOutcome::Failed("cannot start wait thread".to_string());
                }
                let ready_deadline = if needs_ready && !extra_env.is_empty() {
                    Some(Instant::now() + NOTIFY_TIMEOUT)
                } else {
                    None
                };
                StartOutcome::Started {
                    pid,
                    ready: !needs_ready,
                    ready_deadline,
                }
            }
            Err(error) => {
                self.stop_notify(&unit.name);
                if command.ignore_failure {
                    boot_status!(
                        "[ WARN ] {}: failed to start ({error}), ignoring due to ExecStart prefix `-`",
                        unit.name
                    );
                    StartOutcome::Skipped("ExecStart prefix `-`: error ignored".to_string())
                } else {
                    StartOutcome::Failed(format!("failed to start: {error}"))
                }
            }
        }
    }

    fn start_dbus(&mut self, unit: &Unit, command: &ExecCommand) -> StartOutcome {
        boot_status!(
            "[ WARN ] {}: Type=dbus, waiting for bus name {} via busctl",
            unit.name,
            unit.service
                .bus_name
                .as_deref()
                .unwrap_or("(missing BusName)")
        );
        let outcome = self.start_simple_like(unit, command, false);
        match outcome {
            StartOutcome::Started { pid, .. } => {
                if let Some(bus_name) = unit.service.bus_name.clone() {
                    spawn_dbus_monitor(unit.name.clone(), bus_name, self.tx.clone());
                    StartOutcome::Started {
                        pid,
                        ready: false,
                        ready_deadline: Some(Instant::now() + NOTIFY_TIMEOUT),
                    }
                } else {
                    StartOutcome::Started {
                        pid,
                        ready: true,
                        ready_deadline: None,
                    }
                }
            }
            other => other,
        }
    }

    fn start_oneshot(&mut self, unit: &Unit, attempts: u32) -> StartOutcome {
        let _ = attempts;
        boot_status!("[START ] {} (oneshot)", unit.name);
        let unit_owned = unit.clone();
        let ctx = self.ctx.clone();
        let tx = self.tx.clone();
        let name = unit.name.clone();
        let thread_name = format!("trinitd-oneshot-{name}");
        if let Err(error) = thread::Builder::new().name(thread_name).spawn(move || {
            let mut final_outcome = ExitOutcome::success_code();
            for (index, cmd) in unit_owned.service.exec_starts.iter().enumerate() {
                let mode = if index == 0 {
                    LogMode::Truncate
                } else {
                    LogMode::Append
                };
                match spawn_command(&unit_owned, cmd, &ctx, mode, &[]) {
                    Ok(mut child) => {
                        let _ = tx.send(Event::MainPid {
                            name: name.clone(),
                            pid: child.id(),
                        });
                        let outcome = ExitOutcome::from_wait(child.wait());
                        if !outcome.is_success_for(&unit_owned) && !cmd.ignore_failure {
                            final_outcome = outcome;
                            break;
                        }
                    }
                    Err(error) => {
                        final_outcome = ExitOutcome {
                            code: None,
                            signal: None,
                            error: Some(error.to_string()),
                        };
                        break;
                    }
                }
            }
            let _ = tx.send(Event::Exited {
                name,
                outcome: final_outcome,
            });
        }) {
            return StartOutcome::Failed(format!("cannot start oneshot thread: {error}"));
        }
        StartOutcome::Started {
            pid: 0,
            ready: true,
            ready_deadline: None,
        }
    }

    fn start_forking(&mut self, unit: &Unit, command: &ExecCommand, attempts: u32) -> StartOutcome {
        match spawn_command(unit, command, &self.ctx, LogMode::Truncate, &[]) {
            Ok(mut child) => {
                let pid = child.id();
                boot_status!("[START ] {} (pid {pid}, forking)", unit.name);
                let unit_owned = unit.clone();
                let command_owned = command.clone();
                let tx = self.tx.clone();
                let name = unit.name.clone();
                if let Err(error) = thread::Builder::new()
                    .name(format!("trinitd-fork-{name}"))
                    .spawn(move || {
                        let outcome = ExitOutcome::from_wait(child.wait());
                        if !outcome.is_success_for(&unit_owned) && !command_owned.ignore_failure {
                            let _ = tx.send(Event::Exited { name, outcome });
                            return;
                        }
                        let Some(pid_file) = unit_owned.service.pid_file.clone() else {
                            let _ = tx.send(Event::Exited {
                                name,
                                outcome: ExitOutcome {
                                    code: None,
                                    signal: None,
                                    error: Some("missing PIDFile".to_string()),
                                },
                            });
                            return;
                        };
                        // Oczekiwanie na PIDFile TC tylko w tym wątku (5 s).
                        let deadline = Instant::now() + PIDFILE_TIMEOUT;
                        let mut daemon_pid: Option<u32> = None;
                        while Instant::now() < deadline {
                            if let Ok(text) = std::fs::read_to_string(&pid_file) {
                                if let Ok(parsed) = text.trim().parse::<u32>() {
                                    daemon_pid = Some(parsed);
                                    break;
                                }
                            }
                            thread::sleep(Duration::from_millis(10));
                        }
                        match daemon_pid {
                            Some(daemon_pid) => {
                                spawn_daemon_monitor(name.clone(), daemon_pid, tx.clone());
                                let _ = tx.send(Event::ForkedReady {
                                    name,
                                    pid: daemon_pid,
                                });
                            }
                            None => {
                                let _ = tx.send(Event::Exited {
                                    name,
                                    outcome: ExitOutcome {
                                        code: None,
                                        signal: None,
                                        error: Some(format!(
                                            "parent exited without creating PIDFile {}",
                                            pid_file.display()
                                        )),
                                    },
                                });
                            }
                        }
                    })
                {
                    let _ = signal_process(pid, Signal::Term);
                    return StartOutcome::Failed(format!("cannot start forking thread: {error}"));
                }
                let _ = attempts;
                StartOutcome::Started {
                    pid: 0,
                    ready: false,
                    ready_deadline: Some(Instant::now() + PIDFILE_TIMEOUT + Duration::from_secs(1)),
                }
            }
            Err(error) => {
                if command.ignore_failure {
                    StartOutcome::Skipped("ExecStart prefix `-`: error ignored".to_string())
                } else {
                    StartOutcome::Failed(format!("failed to start: {error}"))
                }
            }
        }
    }

    // ------------------------------------------------------------ notify

    fn create_notify_listener(&mut self, unit_name: &str) -> Option<PathBuf> {
        let path = self
            .ctx
            .log_dir
            .join(format!("{}.notify.sock", sanitize(unit_name)));
        let _ = std::fs::remove_file(&path);
        let socket = match UnixDatagram::bind(&path) {
            Ok(socket) => socket,
            Err(error) => {
                boot_status!("[ WARN ] {unit_name}: NOTIFY_SOCKET: {error}");
                return None;
            }
        };
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = stop.clone();
        let thread_path = path.clone();
        let tx = self.tx.clone();
        let name = unit_name.to_string();
        if let Err(error) = thread::Builder::new()
            .name(format!("trinitd-notify-{unit_name}"))
            .spawn(move || {
                let mut buffer = [0u8; 4096];
                loop {
                    if thread_stop.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok((len, _peer)) = socket.recv_from(&mut buffer) else {
                        break;
                    };
                    if thread_stop.load(Ordering::SeqCst) {
                        break;
                    }
                    let text = String::from_utf8_lossy(&buffer[..len]);
                    for line in text.lines() {
                        let line = line.trim();
                        let event = match line {
                            "READY=1" => Some(Event::Ready { name: name.clone() }),
                            "WATCHDOG=1" => Some(Event::WatchdogTick { name: name.clone() }),
                            "RELOADING=1" => Some(Event::Reloading { name: name.clone() }),
                            _ => None,
                        };
                        if let Some(event) = event {
                            let _ = tx.send(event);
                        }
                    }
                }
                let _ = std::fs::remove_file(&thread_path);
            })
        {
            boot_status!("[ WARN ] {unit_name}: cannot start NOTIFY_SOCKET thread: {error}");
            let _ = std::fs::remove_file(&path);
            return None;
        }
        self.notify_stops.insert(unit_name.to_string(), stop);
        self.notify_paths
            .insert(unit_name.to_string(), path.clone());
        Some(path)
    }

    fn stop_notify(&mut self, unit_name: &str) {
        let Some(flag) = self.notify_stops.remove(unit_name) else {
            return;
        };
        flag.store(true, Ordering::SeqCst);
        if let Some(path) = self.notify_paths.remove(unit_name) {
            // Budzimy wątek pustym datagramem do samego siebie.
            let wake_path = self.ctx.log_dir.join(format!(
                "wake-{}-{}.sock",
                std::process::id(),
                sanitize(unit_name)
            ));
            let _ = std::fs::remove_file(&wake_path);
            if let Ok(wake) = UnixDatagram::bind(&wake_path) {
                let _ = wake.send_to(&[], &path);
            }
            let _ = std::fs::remove_file(&wake_path);
        }
    }

    // ------------------------------------------------------------ shutdown

    fn begin_shutdown(&mut self, kind: ShutdownKind) {
        if self.stopping {
            return;
        }
        self.stopping = true;
        // Pierwszy tryb wygrywa (rebootu od PID 1 nie nadpisuje późniejszy SIGTERM).
        if self.shutdown_kind.is_none() {
            self.shutdown_kind = Some(kind);
        }
        boot_status!(
            "[STOP  ] stopping services in reverse order (count: {})",
            self.running.len()
        );

        let mut order: Vec<(usize, String)> = self
            .running
            .iter()
            .map(|(name, state)| (state.seq, name.clone()))
            .collect();
        order.sort_by_key(|entry| std::cmp::Reverse(entry.0));

        for (_seq, name) in &order {
            if let Some(state) = self.running.get_mut(name) {
                state.stopped_by_us = true;
            }
            let pid = self.running.get(name).map(|state| state.pid).unwrap_or(0);
            if pid > 0 {
                if let Err(error) = signal_process(pid, Signal::Term) {
                    boot_error!("[ WARN ] {name}: cannot send SIGTERM: {error}");
                }
            }
            self.spawn_exec_stop(name);
        }

        // Usługi oneshot z RemainAfterExit już się wykonały — dokończ
        // je przez ExecStop (jeśli mają).
        let remained = std::mem::take(&mut self.remained);
        for name in &remained {
            self.spawn_exec_stop(name);
        }

        let cancelled_names: Vec<String> = self.pending_restart.keys().cloned().collect();
        for name in cancelled_names {
            self.status_map.insert(name, UnitStatus::Stopped);
        }
        let cancelled = self.pending_restart.len();
        self.pending_restart.clear();
        if cancelled > 0 {
            boot_status!("[ WARN ] cancelled restarts: {cancelled}");
        }
        self.stop_deadline = Some(Instant::now() + STOP_GRACE);
    }

    fn spawn_exec_stop(&mut self, name: &str) {
        let Some(unit) = self.by_name.get(name).copied() else {
            return;
        };
        let Some(command) = unit.service.exec_stop.clone() else {
            return;
        };
        *self.pending_posts.entry(name.to_string()).or_insert(0) += 1;
        let unit_owned = unit.clone();
        let ctx = self.ctx.clone();
        let tx = self.tx.clone();
        let name = name.to_string();
        let thread_name = name.clone();
        if thread::Builder::new()
            .name(format!("trinitd-execstop-{name}"))
            .spawn(move || {
                run_command_blocking(&unit_owned, &command, &ctx);
                let _ = tx.send(Event::PostDone { name: thread_name });
            })
            .is_err()
        {
            if let Some(count) = self.pending_posts.get_mut(&name) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    self.pending_posts.remove(&name);
                }
            }
        }
    }

    fn schedule_posts(&mut self, name: &str, unit: &Unit) {
        if unit.service.exec_stop_post.is_empty() {
            return;
        }
        *self.pending_posts.entry(name.to_string()).or_insert(0) += 1;
        let unit_owned = unit.clone();
        let commands = unit.service.exec_stop_post.clone();
        let ctx = self.ctx.clone();
        let tx = self.tx.clone();
        let name = name.to_string();
        let thread_name = name.clone();
        if thread::Builder::new()
            .name(format!("trinitd-stoppost-{name}"))
            .spawn(move || {
                for command in &commands {
                    run_command_blocking(&unit_owned, command, &ctx);
                }
                let _ = tx.send(Event::PostDone { name: thread_name });
            })
            .is_err()
        {
            if let Some(count) = self.pending_posts.get_mut(&name) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    self.pending_posts.remove(&name);
                }
            }
        }
    }

    fn handle_reload(&mut self) -> usize {
        let mut reloaded = 0usize;
        for (name, state) in &self.running {
            let Some(unit) = self.by_name.get(name).copied() else {
                continue;
            };
            if unit.service.notify_reload && state.pid > 0 {
                match signal_process(state.pid, Signal::User1) {
                    Ok(()) => {
                        boot_status!("[RELOAD] {name}: sent SIGUSR1");
                        reloaded += 1;
                    }
                    Err(error) => {
                        boot_error!("[ WARN ] {name}: cannot send SIGUSR1: {error}");
                    }
                }
            }
        }
        if reloaded == 0 {
            boot_status!("[ WARN ] no running notify-reload services to reload");
        }
        reloaded
    }

    // ------------------------------------------------------------ exits

    fn on_exited(&mut self, name: &str, outcome: ExitOutcome) {
        let Some(state) = self.running.remove(name) else {
            boot_status!("[ WARN ] {name}: ignoring late exit event");
            return;
        };
        self.stop_notify(name);
        let Some(unit) = self.by_name.get(name).copied() else {
            return;
        };

        // Ręczny restart: zatrzymujemy bieżącą instancję i od razu
        // planujemy następną (niezależnie od polityki Restart=).
        if state.restart_after_stop && !self.stopping {
            self.schedule_posts(name, unit);
            let attempts = if state.attempts >= MAX_RESTARTS {
                0
            } else {
                state.attempts + 1
            };
            self.summary.restarts += 1;
            self.pending_restart.insert(
                name.to_string(),
                PendingRestart {
                    deadline: Instant::now(),
                    attempts,
                },
            );
            self.status_map
                .insert(name.to_string(), UnitStatus::PendingRestart);
            boot_status!("[RESTART] {name} (manual, attempt {attempts}/{MAX_RESTARTS})");
            return;
        }

        if state.stopped_by_us {
            self.summary.stopped += 1;
            self.status_map
                .insert(name.to_string(), UnitStatus::Stopped);
            boot_status!("[ STOPPED ] {name}: {}", outcome.describe());
            self.schedule_posts(name, unit);
            return;
        }

        // Wyjście przed READY/gotowością (notify, dbus) to porażka,
        // nawet z kodem 0 — start się nie zakończył sukcesem.
        let premature = !state.ready && state.ready_deadline.is_some();
        let success = outcome.is_success_for(unit) && !premature;
        let is_oneshot = matches!(unit.service.service_type, ServiceType::Oneshot);

        if success && is_oneshot && unit.service.remain_after_exit {
            boot_status!("[ DONE ] {name}: exit code 0 (remains active)");
            self.status_map
                .insert(name.to_string(), UnitStatus::ActiveExited);
            self.remained.push(name.to_string());
            return;
        }

        if is_restart_outcome(&unit.service, outcome.code, outcome.signal, success)
            && state.attempts < MAX_RESTARTS
        {
            let attempts = state.attempts + 1;
            self.summary.restarts += 1;
            self.pending_restart.insert(
                name.to_string(),
                PendingRestart {
                    deadline: Instant::now() + unit.service.restart_sec,
                    attempts,
                },
            );
            self.status_map
                .insert(name.to_string(), UnitStatus::PendingRestart);
            boot_status!(
                "[RESTART] {name} (attempt {attempts}/{MAX_RESTARTS}) after {}: {}",
                format_duration(unit.service.restart_sec),
                outcome.describe()
            );
            return;
        }

        if success {
            self.status_map
                .insert(name.to_string(), UnitStatus::Inactive);
            boot_status!("[ DONE ] {name}: {}", outcome.describe());
        } else {
            self.summary.failed += 1;
            self.status_map.insert(name.to_string(), UnitStatus::Failed);
            self.unavailable.insert(name.to_string());
            if is_restart_outcome(&unit.service, outcome.code, outcome.signal, success) {
                boot_status!(
                    "[ FAIL ] {name}: {} (restart limit exceeded: {MAX_RESTARTS})",
                    outcome.describe()
                );
            } else if premature {
                boot_status!(
                    "[ FAIL ] {name}: {} (exited before READY or bus name registration)",
                    outcome.describe()
                );
            } else {
                boot_status!("[ FAIL ] {name}: {}", outcome.describe());
            }
            self.schedule_posts(name, unit);
            self.after_terminal_failure(name);
            return;
        }
        self.schedule_posts(name, unit);
    }

    fn on_daemon_gone(&mut self, name: &str) {
        let Some(state) = self.running.remove(name) else {
            boot_status!("[ WARN ] {name}: ignoring late daemon exit");
            return;
        };
        self.stop_notify(name);
        let Some(unit) = self.by_name.get(name).copied() else {
            return;
        };
        if state.stopped_by_us {
            self.summary.stopped += 1;
            self.status_map
                .insert(name.to_string(), UnitStatus::Stopped);
            boot_status!("[ STOPPED ] {name}: daemon stopped");
            self.schedule_posts(name, unit);
            return;
        }
        if should_restart(&unit.service.restart, true) && state.attempts < MAX_RESTARTS {
            let attempts = state.attempts + 1;
            self.summary.restarts += 1;
            self.pending_restart.insert(
                name.to_string(),
                PendingRestart {
                    deadline: Instant::now() + unit.service.restart_sec,
                    attempts,
                },
            );
            self.status_map
                .insert(name.to_string(), UnitStatus::PendingRestart);
            boot_status!(
                "[RESTART] {name} (attempt {attempts}/{MAX_RESTARTS}): daemon disappeared"
            );
            return;
        }
        self.status_map
            .insert(name.to_string(), UnitStatus::Inactive);
        boot_status!("[ DONE ] {name}: daemon exited (unknown status)");
        self.schedule_posts(name, unit);
    }

    fn force_failure(&mut self, name: &str, reason: &str) {
        let Some(state) = self.running.remove(name) else {
            return;
        };
        self.stop_notify(name);
        if state.pid > 0 {
            if let Err(error) = signal_process(state.pid, Signal::Term) {
                boot_error!("[ WARN ] {name}: cannot send SIGTERM: {error}");
            }
        }
        let Some(unit) = self.by_name.get(name).copied() else {
            return;
        };
        if should_restart(&unit.service.restart, false) && state.attempts < MAX_RESTARTS {
            let attempts = state.attempts + 1;
            self.summary.restarts += 1;
            self.pending_restart.insert(
                name.to_string(),
                PendingRestart {
                    deadline: Instant::now() + unit.service.restart_sec,
                    attempts,
                },
            );
            self.status_map
                .insert(name.to_string(), UnitStatus::PendingRestart);
            boot_status!("[RESTART] {name} (attempt {attempts}/{MAX_RESTARTS}): {reason}");
            return;
        }
        self.summary.failed += 1;
        self.status_map.insert(name.to_string(), UnitStatus::Failed);
        self.unavailable.insert(name.to_string());
        boot_status!("[ FAIL ] {name}: {reason}");
        self.schedule_posts(name, unit);
        self.after_terminal_failure(name);
    }

    /// Po terminalnej awarii usługi: BindsTo (stop zależnych) i OnFailure.
    fn after_terminal_failure(&mut self, name: &str) {
        // BindsTo: zatrzymaj zależne, które jeszcze działają.
        let dependents = self.bind_dependents.get(name).cloned().unwrap_or_default();
        for dependent in dependents {
            if self.pending_restart.remove(&dependent).is_some() {
                boot_status!("[ WARN ] {dependent}: restart cancelled (BindsTo {name} failed)");
                self.unavailable.insert(dependent.clone());
            }
            if let Some(state) = self.running.get_mut(&dependent) {
                state.stopped_by_us = true;
                let pid = state.pid;
                boot_status!("[STOP  ] {dependent}: BindsTo {name} failed, stopping");
                if pid > 0 {
                    if let Err(error) = signal_process(pid, Signal::Term) {
                        boot_error!("[ WARN ] {dependent}: SIGTERM: {error}");
                    }
                }
            }
            self.unavailable.insert(dependent);
        }

        // OnFailure: wystartuj usługi ratunkowe (raz — ever_started).
        let Some(unit) = self.by_name.get(name).copied() else {
            return;
        };
        for target in unit.on_failure.clone() {
            if self.ever_started.contains(&target)
                || self.running.contains_key(&target)
                || self.pending_restart.contains_key(&target)
            {
                continue;
            }
            if self.by_name.contains_key(&target) && !target.ends_with("@.service") {
                boot_status!("[ WARN ] {name} failed, starting OnFailure {target}");
                self.start_by_name(&target, 0);
            } else {
                boot_status!("[ WARN ] {name}: OnFailure={target} unavailable, skipping");
            }
        }
    }

    // -------------------------------------------------------- control

    /// Normalizuje nazwę usługi z komendy: `dbus` -> `dbus.service`.
    fn normalize_name(&self, raw: &str) -> Option<String> {
        if self.by_name.contains_key(raw) {
            return Some(raw.to_string());
        }
        let with_suffix = format!("{raw}.service");
        if !raw.ends_with(".service") && self.by_name.contains_key(&with_suffix) {
            return Some(with_suffix);
        }
        None
    }

    fn status_line(&self, name: &str) -> String {
        let status = self
            .status_map
            .get(name)
            .cloned()
            .unwrap_or(UnitStatus::NotStarted);
        match self.running.get(name) {
            Some(state) if state.pid > 0 => {
                let uptime = state.started_at.elapsed().as_secs();
                format!("{} {} {} {}s", name, status.label(), state.pid, uptime)
            }
            _ => format!("{} {} - -", name, status.label()),
        }
    }

    fn verdict_reply(&mut self, name: &str, verdict: StartVerdict) -> String {
        match verdict {
            StartVerdict::Started => format!("uruchomiono {name}\nOK\n"),
            StartVerdict::Skipped(reason) => format!("ERR {name}: pominięto ({reason})\n"),
            StartVerdict::Failed(reason) => format!("ERR {name}: {reason}\n"),
        }
    }

    /// Obsługuje jedną komendę z gniazda sterowania. Zwraca pełną
    /// odpowiedź protokołu (linie danych + `OK`, albo jedna linia `ERR`).
    fn handle_control(&mut self, line: &str) -> String {
        let mut parts = line.split_whitespace();
        let Some(command) = parts.next() else {
            return "ERR pusta komenda\n".to_string();
        };

        match command {
            "ping" => "pong\nOK\n".to_string(),
            "status" => match parts.next() {
                Some(raw) => match self.normalize_name(raw) {
                    Some(name) => format!("{}\nOK\n", self.status_line(&name)),
                    None => format!("ERR nieznana usługa `{raw}`\n"),
                },
                None => {
                    let mut reply = String::new();
                    for name in self.status_map.keys() {
                        reply.push_str(&self.status_line(name));
                        reply.push('\n');
                    }
                    reply.push_str("OK\n");
                    reply
                }
            },
            "start" => {
                let Some(raw) = parts.next() else {
                    return "ERR brak nazwy usługi (użycie: start <usługa>)\n".to_string();
                };
                let Some(name) = self.normalize_name(raw) else {
                    return format!("ERR nieznana usługa `{raw}`\n");
                };
                if self.running.contains_key(&name) {
                    return format!("ERR {name} już działa\n");
                }
                self.pending_restart.remove(&name);
                let verdict = self.start_by_name(&name, 0);
                self.verdict_reply(&name, verdict)
            }
            "stop" => {
                let Some(raw) = parts.next() else {
                    return "ERR brak nazwy usługi (użycie: stop <usługa>)\n".to_string();
                };
                let Some(name) = self.normalize_name(raw) else {
                    return format!("ERR nieznana usługa `{raw}`\n");
                };
                if self.pending_restart.remove(&name).is_some() {
                    self.status_map.insert(name.clone(), UnitStatus::Stopped);
                    return format!("zatrzymano {name} (anulowano restart)\nOK\n");
                }
                if self.remained.contains(&name) {
                    self.remained.retain(|item| item != &name);
                    self.status_map.insert(name.clone(), UnitStatus::Stopped);
                    self.spawn_exec_stop(&name);
                    return format!("zatrzymano {name}\nOK\n");
                }
                if let Some(state) = self.running.get_mut(&name) {
                    state.stopped_by_us = true;
                    state.restart_after_stop = false;
                    state.stop_kill_at = Some(Instant::now() + STOP_GRACE);
                    let pid = state.pid;
                    if pid > 0 {
                        if let Err(error) = signal_process(pid, Signal::Term) {
                            return format!("ERR {name}: nie mogę wysłać SIGTERM: {error}\n");
                        }
                    }
                    self.spawn_exec_stop(&name);
                    return format!("zatrzymuję {name}\nOK\n");
                }
                format!("ERR {name} nie działa\n")
            }
            "restart" => {
                let Some(raw) = parts.next() else {
                    return "ERR brak nazwy usługi (użycie: restart <usługa>)\n".to_string();
                };
                let Some(name) = self.normalize_name(raw) else {
                    return format!("ERR nieznana usługa `{raw}`\n");
                };
                if self.pending_restart.remove(&name).is_some() {
                    let verdict = self.start_by_name(&name, 0);
                    return self.verdict_reply(&name, verdict);
                }
                if let Some(state) = self.running.get_mut(&name) {
                    state.stopped_by_us = true;
                    state.restart_after_stop = true;
                    state.stop_kill_at = Some(Instant::now() + STOP_GRACE);
                    let pid = state.pid;
                    if pid > 0 {
                        if let Err(error) = signal_process(pid, Signal::Term) {
                            return format!("ERR {name}: nie mogę wysłać SIGTERM: {error}\n");
                        }
                    }
                    self.spawn_exec_stop(&name);
                    return format!("restartuję {name}\nOK\n");
                }
                let verdict = self.start_by_name(&name, 0);
                self.verdict_reply(&name, verdict)
            }
            "reload" => {
                let count = self.handle_reload();
                if count > 0 {
                    format!("przeładowano usług: {count}\nOK\n")
                } else {
                    "ERR brak uruchomionych usług notify-reload\n".to_string()
                }
            }
            "poweroff" => {
                self.begin_shutdown(ShutdownKind::PowerOff);
                "poweroff: zatrzymuję usługi\nOK\n".to_string()
            }
            "reboot" => {
                self.begin_shutdown(ShutdownKind::Reboot);
                "reboot: zatrzymuję usługi\nOK\n".to_string()
            }
            other => format!("ERR nieznana komenda `{other}`\n"),
        }
    }

    // ------------------------------------------------------------ timers

    fn next_deadline(&self) -> Option<Instant> {
        let mut earliest: Option<Instant> = None;
        let mut consider = |candidate: Option<Instant>| {
            if let Some(candidate) = candidate {
                earliest = Some(match earliest {
                    Some(current) => current.min(candidate),
                    None => candidate,
                });
            }
        };
        for pending in self.pending_restart.values() {
            consider(Some(pending.deadline));
        }
        for state in self.running.values() {
            if !state.ready {
                consider(state.ready_deadline);
            }
            if let (Some(interval), Some(last)) = (state.watchdog_sec, state.last_watchdog) {
                consider(Some(last + interval * 2));
            }
            consider(state.stop_kill_at);
        }
        consider(self.stop_deadline);
        earliest
    }

    fn process_expiries(&mut self) {
        let now = Instant::now();

        // Pojedynczy stop: po grace dobijamy SIGKILL-em.
        let due_kills: Vec<(String, u32)> = self
            .running
            .iter()
            .filter(|(_, state)| {
                state
                    .stop_kill_at
                    .map(|deadline| deadline <= now)
                    .unwrap_or(false)
            })
            .map(|(name, state)| (name.clone(), state.pid))
            .collect();
        for (name, pid) in due_kills {
            if let Some(state) = self.running.get_mut(&name) {
                state.stop_kill_at = None;
            }
            if pid > 0 {
                boot_status!("[STOP  ] {name}: grace period expired, sending SIGKILL");
                if let Err(error) = signal_process(pid, Signal::Kill) {
                    boot_error!("[ WARN ] {name}: SIGKILL: {error}");
                }
            }
        }

        let due_restarts: Vec<(String, u32)> = self
            .pending_restart
            .iter()
            .filter(|(_, pending)| pending.deadline <= now)
            .map(|(name, pending)| (name.clone(), pending.attempts))
            .collect();
        for (name, attempts) in due_restarts {
            self.pending_restart.remove(&name);
            if self.stopping {
                boot_status!("[ WARN ] {name}: skipping restart during shutdown");
                continue;
            }
            self.start_by_name(&name, attempts);
        }

        let due_ready: Vec<String> = self
            .running
            .iter()
            .filter(|(_, state)| {
                !state.ready
                    && state
                        .ready_deadline
                        .map(|deadline| deadline <= now)
                        .unwrap_or(false)
            })
            .map(|(name, _)| name.clone())
            .collect();
        for name in due_ready {
            self.force_failure(
                &name,
                "timed out waiting for READY or bus name registration",
            );
        }

        let due_watchdog: Vec<String> = self
            .running
            .iter()
            .filter(
                |(_, state)| match (state.watchdog_sec, state.last_watchdog) {
                    (Some(interval), Some(last)) => now >= last + interval * 2,
                    _ => false,
                },
            )
            .map(|(name, _)| name.clone())
            .collect();
        for name in due_watchdog {
            self.force_failure(&name, "watchdog timeout (missing WATCHDOG=1)");
        }
    }

    fn kill_all_after_grace(&mut self) {
        boot_status!(
            "[STOP  ] services still running after {} s, sending SIGKILL",
            STOP_GRACE.as_secs()
        );
        // Zbieramy PID-y, żeby nie trzymać pożyczek.
        let targets: Vec<(String, u32)> = self
            .running
            .iter()
            .map(|(name, state)| (name.clone(), state.pid))
            .collect();
        for (name, pid) in targets {
            if pid > 0 {
                if let Err(error) = signal_process(pid, Signal::Kill) {
                    boot_error!("[ WARN ] {name}: cannot send SIGKILL: {error}");
                }
            }
        }
    }
}

fn spawn_waiter(name: &str, mut child: Child, tx: mpsc::Sender<Event>) -> std::io::Result<()> {
    let thread_name = format!("trinitd-wait-{name}");
    let owned_name = name.to_string();
    thread::Builder::new()
        .name(thread_name)
        .spawn(move || {
            let outcome = ExitOutcome::from_wait(child.wait());
            let _ = tx.send(Event::Exited {
                name: owned_name,
                outcome,
            });
        })
        .map(|_| ())
}

fn spawn_daemon_monitor(name: String, pid: u32, tx: mpsc::Sender<Event>) {
    let _ = thread::Builder::new()
        .name(format!("trinitd-daemon-{name}"))
        .spawn(move || {
            // Daemon nie jest naszym dzieckiem (waitpid niemożliwy).
            // Dlatego okresowe sprawdzenie /proc/<pid> co 100 ms —
            // świadomy, udokumentowany wyjątek od "bez odpytywania".
            loop {
                thread::sleep(Duration::from_millis(100));
                if !Path::new(&format!("/proc/{pid}")).exists() {
                    let _ = tx.send(Event::DaemonGone { name });
                    break;
                }
            }
        });
}

fn spawn_dbus_monitor(name: String, bus_name: String, tx: mpsc::Sender<Event>) {
    let _ = thread::Builder::new()
        .name(format!("trinitd-dbus-{name}"))
        .spawn(move || {
            // Czekanie na nazwę w busie przez busctl (bez powłoki).
            // Jeśli busctl nie istnieje, degradowany fallback: READY od razu.
            for _ in 0..100 {
                match Command::new("busctl")
                    .args([
                        "call",
                        "org.freedesktop.DBus",
                        "/org/freedesktop/DBus",
                        "org.freedesktop.DBus",
                        "NameHasOwner",
                        "s",
                        &bus_name,
                    ])
                    .output()
                {
                    Ok(output) => {
                        let text = String::from_utf8_lossy(&output.stdout);
                        if text.contains("true") {
                            let _ = tx.send(Event::Ready { name });
                            return;
                        }
                    }
                    Err(error) => {
                        boot_status!(
                            "[ WARN ] {name}: busctl unavailable ({error}), assuming ready"
                        );
                        let _ = tx.send(Event::Ready { name });
                        return;
                    }
                }
                thread::sleep(Duration::from_millis(100));
            }
            // Brak READY: pętla główna rozliczy timeout (deadline).
        });
}

fn run_command_blocking(unit: &Unit, command: &ExecCommand, ctx: &SpawnCtx) {
    match spawn_command(unit, command, ctx, LogMode::Append, &[]) {
        Ok(mut child) => {
            let outcome = ExitOutcome::from_wait(child.wait());
            if !outcome.is_success_for(unit) && !command.ignore_failure {
                boot_status!(
                    "[ WARN ] {}: {} exited: {}",
                    unit.name,
                    command.as_line(),
                    outcome.describe()
                );
            }
        }
        Err(error) => {
            boot_status!(
                "[ WARN ] {}: cannot start {}: {error}",
                unit.name,
                command.as_line()
            );
        }
    }
}

fn format_duration(duration: Duration) -> String {
    let millis = duration.as_millis();
    if millis.is_multiple_of(1000) {
        format!("{}s", millis / 1000)
    } else {
        format!("{millis}ms")
    }
}

// ---------------------------------------------------------------- run

/// Uruchamia menedżer na katalogu usług (i katalogach nadpisań z opcji).
/// Blokuje, dopóki wszystkie uruchomione procesy się nie zakończą
/// (albo nie przyjdzie sygnał).
pub fn run(dir: &Path, options: Options) -> Result<Summary, ManagerError> {
    let started_at = Instant::now();

    let all_units = unit::load_units_in_dirs(dir, &options.override_dirs)?;
    let units = match &options.target {
        Some(target) => {
            let selected = graph::units_for_target(&all_units, target);
            if selected.is_empty() {
                return Err(ManagerError::NoUnitsForTarget(target.clone()));
            }
            selected
        }
        None => all_units.clone(),
    };
    // Lookup dla startów poza planem (OnFailure): ratunkowa usługa zwykle
    // NIE należy do transakcji bootu, ale musi być znaleziona po awarii.
    let lookup_units = &all_units;
    let plan: Plan = graph::build_plan(&units)?;

    let log_dir = match options.log_dir {
        Some(path) => path,
        None => std::env::temp_dir().join(format!("trinitd-{}", std::process::id())),
    };
    std::fs::create_dir_all(&log_dir)?;

    match &options.target {
        Some(target) => boot_status!(
            "trinitd 0.1 - target {target}: services: {}, startup groups: {}, logs: {}",
            plan.unit_count(),
            plan.waves.len(),
            log_dir.display()
        ),
        None => boot_status!(
            "trinitd 0.1 - services: {}, startup groups: {}, logs: {}",
            plan.unit_count(),
            plan.waves.len(),
            log_dir.display()
        ),
    }
    print_plan_warnings(&plan);

    let mut by_name: BTreeMap<String, &Unit> = BTreeMap::new();
    for unit in lookup_units {
        by_name.entry(unit.name.clone()).or_insert(unit);
    }

    // Mapy passwd/group wczytujemy raz, tylko gdy któraś usługa ich wymaga.
    let needs_ids = lookup_units
        .iter()
        .any(|unit| unit.service.user.is_some() || unit.service.group.is_some());
    let maps = Arc::new(if needs_ids {
        load_id_maps()
    } else {
        IdMaps::default()
    });
    let ctx = SpawnCtx {
        log_dir: log_dir.clone(),
        maps,
    };

    // Odwrotny indeks BindsTo.
    let mut bind_dependents: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for unit in lookup_units {
        for bound in &unit.binds_to {
            bind_dependents
                .entry(bound.clone())
                .or_default()
                .push(unit.name.clone());
        }
    }

    // Sygnały: SIGTERM/SIGINT = stop, SIGUSR1 = reload (notify-reload).
    let (tx, rx) = mpsc::channel::<Event>();
    let signal_sender = tx.clone();
    let mut signals =
        Signals::new([SIGTERM, SIGINT, SIGUSR1, SIGUSR2]).map_err(ManagerError::Signals)?;
    thread::Builder::new()
        .name("trinitd-sygnaly".to_string())
        .spawn(move || {
            for signal in signals.forever() {
                let event = if signal == SIGUSR1 {
                    Event::Reload
                } else if signal == SIGUSR2 {
                    Event::ShutdownReboot
                } else {
                    Event::Shutdown
                };
                if signal_sender.send(event).is_err() {
                    break;
                }
            }
        })?;

    // Statusy dla gniazda sterowania: każda znana usługa startuje
    // z `not-started`.
    let mut status_map: BTreeMap<String, UnitStatus> = BTreeMap::new();
    for unit in lookup_units {
        status_map.insert(unit.name.clone(), UnitStatus::NotStarted);
    }

    // Gniazdo sterowania. Błąd założenia gniazda nie wywala menedżera
    // (np. brak uprawnień do /run/trinit na hoście deweloperskim).
    let control_path: Option<PathBuf> = if options.control_enabled {
        let path = options
            .control_sock
            .clone()
            .unwrap_or_else(|| PathBuf::from(DEFAULT_CONTROL_SOCK));
        let euid = nix::unistd::Uid::effective().as_raw();
        match crate::control::spawn_server(&path, tx.clone(), euid) {
            Ok(()) => {
                boot_status!("Control socket: {}", path.display());
                Some(path)
            }
            Err(error) => {
                boot_status!(
                    "[ WARN ] cannot create control socket {}: {error}, continuing without it",
                    path.display()
                );
                None
            }
        }
    } else {
        None
    };

    let mut runner = Runner {
        by_name,
        ctx,
        tx: tx.clone(),
        summary: Summary::default(),
        running: BTreeMap::new(),
        pending_restart: BTreeMap::new(),
        remained: Vec::new(),
        pending_posts: BTreeMap::new(),
        ever_started: BTreeSet::new(),
        unavailable: BTreeSet::new(),
        bind_dependents,
        notify_stops: BTreeMap::new(),
        notify_paths: BTreeMap::new(),
        status_map,
        next_seq: 0,
        stopping: false,
        shutdown_kind: None,
        stop_deadline: None,
    };

    // Czekamy tylko na rzeczywistych poprzedników. Niezależne gałęzie
    // wykonują się równolegle, a podczas startu nadal obsługujemy sygnały.
    let mut pending = plan.flat();
    let mut boot_finished = false;
    loop {
        if !boot_finished && !runner.stopping {
            pending.retain(|&name| {
                if runner.status_map.get(name) != Some(&UnitStatus::NotStarted) {
                    return false;
                }
                if !runner.predecessors_ready(&plan, name) {
                    return true;
                }
                runner.start_by_name(name, 0);
                false
            });
            if pending.is_empty() {
                boot_finished = true;
                runner.summary.started_ms = started_at.elapsed().as_millis();
                boot_status!(
                    "[  OK  ] Startup complete: {} started, {} skipped, {} ms",
                    runner.summary.started,
                    runner.summary.skipped,
                    runner.summary.started_ms
                );
            }
        }
        let work_left = !runner.running.is_empty()
            || !runner.pending_restart.is_empty()
            || !runner.pending_posts.is_empty();
        if !work_left && !(options.stay_alive && !runner.stopping) {
            break;
        }
        let deadline = runner.next_deadline();
        let event = match deadline {
            Some(deadline) => {
                let timeout = deadline.saturating_duration_since(Instant::now());
                match rx.recv_timeout(timeout) {
                    Ok(event) => Some(event),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            None => match rx.recv() {
                Ok(event) => Some(event),
                Err(_) => break,
            },
        };

        match event {
            Some(Event::Exited { name, outcome }) => runner.on_exited(&name, outcome),
            Some(Event::MainPid { name, pid }) => {
                if let Some(state) = runner.running.get_mut(&name) {
                    state.pid = pid;
                }
            }
            Some(Event::ForkedReady { name, pid }) => match runner.running.get_mut(&name) {
                Some(state) => {
                    state.pid = pid;
                    state.ready = true;
                    state.ready_deadline = None;
                    boot_status!("[ READY ] {name} (pid {pid})");
                }
                None => boot_status!("[ WARN ] {name}: ignoring late ForkedReady"),
            },
            Some(Event::DaemonGone { name }) => runner.on_daemon_gone(&name),
            Some(Event::Ready { name }) => match runner.running.get_mut(&name) {
                Some(state) => {
                    let first = !state.ready;
                    state.ready = true;
                    state.ready_deadline = None;
                    state.last_watchdog = Some(Instant::now());
                    if first {
                        boot_status!("[ READY ] {name}");
                    } else {
                        boot_status!("[ READY ] {name} (again)");
                    }
                }
                None => boot_status!("[ WARN ] {name}: ignoring late READY"),
            },
            Some(Event::WatchdogTick { name }) => {
                if let Some(state) = runner.running.get_mut(&name) {
                    state.last_watchdog = Some(Instant::now());
                }
            }
            Some(Event::Reloading { name }) => {
                boot_status!("[ WARN ] {name}: RELOADING=1, waiting for READY=1");
            }
            Some(Event::PostDone { name }) => {
                if let Some(count) = runner.pending_posts.get_mut(&name) {
                    *count = count.saturating_sub(1);
                    if *count == 0 {
                        runner.pending_posts.remove(&name);
                    }
                }
                boot_status!("[ POST ] {name}: ExecStop/ExecStopPost completed");
            }
            Some(Event::Shutdown) => runner.begin_shutdown(ShutdownKind::PowerOff),
            Some(Event::ShutdownReboot) => runner.begin_shutdown(ShutdownKind::Reboot),
            Some(Event::Reload) => {
                let _ = runner.handle_reload();
            }
            Some(Event::Control { line, reply }) => {
                let answer = runner.handle_control(&line);
                let _ = reply.send(answer);
            }
            None => {
                // Minął najbliższy termin.
                if runner.stopping
                    && runner
                        .stop_deadline
                        .map(|deadline| Instant::now() >= deadline)
                        .unwrap_or(false)
                {
                    runner.kill_all_after_grace();
                    runner.stop_deadline = None;
                }
                runner.process_expiries();
            }
        }
    }

    // Sprzątamy gniazda notify (wątki same się zakończą po pustym datagramie).
    let notify_names: Vec<String> = runner.notify_stops.keys().cloned().collect();
    for name in notify_names {
        runner.stop_notify(&name);
    }
    if let Some(path) = &control_path {
        let _ = std::fs::remove_file(path);
    }

    // Powiadamiamy PID 1 o rodzaju wyłączenia — ale tylko, gdy naszym
    // rodzicem NAPRAWDĘ jest PID 1 (na hoście rodzicem jest shell/test,
    // wysłanie mu sygnału byłoby błędem).
    if let Some(kind) = runner.shutdown_kind {
        notify_pid1(kind);
    }

    runner.summary.total_ms = started_at.elapsed().as_millis();
    print_summary(&runner.summary);
    Ok(runner.summary.clone())
}

/// Sygnalizuje PID 1, jak wyłączyć maszynę (tylko gdy rodzic == 1).
fn notify_pid1(kind: ShutdownKind) {
    if nix::unistd::getppid().as_raw() != 1 {
        return;
    }
    let signal = match kind {
        ShutdownKind::PowerOff => nix::sys::signal::Signal::SIGTERM,
        ShutdownKind::Reboot => nix::sys::signal::Signal::SIGUSR1,
    };
    let label = match kind {
        ShutdownKind::PowerOff => "poweroff",
        ShutdownKind::Reboot => "reboot",
    };
    match nix::sys::signal::kill(nix::unistd::Pid::from_raw(1), signal) {
        Ok(()) => boot_status!("[STOP  ] notified PID 1: {label}"),
        Err(error) => boot_error!("[ WARN ] cannot notify PID 1 ({label}): {error}"),
    }
}

fn print_plan_warnings(plan: &Plan) {
    for warning in &plan.warnings {
        boot_status!("[ WARN ] {warning}");
    }
    if !plan.missing.is_empty() {
        boot_status!(
            "[ WARN ] ignoring missing dependencies ({}): {}",
            plan.missing.len(),
            summarize_list(&plan.missing, 5)
        );
    }
}

fn summarize_list(items: &[String], limit: usize) -> String {
    let shown: Vec<&str> = items.iter().take(limit).map(String::as_str).collect();
    let mut text = shown.join(", ");
    if items.len() > limit {
        text.push_str(&format!(" ... and {} more", items.len() - limit));
    }
    text
}

fn print_summary(summary: &Summary) {
    println!();
    boot_status!(
        "Summary: {} started, {} failed, {} skipped, {} restarts, {} stopped",
        summary.started,
        summary.failed,
        summary.skipped,
        summary.restarts,
        summary.stopped
    );
    boot_status!(
        "Time: group startup {} ms, total {} ms",
        summary.started_ms,
        summary.total_ms
    );
    if summary.failed == 0 {
        boot_status!("[  OK  ] Service manager exited successfully");
    } else {
        boot_status!("[ FAIL ] Service manager exited with errors");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn maps_fixture() -> IdMaps {
        let passwd = parse_passwd(
            "root:x:0:0:root:/root:/bin/sh\noliwier:x:1000:1000::/home/oliwier:/bin/sh\n",
        );
        let (groups_by_name, groups_by_user) = parse_group_file(
            "root:x:0:\noliwier:x:1000:\nwheel:x:998:oliwier\nvideo:x:983:oliwier\n",
        );
        IdMaps {
            passwd,
            groups_by_name,
            groups_by_user,
        }
    }

    #[test]
    fn nazwa_logu_jest_bezpieczna() {
        assert_eq!(log_file_name("dbus.service"), "dbus.service.log");
        assert_eq!(log_file_name("foo@bar.service"), "foo_bar.service.log");
    }

    #[test]
    fn czyta_plik_srodowiska() {
        let path = std::env::temp_dir().join(format!(
            "trinitd-env-{}-{}",
            std::process::id(),
            Instant::now().elapsed().as_nanos()
        ));
        std::fs::write(&path, "# komentarz\nA=1\n\nB = dwa\nZLE\n").unwrap();
        let pairs = read_environment_file(&path).unwrap();
        assert_eq!(
            pairs,
            vec![
                ("A".to_string(), "1".to_string()),
                ("B".to_string(), "dwa".to_string())
            ]
        );
    }

    #[test]
    fn tozsamosc_bez_zmiany_to_none() {
        let maps = maps_fixture();
        let identity = resolve_identity(Some("oliwier"), None, false, &maps, 1000, 1000).unwrap();
        assert!(identity.is_none());
        let identity = resolve_identity(None, None, false, &maps, 1000, 1000).unwrap();
        assert!(identity.is_none());
    }

    #[test]
    fn tozsamosc_innego_uzytkownika_wymaga_roota() {
        let maps = maps_fixture();
        let error = resolve_identity(Some("root"), None, false, &maps, 1000, 1000).unwrap_err();
        assert!(error.contains("requires root"), "{error}");
    }

    #[test]
    fn tozsamosc_jako_root_ustawia_grupy() {
        let maps = maps_fixture();
        let identity = resolve_identity(Some("oliwier"), None, false, &maps, 0, 0)
            .unwrap()
            .unwrap();
        assert_eq!(identity.uid, 1000);
        assert_eq!(identity.gid, 1000);
        assert!(identity.groups.contains(&998));
        assert!(identity.groups.contains(&983));
        assert!(identity.groups.contains(&1000));
    }

    #[test]
    fn pelne_uprawnienia_ignoruja_user() {
        let maps = maps_fixture();
        let identity = resolve_identity(Some("root"), None, true, &maps, 1000, 1000).unwrap();
        assert!(identity.is_none());
    }

    #[test]
    fn nieznany_uzytkownik_to_blad() {
        let maps = maps_fixture();
        let error = resolve_identity(Some("nie-ma-takiego"), None, false, &maps, 0, 0).unwrap_err();
        assert!(error.contains("unknown user"), "{error}");
    }

    #[test]
    fn numeryczny_uid_dziala() {
        let maps = maps_fixture();
        let identity = resolve_identity(Some("1000"), None, false, &maps, 0, 0)
            .unwrap()
            .unwrap();
        assert_eq!(identity.uid, 1000);
    }

    #[test]
    fn polityka_restartu() {
        assert!(should_restart(&RestartPolicy::Always, true));
        assert!(should_restart(&RestartPolicy::OnFailure, false));
        assert!(!should_restart(&RestartPolicy::OnFailure, true));
        assert!(should_restart(&RestartPolicy::OnSuccess, true));
        assert!(!should_restart(&RestartPolicy::No, false));
    }

    #[test]
    fn podsumowanie_z_bledem_nie_jest_sukcesem() {
        let summary = Summary {
            failed: 1,
            ..Summary::default()
        };
        assert!(!summary.is_success());
        assert!(Summary::default().is_success());
    }
}
