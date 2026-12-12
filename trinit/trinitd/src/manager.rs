//! Menedżer usług — etap 5a.
//!
//! Co robi teraz:
//!
//! - wczytuje usługi z katalogu (`.service` i `.toml`),
//! - buduje plan z `graph.rs`,
//! - startuje **falę po fali**, a w jednej fali **równolegle**,
//! - tylko `Type=simple` (resztę typów dołoży etap 5b),
//! - loguje `[START ]`, `[  OK  ]`, `[ FAIL ]`, `[ POMIN]`,
//! - czeka na zakończenie procesów i podaje podsumowanie,
//! - na `SIGTERM`/`SIGINT` zatrzymuje usługi: `SIGTERM`, po 5 s `SIGKILL`.
//!
//! Czego jeszcze **nie** robi (świadomie, etap 5b):
//!
//! - restartów (`Restart=`/`RestartSec=`),
//! - `User=`/`Group=` (uruchamiamy jako ten, kto uruchomił menedżera),
//! - `Type=oneshot`/`forking`/`notify`/`dbus`,
//! - obsługi `Requires=` przy awarii (graf tylko ustala kolejność),
//! - gniazda sterowania dla `trictl`.
//!
//! Dlaczego wątki, a nie odpytywanie w pętli: każdy proces potomny dostaje
//! własny wątek, który robi `wait()`. Główna pętla śpi na kanale i budzi
//! się **tylko** na zdarzenie (koniec procesu albo sygnał). To spełnia
//! zasadę wydajności z `AGENTS.md`.
//!
//! `User=`/`Group=` wymagają `setuid`/`setgid`, a to w Rust wymaga
//! `unsafe` albo `pre_exec`. Zgodnie z zasadą 7 odkładamy to do etapu 5b
//! i zrobimy **jedno** miejsce z komentarzem, zamiast rozsypywać `unsafe`.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use signal_hook::consts::{SIGINT, SIGTERM};
use signal_hook::iterator::Signals;

use trinit_core::graph::{self, Plan};
use trinit_core::unit::service::{ExecCommand, ServiceType, Unit};
use trinit_core::unit::{self, UnitError};

/// Ile czekamy po `SIGTERM`, zanim wyślemy `SIGKILL`.
const STOP_GRACE: Duration = Duration::from_secs(5);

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
}

impl fmt::Display for ManagerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ManagerError::Load(error) => write!(f, "wczytywanie usług: {error}"),
            ManagerError::Plan(error) => write!(f, "plan startu: {error}"),
            ManagerError::Io(error) => write!(f, "błąd wejścia/wyjścia: {error}"),
            ManagerError::Signals(error) => write!(f, "obsługa sygnałów: {error}"),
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

/// Opcje uruchomienia menedżera.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Gdzie zapisywać logi usług. `None` = katalog tymczasowy procesu.
    pub log_dir: Option<PathBuf>,
}

/// Co udało się zrobić — do podsumowania i kodu wyjścia.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    /// Ile procesów udało się uruchomić.
    pub started: usize,
    /// Ile zakończyło się błędem (albo nie dało się uruchomić).
    pub failed: usize,
    /// Ile pominięto (szablon, nieobsługiwany typ, brak `ExecStart`).
    pub skipped: usize,
    /// Czas od startu menedżera do ostatniego `fork` (dowód równoległości).
    pub started_ms: u128,
    /// Czas od startu do zakończenia wszystkich procesów.
    pub total_ms: u128,
}

impl Summary {
    pub fn is_success(&self) -> bool {
        self.failed == 0
    }
}

/// Zdarzenie z wątku procesu albo z obsługi sygnałów.
enum Event {
    Exited {
        name: String,
        status: std::io::Result<ExitStatus>,
    },
    Shutdown,
}

/// Uruchamia menedżer na katalogu usług. Blokuje, dopóki wszystkie
/// uruchomione procesy się nie zakończą (albo nie przyjdzie sygnał).
pub fn run(dir: &Path, options: Options) -> Result<Summary, ManagerError> {
    let started_at = Instant::now();

    let units = unit::load_units_in_dir(dir)?;
    let plan = graph::build_plan(&units)?;

    let log_dir = match options.log_dir {
        Some(path) => path,
        None => std::env::temp_dir().join(format!("trinitd-{}", std::process::id())),
    };
    std::fs::create_dir_all(&log_dir)?;

    println!(
        "trinitd 0.1 — {} usług, {} fal, logi: {}",
        plan.unit_count(),
        plan.waves.len(),
        log_dir.display()
    );
    print_plan_warnings(&plan);

    // Mapa nazwa -> usługa. `graph` ostrzega o duplikatach; tutaj pierwsza
    // wygrywa, tak samo jak w planie.
    let mut by_name: BTreeMap<&str, &Unit> = BTreeMap::new();
    for unit in &units {
        by_name.entry(unit.name.as_str()).or_insert(unit);
    }

    // Sygnały: SIGTERM i SIGINT mają zatrzymać usługi po dobroci.
    // Wątek sygnałów wysyła tylko zdarzenie — całą logikę robi główna pętla.
    let (tx, rx) = mpsc::channel::<Event>();
    let signal_sender = tx.clone();
    let mut signals = Signals::new([SIGTERM, SIGINT]).map_err(ManagerError::Signals)?;
    thread::Builder::new()
        .name("trinitd-sygnaly".to_string())
        .spawn(move || {
            // `forever()` blokuje na `signalfd`/`sigwait` — bez odpytywania.
            if signals.forever().next().is_some() {
                let _ = signal_sender.send(Event::Shutdown);
            }
        })?;

    let mut summary = Summary::default();
    let mut running: BTreeMap<String, u32> = BTreeMap::new();
    let mut stopping = false;
    let mut stop_deadline: Option<Instant> = None;

    // Start fal. W obrębie fali nie ma kolejności — lecimy równolegle.
    for wave in &plan.waves {
        for name in wave {
            let Some(unit) = by_name.get(name.as_str()).copied() else {
                summary.skipped += 1;
                println!("[ POMIN] {name}: nie ma takiej usługi w katalogu");
                continue;
            };

            match start_unit(unit, &log_dir, started_at, &tx) {
                StartResult::Started(pid) => {
                    summary.started += 1;
                    running.insert(unit.name.clone(), pid);
                }
                StartResult::Skipped(reason) => {
                    summary.skipped += 1;
                    println!("[ POMIN] {}: {reason}", unit.name);
                }
                StartResult::Failed(reason) => {
                    summary.failed += 1;
                    println!("[ FAIL ] {}: {reason}", unit.name);
                }
            }
        }
    }
    summary.started_ms = started_at.elapsed().as_millis();
    println!(
        "[  OK  ] plan wykonany: {} uruchomionych, {} pominiętych, {} ms",
        summary.started, summary.skipped, summary.started_ms
    );

    // Pętla zdarzeń. Nie ma `sleep` w kółko: czekamy na kanał.
    while !running.is_empty() {
        let event = match stop_deadline {
            // Po SIGTERM czekamy maksymalnie `STOP_GRACE`, ale budzimy się
            // tylko na zdarzenie albo na koniec czasu.
            Some(deadline) => {
                match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                    Ok(event) => Some(event),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
            None => match rx.recv() {
                Ok(event) => Some(event),
                Err(_) => break,
            },
        };

        match event {
            Some(Event::Exited { name, status }) => {
                handle_exited(&mut summary, &mut running, &name, status, stopping);
            }
            Some(Event::Shutdown) if !stopping => {
                stopping = true;
                println!("[STOP  ] sygnał — zatrzymuję {} usług", running.len());
                for (name, pid) in &running {
                    if let Err(error) = signal_process(*pid, Signal::Term) {
                        eprintln!("[ UWAGA] {name}: nie mogę wysłać SIGTERM: {error}");
                    }
                }
                stop_deadline = Some(Instant::now() + STOP_GRACE);
            }
            Some(Event::Shutdown) => {}
            // Minął czas łagodnego zatrzymania — dobijamy, co zostało.
            None => {
                println!(
                    "[STOP  ] po {} s usługi nie wyszły — SIGKILL",
                    STOP_GRACE.as_secs()
                );
                for (name, pid) in &running {
                    if let Err(error) = signal_process(*pid, Signal::Kill) {
                        eprintln!("[ UWAGA] {name}: nie mogę wysłać SIGKILL: {error}");
                    }
                }
                // Po SIGKILL procesy muszą zniknąć; czekamy do skutku.
                while !running.is_empty() {
                    match rx.recv() {
                        Ok(Event::Exited { name, status }) => {
                            handle_exited(&mut summary, &mut running, &name, status, stopping);
                        }
                        Ok(Event::Shutdown) => {}
                        Err(_) => break,
                    }
                }
                stop_deadline = None;
            }
        }
    }

    summary.total_ms = started_at.elapsed().as_millis();
    print_summary(&summary);
    Ok(summary)
}

/// Wynik próby startu jednej usługi.
enum StartResult {
    Started(u32),
    Skipped(String),
    Failed(String),
}

/// Sprawdza, czy typ usługi jest obsługiwany w 5a, i uruchamia proces.
fn start_unit(unit: &Unit, log_dir: &Path, started_at: Instant, tx: &Sender<Event>) -> StartResult {
    // Szablon `foo@.service` nie ma konkretnej instancji — uruchomienie go
    // bez nazwy (`foo@bar.service`) nie ma sensu. To ważne: w katalogu
    // `/usr/lib/systemd/system` jest 78 takich plików.
    if unit.name.contains('@') {
        return StartResult::Skipped("szablon @.service — potrzebna instancja".to_string());
    }

    if !matches!(unit.service.service_type, ServiceType::Simple) {
        return StartResult::Skipped(format!(
            "Type={} jeszcze nieobsługiwany w 5a (tylko simple)",
            unit.service.service_type.as_str()
        ));
    }

    let Some(command) = unit.service.exec_start.as_ref() else {
        return StartResult::Skipped("brak ExecStart".to_string());
    };

    match spawn_unit(unit, command, log_dir, started_at) {
        Ok(child) => {
            let pid = child.id();
            let name = unit.name.clone();
            println!("[START ] {} (pid {pid})", unit.name);

            // Wątek tylko czeka. Dzięki temu main nie odpytuje w pętli.
            let sender = tx.clone();
            let thread_name = format!("trinitd-{}", unit.name);
            if let Err(error) = thread::Builder::new().name(thread_name).spawn(move || {
                let mut child = child;
                let status = child.wait();
                let _ = sender.send(Event::Exited { name, status });
            }) {
                return StartResult::Failed(format!("nie mogę utworzyć wątku: {error}"));
            }

            StartResult::Started(pid)
        }
        Err(error) => {
            if command.ignore_failure {
                println!(
                    "[ UWAGA] {}: nie udało się uruchomić ({error}), ale ExecStart ma `-`",
                    unit.name
                );
                StartResult::Skipped("ExecStart z `-`: błąd zignorowany".to_string())
            } else {
                StartResult::Failed(format!("nie mogę uruchomić: {error}"))
            }
        }
    }
}

/// Tworzy proces z uwzględnieniem środowiska i katalogu roboczego.
fn spawn_unit(
    unit: &Unit,
    command: &ExecCommand,
    log_dir: &Path,
    started_at: Instant,
) -> std::io::Result<Child> {
    let mut process = Command::new(&command.program);

    // Prefiks `@`: pierwszy argument staje się `argv[0]`.
    if command.argv0_from_first_arg {
        if let Some(first) = command.args.first() {
            process.arg0(first);
            process.args(&command.args[1..]);
        }
    } else {
        process.args(&command.args);
    }

    // Środowisko: najpierw pliki, potem jawne `Environment=` (jawne wygrywa).
    let mut environment: Vec<(String, String)> = Vec::new();
    for file in &unit.service.environment_files {
        match read_environment_file(&file.path) {
            Ok(pairs) => environment.extend(pairs),
            Err(error) if file.optional => {
                println!(
                    "[ UWAGA] {}: opcjonalny plik środowiska {}: {error}",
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
    process.envs(environment);

    if let Some(directory) = &unit.service.working_directory {
        process.current_dir(directory);
    }

    // Log usługi: jeden plik na usługę. Nagłówek piszemy od razu, żeby
    // po awarii było wiadomo, czego dotyczy plik.
    let log_path = log_dir.join(log_file_name(&unit.name));
    let mut log = File::create(&log_path)?;
    writeln!(
        log,
        "# {} — {} ms od startu menedżera",
        unit.name,
        started_at.elapsed().as_millis()
    )?;
    writeln!(log, "# polecenie: {}", command.as_line())?;
    if let Some(directory) = &unit.service.working_directory {
        writeln!(log, "# katalog roboczy: {}", directory.display())?;
    }
    writeln!(log, "---")?;

    let stderr = log.try_clone()?;
    process.stdout(Stdio::from(log));
    process.stderr(Stdio::from(stderr));

    process.spawn()
}

/// Nazwa pliku logu: `dbus.service` -> `dbus.service.log`.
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

/// Czyta plik `EnvironmentFile=` w prostym formacie systemd:
/// `NAZWA=wartość`, komentarze `#`/`;`, puste linie pomijane.
///
/// Uproszczenie 0.1: nie rozwijamy cudzysłowów ani `\n` w wartościach.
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

/// Sygnał, który umiemy wysłać (bez `unsafe` — przez `nix`).
#[derive(Debug, Clone, Copy)]
enum Signal {
    Term,
    Kill,
}

fn signal_process(pid: u32, signal: Signal) -> Result<(), String> {
    let Ok(pid) = i32::try_from(pid) else {
        return Err(format!("PID {pid} nie mieści się w i32"));
    };
    let signal = match signal {
        Signal::Term => nix::sys::signal::Signal::SIGTERM,
        Signal::Kill => nix::sys::signal::Signal::SIGKILL,
    };
    match nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), signal) {
        Ok(()) => Ok(()),
        // Proces mógł już zniknąć — to nie jest błąd.
        Err(nix::errno::Errno::ESRCH) => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

/// Zamyka wynik zakończenia jednego procesu: aktualizuje liczniki
/// podsumowania i wypisuje odpowiedni komunikat.
fn handle_exited(
    summary: &mut Summary,
    running: &mut BTreeMap<String, u32>,
    name: &str,
    status: std::io::Result<ExitStatus>,
    stopping: bool,
) {
    running.remove(name);
    match status {
        Ok(status) if status.success() => {
            println!("[ KONIEC] {name}: kod 0");
        }
        Ok(status) => {
            summary.failed += 1;
            println!("[ FAIL ] {name}: {}", describe_exit(status));
        }
        Err(_) => {
            // Proces został dobity przez nas (stop) — nie jest błędem.
            if stopping {
                println!("[ ZATRZYMANY] {name}: przerwany sygnałem");
            } else {
                summary.failed += 1;
                println!("[ FAIL ] {name}: nie udało się doczekać procesu");
            }
        }
    }
}

fn describe_exit(status: ExitStatus) -> String {
    match status.code() {
        Some(code) => format!("kod {code}"),
        None => "przerwany sygnałem".to_string(),
    }
}

fn print_plan_warnings(plan: &Plan) {
    for warning in &plan.warnings {
        println!("[ UWAGA] {warning}");
    }
    if !plan.missing.is_empty() {
        println!(
            "[ UWAGA] brakujące nazwy ({}), pomijam w grafie: {}",
            plan.missing.len(),
            summarize_list(&plan.missing, 5)
        );
    }
}

fn summarize_list(items: &[String], limit: usize) -> String {
    let shown: Vec<&str> = items.iter().take(limit).map(String::as_str).collect();
    let mut text = shown.join(", ");
    if items.len() > limit {
        text.push_str(&format!(" ... i {} więcej", items.len() - limit));
    }
    text
}

fn print_summary(summary: &Summary) {
    println!();
    println!(
        "Podsumowanie: {} uruchomionych, {} błędów, {} pominiętych",
        summary.started, summary.failed, summary.skipped
    );
    println!(
        "Czas: start fal {} ms, całość {} ms",
        summary.started_ms, summary.total_ms
    );
    if summary.failed == 0 {
        println!("[  OK  ] menedżer zakończył pracę bez błędów");
    } else {
        println!("[ FAIL ] menedżer zakończył pracę z błędami");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn podsumowanie_bez_bledow_jest_sukcesem() {
        let summary = Summary {
            started: 2,
            failed: 0,
            skipped: 1,
            ..Summary::default()
        };
        assert!(summary.is_success());
    }

    #[test]
    fn podsumowanie_z_bledem_nie_jest_sukcesem() {
        let summary = Summary {
            failed: 1,
            ..Summary::default()
        };
        assert!(!summary.is_success());
    }
}
