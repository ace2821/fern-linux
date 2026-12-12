//! Warunki i asercje (`Condition*=` / `Assert*=`) z sekcji `[Unit]`.
//!
//! Semantyka systemd (`systemd.unit(5)`, sprawdzone lokalnie):
//!
//! - **wszystkie** zwykłe warunki muszą być spełnione (AND),
//! - warunek z `|` po `=` jest *triggerujący*: jeśli istnieje choć jeden
//!   triggerujący, wystarczy, że spełni się **jeden** z nich (OR) —
//!   plus wszystkie zwykłe,
//! - wartość z prefiksem `!` odwraca wynik,
//! - niespełniony `Condition*` pomija start usługi (to nie błąd),
//! - niespełniony `Assert*` to błąd usługi.
//!
//! Obsługujemy podzbiór najczęstszych dyrektyw z pakietów Archa.
//! Nieznany klucz zwracamy jako [`Outcome::Unknown`] — menedżer wtedy
//! ostrzega i **startuje** usługę (lepiej ruszyć niż zablokować boot
//! z powodu warunku, którego nie rozumiemy), a pomiar zgodności wciąż
//! liczy taką usługę jako częściową.

use std::fs;
use std::path::{Path, PathBuf};

/// Jeden wpis `Condition...=wartość` albo `Assert...=wartość`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Condition {
    /// Pełna nazwa dyrektywy, np. `ConditionPathExists`.
    pub directive: String,
    /// Surowa wartość po `=` (jeszcze z ewentualnymi `!` i `|`).
    pub value: String,
}

impl Condition {
    /// Nazwa bez prefiksu `Condition`/`Assert`, np. `PathExists`.
    pub fn kind(&self) -> &str {
        self.directive
            .strip_prefix("Condition")
            .or_else(|| self.directive.strip_prefix("Assert"))
            .unwrap_or(&self.directive)
    }

    /// Czy to warunek triggerujący (wartość zaczyna się od `|`).
    pub fn is_triggering(&self) -> bool {
        self.value.trim_start().starts_with('|')
    }

    /// Wartość oczyszczona z `|` na początku (trigger) — bez `!`
    /// (negacja jest zdejmowana dopiero w ocenie).
    pub fn cleaned_value(&self) -> &str {
        let trimmed = self.value.trim();
        trimmed.strip_prefix('|').unwrap_or(trimmed).trim()
    }
}

/// Wynik oceny jednego warunku.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    True,
    False,
    /// Nie rozumiemy tego warunku (albo nie da się go sprawdzić).
    Unknown,
}

/// Werdykt dla całej listy warunków usługi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    /// Czy warunki pozwalają uruchomić usługę.
    pub satisfied: bool,
    /// Pierwszy niespełniony warunek (do komunikatu), jeśli jest.
    pub failed: Option<String>,
    /// Warunki, których nie rozumiemy (dyrektywa + wartość).
    pub unknown: Vec<String>,
}

/// Czy dyrektywa warunku jest przez nas obsługiwana (kiedykolwiek).
///
/// Używane przez pomiar zgodności: usługa z samymi obsługiwanymi
/// warunkami nie jest już „częściowa” z tego powodu.
pub fn is_supported_directive(directive: &str) -> bool {
    let kind = directive
        .strip_prefix("Condition")
        .or_else(|| directive.strip_prefix("Assert"))
        .unwrap_or(directive);
    matches!(
        kind,
        "PathExists"
            | "PathExistsGlob"
            | "PathIsDirectory"
            | "PathIsSymbolicLink"
            | "PathIsMountPoint"
            | "PathIsReadWrite"
            | "PathIsSocket"
            | "DirectoryNotEmpty"
            | "FileNotEmpty"
            | "FileIsExecutable"
            | "KernelCommandLine"
            | "KernelVersion"
            | "Virtualization"
            | "Security"
            | "Capability"
            | "Architecture"
            | "OSRelease"
            | "Host"
            | "Environment"
            | "ACPower"
            | "FirstBoot"
            | "ControlGroupController"
    )
}

/// Ocenia listę warunków (`Condition*`): AND + triggerujące OR.
///
/// Nieznane warunki nie blokują (traktujemy je jako spełnione
/// i dopisujemy do `unknown`).
pub fn evaluate_conditions(conditions: &[Condition]) -> Verdict {
    let mut unknown = Vec::new();
    let mut regular_failed: Option<String> = None;
    let mut has_triggering = false;
    let mut triggering_satisfied = false;
    let mut first_triggering_failed: Option<String> = None;

    for condition in conditions {
        let outcome = evaluate(condition);
        let label = format!("{}={}", condition.directive, condition.value.trim());
        match outcome {
            Outcome::Unknown => unknown.push(label),
            Outcome::True => {
                if condition.is_triggering() {
                    has_triggering = true;
                    triggering_satisfied = true;
                }
            }
            Outcome::False => {
                if condition.is_triggering() {
                    has_triggering = true;
                    if first_triggering_failed.is_none() {
                        first_triggering_failed = Some(label);
                    }
                } else if regular_failed.is_none() {
                    regular_failed = Some(label);
                }
            }
        }
    }

    if let Some(failed) = regular_failed {
        return Verdict {
            satisfied: false,
            failed: Some(failed),
            unknown,
        };
    }
    if has_triggering && !triggering_satisfied {
        return Verdict {
            satisfied: false,
            failed: first_triggering_failed,
            unknown,
        };
    }
    Verdict {
        satisfied: true,
        failed: None,
        unknown,
    }
}

/// Ocenia asercje (`Assert*`): wszystkie muszą być spełnione.
/// Zwraca pierwszy niespełniony (albo `None`, gdy jest OK).
pub fn evaluate_asserts(asserts: &[Condition]) -> Option<String> {
    for condition in asserts {
        if evaluate(condition) == Outcome::False {
            return Some(format!(
                "{}={}",
                condition.directive,
                condition.value.trim()
            ));
        }
    }
    None
}

/// Ocenia pojedynczy warunek (ze zdjęciem negacji `!`).
pub fn evaluate(condition: &Condition) -> Outcome {
    let raw = condition.cleaned_value();
    let (negated, value) = match raw.strip_prefix('!') {
        Some(rest) => (true, rest.trim()),
        None => (false, raw),
    };

    let outcome = match condition.kind() {
        "PathExists" => bool_outcome(path_arg(value).map(|p| p.exists())),
        "PathIsDirectory" => bool_outcome(path_arg(value).map(|p| p.is_dir())),
        "PathIsSymbolicLink" => bool_outcome(path_arg(value).map(|p| {
            fs::symlink_metadata(p)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false)
        })),
        "PathIsMountPoint" => bool_outcome(path_arg(value).map(is_mount_point)),
        "PathIsReadWrite" => bool_outcome(path_arg(value).map(|p| {
            fs::metadata(p)
                .map(|m| !m.permissions().readonly())
                .unwrap_or(false)
        })),
        "PathIsSocket" => {
            use std::os::unix::fs::FileTypeExt;
            bool_outcome(path_arg(value).map(|p| {
                fs::metadata(p)
                    .map(|m| m.file_type().is_socket())
                    .unwrap_or(false)
            }))
        }
        "DirectoryNotEmpty" => bool_outcome(path_arg(value).map(|p| {
            fs::read_dir(p)
                .map(|mut entries| entries.next().is_some())
                .unwrap_or(false)
        })),
        "FileNotEmpty" => bool_outcome(path_arg(value).map(|p| {
            fs::metadata(p)
                .map(|m| m.is_file() && m.len() > 0)
                .unwrap_or(false)
        })),
        "FileIsExecutable" => {
            use std::os::unix::fs::MetadataExt;
            bool_outcome(path_arg(value).map(|p| {
                fs::metadata(p)
                    .map(|m| m.is_file() && m.mode() & 0o111 != 0)
                    .unwrap_or(false)
            }))
        }
        "PathExistsGlob" => match path_arg(value) {
            Some(pattern) => bool_outcome(Some(glob_path_exists(pattern))),
            None => Outcome::Unknown,
        },
        "KernelCommandLine" => eval_kernel_cmdline(value),
        "KernelVersion" => eval_kernel_version(value),
        "Virtualization" => eval_virtualization(value),
        "Security" => eval_security(value),
        "Capability" => eval_capability(value),
        "Architecture" => {
            let detected = detected_architectures();
            bool_outcome(Some(detected.iter().any(|arch| arch == value)))
        }
        "OSRelease" => eval_os_release(value),
        "Host" => eval_host(value),
        "Environment" => eval_environment(value),
        "ACPower" => {
            let want = parse_bool(value);
            match (want, ac_power_present()) {
                (Some(want), Some(actual)) => bool_outcome(Some(want == actual)),
                _ => Outcome::Unknown,
            }
        }
        "FirstBoot" => eval_first_boot(value),
        "ControlGroupController" => eval_cgroup_controller(value),
        _ => Outcome::Unknown,
    };

    match (outcome, negated) {
        (Outcome::True, true) => Outcome::False,
        (Outcome::False, true) => Outcome::True,
        (other, _) => other,
    }
}

fn bool_outcome(value: Option<bool>) -> Outcome {
    match value {
        Some(true) => Outcome::True,
        Some(false) => Outcome::False,
        None => Outcome::Unknown,
    }
}

/// Argument-ścieżka warunku; pusty albo względny = nie rozumiemy.
fn path_arg(value: &str) -> Option<&Path> {
    let trimmed = value.trim();
    if trimmed.is_empty() || !trimmed.starts_with('/') {
        return None;
    }
    // Ścieżka w warunku to jedno słowo (bez spacji).
    let first = trimmed.split_whitespace().next()?;
    Some(Path::new(first))
}

fn is_mount_point(path: &Path) -> bool {
    let Ok(mounts) = fs::read_to_string("/proc/self/mounts") else {
        return false;
    };
    let target = path.to_string_lossy();
    mounts.lines().any(|line| {
        let mut fields = line.split_whitespace();
        let _device = fields.next();
        let mount_point = fields.next().unwrap_or("");
        unescape_mount(mount_point) == target
    })
}

fn unescape_mount(value: &str) -> String {
    value
        .replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}

/// Dopasowanie glob (* i ?) do pojedynczego komponentu nazwy.
pub fn wildcard_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    glob_match(&pattern, &text)
}

fn glob_match(pattern: &[char], text: &[char]) -> bool {
    if pattern.is_empty() {
        return text.is_empty();
    }
    match pattern[0] {
        '*' => {
            for skip in 0..=text.len() {
                if glob_match(&pattern[1..], &text[skip..]) {
                    return true;
                }
            }
            false
        }
        '?' => !text.is_empty() && glob_match(&pattern[1..], &text[1..]),
        expected => {
            !text.is_empty() && text[0] == expected && glob_match(&pattern[1..], &text[1..])
        }
    }
}

/// Czy ścieżka-glob (`/a/b/*.txt`) pasuje do czegoś istniejącego.
fn glob_path_exists(pattern: &Path) -> bool {
    let pattern_str = pattern.to_string_lossy();
    let absolute = pattern_str.starts_with('/');
    let mut current: Vec<PathBuf> = vec![if absolute {
        PathBuf::from("/")
    } else {
        PathBuf::from(".")
    }];

    for component in pattern.components().filter_map(|c| match c {
        std::path::Component::Normal(part) => part.to_str(),
        _ => None,
    }) {
        let has_meta = component.contains('*') || component.contains('?');
        let mut next = Vec::new();
        for dir in &current {
            if has_meta {
                if let Ok(entries) = fs::read_dir(dir) {
                    for entry in entries.flatten() {
                        let name = entry.file_name();
                        let Some(name) = name.to_str() else {
                            continue;
                        };
                        if wildcard_match(component, name) {
                            next.push(entry.path());
                        }
                    }
                }
            } else {
                let candidate = dir.join(component);
                if candidate.symlink_metadata().is_ok() {
                    next.push(candidate);
                }
            }
        }
        current = next;
        if current.is_empty() {
            return false;
        }
    }

    current.iter().any(|path| path.exists())
}

fn kernel_cmdline() -> String {
    fs::read_to_string("/proc/cmdline")
        .or_else(|_| fs::read_to_string("/proc/1/cmdline"))
        .unwrap_or_default()
        .replace('\0', " ")
}

fn eval_kernel_cmdline(value: &str) -> Outcome {
    let value = value.trim();
    if value.is_empty() {
        return Outcome::Unknown;
    }
    let cmdline = kernel_cmdline();
    let found = if value.contains('=') {
        cmdline.split_whitespace().any(|token| token == value)
    } else {
        cmdline
            .split_whitespace()
            .any(|token| token == value || token.starts_with(&format!("{value}=")))
    };
    bool_outcome(Some(found))
}

fn kernel_version() -> String {
    fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|text| text.trim().to_string())
        .unwrap_or_default()
}

fn version_tuple(version: &str) -> Vec<u64> {
    version
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .map(|part| part.parse::<u64>().unwrap_or(0))
        .collect()
}

fn version_cmp(left: &str, right: &str) -> std::cmp::Ordering {
    let left = version_tuple(left);
    let right = version_tuple(right);
    let len = left.len().max(right.len());
    for index in 0..len {
        let ordering = left
            .get(index)
            .copied()
            .unwrap_or(0)
            .cmp(&right.get(index).copied().unwrap_or(0));
        if ordering != std::cmp::Ordering::Equal {
            return ordering;
        }
    }
    std::cmp::Ordering::Equal
}

fn eval_kernel_version(value: &str) -> Outcome {
    // Lista wyrażeń oddzielonych spacjami; każde może zaczynać się
    // od operatora (=, !=, ==, <, <=, >, >=, <>, $=, !$=). Bez operatora
    // systemd przyjmuje glob ($=). Wszystkie muszą pasować (AND).
    let tokens: Vec<&str> = value.split_whitespace().collect();
    if tokens.is_empty() {
        return Outcome::Unknown;
    }
    let current = kernel_version();
    let mut results = Vec::new();
    for token in &tokens {
        let expression = token.trim_matches(|c| c == '"' || c == '\'');
        let (operator, operand) = split_version_expression(expression);
        let matched = match operator {
            "=" | "==" => current == operand,
            "!=" | "<>" => current != operand,
            "<" => version_cmp(&current, operand) == std::cmp::Ordering::Less,
            "<=" => version_cmp(&current, operand) != std::cmp::Ordering::Greater,
            ">" => version_cmp(&current, operand) == std::cmp::Ordering::Greater,
            ">=" => version_cmp(&current, operand) != std::cmp::Ordering::Less,
            "$=" => wildcard_match(operand, &current),
            "!$=" => !wildcard_match(operand, &current),
            _ => return Outcome::Unknown,
        };
        results.push(matched);
    }
    bool_outcome(Some(results.iter().all(|matched| *matched)))
}

fn split_version_expression(expression: &str) -> (&str, &str) {
    for operator in ["!=", "<>", "==", "<=", ">=", "!$=", "=", "<", ">", "$="] {
        if let Some(rest) = expression.strip_prefix(operator) {
            return (operator, rest);
        }
    }
    ("$=", expression)
}

/// Wykrywanie wirtualizacji: Zwraca (kontener, VM).
/// Kontener = nazwa z `/run/systemd/container` (albo "container"),
/// VM = wykryte z DMI (qemu, kvm, vmware, ...).
fn detect_virtualization() -> (Option<String>, Option<String>) {
    if let Ok(name) = fs::read_to_string("/run/systemd/container") {
        let name = name.trim();
        if !name.is_empty() {
            return (Some(name.to_string()), None);
        }
    }
    if Path::new("/.dockerenv").exists() || Path::new("/run/.containerenv").exists() {
        return (Some("container".to_string()), None);
    }

    let mut haystack = String::new();
    for path in [
        "/sys/class/dmi/id/product_name",
        "/sys/class/dmi/id/sys_vendor",
        "/sys/class/dmi/id/product_family",
    ] {
        if let Ok(text) = fs::read_to_string(path) {
            haystack.push(' ');
            haystack.push_str(&text.to_lowercase());
        }
    }
    for (needle, name) in [
        ("qemu", "qemu"),
        ("kvm", "kvm"),
        ("vmware", "vmware"),
        ("virtualbox", "virtualbox"),
        ("xen", "xen"),
        ("hyper-v", "microsoft"),
        ("bochs", "qemu"),
    ] {
        if haystack.contains(needle) {
            return (None, Some(name.to_string()));
        }
    }
    (None, None)
}

fn eval_virtualization(value: &str) -> Outcome {
    let value = value.trim();
    if value.is_empty() {
        return Outcome::Unknown;
    }
    let (container, vm) = detect_virtualization();
    let matched = match value {
        "no" => container.is_none() && vm.is_none(),
        "container" => container.is_some(),
        other => container.as_deref() == Some(other) || vm.as_deref() == Some(other),
    };
    bool_outcome(Some(matched))
}

fn eval_security(value: &str) -> Outcome {
    let value = value.trim().to_lowercase();
    let exists = |path: &str| Path::new(path).exists();
    let matched = match value.as_str() {
        // Technologie rozpoznawane przez systemd; sprawdzamy wprost
        // w /sys tam, gdzie się da. Pozostałe zwracamy jako False
        // (dokumentacja: "nieznane = False" dla recognized nazw).
        "selinux" => exists("/sys/fs/selinux"),
        "apparmor" => exists("/sys/kernel/security/apparmor"),
        "tomoyo" => exists("/sys/kernel/security/tomoyo"),
        "smack" => exists("/sys/kernel/security/smack"),
        "ima" => exists("/sys/kernel/security/ima"),
        "audit" => kernel_cmdline()
            .split_whitespace()
            .any(|token| token == "audit=1" || token == "audit"),
        "uefi-secureboot" => exists("/sys/firmware/efi/efivars") && secure_boot_enabled(),
        "tpm2" => exists("/dev/tpmrm0") || exists("/sys/class/tpm"),
        "measured-os" | "measured-uki" => kernel_cmdline()
            .split_whitespace()
            .any(|token| token.starts_with("systemd.tpm2_")),
        "cvm" => cpuinfo_is_confidential(),
        _ => return Outcome::Unknown,
    };
    bool_outcome(Some(matched))
}

fn secure_boot_enabled() -> bool {
    // SetupMode != 0 albo brak pliku = nie da się potwierdzić.
    match fs::read("/sys/firmware/efi/efivars/SetupMode-1234") {
        Ok(bytes) => bytes.last().copied().unwrap_or(1) == 0,
        Err(_) => false,
    }
}

fn cpuinfo_is_confidential() -> bool {
    fs::read_to_string("/proc/cpuinfo")
        .map(|text| {
            let lower = text.to_lowercase();
            lower.contains("sev") || lower.contains("tdx") || lower.contains("sme")
        })
        .unwrap_or(false)
}

const CAPABILITY_BITS: &[(&str, u32)] = &[
    ("CAP_CHOWN", 0),
    ("CAP_DAC_OVERRIDE", 1),
    ("CAP_DAC_READ_SEARCH", 2),
    ("CAP_FOWNER", 3),
    ("CAP_FSETID", 4),
    ("CAP_KILL", 5),
    ("CAP_SETGID", 6),
    ("CAP_SETUID", 7),
    ("CAP_SETPCAP", 8),
    ("CAP_LINUX_IMMUTABLE", 9),
    ("CAP_NET_BIND_SERVICE", 10),
    ("CAP_NET_BROADCAST", 11),
    ("CAP_NET_ADMIN", 12),
    ("CAP_NET_RAW", 13),
    ("CAP_IPC_LOCK", 14),
    ("CAP_IPC_OWNER", 15),
    ("CAP_SYS_MODULE", 16),
    ("CAP_SYS_RAWIO", 17),
    ("CAP_SYS_CHROOT", 18),
    ("CAP_SYS_PTRACE", 19),
    ("CAP_SYS_PACCT", 20),
    ("CAP_SYS_ADMIN", 21),
    ("CAP_SYS_BOOT", 22),
    ("CAP_SYS_NICE", 23),
    ("CAP_SYS_RESOURCE", 24),
    ("CAP_SYS_TIME", 25),
    ("CAP_SYS_TTY_CONFIG", 26),
    ("CAP_MKNOD", 27),
    ("CAP_LEASE", 28),
    ("CAP_AUDIT_WRITE", 29),
    ("CAP_AUDIT_CONTROL", 30),
    ("CAP_SETFCAP", 31),
    ("CAP_MAC_OVERRIDE", 32),
    ("CAP_MAC_ADMIN", 33),
    ("CAP_SYSLOG", 34),
    ("CAP_WAKE_ALARM", 35),
    ("CAP_BLOCK_SUSPEND", 36),
    ("CAP_AUDIT_READ", 37),
];

fn eval_capability(value: &str) -> Outcome {
    let raw = value.trim();
    let name = raw
        .strip_prefix("CAP_")
        .map(|rest| format!("CAP_{rest}"))
        .unwrap_or_else(|| raw.to_string())
        .to_uppercase();
    let Some((_, bit)) = CAPABILITY_BITS.iter().find(|(cap, _)| *cap == name) else {
        return Outcome::Unknown;
    };
    let status = match fs::read_to_string("/proc/self/status") {
        Ok(text) => text,
        Err(_) => return Outcome::Unknown,
    };
    // systemd sprawdza zbiór *bounding* (CapBnd), nie efektywny.
    let Some(line) = status.lines().find(|line| line.starts_with("CapBnd:")) else {
        return Outcome::Unknown;
    };
    let hex = line["CapBnd:".len()..].trim();
    let Ok(mask) = u64::from_str_radix(hex, 16) else {
        return Outcome::Unknown;
    };
    bool_outcome(Some(mask & (1u64 << bit) != 0))
}

fn detected_architectures() -> Vec<String> {
    let native = std::env::consts::ARCH;
    let mut detected = vec![native.to_string()];
    match native {
        "x86_64" => detected.push("x86-64".to_string()),
        "aarch64" => detected.push("arm64".to_string()),
        "arm" => detected.push("arm".to_string()),
        _ => {}
    }
    detected
}

fn eval_os_release(value: &str) -> Outcome {
    let Some((key, expected)) = value.trim().split_once('=') else {
        return Outcome::Unknown;
    };
    let text = match fs::read_to_string("/etc/os-release") {
        Ok(text) => text,
        Err(_) => return Outcome::Unknown,
    };
    let mut found = false;
    for line in text.lines() {
        if let Some((line_key, line_value)) = line.split_once('=') {
            if line_key == key {
                let line_value = line_value.trim().trim_matches('"');
                found = line_value == expected.trim();
            }
        }
    }
    bool_outcome(Some(found))
}

fn eval_host(value: &str) -> Outcome {
    let pattern = value.trim();
    if pattern.is_empty() {
        return Outcome::Unknown;
    }
    let mut candidates: Vec<String> = Vec::new();
    for path in [
        "/proc/sys/kernel/hostname",
        "/etc/machine-id",
        "/proc/sys/kernel/random/boot_id",
        "/sys/class/dmi/id/product_uuid",
    ] {
        if let Ok(text) = fs::read_to_string(path) {
            candidates.push(text.trim().to_string());
        }
    }
    bool_outcome(Some(
        candidates
            .iter()
            .any(|candidate| wildcard_match(pattern, candidate)),
    ))
}

fn eval_environment(value: &str) -> Outcome {
    // Jedno przypisanie (albo sama nazwa). Wartość może zawierać
    // spacje, więc nie dzielimy — sprawdzamy całe wyrażenie.
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Outcome::Unknown;
    }
    let matched = match trimmed.split_once('=') {
        Some((name, expected)) => {
            std::env::var(name.trim()).ok().as_deref() == Some(expected.trim())
        }
        None => std::env::var(trimmed).is_ok(),
    };
    bool_outcome(Some(matched))
}

/// Czy system ma zasilanie sieciowe (przybliżenie):
/// dowolny zasilacz z `online=1`. Brak danych = Unknown.
fn ac_power_present() -> Option<bool> {
    let entries = fs::read_dir("/sys/class/power_supply").ok()?;
    let mut any = false;
    let mut mains_online = false;
    for entry in entries.flatten() {
        any = true;
        let base = entry.path();
        let online = fs::read_to_string(base.join("online"))
            .map(|text| text.trim() == "1")
            .unwrap_or(false);
        if online {
            mains_online = true;
        }
    }
    if any {
        Some(mains_online)
    } else {
        None
    }
}

fn eval_first_boot(value: &str) -> Outcome {
    let trimmed = value.trim();
    // Składnia z porównaniami (>=...) jest obsługiwana przez systemd,
    // ale u nas świadomie Unknown — nie zgadujemy dat.
    if trimmed.contains('>') || trimmed.contains('<') {
        return Outcome::Unknown;
    }
    let want = if trimmed.is_empty() {
        true
    } else {
        match parse_bool(trimmed) {
            Some(flag) => flag,
            None => return Outcome::Unknown,
        }
    };
    let machine_id_uninitialized = match fs::read_to_string("/etc/machine-id") {
        Ok(text) => {
            let text = text.trim();
            text.is_empty() || text == "uninitialized"
        }
        Err(_) => true,
    };
    bool_outcome(Some(want == machine_id_uninitialized))
}

fn eval_cgroup_controller(value: &str) -> Outcome {
    let controller = value.split_whitespace().next().unwrap_or("");
    if controller.is_empty() {
        return Outcome::Unknown;
    }
    // cgroup v2: lista w cgroup.controllers; v1: /proc/cgroups (enabled=1).
    if let Ok(text) = fs::read_to_string("/sys/fs/cgroup/cgroup.controllers") {
        return bool_outcome(Some(text.split_whitespace().any(|name| name == controller)));
    }
    match fs::read_to_string("/proc/cgroups") {
        Ok(text) => {
            for line in text.lines() {
                let fields: Vec<&str> = line.split_whitespace().collect();
                if fields.len() >= 4 && fields[0] == controller && fields[3] == "1" {
                    return bool_outcome(Some(true));
                }
            }
            bool_outcome(Some(false))
        }
        Err(_) => Outcome::Unknown,
    }
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.trim() {
        "1" | "yes" | "true" | "on" => Some(true),
        "0" | "no" | "false" | "off" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cond(directive: &str, value: &str) -> Condition {
        Condition {
            directive: directive.to_string(),
            value: value.to_string(),
        }
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "trinit-conditions-test-{}-{tag}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn path_exists_i_negacja() {
        let dir = temp_dir("exists");
        let file = dir.join("jest.txt");
        fs::write(&file, "x").unwrap();
        let path = file.to_string_lossy();
        assert_eq!(evaluate(&cond("ConditionPathExists", &path)), Outcome::True);
        assert_eq!(
            evaluate(&cond("ConditionPathExists", &format!("!{path}"))),
            Outcome::False
        );
        let missing = dir.join("nie-ma.txt").to_string_lossy().into_owned();
        assert_eq!(
            evaluate(&cond("ConditionPathExists", &missing)),
            Outcome::False
        );
        assert_eq!(
            evaluate(&cond("ConditionPathExists", &format!("!{missing}"))),
            Outcome::True
        );
    }

    #[test]
    fn katalog_niebedacy_pusty() {
        let dir = temp_dir("dir");
        assert_eq!(
            evaluate(&cond("ConditionDirectoryNotEmpty", &dir.to_string_lossy())),
            Outcome::False
        );
        fs::write(dir.join("a.txt"), "x").unwrap();
        assert_eq!(
            evaluate(&cond("ConditionDirectoryNotEmpty", &dir.to_string_lossy())),
            Outcome::True
        );
        assert_eq!(
            evaluate(&cond("ConditionPathIsDirectory", &dir.to_string_lossy())),
            Outcome::True
        );
    }

    #[test]
    fn glob_dziala() {
        let dir = temp_dir("glob");
        fs::write(dir.join("a.txt"), "x").unwrap();
        let pattern = dir.join("*.txt").to_string_lossy().into_owned();
        assert_eq!(
            evaluate(&cond("ConditionPathExistsGlob", &pattern)),
            Outcome::True
        );
        let pattern2 = dir.join("*.md").to_string_lossy().into_owned();
        assert_eq!(
            evaluate(&cond("ConditionPathExistsGlob", &pattern2)),
            Outcome::False
        );
    }

    #[test]
    fn warunki_and_i_trigger_or() {
        let dir = temp_dir("andor");
        let file = dir.join("jest.txt");
        fs::write(&file, "x").unwrap();
        let path = file.to_string_lossy().into_owned();
        let missing = dir.join("nie.txt").to_string_lossy().into_owned();

        // AND: jeden fałszywy = całość fałszywa.
        let verdict = evaluate_conditions(&[
            cond("ConditionPathExists", &path),
            cond("ConditionPathExists", &missing),
        ]);
        assert!(!verdict.satisfied);

        // Trigger OR: jeden prawdziwy trigger wystarcza.
        let verdict = evaluate_conditions(&[
            cond("ConditionPathExists", &format!("|{missing}")),
            cond("ConditionPathExists", &format!("|{path}")),
        ]);
        assert!(verdict.satisfied, "{verdict:?}");

        // Trigger OR + zwykły fałszywy = fałsz.
        let verdict = evaluate_conditions(&[
            cond("ConditionPathExists", &format!("|{path}")),
            cond("ConditionPathExists", &missing),
        ]);
        assert!(!verdict.satisfied);
    }

    #[test]
    fn nieznany_warunek_jest_unknown_i_nie_blokuje() {
        let verdict = evaluate_conditions(&[cond("ConditionNopeUnknown", "/x")]);
        assert!(verdict.satisfied);
        assert_eq!(verdict.unknown.len(), 1);
        assert!(!is_supported_directive("ConditionNopeUnknown"));
        assert!(is_supported_directive("ConditionPathExists"));
        assert!(is_supported_directive("AssertPathExists"));
    }

    #[test]
    fn asercja_na_brakujacym_pliku_jest_bledna() {
        let dir = temp_dir("assert");
        let missing = dir.join("nie.txt").to_string_lossy().into_owned();
        let failed = evaluate_asserts(&[cond("AssertPathExists", &missing)]);
        assert!(failed.is_some());
        let file = dir.join("jest.txt");
        fs::write(&file, "x").unwrap();
        let present = file.to_string_lossy().into_owned();
        assert!(evaluate_asserts(&[cond("AssertPathExists", &present)]).is_none());
    }

    #[test]
    fn architektura_biezaca_pasuje() {
        let native = detected_architectures()[0].clone();
        assert_eq!(
            evaluate(&cond("ConditionArchitecture", &native)),
            Outcome::True
        );
        assert_eq!(
            evaluate(&cond("ConditionArchitecture", "zupelnie-inna-arch")),
            Outcome::False
        );
    }

    #[test]
    fn wildcard_dopasowuje() {
        assert!(wildcard_match("*.txt", "a.txt"));
        assert!(wildcard_match("a?c", "abc"));
        assert!(!wildcard_match("a?c", "ac"));
        assert!(wildcard_match("*", "cokolwiek"));
    }
}
