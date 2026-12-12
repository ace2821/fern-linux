//! Model usługi: zamiana „surowych” sekcji z pliku `.service` na konkretne
//! pola, z którymi pracuje menedżer.
//!
//! Trzy warstwy:
//!
//! 1. `ini` — czyta tekst (sekcje, klucze, wartości).
//! 2. `service` (ten plik) — nadaje kluczom znaczenie. `After=a.service`
//!    staje się `unit.after = ["a.service"]`.
//! 3. menedżer (etap 5) — uruchamia procesy według modelu.
//!
//! Zasada z `AGENTS.md`: **nieznane klucze nie są błędem**. Pakiety systemd
//! mają dziesiątki dyrektyw (piaskownica, limity, warunki), których w 0.1
//! nie obsługujemy. Zbieramy je jako `warnings`, żeby dało się je pokazać,
//! ale usługa ma się sparsować.
//!
//! Uproszczenia 0.1 (opisane też w `docs/decyzje.md`):
//!
//! - `Type=dbus` i `Type=notify-reload` rozpoznajemy, ale traktujemy
//!   ostrożnie (menedżer w 0.1 i tak nie czeka wiernie na bus/READY=1
//!   w każdym przypadku),
//! - `RestartSec` przyjmuje jedną jednostkę (`2s`, `150ms`, `1min`),
//!   a nie sumę typu `1min 30s`,
//! - `Condition*`, `Assert*` i cała piaskownica są ignorowane.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::ini::{self, IniFile, IniSection};

/// Domyślny `RestartSec` w systemd, gdy plik nic nie mówi.
pub const DEFAULT_RESTART_SEC: Duration = Duration::from_millis(100);

/// Typ usługi z pola `Type=`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceType {
    /// Proces działa w tle od razu po starcie.
    Simple,
    /// Krótkie zadanie; „działa” dopiero po zakończeniu.
    Oneshot,
    /// Proces rozwidla się i rodzic wychodzi (`forking` + `PIDFile=`).
    Forking,
    /// Usługa wysyła `READY=1` na gniazdo `NOTIFY_SOCKET`.
    Notify,
    /// Gotowość = nazwa w systemowym busie D-Bus (uproszczenie w 0.1).
    Dbus,
    /// Proces główny jest uruchamiany dopiero po starcie innych usług.
    Exec,
    /// Usługa czeka, aż system nie ma nic do roboty.
    Idle,
    /// Typ, którego nie znamy. Nie wywalamy pliku — tylko ostrzegamy.
    Other(String),
}

impl ServiceType {
    /// Rozpoznaje wartość pola `Type=`. Wielkość liter ma znaczenie
    /// (tak jak w systemd — wszystko pisze się małymi literami).
    pub fn parse(value: &str) -> Self {
        match value.trim() {
            "simple" => ServiceType::Simple,
            "oneshot" => ServiceType::Oneshot,
            "forking" => ServiceType::Forking,
            "notify" => ServiceType::Notify,
            "notify-reload" => ServiceType::Notify,
            "dbus" => ServiceType::Dbus,
            "exec" => ServiceType::Exec,
            "idle" => ServiceType::Idle,
            other => ServiceType::Other(other.to_string()),
        }
    }

    /// Krótka nazwa do wyświetlania.
    pub fn as_str(&self) -> &str {
        match self {
            ServiceType::Simple => "simple",
            ServiceType::Oneshot => "oneshot",
            ServiceType::Forking => "forking",
            ServiceType::Notify => "notify",
            ServiceType::Dbus => "dbus",
            ServiceType::Exec => "exec",
            ServiceType::Idle => "idle",
            ServiceType::Other(name) => name,
        }
    }
}

/// Polityka restartu z pola `Restart=`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestartPolicy {
    No,
    OnSuccess,
    OnFailure,
    Always,
    Other(String),
}

impl RestartPolicy {
    pub fn parse(value: &str) -> Self {
        match value.trim() {
            "no" => RestartPolicy::No,
            "on-success" => RestartPolicy::OnSuccess,
            "on-failure" => RestartPolicy::OnFailure,
            "always" => RestartPolicy::Always,
            other => RestartPolicy::Other(other.to_string()),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            RestartPolicy::No => "no",
            RestartPolicy::OnSuccess => "on-success",
            RestartPolicy::OnFailure => "on-failure",
            RestartPolicy::Always => "always",
            RestartPolicy::Other(name) => name,
        }
    }
}

/// Jedno polecenie z `ExecStart=` / `ExecStop=`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecCommand {
    /// Program do uruchomienia (bez prefiksów), np. `/usr/bin/dbus-broker-launch`.
    pub program: String,
    /// Argumenty w kolejności, bez programu.
    pub args: Vec<String>,
    /// Prefiks `-`: błąd uruchomienia nie jest błędem usługi.
    pub ignore_failure: bool,
    /// Prefiks `@`: pierwszy argument ma być użyty jako `argv[0]`.
    pub argv0_from_first_arg: bool,
    /// Prefiks `+` lub `!`: uruchom z pełnymi uprawnieniami (bez `User=`).
    pub full_privileges: bool,
    /// Prefiks `:`: nie rozwijaj `$ZMIENNYCH` w argumentach.
    pub no_env_expand: bool,
    /// Oryginalny tekst po znaku `=`, do logów i komunikatów błędów.
    pub raw: String,
}

impl ExecCommand {
    /// Rozbiera wartość `ExecStart=` na program, argumenty i prefiksy.
    ///
    /// Zwraca `None`, gdy po zdjęciu prefiksów nie zostaje nazwa programu
    /// (np. samo `ExecStart=-`).
    pub fn parse(raw: &str) -> Option<Self> {
        let mut words = split_words(raw);
        if words.is_empty() {
            return None;
        }

        let first = words.remove(0);

        // Prefiksy można łączyć, np. `-@/usr/bin/foo`.
        let mut rest = first.as_str();
        let mut ignore_failure = false;
        let mut argv0_from_first_arg = false;
        let mut full_privileges = false;
        let mut no_env_expand = false;

        while let Some(ch) = rest.chars().next() {
            match ch {
                '-' => ignore_failure = true,
                '@' => argv0_from_first_arg = true,
                '+' | '!' => full_privileges = true,
                ':' => no_env_expand = true,
                _ => break,
            }
            rest = &rest[ch.len_utf8()..];
        }

        if rest.is_empty() {
            return None;
        }

        Some(ExecCommand {
            program: rest.to_string(),
            args: words,
            ignore_failure,
            argv0_from_first_arg,
            full_privileges,
            no_env_expand,
            raw: raw.to_string(),
        })
    }

    /// Pełna linia polecenia — do logów.
    pub fn as_line(&self) -> String {
        if self.args.is_empty() {
            self.program.clone()
        } else {
            format!("{} {}", self.program, self.args.join(" "))
        }
    }
}

/// Plik ze zmiennymi środowiska (`EnvironmentFile=`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvironmentFile {
    pub path: PathBuf,
    /// Prefiks `-`: brak pliku nie jest błędem.
    pub optional: bool,
}

/// Sekcja `[Service]` w formie, której używa menedżer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceConfig {
    pub service_type: ServiceType,
    pub exec_start: Option<ExecCommand>,
    /// Wszystkie `ExecStart=` w kolejności (oneshot wykonuje je po kolei).
    pub exec_starts: Vec<ExecCommand>,
    pub exec_stop: Option<ExecCommand>,
    /// `ExecStopPost=` — wykonywane po zatrzymaniu usługi.
    pub exec_stop_post: Vec<ExecCommand>,
    pub user: Option<String>,
    pub group: Option<String>,
    pub restart: RestartPolicy,
    pub restart_sec: Duration,
    pub environment: Vec<(String, String)>,
    pub environment_files: Vec<EnvironmentFile>,
    pub working_directory: Option<PathBuf>,
    pub remain_after_exit: bool,
    pub pid_file: Option<PathBuf>,
    pub bus_name: Option<String>,
    /// `SuccessExitStatus=`: kody wyjścia albo numery sygnałów uznawane
    /// za sukces (patrz `unit::service::is_success_outcome`).
    pub success_exit_status: Vec<i32>,
    /// `RestartPreventExitStatus=`: kody/sygnały, które blokują restart.
    pub restart_prevent_exit_status: Vec<i32>,
    /// `RestartForceExitStatus=`: kody/sygnały, które wymuszają restart.
    pub restart_force_exit_status: Vec<i32>,
    /// `Type=notify-reload`: jak notify, ale po SIGUSR1 usługa przeładowuje
    /// konfigurację i wysyła ponowne `READY=1`.
    pub notify_reload: bool,
    /// `WatchdogSec=`: co ile usługa ma wysyłać `WATCHDOG=1` (notify).
    pub watchdog_sec: Option<Duration>,
    /// `Tty=` (rozszerzenie Fern Linux): urządzenie TTY dla stdio procesu,
    /// np. `/dev/tty1` dla greetd (bez tego usługi VT dostają plik logu
    /// zamiast konsoli).
    pub tty: Option<PathBuf>,
}

impl Default for ServiceConfig {
    fn default() -> Self {
        Self {
            service_type: ServiceType::Simple,
            exec_start: None,
            exec_starts: Vec::new(),
            exec_stop: None,
            exec_stop_post: Vec::new(),
            user: None,
            group: None,
            restart: RestartPolicy::No,
            restart_sec: DEFAULT_RESTART_SEC,
            environment: Vec::new(),
            environment_files: Vec::new(),
            working_directory: None,
            remain_after_exit: false,
            pid_file: None,
            bus_name: None,
            success_exit_status: Vec::new(),
            restart_prevent_exit_status: Vec::new(),
            restart_force_exit_status: Vec::new(),
            notify_reload: false,
            watchdog_sec: None,
            tty: None,
        }
    }
}

/// Sekcja `[Install]`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InstallConfig {
    /// Targety, do których usługa ma być „podpięta”.
    pub wanted_by: Vec<String>,
}

/// Cała usługa: nazwa pliku + to, co z niego wyczytaliśmy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    /// Nazwa jednostki, np. `dbus.service` (z nazwy pliku).
    pub name: String,
    pub description: Option<String>,
    pub after: Vec<String>,
    pub before: Vec<String>,
    pub requires: Vec<String>,
    pub wants: Vec<String>,
    pub service: ServiceConfig,
    pub install: InstallConfig,
    /// `Condition*=` z sekcji `[Unit]` (niespełnienie pomija start usługi).
    /// `BindsTo=` (między innymi).
    pub binds_to: Vec<String>,
    /// `PartOf=`.
    pub part_of: Vec<String>,
    /// `OnFailure=` — usługi startowane po awarii tej usługi.
    pub on_failure: Vec<String>,
    /// `Upholds=`.
    pub upholds: Vec<String>,
    pub conditions: Vec<super::conditions::Condition>,
    /// `Assert*=` z sekcji `[Unit]` (niespełnienie = błąd usługi).
    pub asserts: Vec<super::conditions::Condition>,
    /// Rzeczy, które pominęliśmy albo potraktowaliśmy inaczej.
    /// To **nie** są błędy — usługa i tak się uruchomi.
    pub warnings: Vec<String>,
}

impl Unit {
    /// Buduje model z nazwy jednostki i sparsowanego pliku INI.
    pub fn from_ini(name: impl Into<String>, file: &IniFile) -> Self {
        let name = name.into();
        let mut warnings = Vec::new();

        let unit_section = file.section("Unit");
        let service_section = file.section("Service");
        let install_section = file.section("Install");

        if service_section.is_none() {
            warnings.push("brak sekcji [Service] — usługa nie ma czego uruchomić".to_string());
        }

        let description = unit_section
            .and_then(|s| s.get("Description"))
            .filter(|v| !v.is_empty())
            .map(str::to_string);

        let binds_to = collect_words(unit_section, "BindsTo");
        let part_of = collect_words(unit_section, "PartOf");
        let on_failure = collect_words(unit_section, "OnFailure");
        let upholds = collect_words(unit_section, "Upholds");
        let after = collect_words(unit_section, "After");
        let before = collect_words(unit_section, "Before");
        let requires = collect_words(unit_section, "Requires");
        let wants = collect_words(unit_section, "Wants");

        let mut service = ServiceConfig::default();

        // --- Type ---
        if let Some(value) = service_section.and_then(|s| s.get("Type")) {
            service.service_type = ServiceType::parse(value);
            match &service.service_type {
                ServiceType::Other(other) => warnings.push(format!(
                    "[Service] nieznany Type=`{other}` — menedżer potraktuje usługę jak `simple`"
                )),
                ServiceType::Dbus => warnings.push(
                    "[Service] Type=`dbus`: w 0.1 nie czekamy wiernie na nazwę w busie (uproszczenie)"
                        .to_string(),
                ),
                _ => {}
            }
            // `notify-reload` mapuje się na Notify — powiedz o tym wprost.
            if value.trim() == "notify-reload" {
                service.notify_reload = true;
                warnings.push(
                    "[Service] Type=`notify-reload` obsługiwany jak `notify` (reload przez SIGUSR1)"
                        .to_string(),
                );
            }
        }

        // --- ExecStart (może wystąpić kilka razy przy oneshot) ---
        let mut exec_starts: Vec<&str> = Vec::new();
        if let Some(section) = service_section {
            for value in section.get_all("ExecStart") {
                if value.is_empty() {
                    // Puste `ExecStart=` w systemd czyści listę. U nas
                    // po prostu nie dodajemy nic.
                    exec_starts.clear();
                    continue;
                }
                exec_starts.push(value);
            }
        }

        if exec_starts.len() > 1 && !matches!(service.service_type, ServiceType::Oneshot) {
            warnings.push(format!(
                "wiele linii ExecStart= ({}), używamy pierwszej",
                exec_starts.len()
            ));
        }

        service.exec_starts = exec_starts
            .iter()
            .filter_map(|raw| ExecCommand::parse(raw))
            .collect();
        service.exec_start = service.exec_starts.first().cloned();
        if service.exec_start.is_none() && !exec_starts.is_empty() {
            warnings.push("ExecStart= nie zawiera nazwy programu".to_string());
        }

        service.exec_stop = service_section
            .and_then(|s| s.get("ExecStop"))
            .filter(|v| !v.is_empty())
            .and_then(ExecCommand::parse);

        if let Some(section) = service_section {
            for value in section.get_all("ExecStopPost") {
                if !value.trim().is_empty() {
                    if let Some(cmd) = ExecCommand::parse(value) {
                        service.exec_stop_post.push(cmd);
                    }
                }
            }
        }

        // Są prawdziwe usługi z samym `ExecStop=` i `RemainAfterExit=yes`
        // (np. systemd-homed-activate). To nie błąd, ale warto o tym
        // powiedzieć, bo menedżer nie będzie miał czego uruchomić.
        if service_section.is_some() && service.exec_start.is_none() && service.exec_stop.is_none()
        {
            warnings.push(
                "sekcja [Service] nie ma ani ExecStart=, ani ExecStop= — nie ma czego uruchomić"
                    .to_string(),
            );
        }

        service.user = non_empty(service_section.and_then(|s| s.get("User")));
        service.group = non_empty(service_section.and_then(|s| s.get("Group")));

        // --- Restart ---
        if let Some(value) = service_section.and_then(|s| s.get("Restart")) {
            service.restart = RestartPolicy::parse(value);
            if let RestartPolicy::Other(other) = &service.restart {
                warnings.push(format!(
                    "[Service] nieznane Restart=`{other}` — traktujemy jak `no`"
                ));
                service.restart = RestartPolicy::No;
            }
        }

        if let Some(value) = service_section.and_then(|s| s.get("RestartSec")) {
            match parse_duration(value) {
                Some(duration) => service.restart_sec = duration,
                None => warnings.push(format!(
                    "[Service] nie umiem odczytać RestartSec=`{value}` — zostaje 100ms"
                )),
            }
        }

        // --- Environment ---
        if let Some(section) = service_section {
            for value in section.get_all("Environment") {
                match parse_environment(value) {
                    Ok(pairs) => service.environment.extend(pairs),
                    Err(message) => warnings.push(format!("[Service] {message}")),
                }
            }

            // systemd pozwala podać kilka plików w jednej linii, wziąć
            // ścieżkę w cudzysłów i oznaczyć plik jako opcjonalny przez `-`.
            for value in section.get_all("EnvironmentFile") {
                for word in split_words(value) {
                    let (optional, path) = match word.strip_prefix('-') {
                        Some(rest) => (true, rest),
                        None => (false, word.as_str()),
                    };
                    if path.is_empty() {
                        continue;
                    }
                    service.environment_files.push(EnvironmentFile {
                        path: PathBuf::from(path),
                        optional,
                    });
                }
            }
        }

        // Ścieżki mogą być w cudzysłowach (np. gdy przechodzą z TOML-a).
        service.working_directory = service_section
            .and_then(|s| s.get("WorkingDirectory"))
            .and_then(|value| split_words(value).into_iter().next())
            .filter(|path| !path.is_empty())
            .map(PathBuf::from);

        if let Some(value) = service_section.and_then(|s| s.get("RemainAfterExit")) {
            match parse_bool(value) {
                Some(flag) => service.remain_after_exit = flag,
                None => warnings.push(format!(
                    "[Service] nie umiem odczytać RemainAfterExit=`{value}`"
                )),
            }
        }

        service.pid_file = service_section
            .and_then(|s| s.get("PIDFile"))
            .and_then(|value| split_words(value).into_iter().next())
            .filter(|path| !path.is_empty())
            .map(PathBuf::from);
        service.bus_name = non_empty(service_section.and_then(|s| s.get("BusName")));
        service.tty = service_section
            .and_then(|s| s.get("Tty"))
            .and_then(|value| split_words(value).into_iter().next())
            .filter(|path| !path.is_empty())
            .map(PathBuf::from);

        // --- SuccessExitStatus / WatchdogSec ---
        if let Some(section) = service_section {
            for value in section.get_all("SuccessExitStatus") {
                if value.trim().is_empty() {
                    // Puste przypisanie w systemd resetuje listę.
                    service.success_exit_status.clear();
                    continue;
                }
                for token in value.split_whitespace() {
                    // Wartości z TOML-a przychodzą w cudzysłowach.
                    let token = token.trim_matches(|c| c == '"' || c == '\'');
                    match parse_exit_status(token) {
                        Some(parsed) => service.success_exit_status.push(parsed),
                        None => warnings.push(format!(
                            "[Service] nie rozumiem SuccessExitStatus=`{token}` — pomijam"
                        )),
                    }
                }
            }
            for value in section.get_all("RestartPreventExitStatus") {
                for token in value.split_whitespace() {
                    let token = token.trim_matches(|c| c == '"' || c == '\'');
                    match parse_exit_status(token) {
                        Some(parsed) => service.restart_prevent_exit_status.push(parsed),
                        None => warnings.push(format!(
                            "[Service] nie rozumiem RestartPreventExitStatus=`{token}` — pomijam"
                        )),
                    }
                }
            }
            for value in section.get_all("RestartForceExitStatus") {
                for token in value.split_whitespace() {
                    let token = token.trim_matches(|c| c == '"' || c == '\'');
                    match parse_exit_status(token) {
                        Some(parsed) => service.restart_force_exit_status.push(parsed),
                        None => warnings.push(format!(
                            "[Service] nie rozumiem RestartForceExitStatus=`{token}` — pomijam"
                        )),
                    }
                }
            }
            if let Some(value) = section.get("WatchdogSec") {
                match parse_duration(value) {
                    Some(duration) if duration > Duration::ZERO => {
                        service.watchdog_sec = Some(duration);
                    }
                    _ => warnings.push(format!(
                        "[Service] nie umiem odczytać WatchdogSec=`{value}` — pomijam"
                    )),
                }
            }
        }

        // --- Install ---
        let install = InstallConfig {
            wanted_by: collect_words(install_section, "WantedBy"),
        };

        // --- Condition*/Assert* (sekcja [Unit]) ---
        let mut conditions = Vec::new();
        let mut asserts = Vec::new();
        if let Some(section) = unit_section {
            for entry in &section.entries {
                if entry.key.starts_with("Condition") {
                    conditions.push(super::conditions::Condition {
                        directive: entry.key.clone(),
                        value: entry.value.clone(),
                    });
                } else if entry.key.starts_with("Assert") {
                    asserts.push(super::conditions::Condition {
                        directive: entry.key.clone(),
                        value: entry.value.clone(),
                    });
                }
            }
        }

        // --- Nieznane klucze ---
        collect_unknown_keys(file, &mut warnings);

        Unit {
            name,
            description,
            binds_to,
            part_of,
            on_failure,
            upholds,
            after,
            before,
            requires,
            wants,
            service,
            install,
            conditions,
            asserts,
            warnings,
        }
    }

    /// Wczytuje usługę z pliku; nazwa jednostki powstaje z nazwy pliku.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ini::LoadError> {
        let path = path.as_ref();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("nieznana.service")
            .to_string();
        let ini = ini::load_file(path)?;
        Ok(Unit::from_ini(name, &ini))
    }
}

/// Klucze, które naprawdę czytamy — reszta idzie do ostrzeżeń.
fn used_keys(section: &str) -> &'static [&'static str] {
    match section {
        "Unit" => &[
            "Description",
            "After",
            "Before",
            "Requires",
            "Wants",
            "BindsTo",
            "PartOf",
            "OnFailure",
            "Upholds",
        ],
        "Service" => &[
            "Type",
            "ExecStart",
            "ExecStop",
            "ExecStopPost",
            "User",
            "Group",
            "Restart",
            "RestartSec",
            "Environment",
            "EnvironmentFile",
            "WorkingDirectory",
            "RemainAfterExit",
            "PIDFile",
            "BusName",
            "SuccessExitStatus",
            "RestartPreventExitStatus",
            "RestartForceExitStatus",
            "WatchdogSec",
            "Tty",
        ],
        "Install" => &["WantedBy"],
        _ => &[],
    }
}

/// Klucze, które w 0.1 **świadomie** pomijamy. Nie chcemy setek ostrzeżeń
/// o piaskownicy w każdej usłudze — to nie jest problem użytkownika.
fn is_known_ignored(key: &str) -> bool {
    const EXACT: &[&str] = &[
        "Documentation",
        "DefaultDependencies",
        "Conflicts",
        "BindsTo",
        "Also",
        "Alias",
        "Sockets",
        "RequiresMountsFor",
        "OnFailure",
        "PartOf",
        "Upholds",
        "IgnoreOnIsolate",
        "StopWhenUnneeded",
        "RefuseManualStart",
        "RefuseManualStop",
        "NotifyAccess",
        "ExecReload",
        "OOMScoreAdjust",
        "NoNewPrivileges",
        "ReadWritePaths",
        "ReadOnlyPaths",
        "InaccessiblePaths",
        "StateDirectory",
        "StateDirectoryMode",
        "ConfigurationDirectory",
        "ConfigurationDirectoryMode",
        "RuntimeDirectory",
        "LogsDirectory",
        "CacheDirectory",
        "StandardOutput",
        "StandardError",
        "SyslogIdentifier",
        "EnvironmentFileMode",
        "SuccessExitStatus",
        "WorkingDirectoryMode",
    ];

    // Prefiksy: całe rodziny dyrektyw, które w 0.1 pomijamy hurtem.
    const PREFIXES: &[&str] = &[
        "Condition",
        "Assert",
        "Protect",
        "Private",
        "Restrict",
        "Limit",
        "Capability",
        "MemoryDeny",
        "SystemCall",
        "Timeout",
        "Kill",
        "Watchdog",
        "StartLimit",
        "JobTimeout",
        "Nice",
        "IOScheduling",
        "CPUScheduling",
        "CPUAffinity",
        "UMask",
        "Personality",
        "LockPersonality",
        "RootDirectory",
        "MountFlags",
        "DeviceAllow",
        "DevicePolicy",
        "TasksMax",
        "Delegate",
    ];

    EXACT.contains(&key) || PREFIXES.iter().any(|prefix| key.starts_with(prefix))
}

/// Dopisuje ostrzeżenia o kluczach, o których nic nie wiemy.
fn collect_unknown_keys(file: &IniFile, warnings: &mut Vec<String>) {
    for section in &file.sections {
        let used = used_keys(&section.name);
        for entry in &section.entries {
            if used.contains(&entry.key.as_str()) || is_known_ignored(&entry.key) {
                continue;
            }
            warnings.push(format!(
                "[{}] nieznany klucz `{}` (linia {}) — pomijamy",
                section.name, entry.key, entry.line
            ));
        }
    }
}

/// Zbiera listę słów z powtórzonych kluczy, np. kilka linii `After=`.
fn collect_words(section: Option<&IniSection>, key: &str) -> Vec<String> {
    let Some(section) = section else {
        return Vec::new();
    };
    section
        .get_all(key)
        .iter()
        .flat_map(|value| split_words(value))
        .collect()
}

/// Wartość, która nie jest pusta (po obcięciu spacji).
fn non_empty(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// Czyta jeden element `SuccessExitStatus=`: liczbę albo nazwę sygnału
/// (`SIGTERM`) albo nazwę statusu bez prefiksu (`FAILURE`, `SUCCESS`).
/// Zwraca numer sygnału dla nazw sygnałów, kod wyjścia dla reszty.
fn parse_exit_status(token: &str) -> Option<i32> {
    if let Ok(number) = token.parse::<i32>() {
        return Some(number);
    }
    let signal = match token {
        "SIGHUP" => 1,
        "SIGINT" => 2,
        "SIGQUIT" => 3,
        "SIGILL" => 4,
        "SIGTRAP" => 5,
        "SIGABRT" | "SIGIOT" => 6,
        "SIGBUS" => 7,
        "SIGFPE" => 8,
        "SIGKILL" => 9,
        "SIGUSR1" => 10,
        "SIGSEGV" => 11,
        "SIGUSR2" => 12,
        "SIGPIPE" => 13,
        "SIGALRM" => 14,
        "SIGTERM" => 15,
        _ => 0,
    };
    if signal != 0 {
        return Some(signal);
    }
    // Nazwy statusów systemd (bez `EXIT_`/`EX_`): tylko najczęstsze.
    match token {
        "SUCCESS" => Some(0),
        "FAILURE" => Some(1),
        "INVALIDARGUMENT" => Some(2),
        "UNIMPLEMENTED" => Some(3),
        "NOPERMISSION" => Some(4),
        "CONFIGURATION" => Some(5),
        "NOTEXECUTABLE" => Some(7),
        _ => None,
    }
}

/// Czy zakończenie procesu liczy się jako sukces usługi.
///
/// Reguła systemd (`SuccessExitStatus=`): kod 0 zawsze jest sukcesem;
/// dodatkowo dla typów innych niż `oneshot` sukcesem są też sygnały
/// SIGHUP (1), SIGINT (2), SIGPIPE (13) i SIGTERM (15). Kody/sygnały
/// z `SuccessExitStatus=` dokładamy do listy.
pub fn is_success_outcome(config: &ServiceConfig, code: Option<i32>, signal: Option<i32>) -> bool {
    if let Some(signal) = signal {
        if config.success_exit_status.contains(&signal) {
            return true;
        }
        return !matches!(config.service_type, ServiceType::Oneshot)
            && matches!(signal, 1 | 2 | 13 | 15);
    }
    match code {
        Some(code) => code == 0 || config.success_exit_status.contains(&code),
        None => false,
    }
}

/// Czy restart jest wymagany po tym zakończeniu (z listami force/prevent).
pub fn is_restart_outcome(
    config: &ServiceConfig,
    code: Option<i32>,
    signal: Option<i32>,
    success: bool,
) -> bool {
    let matches_list = |list: &[i32]| match (code, signal) {
        (Some(code), _) => list.contains(&code),
        (_, Some(signal)) => list.contains(&signal),
        _ => false,
    };
    if matches_list(&config.restart_force_exit_status) {
        return true;
    }
    if matches_list(&config.restart_prevent_exit_status) {
        return false;
    }
    matches!(config.restart, RestartPolicy::Always)
        || (matches!(config.restart, RestartPolicy::OnFailure) && !success)
        || (matches!(config.restart, RestartPolicy::OnSuccess) && success)
}

/// Czyta `RemainAfterExit=`: systemd akceptuje `yes`/`no`, `true`/`false`,
/// `1`/`0` i `on`/`off`.
fn parse_bool(value: &str) -> Option<bool> {
    match value.trim() {
        "1" | "yes" | "true" | "on" => Some(true),
        "0" | "no" | "false" | "off" => Some(false),
        _ => None,
    }
}

/// Czas w stylu systemd, ale tylko z **jedną** jednostką: `500ms`, `2s`,
/// `1min`, `1h`. Zwraca `None`, gdy wartość jest niepoprawna.
///
/// Uproszczenie: systemd umie `1min 30s`; my nie. Jeśli plik tego użyje,
/// dostaniemy ostrzeżenie, a nie cichy błąd.
pub fn parse_duration(value: &str) -> Option<Duration> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }

    let split_at = value
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(value.len());
    let number: f64 = value[..split_at].parse().ok()?;
    let unit = value[split_at..].trim();

    let multiplier = match unit {
        "" | "s" | "sec" | "second" | "seconds" => 1.0,
        "ms" | "msec" => 0.001,
        "us" | "usec" => 0.000_001,
        "min" | "m" | "minute" | "minutes" => 60.0,
        "h" | "hr" | "hour" | "hours" => 3_600.0,
        "d" | "day" | "days" => 86_400.0,
        _ => return None,
    };

    if !number.is_finite() || number < 0.0 {
        return None;
    }
    Some(Duration::from_secs_f64(number * multiplier))
}

/// Czyta `Environment=` w postaci `A=1 B=2 "C=3 4"`.
pub fn parse_environment(value: &str) -> Result<Vec<(String, String)>, String> {
    let mut pairs = Vec::new();
    for word in split_words(value) {
        match word.split_once('=') {
            Some((key, val)) if !key.is_empty() => {
                pairs.push((key.to_string(), val.to_string()));
            }
            _ => {
                return Err(format!(
                    "wpis Environment=`{word}` nie ma postaci NAZWA=wartość"
                ));
            }
        }
    }
    Ok(pairs)
}

/// Dzieli tekst na słowa, jak robi to systemd w `ExecStart=`:
/// spacje rozdzielają, `"..."` i `'...'` grupują, a w cudzysłowach
/// podwójnych `\` jest znakiem ucieczki.
///
/// To uproszczenie — pełna gramatyka systemd ma jeszcze `$` i `%`
/// (rozwijanie zmiennych i specyfikatorów), które dojdą później.
pub fn split_words(input: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut in_word = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                in_word = true;
                while let Some(inner) = chars.next() {
                    match inner {
                        '"' => break,
                        '\\' => {
                            if let Some(escaped) = chars.next() {
                                current.push(escaped);
                            }
                        }
                        other => current.push(other),
                    }
                }
            }
            '\'' => {
                in_word = true;
                for inner in chars.by_ref() {
                    if inner == '\'' {
                        break;
                    }
                    current.push(inner);
                }
            }
            ch if ch.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut current));
                    in_word = false;
                }
            }
            other => {
                in_word = true;
                current.push(other);
            }
        }
    }

    if in_word {
        words.push(current);
    }

    words
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit_from(text: &str) -> Unit {
        let ini = ini::parse(text).unwrap();
        Unit::from_ini("test.service", &ini)
    }

    #[test]
    fn czyta_podstawowe_pola() {
        let unit = unit_from(
            "[Unit]\n\
             Description=Testowa usługa\n\
             After=a.service b.service\n\
             Wants=c.service\n\
             \n\
             [Service]\n\
             ExecStart=/bin/echo cześć\n\
             User=test\n\
             Restart=on-failure\n\
             RestartSec=2s\n\
             Environment=A=1 B=2\n\
             \n\
             [Install]\n\
             WantedBy=multi-user.target\n",
        );

        assert_eq!(unit.description.as_deref(), Some("Testowa usługa"));
        assert_eq!(unit.after, vec!["a.service", "b.service"]);
        assert_eq!(unit.wants, vec!["c.service"]);
        assert_eq!(unit.service.user.as_deref(), Some("test"));
        assert_eq!(unit.service.restart, RestartPolicy::OnFailure);
        assert_eq!(unit.service.restart_sec, Duration::from_secs(2));
        assert_eq!(
            unit.service.environment,
            vec![
                ("A".to_string(), "1".to_string()),
                ("B".to_string(), "2".to_string())
            ]
        );
        assert_eq!(unit.install.wanted_by, vec!["multi-user.target"]);
        assert!(unit.warnings.is_empty(), "{:?}", unit.warnings);
    }

    #[test]
    fn rozpoznaje_prefiksy_execstart() {
        let cmd = ExecCommand::parse("-@/usr/bin/foo --bar").unwrap();
        assert_eq!(cmd.program, "/usr/bin/foo");
        assert_eq!(cmd.args, vec!["--bar"]);
        assert!(cmd.ignore_failure);
        assert!(cmd.argv0_from_first_arg);
        assert!(!cmd.full_privileges);
    }

    #[test]
    fn prefiks_plus_i_dwukropek() {
        let cmd = ExecCommand::parse("+:/bin/sh -c echo").unwrap();
        assert!(cmd.full_privileges);
        assert!(cmd.no_env_expand);
        assert_eq!(cmd.program, "/bin/sh");
    }

    #[test]
    fn execstart_bez_programu_to_none() {
        assert!(ExecCommand::parse("-").is_none());
        assert!(ExecCommand::parse("   ").is_none());
    }

    #[test]
    fn dzieli_argumenty_z_cudzyslowami() {
        assert_eq!(
            split_words(r#"/bin/echo "a b" 'c d' e"#),
            vec!["/bin/echo", "a b", "c d", "e"]
        );
    }

    #[test]
    fn ucieczka_w_cudzyslowie_podwojnym() {
        assert_eq!(
            split_words(r#"/bin/echo "a \"b\" c""#),
            vec!["/bin/echo", "a \"b\" c"]
        );
    }

    #[test]
    fn czyta_environment_z_cudzyslowami() {
        let pairs = parse_environment(r#"A=1 "B=2 3""#).unwrap();
        assert_eq!(
            pairs,
            vec![
                ("A".to_string(), "1".to_string()),
                ("B".to_string(), "2 3".to_string())
            ]
        );
    }

    #[test]
    fn environment_bez_rownania_to_blad() {
        assert!(parse_environment("A=1 BAD").is_err());
    }

    #[test]
    fn environment_moze_zawierac_rownanie_w_wartosci() {
        let pairs = parse_environment("A=B=C").unwrap();
        assert_eq!(pairs[0].1, "B=C");
    }

    #[test]
    fn rozne_jednostki_czasu() {
        assert_eq!(parse_duration("2s"), Some(Duration::from_secs(2)));
        assert_eq!(parse_duration("150ms"), Some(Duration::from_millis(150)));
        assert_eq!(parse_duration("1min"), Some(Duration::from_secs(60)));
        assert_eq!(parse_duration("0"), Some(Duration::ZERO));
        assert_eq!(parse_duration("abc"), None);
        assert_eq!(parse_duration("1min 30s"), None);
    }

    #[test]
    fn type_notify_reload_daje_ostrzezenie() {
        let unit = unit_from("[Service]\nType=notify-reload\nExecStart=/bin/true\n");
        assert_eq!(unit.service.service_type, ServiceType::Notify);
        assert!(unit.warnings.iter().any(|w| w.contains("notify-reload")));
    }

    #[test]
    fn type_dbus_daje_ostrzezenie_o_uproszczeniu() {
        let unit = unit_from("[Service]\nType=dbus\nBusName=org.example\nExecStart=/bin/true\n");
        assert_eq!(unit.service.service_type, ServiceType::Dbus);
        assert_eq!(unit.service.bus_name.as_deref(), Some("org.example"));
        assert!(unit.warnings.iter().any(|w| w.contains("busie")));
    }

    #[test]
    fn nieznany_klucz_daje_ostrzezenie_ale_nie_blad() {
        let unit = unit_from("[Service]\nExecStart=/bin/true\nZupelnieNowyKlucz=1\n");
        assert!(unit
            .warnings
            .iter()
            .any(|w| w.contains("ZupelnieNowyKlucz")));
    }

    #[test]
    fn piaskownica_nie_generuje_ostrzezen() {
        let unit = unit_from(
            "[Service]\nExecStart=/bin/true\nProtectSystem=strict\nPrivateTmp=true\nLimitNOFILE=65536\n",
        );
        assert!(unit.warnings.is_empty(), "{:?}", unit.warnings);
    }

    #[test]
    fn oneshot_moze_miec_wiele_execstart() {
        let unit =
            unit_from("[Service]\nType=oneshot\nExecStart=/bin/echo a\nExecStart=/bin/echo b\n");
        assert_eq!(unit.service.service_type, ServiceType::Oneshot);
        assert!(!unit.warnings.iter().any(|w| w.contains("wiele linii")));
        // Bierzemy pierwszą — kolejne dojdą w etapie 5.
        assert_eq!(
            unit.service.exec_start.as_ref().unwrap().program,
            "/bin/echo"
        );
    }

    #[test]
    fn environmentfile_z_myslnikiem_jest_opcjonalny() {
        let unit = unit_from("[Service]\nExecStart=/bin/true\nEnvironmentFile=-/etc/foo.env\n");
        assert_eq!(unit.service.environment_files.len(), 1);
        assert!(unit.service.environment_files[0].optional);
        assert_eq!(
            unit.service.environment_files[0].path,
            PathBuf::from("/etc/foo.env")
        );
    }

    #[test]
    fn jednostka_bez_sekcji_service_daje_ostrzezenie() {
        let unit = unit_from("[Unit]\nDescription=Nic\n");
        assert!(unit
            .warnings
            .iter()
            .any(|w| w.contains("brak sekcji [Service]")));
    }
}
