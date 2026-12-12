//! Własny format TOML dla usług Fern Linux.
//!
//! TOML jest **tylko innym zapisem tych samych pól** co plik `.service`.
//! Dlatego nie piszemy drugiego parsera: zamieniamy TOML na sekcje INI
//! i puszczamy przez `Unit::from_ini`. Jedno źródło prawdy dla walidacji
//! i zachowania.
//!
//! Format (opis w `docs/format-uslug-toml.md`):
//!
//! ```toml
//! [Unit]
//! Description = "System bus DBus"
//! After = []
//!
//! [Service]
//! Type = "notify"
//! ExecStart = "/usr/bin/dbus-broker-launch --scope system --audit"
//! Restart = "on-failure"
//! RestartSec = 2
//!
//! [Install]
//! WantedBy = ["multi-user.target"]
//! ```
//!
//! W odróżnieniu od `.service` z pakietów, TOML jest **surowy**:
//! nieznane pole albo nieznany `Type` to błąd, bo to nasz własny plik
//! i literówka powinna być widoczna od razu.

use std::path::Path;

use serde::Deserialize;

use super::ini::{IniEntry, IniFile, IniSection};
use super::service::Unit;
use super::UnitError;

/// Sekcje, które wolno mieć w pliku.
const ALLOWED_SECTIONS: &[&str] = &["Unit", "Service", "Install"];

/// Klucze dozwolone w `[Unit]`.
const UNIT_KEYS: &[&str] = &[
    "Description",
    "After",
    "Before",
    "Requires",
    "Wants",
    "BindsTo",
    "PartOf",
    "OnFailure",
    "Upholds",
];

/// Klucze dozwolone w `[Service]`.
const SERVICE_KEYS: &[&str] = &[
    "Type",
    "ExecStart",
    "ExecStop",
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
    "WatchdogSec",
    "Tty",
    "SuccessExitStatus",
    "ExecStopPost",
];

/// Klucze dozwolone w `[Install]`.
const INSTALL_KEYS: &[&str] = &["WantedBy"];

/// Typy usług, które rozumiemy w TOML.
const ALLOWED_TYPES: &[&str] = &[
    "simple",
    "oneshot",
    "forking",
    "notify",
    "notify-reload",
    "dbus",
    "exec",
    "idle",
];

/// Polityki restartu, które rozumiemy w TOML.
const ALLOWED_RESTART: &[&str] = &["no", "on-success", "on-failure", "always"];

/// Pośrednia struktura: dokładnie te pola, które zapisujemy w TOML.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawUnit {
    #[serde(rename = "Unit", default)]
    unit: RawUnitSection,
    #[serde(rename = "Service")]
    service: RawService,
    #[serde(rename = "Install", default)]
    install: RawInstall,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawUnitSection {
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    after: Vec<String>,
    #[serde(default)]
    before: Vec<String>,
    #[serde(default)]
    requires: Vec<String>,
    #[serde(default)]
    wants: Vec<String>,
    #[serde(default)]
    binds_to: Vec<String>,
    #[serde(default)]
    part_of: Vec<String>,
    #[serde(default)]
    on_failure: Vec<String>,
    #[serde(default)]
    upholds: Vec<String>,
    /// `Condition*=` / `Assert*=` — dowolne klucze (walidowane wyżej).
    #[serde(flatten)]
    conditions: std::collections::BTreeMap<String, toml::Value>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "PascalCase")]
struct RawService {
    #[serde(rename = "Type", default)]
    service_type: Option<String>,
    #[serde(default)]
    exec_start: Option<String>,
    #[serde(default)]
    exec_stop: Option<String>,
    #[serde(default)]
    user: Option<String>,
    #[serde(default)]
    group: Option<String>,
    #[serde(default)]
    restart: Option<String>,
    /// Sekundy — w TOML piszemy liczbę, nie `"2s"`.
    #[serde(default)]
    restart_sec: Option<u64>,
    #[serde(default)]
    environment: Vec<String>,
    #[serde(default)]
    environment_file: Vec<String>,
    #[serde(default)]
    working_directory: Option<String>,
    #[serde(default)]
    remain_after_exit: Option<bool>,
    #[serde(rename = "PIDFile", default)]
    pid_file: Option<String>,
    #[serde(default)]
    bus_name: Option<String>,
    #[serde(rename = "Tty", default)]
    tty: Option<String>,
    /// Sekundy — jak RestartSec.
    #[serde(default)]
    watchdog_sec: Option<u64>,
    #[serde(default)]
    success_exit_status: Vec<String>,
    #[serde(default)]
    exec_stop_post: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "PascalCase")]
struct RawInstall {
    #[serde(default)]
    wanted_by: Vec<String>,
}

impl Unit {
    /// Buduje usługę z tekstu TOML.
    pub fn from_toml_str(name: impl Into<String>, text: &str) -> Result<Self, UnitError> {
        // Najpierw sprawdzamy sekcje i nazwy kluczy sami — dzięki temu
        // komunikaty są po polsku i mówią, co wolno wpisać.
        validate_sections_and_keys(text)?;

        let raw: RawUnit = toml::from_str(text)
            .map_err(|error| UnitError::Toml(format!("błąd składni TOML: {error}")))?;

        let ini = into_ini(raw)?;
        let unit = Unit::from_ini(name, &ini);

        // Dodatkowa kontrola spójności — walidacja typów jest w `into_ini`.
        if unit.service.exec_start.is_none() {
            return Err(UnitError::Toml(
                "sekcja [Service] musi mieć niepuste `ExecStart`".to_string(),
            ));
        }

        Ok(unit)
    }

    /// Wczytuje usługę z pliku `.toml`.
    pub fn load_toml(path: impl AsRef<Path>) -> Result<Self, UnitError> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path)?;
        let name = unit_name_from_path(path);
        Unit::from_toml_str(name, &text)
    }

    /// Wczytuje usługę niezależnie od formatu: `.toml` albo `.service`.
    pub fn load_any(path: impl AsRef<Path>) -> Result<Self, UnitError> {
        let path = path.as_ref();
        let is_toml = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("toml"));

        if is_toml {
            Unit::load_toml(path)
        } else {
            Unit::load(path).map_err(UnitError::from)
        }
    }
}

/// Sprawdza, czy plik nie ma literówek w nazwach sekcji i kluczy.
///
/// Robimy to na poziomie tekstu (TOML → drzewo wartości), bo `serde`
/// potrafi tylko powiedzieć po angielsku „unknown field”.
fn validate_sections_and_keys(text: &str) -> Result<(), UnitError> {
    let value: toml::Value = toml::from_str(text)
        .map_err(|error| UnitError::Toml(format!("błąd składni TOML: {error}")))?;

    let Some(table) = value.as_table() else {
        return Err(UnitError::Toml(
            "plik musi być tabelą TOML, np. zaczynać się od `[Unit]`".to_string(),
        ));
    };

    for (section, section_value) in table {
        if !ALLOWED_SECTIONS.contains(&section.as_str()) {
            return Err(UnitError::Toml(format!(
                "nieznana sekcja [{section}]; dozwolone: {}",
                ALLOWED_SECTIONS.join(", ")
            )));
        }

        let allowed = match section.as_str() {
            "Unit" => UNIT_KEYS,
            "Service" => SERVICE_KEYS,
            "Install" => INSTALL_KEYS,
            _ => unreachable!("sekcja sprawdzona wyżej"),
        };

        let Some(section_table) = section_value.as_table() else {
            return Err(UnitError::Toml(format!(
                "[{section}] musi być tabelą, np. `[{}]` z kluczami",
                section
            )));
        };

        for key in section_table.keys() {
            let is_condition_key =
                section == "Unit" && (key.starts_with("Condition") || key.starts_with("Assert"));
            if !allowed.contains(&key.as_str()) && !is_condition_key {
                return Err(UnitError::Toml(format!(
                    "nieznany klucz `{key}` w sekcji [{section}]; dozwolone: {}",
                    allowed.join(", ")
                )));
            }
        }
    }

    if !table.contains_key("Service") {
        return Err(UnitError::Toml(
            "brak sekcji [Service] — bez niej nie ma czego uruchomić".to_string(),
        ));
    }

    Ok(())
}

/// Zamienia TOML na sekcje INI — ten sam format, który czyta `from_ini`.
fn into_ini(raw: RawUnit) -> Result<IniFile, UnitError> {
    let mut file = IniFile::default();

    let mut unit_section = IniSection {
        name: "Unit".to_string(),
        entries: Vec::new(),
        line: 0,
    };
    if let Some(description) = raw.unit.description {
        push(&mut unit_section, "Description", description);
    }
    push_list(&mut unit_section, "After", &raw.unit.after);
    push_list(&mut unit_section, "Before", &raw.unit.before);
    push_list(&mut unit_section, "Requires", &raw.unit.requires);
    push_list(&mut unit_section, "Wants", &raw.unit.wants);
    push_list(&mut unit_section, "BindsTo", &raw.unit.binds_to);
    push_list(&mut unit_section, "PartOf", &raw.unit.part_of);
    push_list(&mut unit_section, "OnFailure", &raw.unit.on_failure);
    push_list(&mut unit_section, "Upholds", &raw.unit.upholds);
    for (key, value) in &raw.unit.conditions {
        if key.starts_with("Condition") || key.starts_with("Assert") {
            let text = value
                .as_str()
                .map(|s| s.to_string())
                .unwrap_or_else(|| value.to_string());
            push(&mut unit_section, key, text);
        }
    }
    file.sections.push(unit_section);

    let mut service_section = IniSection {
        name: "Service".to_string(),
        entries: Vec::new(),
        line: 0,
    };

    if let Some(service_type) = raw.service.service_type {
        if !ALLOWED_TYPES.contains(&service_type.as_str()) {
            return Err(UnitError::Toml(format!(
                "nieznany `Type = \"{service_type}\"`; dozwolone: {}",
                ALLOWED_TYPES.join(", ")
            )));
        }
        push(&mut service_section, "Type", service_type);
    }

    let Some(exec_start) = raw.service.exec_start.filter(|v| !v.trim().is_empty()) else {
        return Err(UnitError::Toml(
            "brak pola `ExecStart` w sekcji [Service]".to_string(),
        ));
    };
    push(&mut service_section, "ExecStart", exec_start);

    if let Some(exec_stop) = raw.service.exec_stop.filter(|v| !v.trim().is_empty()) {
        push(&mut service_section, "ExecStop", exec_stop);
    }
    if let Some(user) = raw.service.user {
        push(&mut service_section, "User", user);
    }
    if let Some(group) = raw.service.group {
        push(&mut service_section, "Group", group);
    }

    if let Some(restart) = raw.service.restart {
        if !ALLOWED_RESTART.contains(&restart.as_str()) {
            return Err(UnitError::Toml(format!(
                "nieznany `Restart = \"{restart}\"`; dozwolone: {}",
                ALLOWED_RESTART.join(", ")
            )));
        }
        push(&mut service_section, "Restart", restart);
    }

    if let Some(seconds) = raw.service.restart_sec {
        push(&mut service_section, "RestartSec", format!("{seconds}s"));
    }

    for item in &raw.service.environment {
        if !item.contains('=') {
            return Err(UnitError::Toml(format!(
                "wpis `Environment` = \"{item}\" nie ma postaci NAZWA=wartość"
            )));
        }
        push(&mut service_section, "Environment", quote(item));
    }

    for path in &raw.service.environment_file {
        push(&mut service_section, "EnvironmentFile", quote(path));
    }

    if let Some(directory) = raw.service.working_directory {
        push(&mut service_section, "WorkingDirectory", quote(&directory));
    }
    if let Some(flag) = raw.service.remain_after_exit {
        push(
            &mut service_section,
            "RemainAfterExit",
            if flag { "yes" } else { "no" }.to_string(),
        );
    }
    if let Some(pid_file) = raw.service.pid_file {
        push(&mut service_section, "PIDFile", quote(&pid_file));
    }
    if let Some(bus_name) = raw.service.bus_name {
        push(&mut service_section, "BusName", bus_name);
    }
    if let Some(tty) = raw.service.tty {
        push(&mut service_section, "Tty", quote(&tty));
    }
    if let Some(seconds) = raw.service.watchdog_sec {
        push(&mut service_section, "WatchdogSec", format!("{seconds}s"));
    }
    for item in &raw.service.success_exit_status {
        push(&mut service_section, "SuccessExitStatus", quote(item));
    }
    for command in &raw.service.exec_stop_post {
        push(&mut service_section, "ExecStopPost", quote(command));
    }

    file.sections.push(service_section);

    let mut install_section = IniSection {
        name: "Install".to_string(),
        entries: Vec::new(),
        line: 0,
    };
    push_list(&mut install_section, "WantedBy", &raw.install.wanted_by);
    file.sections.push(install_section);

    Ok(file)
}

/// Dokłada wpis do sekcji.
fn push(section: &mut IniSection, key: &str, value: String) {
    section.entries.push(IniEntry {
        key: key.to_string(),
        value,
        line: 0,
    });
}

/// Dokłada listę jako **jeden** wpis (wartości rozdzielone spacją).
fn push_list(section: &mut IniSection, key: &str, values: &[String]) {
    if values.is_empty() {
        return;
    }
    let joined = values
        .iter()
        .map(|v| quote(v))
        .collect::<Vec<_>>()
        .join(" ");
    push(section, key, joined);
}

/// Bierze w cudzysłów wartość, która może zawierać spacje.
fn quote(value: &str) -> String {
    let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

/// Nazwa jednostki z nazwy pliku.
///
/// `dbus.toml` → `dbus.service`, bo w grafie zależności i w `.service`
/// z pakietów usługi nazywają się `*.service`. Dzięki temu
/// `After = ["dbus.service"]` w TOML-u trafia w usługę `dbus.toml`.
fn unit_name_from_path(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or("nieznana");
    if stem.ends_with(".service") {
        stem.to_string()
    } else {
        format!("{stem}.service")
    }
}

#[cfg(test)]
mod tests {
    use super::super::service::{RestartPolicy, ServiceType};
    use super::*;
    use std::path::PathBuf;
    use std::time::Duration;

    #[test]
    fn czyta_podstawowy_toml() {
        let unit = Unit::from_toml_str(
            "test.toml",
            r#"
[Unit]
Description = "Testowa usługa"
After = ["a.service", "b.service"]
Wants = ["c.service"]

[Service]
Type = "simple"
ExecStart = "/bin/echo cześć"
User = "test"
Restart = "on-failure"
RestartSec = 2
Environment = ["A=1", "B=2 3"]
WorkingDirectory = "/tmp"
RemainAfterExit = true

[Install]
WantedBy = ["multi-user.target"]
"#,
        )
        .expect("TOML powinien się sparsować");

        assert_eq!(unit.name, "test.toml");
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
                ("B".to_string(), "2 3".to_string())
            ]
        );
        assert_eq!(unit.service.working_directory, Some(PathBuf::from("/tmp")));
        assert!(unit.service.remain_after_exit);
        assert_eq!(unit.install.wanted_by, vec!["multi-user.target"]);
        assert_eq!(
            unit.service.exec_start.as_ref().unwrap().program,
            "/bin/echo"
        );
    }

    #[test]
    fn toml_i_service_daja_ten_sam_model() {
        let z_toml = Unit::from_toml_str(
            "x",
            r#"
[Unit]
Description = "D-Bus"
After = ["dbus.socket"]

[Service]
Type = "notify"
ExecStart = "/usr/bin/dbus-broker-launch --scope system --audit"
Restart = "on-failure"

[Install]
WantedBy = ["multi-user.target"]
"#,
        )
        .unwrap();

        let z_ini = Unit::from_ini(
            "x",
            &super::super::ini::parse(
                "[Unit]\n\
                 Description=D-Bus\n\
                 After=dbus.socket\n\
                 \n\
                 [Service]\n\
                 Type=notify\n\
                 ExecStart=/usr/bin/dbus-broker-launch --scope system --audit\n\
                 Restart=on-failure\n\
                 \n\
                 [Install]\n\
                 WantedBy=multi-user.target\n",
            )
            .unwrap(),
        );

        assert_eq!(z_toml.description, z_ini.description);
        assert_eq!(z_toml.after, z_ini.after);
        assert_eq!(z_toml.service, z_ini.service);
        assert_eq!(z_toml.install, z_ini.install);
    }

    #[test]
    fn brak_execstart_to_blad() {
        let error = Unit::from_toml_str("x", "[Service]\nType = \"simple\"\n").unwrap_err();
        assert!(
            error.to_string().contains("ExecStart"),
            "komunikat: {error}"
        );
    }

    #[test]
    fn nieznany_klucz_to_blad_z_nazwa() {
        let error = Unit::from_toml_str(
            "x",
            "[Service]\nExecStart = \"/bin/true\"\nExecStrat = \"/bin/false\"\n",
        )
        .unwrap_err();
        let message = error.to_string();
        assert!(message.contains("ExecStrat"), "komunikat: {message}");
        assert!(message.contains("[Service]"), "komunikat: {message}");
    }

    #[test]
    fn nieznana_sekcja_to_blad() {
        let error = Unit::from_toml_str("x", "[Serwis]\nExecStart = \"/bin/true\"\n").unwrap_err();
        assert!(error.to_string().contains("Serwis"), "{error}");
    }

    #[test]
    fn nieznany_typ_to_blad_z_lista() {
        let error = Unit::from_toml_str(
            "x",
            "[Service]\nType = \"magic\"\nExecStart = \"/bin/true\"\n",
        )
        .unwrap_err();
        let message = error.to_string();
        assert!(message.contains("magic"), "{message}");
        assert!(message.contains("simple"), "{message}");
    }

    #[test]
    fn nieznany_restart_to_blad() {
        let error = Unit::from_toml_str(
            "x",
            "[Service]\nExecStart = \"/bin/true\"\nRestart = \"zawsze\"\n",
        )
        .unwrap_err();
        assert!(error.to_string().contains("zawsze"), "{error}");
    }

    #[test]
    fn environment_bez_rownania_to_blad() {
        let error = Unit::from_toml_str(
            "x",
            "[Service]\nExecStart = \"/bin/true\"\nEnvironment = [\"BEZROWNA\"]\n",
        )
        .unwrap_err();
        assert!(error.to_string().contains("NAZWA=wartość"), "{error}");
    }

    #[test]
    fn blad_skladni_toml_jest_czytelny() {
        let error = Unit::from_toml_str("x", "[Service\nExecStart = \"/bin/true\"\n").unwrap_err();
        assert!(error.to_string().contains("TOML"), "{error}");
    }

    #[test]
    fn wartosci_ze_spacjami_i_cudzyslowami_przezywaja() {
        let unit = Unit::from_toml_str(
            "x",
            "[Service]\nExecStart = \"/bin/true\"\nEnvironment = [\"A=1\", \"B=ma spacje i \\\"cudzysłów\\\"\"]\n",
        )
        .unwrap();
        assert_eq!(unit.service.environment[1].1, "ma spacje i \"cudzysłów\"");
    }

    #[test]
    fn komentarze_toml_sa_ok() {
        let unit = Unit::from_toml_str(
            "x",
            "# komentarz\n[Service]\nExecStart = \"/bin/true\" # też komentarz\n",
        )
        .unwrap();
        assert_eq!(unit.service.exec_start.unwrap().program, "/bin/true");
    }

    #[test]
    fn czyta_pola_5b() {
        let unit = Unit::from_toml_str(
            "x.service",
            "[Unit]\nBindsTo = [\"a.service\"]\nConditionPathExists = \"/tmp\"\n\n[Service]\nType = \"notify-reload\"\nExecStart = \"/bin/true\"\nWatchdogSec = 5\nSuccessExitStatus = [\"3\"]\nExecStopPost = [\"/bin/true\"]\n",
        )
        .unwrap();
        assert_eq!(unit.binds_to, vec!["a.service"]);
        assert_eq!(unit.conditions.len(), 1);
        assert!(unit.service.notify_reload);
        assert_eq!(
            unit.service.watchdog_sec,
            Some(std::time::Duration::from_secs(5))
        );
        assert_eq!(unit.service.success_exit_status, vec![3]);
        assert_eq!(unit.service.exec_stop_post.len(), 1);
    }

    #[test]
    fn typ_dbus_jest_dopuszczony() {
        let unit = Unit::from_toml_str(
            "x",
            "[Service]\nType = \"dbus\"\nBusName = \"org.example\"\nExecStart = \"/bin/true\"\n",
        )
        .unwrap();
        assert_eq!(unit.service.service_type, ServiceType::Dbus);
        assert_eq!(unit.service.bus_name.as_deref(), Some("org.example"));
    }
}
