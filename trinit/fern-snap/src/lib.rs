//! `fern-snap` — executor migawki btrfs Fern Linux (część wspólna).
//!
//! Ten crate to **osobny proces root** wołany przez użytkownika, hook alpm
//! i przykrywkę `fpkg`. Decyzje „co" (parser `fern.toml`, model migawki,
//! retencja, generatory wpisów bootloadera) żyją w `trinit-core::snapshot`
//! i są tu wyłącznie używane; ten crate robi „jak": woła `btrfs`/`mount`
//! argumentami argv (bez shella, ścieżki narzędzi absolutne), pisze pliki
//! na ESP i pilnuje atomowości tworzenia migawki (wpisy bootloadera są
//! ostatnim, „commitującym", krokiem — błąd wcześniej usuwa
//! nieopublikowaną migawkę).
//!
//! Układ partycji (decyzja właściciela): btrfs top-level z subwoluminami
//! `@` (system, migawkowany — **tylko** on), `@home` (nigdy),
//! `@snapshots` (migawki + `.meta/`), `@var_cache`, `@var_log`, `@tmp`;
//! ESP osobno (`/boot/efi`). Baza pacmana (`/var/lib/pacman`) jest w `@`,
//! więc cofa się razem z systemem.
//!
//! Bezpieczeństwo procesu root (recenzja W-5): na starcie ustawiamy
//! `PATH=/usr/bin:/bin`, narzędzia wołamy po ścieżkach absolutnych,
//! operacje mutujące wymagają `euid == 0` (czytelna odmowa przed
//! jakimkolwiek zapisem), a `FERN_SNAP_BIN` jest ignorowane dla roota.

#![forbid(unsafe_code)]

pub mod btrfs;
pub mod entries;
pub mod journal;
pub mod lock;
pub mod pacman;
pub mod snapshots;

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use trinit_core::snapshot::{Bootloader, SnapshotReason};

/// Błąd operacji executora z nazwą etapu (po polsku).
///
/// Każdy krok dyskowy/opisany tutaj zwraca ten błąd ze swoją nazwą etapu,
/// dzięki czemu użytkownik (i hook alpm) widzi, na którym kroku padło —
/// nigdy cichego „coś poszło nie tak".
#[derive(Debug, Clone)]
pub struct ExecError {
    /// Nazwa etapu, który się nie powiódł (np. „tworzenie migawki btrfs").
    pub stage: String,
    /// Komunikat po polsku z przyczyną.
    pub message: String,
}

impl ExecError {
    /// Buduje błąd etapu.
    pub fn new(stage: impl Into<String>, message: impl Into<String>) -> Self {
        ExecError {
            stage: stage.into(),
            message: message.into(),
        }
    }

    /// Dokłada etap kontekstu do błędu z warstwy niżej (zachowuje przyczynę).
    pub fn with_stage(self, stage: impl Into<String>) -> Self {
        ExecError {
            stage: stage.into(),
            message: self.message,
        }
    }
}

impl fmt::Display for ExecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[ FAIL ] etap `{}`: {}", self.stage, self.message)
    }
}

impl std::error::Error for ExecError {}

/// Wynik operacji executora.
pub type ExecResult<T> = Result<T, ExecError>;

/// Efektywny UID procesu, czytany z `/proc/self/status` (bez `libc`).
/// `None`, gdy pliku nie da się odczytać (np. egzotyczne środowisko).
pub fn effective_uid() -> Option<u32> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    for line in status.lines() {
        let Some(rest) = line.strip_prefix("Uid:") else {
            continue;
        };
        // Kolejno: real, effective, saved, fs. Bierzemy effective.
        let fields: Vec<&str> = rest.split_whitespace().collect();
        return fields.get(1).and_then(|value| value.parse().ok());
    }
    None
}

/// Ustawia bezpieczne środowisko procesu: `PATH=/usr/bin:/bin`.
/// Wywoływane na starcie obu binarek, zanim cokolwiek uruchomimy.
pub fn setup_environment() {
    std::env::set_var("PATH", "/usr/bin:/bin");
}

/// Wymaga uruchomienia jako root dla operacji mutujących.
///
/// Czytelna odmowa **przed** jakimkolwiek zapisem (W-5). W testach
/// (uruchamianych nie-rootem) mutacja na wskazanym `--top` nadal wymaga
/// uprawnień btrfs, więc odmowa jest poprawna; test integracyjny działa
/// jako root.
pub fn require_root(operation: &str) -> ExecResult<()> {
    match effective_uid() {
        Some(0) => Ok(()),
        Some(uid) => Err(ExecError::new(
            "uprawnienia",
            format!(
                "operacja `{operation}` wymaga roota (efektywny UID: {uid}); \
                 uruchom przez sudo"
            ),
        )),
        None => Err(ExecError::new(
            "uprawnienia",
            format!("operacja `{operation}` wymaga roota, a nie dało się ustalić UID procesu"),
        )),
    }
}

/// Opcje globalne `fern-snap` (i przekazywane przez `fpkg` do `fern-snap`).
///
/// Ścieżki są parametryzowane flagami po to, żeby dało się testować na
/// zwykłym katalogu z zamontowanym obrazem btrfs (bez dotykania prawdziwego
/// systemu): `--top`, `--esp`, `--config`, `--target-root`.
#[derive(Debug, Clone)]
pub struct GlobalOpts {
    /// Jawny katalog zamontowanego top-level btrfs (subvolid=5).
    /// `None` = executor sam montuje pod `/run/fern-snap/top`.
    pub top: Option<PathBuf>,
    /// Katalog ESP (domyślnie `/boot/efi`).
    pub esp: PathBuf,
    /// Plik konfiguracji (domyślnie `/etc/fern.toml`).
    pub config: PathBuf,
    /// Czy `--config` podano jawnie (promote używa tego do wyboru
    /// „bieżącego" fern.toml).
    pub config_explicit: bool,
    /// Opcjonalny katalog docelowy instalacji (testy): wpisy GRUB lądują
    /// wtedy w `<target-root>/boot/grub.d/`.
    pub target_root: Option<PathBuf>,
    /// Jawny katalog na fragment GRUBa (nadpisuje `--target-root`/domyślny).
    pub grub_dir: Option<PathBuf>,
    /// Jawny UUID partycji root do wpisów bootloadera (testy);
    /// bez niego: `/proc/cmdline`, potem `fstab` w `@`.
    pub root_uuid: Option<String>,
    /// Bootloader zapisywany w metadanych migawki (oba zestawy wpisów
    /// i tak generujemy: GRUB + Triboot).
    pub bootloader: Bootloader,
    /// Czy `--bootloader` podano jawnie (tylko do przekazywania dalej).
    pub bootloader_explicit: bool,
    /// Plik linii poleceń jądra (domyślnie `/proc/cmdline`; flaga tylko
    /// do testów parsowania bootowanej migawki).
    pub cmdline_path: PathBuf,
}

impl Default for GlobalOpts {
    fn default() -> Self {
        GlobalOpts {
            top: None,
            esp: PathBuf::from("/boot/efi"),
            config: PathBuf::from("/etc/fern.toml"),
            config_explicit: false,
            target_root: None,
            grub_dir: None,
            root_uuid: None,
            bootloader: Bootloader::Triboot,
            bootloader_explicit: false,
            cmdline_path: PathBuf::from("/proc/cmdline"),
        }
    }
}

impl GlobalOpts {
    /// Argumenty globalne do przekazania innemu wywołaniu `fern-snap`
    /// (używane przez `fpkg`: buduje z nich argv dla procesu `fern-snap`).
    pub fn to_forward_args(&self) -> Vec<String> {
        let mut args = Vec::new();
        if let Some(top) = &self.top {
            args.push("--top".to_string());
            args.push(top.display().to_string());
        }
        // ESP przekazujemy zawsze, gdy nie jest standardowe.
        if self.esp.as_path() != Path::new("/boot/efi") {
            args.push("--esp".to_string());
            args.push(self.esp.display().to_string());
        }
        if self.config_explicit {
            args.push("--config".to_string());
            args.push(self.config.display().to_string());
        }
        if let Some(target_root) = &self.target_root {
            args.push("--target-root".to_string());
            args.push(target_root.display().to_string());
        }
        if let Some(grub_dir) = &self.grub_dir {
            args.push("--grub-dir".to_string());
            args.push(grub_dir.display().to_string());
        }
        if let Some(uuid) = &self.root_uuid {
            args.push("--root-uuid".to_string());
            args.push(uuid.clone());
        }
        if self.bootloader_explicit {
            args.push("--bootloader".to_string());
            args.push(self.bootloader.as_str().to_string());
        }
        if self.cmdline_path.as_path() != Path::new("/proc/cmdline") {
            args.push("--cmdline".to_string());
            args.push(self.cmdline_path.display().to_string());
        }
        args
    }

    /// Katalog na fragment GRUBa: jawny `--grub-dir`, inaczej
    /// `<target-root>/boot/grub.d`, inaczej `/boot/grub.d` (K-3: właściwe
    /// miejsce docelowe, nie ESP; fragment musi być wciągnięty do
    /// `grub.cfg` przez `grub-mkconfig`/`custom.d` — patrz README pakietu).
    pub fn grub_dir(&self) -> PathBuf {
        if let Some(dir) = &self.grub_dir {
            return dir.clone();
        }
        if let Some(root) = &self.target_root {
            return root.join("boot").join("grub.d");
        }
        PathBuf::from("/boot/grub.d")
    }
}

/// Flagi globalne z wartością (kolejna forma: `--flaga wartość` i `--flaga=wartość`).
const GLOBAL_VALUE_FLAGS: &[&str] = &[
    "--top",
    "--esp",
    "--config",
    "--target-root",
    "--grub-dir",
    "--root-uuid",
    "--bootloader",
    "--cmdline",
];

/// Wstawia wartość flagi globalnej do opcji. Błąd po polsku.
fn apply_global_flag(opts: &mut GlobalOpts, flag: &str, value: &str) -> Result<(), String> {
    match flag {
        "--top" => opts.top = Some(PathBuf::from(value)),
        "--esp" => opts.esp = PathBuf::from(value),
        "--config" => {
            opts.config = PathBuf::from(value);
            opts.config_explicit = true;
        }
        "--target-root" => opts.target_root = Some(PathBuf::from(value)),
        "--grub-dir" => opts.grub_dir = Some(PathBuf::from(value)),
        "--root-uuid" => opts.root_uuid = Some(value.to_string()),
        "--bootloader" => {
            opts.bootloader = match value {
                "grub" => Bootloader::Grub,
                "triboot" => Bootloader::Triboot,
                other => {
                    return Err(format!(
                        "flaga --bootloader ma nieznaną wartość `{other}`; dozwolone: grub, triboot"
                    ));
                }
            };
            opts.bootloader_explicit = true;
        }
        "--cmdline" => opts.cmdline_path = PathBuf::from(value),
        other => return Err(format!("nieznana flaga globalna `{other}`")),
    }
    Ok(())
}

/// Dzieli argument `arg` na (flaga, wartość) dla form `--flaga=wartość`
/// oraz `--flaga wartość`. Zwraca `None`, gdy `arg` nie jest flagą z listy.
fn split_global_flag(args: &[String], index: usize) -> Option<(&str, String, usize)> {
    let arg = args.get(index)?;
    for flag in GLOBAL_VALUE_FLAGS {
        if let Some(value) = arg.strip_prefix(&format!("{flag}=")) {
            return Some((flag, value.to_string(), index + 1));
        }
        if arg == *flag {
            let value = args.get(index + 1)?;
            return Some((flag, value.clone(), index + 2));
        }
    }
    None
}

/// Wyciąga flagi globalne z argumentów.
///
/// `anywhere = true` (binarka `fern-snap`): flagi wolno podać przed lub po
/// podkomendzie, np. `fern-snap --top /mnt create` i
/// `fern-snap create --top /mnt`. Wartości flag podkomendy
/// (`--reason`, `--description`) nie są mylone z globalnymi.
///
/// `anywhere = false` (przykrywka `fpkg`): wyciągane są wyłącznie flagi
/// **na początku** argumentów; reszta trafia do `pacmana` 1:1, bez zmian.
pub fn extract_global_opts(
    args: &[String],
    anywhere: bool,
) -> Result<(GlobalOpts, Vec<String>), String> {
    let mut opts = GlobalOpts::default();
    let mut rest: Vec<String> = Vec::new();
    let mut index = 0;
    let mut rest_started = false;

    while index < args.len() {
        let arg = &args[index];
        if arg == "--" {
            if anywhere {
                rest.push(arg.clone());
                index += 1;
                continue;
            }
            // W trybie fpkg `--` należy już do pacmana bez zmian.
            rest.extend_from_slice(&args[index..]);
            break;
        }
        if anywhere || !rest_started {
            if let Some((flag, value, next)) = split_global_flag(args, index) {
                apply_global_flag(&mut opts, flag, &value)?;
                index = next;
                continue;
            }
        }
        if !anywhere {
            rest_started = true;
        }
        // W trybie anywhere wartość --reason/--description kopiujemy razem
        // z flagą, żeby np. opis „--top" nie został połknięty jako flaga.
        if anywhere && (arg == "--reason" || arg == "--description") && index + 1 < args.len() {
            rest.push(arg.clone());
            rest.push(args[index + 1].clone());
            index += 2;
            continue;
        }
        rest.push(arg.clone());
        index += 1;
    }
    Ok((opts, rest))
}

/// Parsuje powód migawki z tekstu (`pre-update|manual|install|pre-install`).
pub fn parse_reason(text: &str) -> Result<SnapshotReason, String> {
    match text {
        "pre-update" => Ok(SnapshotReason::PreUpdate),
        "manual" => Ok(SnapshotReason::Manual),
        "install" => Ok(SnapshotReason::Install),
        "pre-install" => Ok(SnapshotReason::PreInstall),
        other => Err(format!(
            "nieznany powód migawki `{other}`; dozwolone: pre-update, manual, install, pre-install"
        )),
    }
}

// ---------------------------------------------------------------------------
// Czas UTC bez biblioteki dat (ten sam kalendarz gregoriański co model).
// ---------------------------------------------------------------------------

/// Rozbite na pola UTC z sekund epoki.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UtcParts {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

/// Zamienia liczbę dni od epoki (1970-01-01) na rok/miesiąc/dzień
/// (algorytm Hinnanta — odwrotność `days_from_civil` z modelu).
fn civil_from_days(z_in: i64) -> (i64, u32, u32) {
    let z = z_in + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_prime + 2) / 5 + 1) as u32;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    } as u32;
    if month <= 2 {
        year += 1;
    }
    (year, month, day)
}

/// Rozbija sekundy epoki Uniksa na pola UTC.
pub fn utc_parts_from_epoch(epoch_secs: i64) -> UtcParts {
    let days = epoch_secs.div_euclid(86_400);
    let secs_of_day = epoch_secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    UtcParts {
        year,
        month,
        day,
        hour: (secs_of_day / 3_600) as u32,
        minute: ((secs_of_day % 3_600) / 60) as u32,
        second: (secs_of_day % 60) as u32,
    }
}

/// Aktualny moment UTC sformatowany pod id migawki i metadane.
#[derive(Debug, Clone)]
pub struct UtcNow {
    /// Znacznik do id: `20261214T183022` (sortowalny leksykograficznie).
    pub id_timestamp: String,
    /// Data ISO 8601 do metadanych: `2026-12-14T18:30:22Z`.
    pub created_at: String,
    /// Dzisiejsza data `RRRR-MM-DD` (kontekst retencji).
    pub today: String,
}

/// Bierze bieżący czas UTC z zegara systemowego.
pub fn utc_now() -> ExecResult<UtcNow> {
    let unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| {
            ExecError::new(
                "data systemowa",
                format!("zegar systemowy jest przed epoką Uniksa: {error}"),
            )
        })?;
    Ok(format_utc(unix_secs.as_secs() as i64))
}

/// Formatuje sekundy epoki na pola `UtcNow` (testowalne bez zegara).
pub fn format_utc(epoch_secs: i64) -> UtcNow {
    let parts = utc_parts_from_epoch(epoch_secs);
    UtcNow {
        id_timestamp: format!(
            "{:04}{:02}{:02}T{:02}{:02}{:02}",
            parts.year, parts.month, parts.day, parts.hour, parts.minute, parts.second
        ),
        created_at: format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
            parts.year, parts.month, parts.day, parts.hour, parts.minute, parts.second
        ),
        today: format!("{:04}-{:02}-{:02}", parts.year, parts.month, parts.day),
    }
}

/// Bazowe id migawki: znacznik UTC + slug powodu,
/// np. `20261214T183022-pre-update`.
pub fn snapshot_id_base(now: &UtcNow, reason: SnapshotReason) -> String {
    format!("{}-{}", now.id_timestamp, reason.as_str())
}

/// Czy tekst wygląda na poprawne id migawki (litery/cyfry/`-`/`_`, maks. 64)?
/// Ta sama reguła co walidacja modelu — odrzucamy też `..` i puste.
pub fn is_valid_snapshot_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

// ---------------------------------------------------------------------------
// Linia poleceń jądra (`/proc/cmdline`) — ścisłe parsowanie.
// ---------------------------------------------------------------------------

/// Zinterpretowany `rootflags=subvol=...` z cmdline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RootSubvol {
    /// Brak parametru `subvol=` (montowanie domyślnego subwoluminu).
    Absent,
    /// `subvol=@` (lub `/@`) — boot z bieżącego systemu.
    At,
    /// `subvol=@snapshots/<id>` (lub z wiodącym `/`) — boot z migawki.
    Snapshot(String),
    /// Parametr jest, ale nie umiemy go zinterpretować (S-5: wtedy
    /// prune/delete odmawiają, zamiast zakładać boot z `@`).
    Unknown(String),
}

/// Interpretuje `rootflags=subvol=...` z linii poleceń jądra.
///
/// Ostatni token `rootflags=` wygrywa (jądro bierze... w praktyce jest jeden);
/// przy kilku różnych wartościach zwracamy `Unknown`, żeby nie zgadywać.
pub fn parse_root_subvol(cmdline: &str) -> RootSubvol {
    let mut found: Vec<String> = Vec::new();
    for token in cmdline.split_whitespace() {
        let Some(flags) = token.strip_prefix("rootflags=") else {
            continue;
        };
        for part in flags.split(',') {
            if let Some(path) = part.strip_prefix("subvol=") {
                found.push(path.to_string());
            }
        }
    }
    let unique: Vec<&String> = {
        let mut unique: Vec<&String> = Vec::new();
        for value in &found {
            if !unique.contains(&value) {
                unique.push(value);
            }
        }
        unique
    };
    match unique.as_slice() {
        [] => RootSubvol::Absent,
        [one] => {
            let value = one.as_str();
            let normalized = value.strip_prefix('/').unwrap_or(value);
            if normalized == "@" {
                RootSubvol::At
            } else if let Some(id) = normalized.strip_prefix("@snapshots/") {
                if is_valid_snapshot_id(id) {
                    RootSubvol::Snapshot(id.to_string())
                } else {
                    RootSubvol::Unknown(value.to_string())
                }
            } else {
                RootSubvol::Unknown(value.to_string())
            }
        }
        many => RootSubvol::Unknown(
            many.iter()
                .map(|value| value.as_str())
                .collect::<Vec<_>>()
                .join(" | "),
        ),
    }
}

/// Id migawki aktualnie bootowanej (`None` przy boocie z `@` lub braku
/// informacji; przy `Unknown` też `None` — wołający musi sprawdzić
/// `parse_root_subvol` sam, gdy różnica ma znaczenie, jak w prune/delete).
pub fn parse_booted_snapshot_id(cmdline: &str) -> Option<String> {
    match parse_root_subvol(cmdline) {
        RootSubvol::Snapshot(id) => Some(id),
        _ => None,
    }
}

/// Znajduje `root=UUID=...` w linii poleceń i zwraca samo UUID.
pub fn parse_root_uuid(cmdline: &str) -> Option<String> {
    for token in cmdline.split_whitespace() {
        if let Some(uuid) = token.strip_prefix("root=UUID=") {
            let uuid = uuid.trim();
            if !uuid.is_empty() {
                return Some(uuid.to_string());
            }
        }
    }
    None
}

/// Zwraca argument urządzenia roota do `mount` z `root=...`
/// (`UUID=...`, `PARTUUID=...`, `/dev/...`) — używane, gdy executor sam
/// montuje top-level btrfs.
pub fn parse_root_device(cmdline: &str) -> Option<String> {
    for token in cmdline.split_whitespace() {
        if let Some(device) = token.strip_prefix("root=") {
            let device = device.trim();
            if !device.is_empty() {
                return Some(device.to_string());
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Atomowy zapis plików (W-6: O_EXCL + losowa nazwa tmp zamiast przewidywalnej).
// ---------------------------------------------------------------------------

/// Losowy (nieprzewidywalny w praktyce) sufiks nazwy tymczasowej: pid,
/// nanosekundy i licznik procesu. Bez zewnętrznej biblioteki losującej.
fn unique_tmp_suffix() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.subsec_nanos())
        .unwrap_or(0);
    format!(
        "{}-{nanos}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

/// Zapisuje plik atomowo: tmp w tym samym katalogu (O_EXCL, losowa nazwa,
/// tryb `mode`) + fsync pliku + rename + `syncfs` katalogu docelowego
/// (`sync -f`, S-2: na FAT fsync katalogu zwraca błąd, a rename nie jest
/// trwały bez synchronizacji całego systemu plików ESP).
///
/// Błąd synchronizacji jest błędem etapu (nigdy ciche `let _ =`).
pub fn atomic_write(path: &Path, data: &[u8], mode: u32) -> ExecResult<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    let stage = "atomowy zapis pliku";
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "plik".to_string());
    let tmp = parent.join(format!(".tmp-{}-{file_name}", unique_tmp_suffix()));
    let result = (|| -> ExecResult<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&tmp)
            .map_err(|error| ExecError::new(stage, format!("{}: {error}", tmp.display())))?;
        file.write_all(data)
            .and_then(|()| file.sync_all())
            .map_err(|error| ExecError::new(stage, format!("zapis {}: {error}", tmp.display())))?;
        drop(file);
        std::fs::rename(&tmp, path).map_err(|error| {
            ExecError::new(
                stage,
                format!(
                    "przeniesienie {} → {}: {error}",
                    tmp.display(),
                    path.display()
                ),
            )
        })?;
        // S-2: fsync katalogu na vfat zwraca błąd, więc zamiast niego
        // synchronizujemy cały system plików katalogu docelowego
        // (`sync -f` = syncfs) i propagujemy błąd etapu.
        btrfs::sync_filesystem(parent).map_err(|error| error.with_stage(stage))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Kopiuje plik atomowo (jak `atomic_write`, ale ze ścieżki źródłowej),
/// zachowując tryb `mode` dla celu.
pub fn copy_atomic(source: &Path, destination: &Path, mode: u32) -> ExecResult<()> {
    let data = std::fs::read(source).map_err(|error| {
        ExecError::new(
            "kopiowanie pliku",
            format!("nie udało się wczytać {}: {error}", source.display()),
        )
    })?;
    atomic_write(destination, &data, mode)
}

/// Szuka binarki `fern-snap` do wywołania z `fpkg`:
/// rodzeństwo przy `fpkg` (`current_exe`), potem `fern-snap` z PATH.
/// Zmienna `FERN_SNAP_BIN` jest honorowana **tylko dla nie-roota**
/// (W-5: root nie może podmienić binarki przez środowisko).
pub fn fern_snap_binary_path() -> PathBuf {
    let is_root = effective_uid() == Some(0);
    if !is_root {
        if let Ok(value) = std::env::var("FERN_SNAP_BIN") {
            if !value.trim().is_empty() {
                return PathBuf::from(value);
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("fern-snap");
            if sibling.exists() {
                return sibling;
            }
        }
    }
    PathBuf::from("/usr/bin/fern-snap")
}

/// Uruchamia `fern-snap` z opcjami globalnymi i zwraca kod wyjścia
/// (1, gdy procesu nie dało się uruchomić). Używane przez `fpkg`.
pub fn invoke_fern_snap(opts: &GlobalOpts, args: &[String]) -> i32 {
    let binary = fern_snap_binary_path();
    let mut forwarded = opts.to_forward_args();
    forwarded.extend(args.iter().cloned());
    match std::process::Command::new(&binary)
        .args(&forwarded)
        .status()
    {
        Ok(status) => status.code().unwrap_or(1),
        Err(error) => {
            eprintln!(
                "[ UWAGA] nie udało się uruchomić fern-snap ({}): {error}",
                binary.display()
            );
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoka_i_znane_czasy() {
        let epoch = format_utc(0);
        assert_eq!(epoch.id_timestamp, "19700101T000000");
        assert_eq!(epoch.created_at, "1970-01-01T00:00:00Z");
        assert_eq!(epoch.today, "1970-01-01");
        // Znany znacznik: 1700000000 = 2023-11-14T22:13:20Z.
        let known = format_utc(1_700_000_000);
        assert_eq!(known.id_timestamp, "20231114T221320");
        assert_eq!(known.created_at, "2023-11-14T22:13:20Z");
        let parts = utc_parts_from_epoch(1_766_000_000);
        assert_eq!(parts.year, 2025);
        assert_eq!(format_utc(1_766_000_000).today.len(), 10);
    }

    #[test]
    fn id_migawki_i_kolizje() {
        let now = format_utc(1_700_000_000);
        let base = snapshot_id_base(&now, SnapshotReason::PreUpdate);
        assert_eq!(base, "20231114T221320-pre-update");
        assert!(is_valid_snapshot_id(&base));
        assert!(is_valid_snapshot_id(&format!("{base}-2")));
        assert!(!is_valid_snapshot_id("../etc"));
    }

    #[test]
    fn bootowana_z_rootflags() {
        let cmdline = "BOOT_IMAGE=/vmlinuz root=UUID=abc rw \
                       rootflags=subvol=@snapshots/20261214T183022-pre-update ro init=/usr/bin/trinit";
        assert_eq!(
            parse_root_subvol(cmdline),
            RootSubvol::Snapshot("20261214T183022-pre-update".to_string())
        );
        // Wariant ze slashem na początku i dodatkowymi opcjami przecinkami.
        let cmdline2 =
            "root=UUID=abc rootflags=rw,subvol=/@snapshots/20260101T000000-manual,compressed";
        assert_eq!(
            parse_root_subvol(cmdline2),
            RootSubvol::Snapshot("20260101T000000-manual".to_string())
        );
        // Zwykły boot z @.
        assert_eq!(
            parse_root_subvol("root=UUID=abc rootflags=subvol=@ rw"),
            RootSubvol::At
        );
        assert_eq!(parse_root_subvol("root=UUID=abc rw"), RootSubvol::Absent);
        // Niejednoznaczne: nie umiemy zinterpretować → Unknown (S-5).
        assert_eq!(
            parse_root_subvol("rootflags=subvol=@snapshots/../@"),
            RootSubvol::Unknown("@snapshots/../@".to_string())
        );
        assert_eq!(
            parse_root_subvol("rootflags=subvol=@ rootflags=subvol=@snapshots/x"),
            RootSubvol::Unknown("@ | @snapshots/x".to_string())
        );
        // UUID i urządzenie roota.
        assert_eq!(
            parse_root_uuid("root=UUID=d80952e4-3ae9 rw").as_deref(),
            Some("d80952e4-3ae9")
        );
        assert_eq!(
            parse_root_device("root=UUID=d80952e4-3ae9 rw").as_deref(),
            Some("UUID=d80952e4-3ae9")
        );
        assert_eq!(
            parse_root_device("root=/dev/sda2 rw").as_deref(),
            Some("/dev/sda2")
        );
    }

    #[test]
    fn globalne_flagi_anywhere_i_leading() {
        let args: Vec<String> = [
            "--top",
            "/mnt/top",
            "create",
            "--reason",
            "manual",
            "--esp=/tmp/esp",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let (opts, rest) = match extract_global_opts(&args, true) {
            Ok(v) => v,
            Err(e) => panic!("parsowanie powinno działać: {e}"),
        };
        assert_eq!(opts.top.as_deref(), Some(std::path::Path::new("/mnt/top")));
        assert_eq!(opts.esp, PathBuf::from("/tmp/esp"));
        assert_eq!(rest, vec!["create", "--reason", "manual"]);

        // Tryb fpkg: tylko początek; reszta 1:1 dla pacmana.
        let args2: Vec<String> = ["--top", "/mnt/top", "-Syu", "--esp", "/x"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (_, rest2) = match extract_global_opts(&args2, false) {
            Ok(v) => v,
            Err(e) => panic!("parsowanie powinno działać: {e}"),
        };
        assert_eq!(rest2, vec!["-Syu", "--esp", "/x"]);

        // Wartość --description wyglądająca jak flaga nie jest połykana.
        let args3: Vec<String> = ["create", "--description", "--top"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (opts3, rest3) = match extract_global_opts(&args3, true) {
            Ok(v) => v,
            Err(e) => panic!("parsowanie powinno działać: {e}"),
        };
        assert!(opts3.top.is_none());
        assert_eq!(rest3, vec!["create", "--description", "--top"]);
    }

    /// Zapis atomowy: nowy plik, nadpisanie, brak plików `.tmp-*` po sukcesie.
    #[test]
    fn atomic_write_zapisuje_nadpisuje_i_sprzata_tmp() {
        let dir = std::env::temp_dir().join(format!(
            "fern-snap-atomic-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("wpis.conf");
        atomic_write(&path, b"v1", 0o644).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"v1");
        atomic_write(&path, b"v2", 0o644).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"v2");
        let leftovers: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "zostały pliki tmp: {leftovers:?}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
