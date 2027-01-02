//! Backend instalacji FE Installera (etap 12b): orkiestracja kroków,
//! strumieniowanie logu i postępu do GUI, anulowanie, dziennik kroków.
//!
//! Zasady bezpieczeństwa (docs/fe-installer-architektura.md §2):
//! - każda komenda to argv bez powłoki (`Command`), stdout/stderr czytane na żywo,
//! - cel instalacji jest walidowany przed KAŻDYM zapisem destrukcyjnym,
//! - dysk z działającym systemem, nośnikiem live albo swapem nigdy nie jest celem,
//! - przy błędzie NIE rebootujemy i NIE odmontowujemy celu (diagnostyka, tty2),
//! - hasła nigdy nie trafiają do logu ani do argv (tylko stdin `chpasswd`).

use std::collections::BTreeSet;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// Kroki instalacji widoczne w GUI (ekran 7). Kolejność = kolejność wykonania.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallStep {
    Prepare = 0,
    Copy = 1,
    Configure = 2,
    Desktop = 3,
    Initramfs = 4,
    Bootloader = 5,
    SaveLog = 6,
}

impl InstallStep {
    pub const ALL: [InstallStep; 7] = [
        InstallStep::Prepare,
        InstallStep::Copy,
        InstallStep::Configure,
        InstallStep::Desktop,
        InstallStep::Initramfs,
        InstallStep::Bootloader,
        InstallStep::SaveLog,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn name(self) -> &'static str {
        match self {
            InstallStep::Prepare => "Przygotowanie partycji",
            InstallStep::Copy => "Kopiowanie systemu z ISO",
            InstallStep::Configure => "Konfiguracja systemu (locale, fstab)",
            InstallStep::Desktop => "Pakiety środowiska graficznego",
            InstallStep::Initramfs => "Generowanie initramfs",
            InstallStep::Bootloader => "Bootloader",
            InstallStep::SaveLog => "Zapisanie logu instalacji",
        }
    }
}

/// Zdarzenia backendu → GUI (wątek roboczy → wątek GTK przez `mpsc`).
#[derive(Debug)]
pub enum InstallEvent {
    /// Zaczęto krok `step`.
    StepStarted(InstallStep),
    /// Krok `step` zakończony (`ok=false` = błąd).
    StepFinished { step: InstallStep, ok: bool },
    /// Linia logu (bez znacznika czasu — GUI go dokleja).
    Log(String),
    /// Postęp ogólny 0.0–1.0.
    Progress(f64),
    /// Koniec instalacji: `Ok` albo błąd do pokazania w GUI.
    Finished(std::result::Result<(), BackendError>),
}

/// Rodzaj błędu: czy da się go ponowić, czy to anulowanie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    Fatal,
    Reversible,
    Cancelled,
}

/// Błąd backendu z komunikatem po polsku (bez sekretów).
#[derive(Clone, Debug)]
pub struct BackendError {
    pub kind: ErrorKind,
    pub message: String,
}

impl BackendError {
    pub fn new(message: impl Into<String>) -> Self {
        BackendError {
            kind: ErrorKind::Fatal,
            message: message.into(),
        }
    }

    pub fn reversible(message: impl Into<String>) -> Self {
        BackendError {
            kind: ErrorKind::Reversible,
            message: message.into(),
        }
    }

    pub fn cancelled() -> Self {
        BackendError {
            kind: ErrorKind::Cancelled,
            message: "anulowano przez użytkownika".to_string(),
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.kind == ErrorKind::Cancelled
    }

    /// Oznaczenie błędu jako odwracalnego (np. błąd sieci/repozytorium).
    pub fn into_reversible(mut self) -> Self {
        if self.kind == ErrorKind::Fatal {
            self.kind = ErrorKind::Reversible;
        }
        self
    }
}

impl fmt::Display for BackendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for BackendError {}

impl From<std::io::Error> for BackendError {
    fn from(error: std::io::Error) -> Self {
        BackendError::new(format!("błąd wejścia/wyjścia: {error}"))
    }
}

pub type Result<T> = std::result::Result<T, BackendError>;

/// Hasło i login użytkownika docelowego. `Debug` ręcznie bez hasła.
#[derive(Clone, Default)]
pub struct UserPlan {
    pub login: String,
    pub fullname: String,
    pub password: String,
    /// `None` = konto roota zablokowane (sudo przez grupę wheel).
    pub root_password: Option<String>,
}

impl fmt::Debug for UserPlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UserPlan")
            .field("login", &self.login)
            .field("fullname", &self.fullname)
            .field("password", &"<ukryte>")
            .field(
                "root_password",
                &self.root_password.as_ref().map(|_| "<ukryte>"),
            )
            .finish()
    }
}

/// Sposób logowania do pulpitu po instalacji.
///
/// Domyślnie autologin: greetd uruchamia sesję użytkownika przez
/// `[initial_session]`, bez ekranu logowania. Alternatywy to prompt
/// greetd + tuigreet albo greeter środowiska (SDDM/GDM/LightDM), jeśli
/// dany profil DE go dostarcza.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoginMode {
    /// Autologin do pulpitu (greetd `[initial_session]`) — domyślnie.
    #[default]
    Autologin,
    /// Ekran logowania greetd + tuigreet.
    Prompt,
    /// Greeter środowiska: SDDM (KDE Plasma).
    Sddm,
    /// Greeter środowiska: GDM (GNOME).
    Gdm,
    /// Greeter środowiska: LightDM (XFCE).
    Lightdm,
}

impl LoginMode {
    pub const ALL: [LoginMode; 5] = [
        LoginMode::Autologin,
        LoginMode::Prompt,
        LoginMode::Sddm,
        LoginMode::Gdm,
        LoginMode::Lightdm,
    ];

    /// Wartość CLI (`--login …`) i zapis w dzienniku.
    pub fn as_str(self) -> &'static str {
        match self {
            LoginMode::Autologin => "autologin",
            LoginMode::Prompt => "prompt",
            LoginMode::Sddm => "sddm",
            LoginMode::Gdm => "gdm",
            LoginMode::Lightdm => "lightdm",
        }
    }

    /// Odczyt wartości `--login`; `None` dla nieznanej.
    pub fn parse(value: &str) -> Option<LoginMode> {
        LoginMode::ALL
            .into_iter()
            .find(|mode| mode.as_str() == value)
    }

    /// Czy to greeter środowiska (display manager) zamiast greetd.
    pub fn is_display_manager(self) -> bool {
        matches!(self, LoginMode::Sddm | LoginMode::Gdm | LoginMode::Lightdm)
    }

    /// Nazwa greetera do UI/podsumowania (`greetd`, `SDDM`, `GDM`, `LightDM`).
    pub fn greeter_name(self) -> &'static str {
        match self {
            LoginMode::Autologin | LoginMode::Prompt => "greetd",
            LoginMode::Sddm => "SDDM",
            LoginMode::Gdm => "GDM",
            LoginMode::Lightdm => "LightDM",
        }
    }

    /// Program display managera w systemie docelowym (`None` dla greetd).
    pub fn dm_binary(self) -> Option<&'static str> {
        match self {
            LoginMode::Sddm => Some("sddm"),
            LoginMode::Gdm => Some("gdm"),
            LoginMode::Lightdm => Some("lightdm"),
            _ => None,
        }
    }

    /// Krótki opis do dziennika instalacji.
    pub fn label(self) -> &'static str {
        match self {
            LoginMode::Autologin => "autologin do pulpitu (greetd)",
            LoginMode::Prompt => "prompt logowania (greetd + tuigreet)",
            LoginMode::Sddm => "greeter środowiska: SDDM",
            LoginMode::Gdm => "greeter środowiska: GDM",
            LoginMode::Lightdm => "greeter środowiska: LightDM",
        }
    }
}

impl fmt::Display for LoginMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

/// Greeter dostarczany przez profil DE (tylko tam, gdzie pakiet jest
/// realnie częścią środowiska): SDDM dla KDE, GDM dla GNOME, LightDM
/// dla XFCE. Pozostałe profile nie mają własnego greetera.
pub fn de_default_login(desktop: &str) -> Option<LoginMode> {
    match desktop {
        "kde" => Some(LoginMode::Sddm),
        "gnome" => Some(LoginMode::Gdm),
        "xfce" => Some(LoginMode::Lightdm),
        _ => None,
    }
}

/// Walidacja zgodności wyboru logowania z profilem DE: greeter środowiska
/// tylko wtedy, gdy jego pakiet jest w profilu (mapowanie `de_default_login`).
pub fn validate_login_choice(desktop: &str, login: LoginMode) -> std::result::Result<(), String> {
    if !matches!(
        desktop,
        "labwc" | "terminal" | "gnome" | "kde" | "xfce" | "cinnamon" | "hyprland" | "niri"
    ) {
        return Err(format!("nieznany profil pulpitu: {desktop:?}"));
    }
    match de_default_login(desktop) {
        Some(own) if login.is_display_manager() && login != own => Err(format!(
            "{} nie jest greeterem profilu {desktop} (własny: {})",
            login.greeter_name(),
            own.greeter_name()
        )),
        None if login.is_display_manager() => Err(format!(
            "profil {desktop} nie zawiera greetera {}",
            login.greeter_name()
        )),
        _ => Ok(()),
    }
}

/// Nazwa pakietu Archa: małe litery, cyfry i `@ . _ + -`, zaczyna się od
/// litery albo cyfry (odrzuca m.in. `-` na początku, spacje i `/`).
pub fn validate_package_name(name: &str) -> std::result::Result<(), String> {
    if name.is_empty() {
        return Err("nazwa pakietu jest pusta".to_string());
    }
    if name.len() > 128 {
        return Err(format!("nazwa pakietu {name:?} jest za długa"));
    }
    let mut chars = name.chars();
    let first = chars.next().unwrap_or(' ');
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return Err(format!(
            "nazwa pakietu {name:?} musi zaczynać się od małej litery albo cyfry"
        ));
    }
    if !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "@._+-".contains(c)) {
        return Err(format!(
            "nazwa pakietu {name:?} może zawierać tylko małe litery, cyfry, @ . _ + -"
        ));
    }
    Ok(())
}

/// Lista pakietów z CLI (`--packages "firefox,git"`): po przecinku, trim,
/// bez duplikatów; każda nazwa walidowana.
pub fn parse_package_list(text: &str) -> std::result::Result<Vec<String>, String> {
    let mut result: Vec<String> = Vec::new();
    for raw in text.split(',') {
        let name = raw.trim();
        if name.is_empty() {
            continue;
        }
        validate_package_name(name)?;
        if !result.iter().any(|existing| existing == name) {
            result.push(name.to_string());
        }
    }
    Ok(result)
}

/// Bootloader wybrany w GUI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bootloader {
    Grub,
    Triboot,
}

impl Bootloader {
    pub fn label(self) -> &'static str {
        match self {
            Bootloader::Grub => "GRUB",
            Bootloader::Triboot => "Triboot",
        }
    }
}

/// Plan instalacji: czyste dane (bez GTK) zbudowane przez GUI albo CLI.
#[derive(Clone, Debug)]
pub struct InstallPlan {
    /// Dysk docelowy (cały dysk, np. `/dev/vdb`) albo obraz-plik w trybie testowym.
    pub target_disk: PathBuf,
    pub partitioning: crate::disk_plan::Mode,
    pub bootloader: Bootloader,
    pub user: Option<UserPlan>,
    pub hostname: String,
    /// Np. `pl_PL.UTF-8`.
    pub locale: String,
    /// Np. `pl` (vconsole).
    pub keymap: String,
    /// Np. `Europe/Warsaw` albo `UTC`.
    pub timezone: String,
    /// Wartość DE z GUI: `labwc`, `gnome`, `terminal`, …
    pub desktop: String,
    /// Pakiety DE do doinstalowania w chroocie (puste = środowisko z ISO).
    pub packages: Vec<String>,
    /// Sposób logowania do pulpitu (autologin/prompt greetd albo greeter DE).
    pub login: LoginMode,
    /// Dodatkowe programy wybrane w GUI/CLI (instalowane po pakietach DE,
    /// błąd nie przerywa instalacji systemu bazowego).
    pub additional_packages: Vec<String>,
    /// Źródło systemu: squashfs z nośnika live.
    pub source_squashfs: PathBuf,
    /// Punkt montowania celu.
    pub mountpoint: PathBuf,
    /// Dziennik instalacji w live (kopia trafia też na cel).
    pub log_path: PathBuf,
    /// Binarka triboota do skopiowania na ESP.
    pub triboot_efi_source: PathBuf,
    /// Tryb testowy: cel może być plikiem-obrazem, bez rebootu i NVRAM.
    pub test_mode: bool,
    /// Reboot po udanej instalacji (CLI `--reboot`; GUI robi to przyciskiem).
    pub reboot_after: bool,
}

impl InstallPlan {
    /// Walidacja danych wejściowych (defense in depth: GUI waliduje, backend też).
    pub fn validate(&self) -> Result<()> {
        if let crate::disk_plan::Mode::Keep(selection) = &self.partitioning {
            selection.validate()?;
            if self.target_disk != selection.table.disk
                || self.test_mode
                || self.bootloader != Bootloader::Grub
            {
                return Err(BackendError::new(
                    "Niezgodny plan partycjonowania. Zachowanie partycji wymaga GRUB-a.",
                ));
            }
        }
        if !self.target_disk.is_absolute() {
            return Err(BackendError::new(
                "ścieżka dysku docelowego musi być bezwzględna",
            ));
        }
        if self.mountpoint == Path::new("/")
            || self
                .mountpoint
                .components()
                .any(|c| c == std::path::Component::ParentDir)
            || self
                .mountpoint
                .canonicalize()
                .is_ok_and(|p| p == Path::new("/"))
        {
            return Err(BackendError::new("punkt montowania celu nie może być /"));
        }
        if !self.mountpoint.is_absolute() {
            return Err(BackendError::new(
                "punkt montowania celu musi być bezwzględny",
            ));
        }
        if let Some(user) = &self.user {
            if let Err(reason) = validate_login(&user.login) {
                return Err(BackendError::new(reason));
            }
            if user.password.contains(['\n', '\r', '\0'])
                || user
                    .root_password
                    .as_deref()
                    .is_some_and(|s| s.contains(['\n', '\r', '\0']))
            {
                return Err(BackendError::new(
                    "hasło zawiera niedozwolony znak końca linii lub NUL",
                ));
            }
        } else if self.login != LoginMode::Prompt || !self.additional_packages.is_empty() {
            return Err(BackendError::new(
                "Konto i dodatkowe pakiety należą do pierwszego uruchomienia",
            ));
        }
        if self.hostname.is_empty()
            || !self
                .hostname
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
            || self.hostname.starts_with('-')
        {
            return Err(BackendError::new(format!(
                "nieprawidłowa nazwa hosta: {:?}",
                self.hostname
            )));
        }
        for value in [&self.locale, &self.keymap, &self.timezone] {
            if value.is_empty() || value.contains(['\n', '\r', '\0']) {
                return Err(BackendError::new(
                    "nieprawidłowe locale, klawiatura lub strefa czasowa",
                ));
            }
        }
        if Path::new(&self.timezone)
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
        {
            return Err(BackendError::new(
                "strefa czasowa musi być nazwą z zoneinfo",
            ));
        }
        validate_login_choice(&self.desktop, self.login).map_err(BackendError::new)?;
        for package in &self.additional_packages {
            validate_package_name(package).map_err(BackendError::new)?;
        }
        if !self.source_squashfs.is_absolute() {
            return Err(BackendError::new(
                "ścieżka squashfs źródłowego musi być bezwzględna",
            ));
        }
        Ok(())
    }
}

/// Reguła loginu jak w UI: `^[a-z_][a-z0-9_-]*$`, maks. 32 znaki, bez roota.
pub fn validate_login(login: &str) -> std::result::Result<(), String> {
    if login.is_empty() {
        return Err("login jest pusty".to_string());
    }
    if login.len() > 32 {
        return Err("login może mieć maksymalnie 32 znaki".to_string());
    }
    let mut chars = login.chars();
    let first = chars.next().unwrap_or(' ');
    if !(first.is_ascii_lowercase() || first == '_') {
        return Err(format!(
            "login {login:?} musi zaczynać się od małej litery a-z albo _"
        ));
    }
    if !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-') {
        return Err(format!(
            "login {login:?} może zawierać tylko małe litery, cyfry, _ i -"
        ));
    }
    match login {
        "root" | "admin" | "live" => Err(format!("login {login:?} jest zarezerwowany")),
        _ => Ok(()),
    }
}

/// Jedna skończona linia stdout/stderr procesu.
struct OutputLine {
    text: String,
    stderr: bool,
}

/// Opcje pojedynczej komendy.
#[derive(Default)]
pub struct RunOptions<'a> {
    pub timeout: Option<Duration>,
    /// Dane na stdin (np. skrypt sfdisk albo hasła chpasswd) — NIGDY nie logowane.
    pub input: Option<&'a [u8]>,
    /// Czy linie stdout mają trafiać do logu (stderr trafia zawsze).
    pub echo_stdout: bool,
    pub cwd: Option<&'a Path>,
}

/// Wynik komendy: przechwycony stdout (stderr poszedł do logu).
pub struct CmdOutput {
    pub stdout: String,
}

/// Kontekst przebiegu instalacji: log, strumień zdarzeń, anulowanie, montowania.
pub struct Ctx {
    tx: Option<Sender<InstallEvent>>,
    cancel: Arc<AtomicBool>,
    log_file: std::cell::RefCell<Option<File>>,
    /// Drugi plik dziennika (na celu, po zamontowaniu).
    target_log: std::cell::RefCell<Option<File>>,
    echo: bool,
    started: Instant,
    /// Zamontowane ścieżki w kolejności montowania (odmontowanie w odwrotnej).
    mounts: std::cell::RefCell<Vec<PathBuf>>,
    test_mode: bool,
}

impl Ctx {
    pub fn new(
        tx: Option<Sender<InstallEvent>>,
        cancel: Arc<AtomicBool>,
        log_path: Option<PathBuf>,
        echo: bool,
        test_mode: bool,
    ) -> Ctx {
        let mut log_file = None;
        if let Some(path) = log_path {
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            match OpenOptions::new().create(true).append(true).open(&path) {
                Ok(file) => log_file = Some(file),
                Err(error) => {
                    if echo {
                        eprintln!(
                            "fe-installer: nie mogę otworzyć logu {}: {error} (log tylko na stdout)",
                            path.display()
                        );
                    }
                }
            }
        }
        Ctx {
            tx,
            cancel,
            log_file: std::cell::RefCell::new(log_file),
            target_log: std::cell::RefCell::new(None),
            echo,
            started: Instant::now(),
            mounts: std::cell::RefCell::new(Vec::new()),
            test_mode,
        }
    }

    pub fn test_mode(&self) -> bool {
        self.test_mode
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    pub fn check_cancel(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(BackendError::cancelled())
        } else {
            Ok(())
        }
    }

    pub fn emit(&self, event: InstallEvent) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(event);
        }
    }

    /// Linia logu: do pliku (z czasem od startu) i do GUI (bez czasu).
    pub fn log(&self, message: &str) {
        if self.echo {
            // Ignorujemy błąd zapisu (np. zamknięta rura przy `| head`).
            let _ = writeln!(std::io::stdout(), "{message}");
        }
        let line = format!(
            "[{:>8.1}s] {message}\n",
            self.started.elapsed().as_secs_f64()
        );
        for file in [
            &mut *self.log_file.borrow_mut(),
            &mut *self.target_log.borrow_mut(),
        ]
        .into_iter()
        .flatten()
        {
            let _ = file.write_all(line.as_bytes());
            let _ = file.flush();
        }
        self.emit(InstallEvent::Log(message.to_string()));
    }

    /// Podpięcie drugiego dziennika na zamontowanym celu (po mountcie roota).
    pub fn attach_target_log(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        match OpenOptions::new().create(true).append(true).open(path) {
            Ok(file) => {
                *self.target_log.borrow_mut() = Some(file);
                self.log(&format!("Dziennik celu: {}", path.display()));
                Ok(())
            }
            Err(error) => {
                self.log(&format!(
                    "UWAGA: nie mogę otworzyć dziennika na celu {}: {error}",
                    path.display()
                ));
                Ok(())
            }
        }
    }

    /// Zamknięcie dziennika celu przed odmontowaniem (otwarty plik
    /// trzyma montowanie jako „busy”).
    pub fn close_target_log(&self) {
        *self.target_log.borrow_mut() = None;
    }

    /// Zapis znacznika kroku do dziennika (START/OK/FAIL) po stronie live i celu.
    pub fn journal_step(&self, step: InstallStep, status: &str, detail: &str) {
        let suffix = if detail.is_empty() {
            String::new()
        } else {
            format!(" ({detail})")
        };
        self.log(&format!(
            "== KROK {}/{} {}: {status}{suffix}",
            step.index() + 1,
            InstallStep::ALL.len(),
            step.name()
        ));
    }

    /// Montowanie z rejestracją do późniejszego odmontowania.
    pub fn mount(
        &self,
        source: &str,
        target: &Path,
        fstype: Option<&str>,
        options: &[&str],
    ) -> Result<()> {
        fs::create_dir_all(target)?;
        let mut args: Vec<String> = Vec::new();
        if let Some(fs_type) = fstype {
            args.push("-t".to_string());
            args.push(fs_type.to_string());
        }
        if !options.is_empty() {
            args.push("-o".to_string());
            args.push(options.join(","));
        }
        args.push(source.to_string());
        args.push(target.display().to_string());
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        run(self, "mount", &args)?;
        self.mounts.borrow_mut().push(target.to_path_buf());
        Ok(())
    }

    /// Bind-mount (chroot: /proc, /sys, /dev, /run).
    pub fn bind_mount(&self, source: &Path, target: &Path, recursive: bool) -> Result<()> {
        fs::create_dir_all(target)?;
        let flag = if recursive { "--rbind" } else { "--bind" };
        run(
            self,
            "mount",
            &[
                flag,
                &source.display().to_string(),
                &target.display().to_string(),
            ],
        )?;
        self.mounts.borrow_mut().push(target.to_path_buf());
        Ok(())
    }

    pub fn mounted_paths(&self) -> Vec<PathBuf> {
        self.mounts.borrow().clone()
    }

    /// Rekurencyjne odmontowanie drzewa (`umount -R`) dla bind-mountów
    /// z zagnieżdżonymi montowaniami (/dev, /run). Gdy coś trzyma montowanie,
    /// próbujemy leniwie (`umount -R -l`): instalacja jest już zakończona
    /// i zsynchronizowana, a odpina drzewo z przestrzeni nazw.
    pub fn umount_recursive(&self, target: &Path) -> Result<()> {
        let target_str = target.display().to_string();
        match run(self, "umount", &["-R", &target_str]) {
            Ok(_) => {
                self.mounts.borrow_mut().retain(|path| path != target);
                Ok(())
            }
            Err(error) => {
                self.log(&format!(
                    "UWAGA: umount -R {target_str} nie powiódł się ({error}); próbuję leniwie"
                ));
                match run(self, "umount", &["-R", "-l", &target_str]) {
                    Ok(_) => {
                        self.mounts.borrow_mut().retain(|path| path != target);
                        Ok(())
                    }
                    Err(lazy_error) => Err(BackendError::new(format!(
                        "{error}; leniwie też nie: {lazy_error}"
                    ))),
                }
            }
        }
    }

    /// Odmontowanie konkretnej ścieżki (usuwa ją z listy po sukcesie).
    pub fn umount_path(&self, target: &Path) -> Result<()> {
        match run(self, "umount", &[&target.display().to_string()]) {
            Ok(_) => {
                self.mounts.borrow_mut().retain(|path| path != target);
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    /// Odmontowanie wszystkiego w odwrotnej kolejności montowania.
    /// Próbuje wszystkie ścieżki, zwraca pierwszy błąd (jeśli był).
    pub fn umount_all(&self) -> Result<()> {
        let mut first_error = None;
        loop {
            let target = self.mounts.borrow().last().cloned();
            let Some(target) = target else { break };
            match run(self, "umount", &[&target.display().to_string()]) {
                Ok(_) => {
                    self.mounts.borrow_mut().pop();
                }
                Err(error) => {
                    self.log(&format!(
                        "UWAGA: nie udało się odmontować {}: {error}",
                        target.display()
                    ));
                    // Lazy unmount jako ostatnia deska ratunku (cel nie będzie używany).
                    match run(self, "umount", &["-l", &target.display().to_string()]) {
                        Ok(_) => {
                            self.log(&format!("UWAGA: {} odpięty leniwie", target.display()));
                        }
                        Err(lazy_error) => {
                            self.log(&format!(
                                "BŁĄD: leniwe odpięcie {} też się nie udało: {lazy_error}",
                                target.display()
                            ));
                            if first_error.is_none() {
                                first_error = Some(error);
                            }
                        }
                    }
                    self.mounts.borrow_mut().pop();
                }
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

/// Uruchomienie komendy z domyślnymi opcjami (stdout w logu).
pub fn run(ctx: &Ctx, program: &str, args: &[&str]) -> Result<CmdOutput> {
    run_with(
        ctx,
        program,
        args,
        RunOptions {
            echo_stdout: true,
            ..RunOptions::default()
        },
    )
}

/// Komenda z przechwyconym stdout (stdout NIE zaśmieca logu, stderr tak).
pub fn capture(ctx: &Ctx, program: &str, args: &[&str]) -> Result<CmdOutput> {
    run_with(ctx, program, args, RunOptions::default())
}

/// Komenda z limitem czasu.
pub fn run_timeout(
    ctx: &Ctx,
    program: &str,
    args: &[&str],
    timeout: Duration,
) -> Result<CmdOutput> {
    run_with(
        ctx,
        program,
        args,
        RunOptions {
            timeout: Some(timeout),
            echo_stdout: true,
            ..RunOptions::default()
        },
    )
}

/// Komenda z danymi na stdin (dane nie są logowane).
pub fn run_with_input(ctx: &Ctx, program: &str, args: &[&str], input: &[u8]) -> Result<CmdOutput> {
    run_with(
        ctx,
        program,
        args,
        RunOptions {
            input: Some(input),
            echo_stdout: true,
            ..RunOptions::default()
        },
    )
}

/// Domyślna ścieżka wyszukiwania, gdy proces nie ma PATH w środowisku
/// (np. bash jako PID 1 po switch_root bez eksportu PATH).
pub const DEFAULT_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

/// PATH procesu albo sensowna domyślna ścieżka.
pub fn search_path() -> std::ffi::OsString {
    match std::env::var_os("PATH") {
        Some(path) if !path.is_empty() => path,
        _ => std::ffi::OsString::from(DEFAULT_PATH),
    }
}

/// Czy program jest dostępny w PATH (albo ścieżka istnieje).
pub fn command_exists(program: &str) -> bool {
    if program.contains('/') {
        return Path::new(program).exists();
    }
    std::env::split_paths(&search_path()).any(|dir| dir.join(program).is_file())
}

/// Cytowanie argumentu do wyświetlenia w logu (tylko prezentacja).
fn display_arg(arg: &str) -> String {
    if arg.is_empty() {
        return "''".to_string();
    }
    if arg
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-_./=:,@+%".contains(c))
    {
        arg.to_string()
    } else {
        format!("'{}'", arg.replace('\'', "'\\''"))
    }
}

/// Komenda w formie czytelnej dla człowieka (bez sekretów — sekrety idą stdin).
pub fn display_command(program: &str, args: &[&str]) -> String {
    let mut text = program.to_string();
    for arg in args {
        text.push(' ');
        text.push_str(&display_arg(arg));
    }
    text
}

/// Właściwe wykonanie procesu: spawn, czytanie wyjścia na żywo, anulowanie,
/// limit czasu. Proces dostaje własną grupę procesów, żeby anulowanie
/// zabijało też jego dzieci (pacman → scriptlety, unsquashfs).
pub fn run_with(
    ctx: &Ctx,
    program: &str,
    args: &[&str],
    opts: RunOptions<'_>,
) -> Result<CmdOutput> {
    ctx.check_cancel()?;
    ctx.log(&format!("$ {}", display_command(program, args)));

    let mut command = Command::new(program);
    command.args(args);
    if let Some(dir) = opts.cwd {
        command.current_dir(dir);
    }
    command.env("PATH", search_path());
    command
        .stdin(if opts.input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Własna grupa procesów: kill(-pid) zabija też dzieci.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }

    let mut child = command.spawn().map_err(|error| {
        BackendError::new(format!("nie udało się uruchomić {program}: {error}"))
    })?;

    if let Some(input) = opts.input {
        if let Some(mut stdin) = child.stdin.take() {
            // Program może zakończyć czytanie wcześniej (EPIPE) — to nie błąd,
            // jeśli sam proces zakończy się sukcesem.
            if let Err(error) = stdin.write_all(input) {
                if error.kind() != std::io::ErrorKind::BrokenPipe {
                    return Err(error.into());
                }
            }
            // drop zamyka stdin (chpasswd kończy czytanie)
        }
    }

    let (line_tx, line_rx) = mpsc::sync_channel::<OutputLine>(256);
    let out_thread = child
        .stdout
        .take()
        .map(|stdout| spawn_reader(stdout, line_tx.clone(), false));
    let err_thread = child
        .stderr
        .take()
        .map(|stderr| spawn_reader(stderr, line_tx.clone(), true));
    drop(line_tx);

    let mut stdout = String::new();
    let handle_line = |line: OutputLine, stdout: &mut String| {
        if line.stderr {
            if !line.text.trim().is_empty() {
                ctx.log(&format!("! {}", line.text));
            }
        } else {
            if opts.echo_stdout && !line.text.trim().is_empty() {
                ctx.log(&line.text);
            }
            stdout.push_str(&line.text);
            stdout.push('\n');
        }
    };

    let started = Instant::now();
    let mut timed_out = false;
    let status: ExitStatus = loop {
        match line_rx.recv_timeout(Duration::from_millis(40)) {
            Ok(line) => handle_line(line, &mut stdout),
            Err(RecvTimeoutError::Timeout) => {}
            // Po zamknięciu obu rur recv_timeout wraca natychmiast.
            Err(RecvTimeoutError::Disconnected) => {
                if let Some(status) = child.try_wait()? {
                    break status;
                }
                thread::sleep(Duration::from_millis(40));
            }
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if ctx.is_cancelled() {
            ctx.log("!! anulowanie: zatrzymuję bieżący proces");
            kill_group(&mut child);
            let _ = child.wait();
            return Err(BackendError::cancelled());
        }
        if let Some(timeout) = opts.timeout {
            if started.elapsed() > timeout {
                timed_out = true;
                ctx.log(&format!(
                    "!! przekroczono limit czasu ({:.0} s): zatrzymuję {program}",
                    timeout.as_secs_f64()
                ));
                kill_group(&mut child);
                break child.wait()?;
            }
        }
    };

    // Dokończ czytanie linii, które już są w rurze (max 2 s; procesy-potomkowie
    // trzymające rurę nie mogą zawiesić instalatora).
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        match line_rx.recv_timeout(Duration::from_millis(50)) {
            Ok(line) => handle_line(line, &mut stdout),
            Err(RecvTimeoutError::Timeout) => {
                let readers_done = out_thread.as_ref().map(|h| h.is_finished()).unwrap_or(true)
                    && err_thread.as_ref().map(|h| h.is_finished()).unwrap_or(true);
                if readers_done {
                    break;
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    // Wątki-czytelnicy mogą jeszcze wisieć na rurze trzymanej przez potomka;
    // detach (drop JoinHandle) zamiast blokować instalator.
    drop(out_thread);
    drop(err_thread);

    if timed_out {
        return Err(BackendError::new(format!(
            "{program}: przekroczono limit czasu"
        )));
    }
    if !status.success() {
        return Err(BackendError::new(format!(
            "{program}: kod wyjścia {:?}",
            status.code()
        )));
    }
    Ok(CmdOutput { stdout })
}

/// Wątek czytający jedną rurę procesu (bajty → linie UTF-8 z utratą).
fn spawn_reader<R: Read + Send + 'static>(
    reader: R,
    tx: mpsc::SyncSender<OutputLine>,
    stderr: bool,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut reader = BufReader::new(reader);
        let mut raw = Vec::new();
        loop {
            raw.clear();
            match reader.read_until(b'\n', &mut raw) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let text = String::from_utf8_lossy(&raw)
                        .trim_end_matches(['\n', '\r'])
                        .to_string();
                    if tx.send(OutputLine { text, stderr }).is_err() {
                        break;
                    }
                }
            }
        }
    })
}

/// Zatrzymanie procesu razem z jego grupą: SIGTERM, po 2 s SIGKILL.
fn kill_group(child: &mut Child) {
    let pid = child.id();
    let target = format!("-{pid}");
    let _ = Command::new("kill")
        .args(["-TERM", "--", &target])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    for _ in 0..40 {
        match child.try_wait() {
            Ok(Some(_)) => return,
            _ => thread::sleep(Duration::from_millis(50)),
        }
    }
    let _ = Command::new("kill")
        .args(["-KILL", "--", &target])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = child.kill();
}

// ---------------------------------------------------------------------------
// Ochrona dysków
// ---------------------------------------------------------------------------

/// Nazwy dysków, których instalator NIGDY nie może tknąć: dysk z `/`,
/// z nośnikiem live (`/run/archiso`), z jakimkolwiek zamontowanym systemem
/// plików albo swapem. Zwraca nazwy bazowe (`sda`, `nvme0n1`, `vda`…).
fn protected_block_disks() -> Result<BTreeSet<String>> {
    let mounts = fs::read_to_string("/proc/mounts")?;
    let swaps = fs::read_to_string("/proc/swaps")?;
    let mut disks = BTreeSet::new();
    for line in mounts.lines().chain(swaps.lines().skip(1)) {
        let Some(source) = line.split_whitespace().next() else {
            continue;
        };
        if !source.starts_with("/dev/") {
            continue;
        }
        let device = PathBuf::from(unescape_mount(source));
        let base = base_disks_of(&device);
        // Loop z archiso może mieć plik na tmpfs. Nośnik bootmnt
        // sprawdzamy niezależnie jako osobne montowanie.
        if base.is_empty() && !source.starts_with("/dev/loop") {
            return Err(BackendError::new(format!(
                "nie można ustalić dysku dla {source} — odmawiam zapisu"
            )));
        }
        disks.extend(base);
    }
    Ok(disks)
}

/// Odwrotność escapowania `/proc/mounts` (`\040` = spacja itd.).
fn unescape_mount(field: &str) -> String {
    field
        .replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}

/// Dyski bazowe urządzenia blokowego: rozwiązuje partycje, dm/md/raid przez
/// `slaves`, a loop przez plik nośnika. Urządzenia nieblokowe → pusto.
pub fn base_disks_of(device: &Path) -> BTreeSet<String> {
    let mut result = BTreeSet::new();
    let Ok(meta) = fs::metadata(device) else {
        return result;
    };
    if !meta.file_type().is_block_device() {
        return result;
    }
    let rdev = meta.rdev();
    // Kodowanie dev_t w Linuksie (jak gnu_dev_major/minor).
    let major = (rdev >> 8) & 0xfff;
    let minor = (rdev & 0xff) | ((rdev >> 12) & 0xfff00);
    resolve_sysfs_device(&format!("{major}:{minor}"), &mut result);
    result
}

/// Rekurencyjne rozwiązanie `/sys/dev/block/<maj:min>` do nazw dysków.
fn resolve_sysfs_device(dev_id: &str, result: &mut BTreeSet<String>) {
    let Ok(link) = fs::read_link(format!("/sys/dev/block/{dev_id}")) else {
        return;
    };
    // NVMe nie musi mieć katalogu „block” w ścieżce. Ostatni człon
    // identyfikuje urządzenie, a rodzica partycji ustala resolve_block_name.
    if let Some(name) = sysfs_name(&link) {
        resolve_block_name(name, result, 0);
    }
}

fn sysfs_name(link: &Path) -> Option<&str> {
    link.file_name()?.to_str()
}

/// Nazwa urządzenia blokowego → dysk(i) bazowe.
fn resolve_block_name(name: &str, result: &mut BTreeSet<String>, depth: usize) {
    if depth > 8 {
        return;
    }
    // Loop: ochrona pliku nośnika (jeśli to urządzenie albo plik na dysku).
    if name.starts_with("loop") {
        if let Ok(backing) =
            fs::read_to_string(format!("/sys/class/block/{name}/loop/backing_file"))
        {
            let backing = backing.trim();
            let backing_path = if backing.starts_with('/') {
                PathBuf::from(backing)
            } else {
                PathBuf::from("/").join(backing)
            };
            if backing_path.to_string_lossy().starts_with("/dev/") {
                result.extend(base_disks_of(&backing_path));
            } else if let Some(disk) = disk_backing_path(&backing_path) {
                result.insert(disk);
            }
        }
        return;
    }
    // dm/md/raid: zejdź po slaves.
    let slaves_dir = format!("/sys/class/block/{name}/slaves");
    let mut had_slave = false;
    if let Ok(entries) = fs::read_dir(&slaves_dir) {
        for entry in entries.flatten() {
            had_slave = true;
            resolve_block_name(&entry.file_name().to_string_lossy(), result, depth + 1);
        }
    }
    if had_slave {
        return;
    }
    // Partycja ma plik `partition`; dysk nadrzędny to katalog wyżej w sysfs.
    if Path::new(&format!("/sys/class/block/{name}/partition")).exists() {
        if let Ok(link) = fs::read_link(format!("/sys/class/block/{name}")) {
            if let Some(parent) = link.parent() {
                if let Some(disk) = parent.file_name() {
                    resolve_block_name(&disk.to_string_lossy(), result, depth + 1);
                    return;
                }
            }
        }
        return;
    }
    // Cały dysk (albo loop bez nośnika) — zapamiętaj nazwę.
    result.insert(name.to_string());
}

/// Dysk, na którym leży plik `path` (po najdłuższym dopasowaniu mountpointu).
fn disk_backing_path(path: &Path) -> Option<String> {
    let canonical = fs::canonicalize(path).ok()?;
    let text = fs::read_to_string("/proc/mounts").ok()?;
    let mut best: Option<(usize, PathBuf)> = None;
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let source = fields.next().unwrap_or("");
        let target = unescape_mount(fields.next().unwrap_or(""));
        if !source.starts_with("/dev/") || !canonical.starts_with(&target) {
            continue;
        }
        let len = target.len();
        if best
            .as_ref()
            .map(|(best_len, _)| len > *best_len)
            .unwrap_or(true)
        {
            best = Some((len, PathBuf::from(unescape_mount(source))));
        }
    }
    let (_, device) = best?;
    base_disks_of(&device).into_iter().next()
}

/// Walidacja celu przed jakimkolwiek zapisem: to naprawdę wybrany dysk?
/// - blokowy: musi być całym dyskiem (nie partycją), widocznym w `/sys/block`,
///   i nie może być dyskiem chronionym (system live, `/`, swap, zamontowany),
/// - plik: tylko w trybie testowym, musi być zwykłym plikiem-obrazem.
pub fn assert_target_safe(target: &Path, test_mode: bool) -> Result<()> {
    let meta = fs::symlink_metadata(target).map_err(|error| {
        BackendError::new(format!("cel {} niedostępny: {error}", target.display()))
    })?;
    if meta.file_type().is_symlink() {
        return Err(BackendError::new(format!(
            "cel {} jest symlinkiem — podaj prawdziwą ścieżkę urządzenia",
            target.display()
        )));
    }
    if meta.is_file() {
        if !test_mode {
            return Err(BackendError::new(format!(
                "cel {} jest plikiem, a nie dyskiem (pliki dozwolone tylko w trybie testowym)",
                target.display()
            )));
        }
        if meta.nlink() != 1 {
            return Err(BackendError::new("obraz ma więcej niż jedno dowiązanie"));
        }
        if is_path_mounted(target)? {
            return Err(BackendError::new(format!(
                "obraz {} jest zamontowany — odmontuj go przed testem",
                target.display()
            )));
        }
        return Ok(());
    }
    if !meta.file_type().is_block_device() {
        return Err(BackendError::new(format!(
            "cel {} nie jest urządzeniem blokowym",
            target.display()
        )));
    }

    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    if Path::new(&format!("/sys/class/block/{name}/partition")).exists() {
        return Err(BackendError::new(format!(
            "cel {name} jest partycją, a nie całym dyskiem"
        )));
    }
    if !Path::new(&format!("/sys/block/{name}")).exists() {
        return Err(BackendError::new(format!(
            "cel {name} nie jest całym dyskiem widzianym w /sys/block"
        )));
    }
    if test_mode {
        // Tryb testowy nadawany wyłącznie po podłączeniu zwykłego pliku.
        if name.starts_with("loop")
            && target == Path::new("/dev").join(&name)
            && fs::read_to_string(format!("/sys/block/{name}/loop/backing_file")).is_ok()
        {
            return Ok(());
        }
        return Err(BackendError::new(
            "nieprawidłowe urządzenie obrazu testowego",
        ));
    }
    if name.starts_with("loop")
        || name.starts_with("ram")
        || name.starts_with("zram")
        || name.starts_with("dm-")
    {
        return Err(BackendError::new(format!(
            "cel {name} nie jest dyskiem fizycznym"
        )));
    }
    let protected = protected_block_disks()?;
    let target_disks = base_disks_of(target);
    if target != Path::new("/dev").join(&name)
        || target_disks.is_empty()
        || fs::read_to_string(format!("/sys/block/{name}/ro"))?.trim() != "0"
    {
        return Err(BackendError::new(format!(
            "nie można potwierdzić dysku {name} do zapisu"
        )));
    }
    check_protected(&target_disks, &protected)
}

fn check_protected(target_disks: &BTreeSet<String>, protected: &BTreeSet<String>) -> Result<()> {
    for disk in target_disks {
        if protected.contains(disk) {
            return Err(BackendError::new(format!(
                "dysk {disk} zawiera działający system, nośnik live albo swap — odmawiam zapisu"
            )));
        }
    }
    Ok(())
}

fn is_path_mounted(path: &Path) -> Result<bool> {
    let canonical = fs::canonicalize(path)?;
    Ok(fs::read_to_string("/proc/mounts")?.lines().any(|line| {
        line.split_whitespace()
            .nth(1)
            .is_some_and(|target| canonical == Path::new(&unescape_mount(target)))
    }))
}

/// Opis dysku do potwierdzenia w GUI/CLI (ścieżka, rozmiar, model, serial).
pub fn describe_disk(target: &Path) -> String {
    if let Some(name) = target.file_name().map(|n| n.to_string_lossy().to_string()) {
        let base = Path::new("/sys/block").join(&name);
        if base.exists() {
            let size = fs::read_to_string(base.join("size"))
                .ok()
                .and_then(|text| text.trim().parse::<u64>().ok())
                .map(|sectors| bytes_human(sectors * 512))
                .unwrap_or_else(|| "?".to_string());
            let model = fs::read_to_string(base.join("device/model"))
                .map(|text| text.trim().to_string())
                .unwrap_or_default();
            let serial = fs::read_to_string(base.join("device/serial"))
                .map(|text| text.trim().to_string())
                .unwrap_or_default();
            let mut text = format!("{} ({size}", target.display());
            if !model.is_empty() {
                text.push_str(&format!(", model: {model}"));
            }
            if !serial.is_empty() {
                text.push_str(&format!(", serial: {serial}"));
            }
            text.push(')');
            return text;
        }
    }
    match fs::metadata(target) {
        Ok(meta) if meta.is_file() => format!(
            "{} (obraz-plik, {}, tryb testowy)",
            target.display(),
            bytes_human(meta.len())
        ),
        _ => target.display().to_string(),
    }
}

pub fn bytes_human(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

// ---------------------------------------------------------------------------
// Orkiestracja
// ---------------------------------------------------------------------------

/// Pełna instalacja wg planu. Wołane w wątku roboczym (GUI) albo z CLI.
/// Sukces = cel odmontowany; reboot robi `reboot::finish` tylko na żądanie.
pub fn run_install(plan: &InstallPlan, ctx: &Ctx) -> Result<()> {
    plan.validate()?;
    log_plan(plan, ctx);
    preflight(plan, ctx)?;
    if !plan.test_mode {
        return install_to_device(plan, ctx);
    }
    // Zwykły plik po zmianie GPT nie tworzy urządzeń partycji.
    // Testujemy zawsze przez osobny loop z odczytem tablicy partycji.
    let image = plan
        .target_disk
        .to_str()
        .ok_or_else(|| BackendError::new("nieprawidłowa ścieżka obrazu"))?;
    if !capture(ctx, "losetup", &["-j", image])?
        .stdout
        .trim()
        .is_empty()
    {
        return Err(BackendError::new("obraz jest już używany przez losetup"));
    }
    let output = Command::new("losetup")
        .args(["--find", "--show", "--partscan", image])
        .output()?;
    if !output.status.success() {
        return Err(BackendError::new(format!(
            "losetup: {}",
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    let device = String::from_utf8_lossy(&output.stdout);
    let mut mapped = plan.clone();
    mapped.target_disk = PathBuf::from(device.trim());
    let result = install_to_device(&mapped, ctx);
    // Odpięcie również po anulowaniu. Przy aktywnym montowaniu jądro
    // zwolni urządzenie dopiero po odmontowaniu przez administratora.
    let detach = Command::new("losetup")
        .arg("-d")
        .arg(&mapped.target_disk)
        .status();
    result?;
    if !detach?.success() {
        return Err(BackendError::new("nie udało się odłączyć obrazu testowego"));
    }
    Ok(())
}

fn install_to_device(plan: &InstallPlan, ctx: &Ctx) -> Result<()> {
    let layout = run_step(ctx, InstallStep::Prepare, || {
        let layout = crate::partitioning::prepare_disk(ctx, plan)?;
        crate::btrfs_subvolumes::setup(ctx, plan, &layout)?;
        Ok(layout)
    })?;
    // Od tego momentu dziennik idzie też na cel (diagnostyka po fakcie).
    ctx.attach_target_log(&plan.mountpoint.join("var/log/fern-install.log"))?;

    run_step(ctx, InstallStep::Copy, || {
        crate::system_copy::copy_root(ctx, plan)?;
        crate::system_copy::clean_live_traces(ctx, plan)
    })?;

    run_step(ctx, InstallStep::Configure, || {
        crate::fstab_generator::write_fstab(ctx, plan, &layout)?;
        crate::user_setup::configure(ctx, plan)
    })?;

    run_step(ctx, InstallStep::Desktop, || {
        crate::system_copy::install_desktop_packages(ctx, plan)?;
        // Po pakietach DE wiadomo, czy greeter środowiska faktycznie jest
        // w celu; dopiero teraz domykamy greetd/DM (dokładnie jeden greeter).
        crate::user_setup::finalize_login(ctx, plan)
    })?;

    run_step(ctx, InstallStep::Initramfs, || {
        crate::system_copy::build_initramfs(ctx, plan)
    })?;

    run_step(ctx, InstallStep::Bootloader, || {
        crate::bootloader::install(ctx, plan, &layout)
    })?;

    run_step(ctx, InstallStep::SaveLog, || {
        save_log_to_target(ctx, plan)?;
        verify_installation(ctx, plan, &layout)?;
        crate::user_setup::mark_setup_done(plan)
    })?;

    crate::reboot::finish(ctx, plan)
}

/// Wykonanie jednego kroku z raportowaniem START/OK/FAIL i postępu.
fn run_step<T>(ctx: &Ctx, step: InstallStep, body: impl FnOnce() -> Result<T>) -> Result<T> {
    ctx.check_cancel()?;
    ctx.emit(InstallEvent::StepStarted(step));
    ctx.journal_step(step, "START", "");
    match body() {
        Ok(value) => {
            ctx.journal_step(step, "OK", "");
            ctx.emit(InstallEvent::StepFinished { step, ok: true });
            let done = step.index() + 1;
            ctx.emit(InstallEvent::Progress(
                done as f64 / InstallStep::ALL.len() as f64,
            ));
            Ok(value)
        }
        Err(error) => {
            if error.is_cancelled() {
                ctx.log("Instalacja anulowana przez użytkownika.");
            }
            ctx.journal_step(step, "FAIL", &error.message);
            ctx.emit(InstallEvent::StepFinished { step, ok: false });
            Err(error)
        }
    }
}

/// Nagłówek dziennika: podsumowanie planu BEZ sekretów.
fn log_plan(plan: &InstallPlan, ctx: &Ctx) {
    ctx.log("==== FE Installer: backend instalacji (12b) ====");
    ctx.log(&format!("Cel: {}", describe_disk(&plan.target_disk)));
    ctx.log(&format!("Tryb testowy: {}", plan.test_mode));
    ctx.log(&format!("Bootloader: {}", plan.bootloader.label()));
    ctx.log(&format!("Środowisko: {}", plan.desktop));
    ctx.log(&format!("Logowanie: {}", plan.login.label()));
    if plan.additional_packages.is_empty() {
        ctx.log("Dodatkowe programy: brak");
    } else {
        ctx.log(&format!(
            "Dodatkowe programy: {}",
            plan.additional_packages.join(" ")
        ));
    }
    if let Some(user) = &plan.user {
        ctx.log(&format!("Użytkownik: {}", user.login));
    }
    ctx.log(&format!("Hostname: {}", plan.hostname));
    ctx.log(&format!(
        "Locale: {} (klawiatura: {})",
        plan.locale, plan.keymap
    ));
    ctx.log(&format!("Strefa czasowa: {}", plan.timezone));
    ctx.log(&format!(
        "Źródło systemu: {}",
        plan.source_squashfs.display()
    ));
}

/// Sprawdzenia przed pierwszym zapisem destrukcyjnym: cel, źródło, narzędzia,
/// sieć (gdy DE wymaga pakietów). Błąd sieci jest odwracalny i blokuje wymazanie.
fn preflight(plan: &InstallPlan, ctx: &Ctx) -> Result<()> {
    ctx.log("== Preflight ==");
    assert_target_safe(&plan.target_disk, plan.test_mode)?;
    if !Path::new("/usr/share/zoneinfo")
        .join(&plan.timezone)
        .is_file()
    {
        return Err(BackendError::new(format!(
            "nieznana strefa czasowa {}",
            plan.timezone
        )));
    }
    if !plan.source_squashfs.is_file() {
        return Err(BackendError::new(format!(
            "brak squashfs źródłowego {} — to nie wygląda na system live",
            plan.source_squashfs.display()
        )));
    }

    let mut required: Vec<&str> = vec![
        "wipefs",
        "mount",
        "umount",
        "blkid",
        "unsquashfs",
        "chroot",
        "sync",
        "mkinitcpio",
    ];
    if plan.test_mode {
        required.push("losetup");
    }
    if matches!(plan.partitioning, crate::disk_plan::Mode::Keep(_)) {
        required.extend(["sfdisk", "df"]);
    }
    required.push("mkfs.vfat");
    required.push("mkfs.btrfs");
    required.push("btrfs");
    if command_exists("sgdisk") {
        ctx.log("Partycjonowanie: sgdisk");
    } else if command_exists("sfdisk") {
        ctx.log("Partycjonowanie: sfdisk (sgdisk niedostępny)");
        required.push("sfdisk");
    } else {
        return Err(BackendError::new(
            "brak narzędzia partycjonowania: zainstaluj gdisk (sgdisk) albo util-linux (sfdisk)",
        ));
    }
    match plan.bootloader {
        Bootloader::Grub => {
            required.push("grub-install");
            required.push("grub-mkconfig");
        }
        Bootloader::Triboot => {
            if cfg!(target_arch = "aarch64") {
                return Err(BackendError::new(
                    "Na AArch64 wybierz GRUB. Triboot wymaga x86_64.",
                ));
            }
            if !plan.triboot_efi_source.exists() {
                return Err(BackendError::new(format!(
                    "brak binarki triboota {} (pakiet triboot nie jest zainstalowany?)",
                    plan.triboot_efi_source.display()
                )));
            }
        }
    }
    if !plan.packages.is_empty() || !plan.additional_packages.is_empty() {
        required.push("pacman");
        if !network_available() {
            return Err(BackendError::reversible(
                "brak połączenia z siecią, a wybrane środowisko/programy wymagają pobrania pakietów",
            ));
        }
    }
    for tool in required {
        if !command_exists(tool) {
            return Err(BackendError::new(format!(
                "brak wymaganego narzędzia: {tool}"
            )));
        }
    }
    ctx.log("Preflight: OK");
    Ok(())
}

/// Czy jest jakikolwiek interfejs sieciowy ze stanem `up` (poza `lo`).
fn network_available() -> bool {
    let Ok(entries) = fs::read_dir("/sys/class/net") else {
        return false;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name == "lo" {
            continue;
        }
        let state = fs::read_to_string(entry.path().join("operstate")).unwrap_or_default();
        if state.trim() == "up" {
            return true;
        }
    }
    false
}

/// Kopia dziennika live na cel (`/var/log/fern-install.log`).
fn save_log_to_target(ctx: &Ctx, plan: &InstallPlan) -> Result<()> {
    let target_log = plan.mountpoint.join("var/log/fern-install.log");
    let live_log = &plan.log_path;
    if let Some(parent) = target_log.parent() {
        fs::create_dir_all(parent)?;
    }
    if live_log.exists() {
        fs::copy(live_log, &target_log)?;
        ctx.log(&format!("Kopia logu na cel: {}", target_log.display()));
    } else {
        ctx.log("UWAGA: brak pliku logu live do skopiowania");
    }
    Ok(())
}

/// Końcowa weryfikacja po faktach: fstab, użytkownik, subwoluminy, bootloader.
fn verify_installation(
    ctx: &Ctx,
    plan: &InstallPlan,
    layout: &crate::partitioning::DiskLayout,
) -> Result<()> {
    let target = &plan.mountpoint;
    ctx.log("== Weryfikacja instalacji ==");
    let fstab = fs::read_to_string(target.join("etc/fstab"))
        .map_err(|error| BackendError::new(format!("brak /etc/fstab na celu: {error}")))?;
    for subvol in crate::btrfs_subvolumes::SUBVOLUMES {
        if !fstab.contains(&format!("subvol={}", subvol.0)) {
            return Err(BackendError::new(format!(
                "fstab nie zawiera subwolumenu {}",
                subvol.0
            )));
        }
    }
    if !fstab.contains("UUID=") {
        return Err(BackendError::new("fstab bez UUID"));
    }
    let shadow = fs::read_to_string(target.join("etc/shadow"))
        .map_err(|error| BackendError::new(format!("brak /etc/shadow na celu: {error}")))?;
    if let Some(user) = &plan.user {
        if !shadow
            .lines()
            .any(|line| line.starts_with(&format!("{}:", user.login)))
        {
            return Err(BackendError::new(format!(
                "użytkownik {} nie istnieje w /etc/shadow",
                user.login
            )));
        }
    } else {
        if !shadow
            .lines()
            .any(|l| l.starts_with("root:!") || l.starts_with("root:*"))
        {
            return Err(BackendError::new("Konto root nie jest zablokowane"));
        }
        for required in [
            "usr/bin/fern-setup",
            "usr/local/bin/fern-firstboot",
            "usr/bin/cage",
            "usr/lib/fern/services/firstboot-setup.toml",
        ] {
            if !target.join(required).is_file() {
                return Err(BackendError::new(format!("Brak {required}")));
            }
        }
    }
    let passwd = fs::read_to_string(target.join("etc/passwd")).unwrap_or_default();
    if passwd.lines().any(|line| line.starts_with("live:")) {
        return Err(BackendError::new(
            "w celu został użytkownik live z nośnika instalacyjnego",
        ));
    }
    if target.join("etc/sudoers.d/live").exists() {
        return Err(BackendError::new(
            "w celu został /etc/sudoers.d/live z nośnika instalacyjnego",
        ));
    }
    if target.join("etc/machine-id").exists() {
        return Err(BackendError::new(
            "w celu został /etc/machine-id (Trinit ma go wygenerować przy pierwszym boocie)",
        ));
    }
    // Układ subwoluminów i quota faktycznie na dysku (nie tylko w fstab).
    let subvolumes = crate::btrfs_subvolumes::list_subvolumes(ctx, target)?;
    for (name, _) in crate::btrfs_subvolumes::SUBVOLUMES {
        if !subvolumes.iter().any(|subvol| subvol == name) {
            return Err(BackendError::new(format!(
                "brak subwolumenu {name} na dysku (jest: {subvolumes:?})"
            )));
        }
    }
    if !crate::btrfs_subvolumes::quota_enabled(ctx, target) {
        return Err(BackendError::new("quota btrfs nie jest włączona"));
    }
    crate::bootloader::verify(ctx, plan)?;
    ctx.log(&format!(
        "Weryfikacja: OK (dysk: {})",
        layout.disk.display()
    ));
    Ok(())
}

// ---------------------------------------------------------------------------
// Pomocnicze
// ---------------------------------------------------------------------------

/// Utworzenie katalogu-punktu montowania, jeśli nie istnieje.
pub fn ensure_dir(path: &Path) -> Result<()> {
    fs::create_dir_all(path).map_err(BackendError::from)
}

/// Usunięcie pliku, jeśli istnieje (bez błędu).
pub fn remove_file_if_exists(path: &Path) {
    if path.exists() || path.symlink_metadata().is_ok() {
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
pub fn temp_dir_for_tests(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("fe-installer-test-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_validation() {
        assert!(validate_login("jan").is_ok());
        assert!(validate_login("jan-kowalski").is_ok());
        assert!(validate_login("_user_1").is_ok());
        assert!(validate_login("Jan").is_err());
        assert!(validate_login("1jan").is_err());
        assert!(validate_login("root").is_err());
        assert!(validate_login("").is_err());
        assert!(validate_login(&"a".repeat(33)).is_err());
    }

    #[test]
    fn timeout_dziala_takze_przy_ciaglym_wypisywaniu() {
        let ctx = Ctx::new(None, Arc::new(AtomicBool::new(false)), None, false, true);
        let result = run_timeout(
            &ctx,
            "/usr/bin/python3",
            &[
                "-c",
                "import time; end=time.monotonic()+2\nwhile time.monotonic()<end: print(1)",
            ],
            Duration::from_millis(120),
        );
        assert!(result
            .err()
            .is_some_and(|e| e.message.contains("limit czasu")));
    }

    #[test]
    fn human_bytes() {
        assert_eq!(bytes_human(512), "512 B");
        assert_eq!(bytes_human(1024), "1.0 KiB");
        assert_eq!(bytes_human(8 * 1024 * 1024 * 1024), "8.0 GiB");
    }

    #[test]
    fn display_command_quotes_spaces() {
        let text = display_command("mkfs.btrfs", &["-L", "FERN ROOT", "/dev/vdb2"]);
        assert_eq!(text, "mkfs.btrfs -L 'FERN ROOT' /dev/vdb2");
    }

    #[test]
    fn plan_validation_rejects_bad_input() {
        let base = InstallPlan {
            partitioning: crate::disk_plan::Mode::Erase,
            target_disk: PathBuf::from("/dev/vdb"),
            bootloader: Bootloader::Grub,
            user: Some(UserPlan {
                login: "jan".to_string(),
                fullname: "Jan".to_string(),
                password: String::new(),
                root_password: None,
            }),
            hostname: "fern-linux".to_string(),
            locale: "pl_PL.UTF-8".to_string(),
            keymap: "pl".to_string(),
            timezone: "Europe/Warsaw".to_string(),
            desktop: "labwc".to_string(),
            packages: Vec::new(),
            login: LoginMode::Autologin,
            additional_packages: Vec::new(),
            source_squashfs: PathBuf::from("/run/archiso/bootmnt/fern/x86_64/airootfs.sfs"),
            mountpoint: PathBuf::from("/mnt/fe"),
            log_path: PathBuf::from("/var/log/fe-installer.log"),
            triboot_efi_source: PathBuf::from("/usr/share/triboot/tribootx64.efi"),
            test_mode: false,
            reboot_after: false,
        };
        assert!(base.validate().is_ok());
        let mut gui = base.clone();
        gui.user = None;
        assert!(gui.validate().is_err());
        gui.login = LoginMode::Prompt;
        assert!(gui.validate().is_ok());
        gui.additional_packages.push("htop".into());
        assert!(gui.validate().is_err());
        let mut bad = base.clone();
        bad.user.as_mut().unwrap().login = "Root".to_string();
        assert!(bad.validate().is_err());
        let mut bad = base.clone();
        bad.mountpoint = PathBuf::from("/");
        assert!(bad.validate().is_err());
        bad.mountpoint = PathBuf::from("/mnt/..");
        assert!(bad.validate().is_err());
        let mut bad = base.clone();
        bad.user.as_mut().unwrap().password = "ok\nroot:inne".into();
        assert!(bad.validate().is_err());
        for tz in ["/etc/passwd", "../UTC", ""] {
            let mut bad = base.clone();
            bad.timezone = tz.into();
            assert!(bad.validate().is_err());
        }
        let mut bad = base.clone();
        bad.keymap = "us\nKEYMAP=pl".into();
        assert!(bad.validate().is_err());
        let mut bad = base;
        bad.hostname = "zła nazwa".to_string();
        assert!(bad.validate().is_err());
    }

    #[test]
    fn login_mode_parse_roundtrip() {
        for mode in LoginMode::ALL {
            assert_eq!(LoginMode::parse(mode.as_str()), Some(mode));
        }
        assert_eq!(LoginMode::parse("root"), None);
        assert_eq!(LoginMode::parse(""), None);
        assert_eq!(LoginMode::default(), LoginMode::Autologin);
    }

    #[test]
    fn login_choice_matches_desktop_profile() {
        // Greeter środowiska tylko tam, gdzie jest w profilu DE.
        assert!(validate_login_choice("kde", LoginMode::Sddm).is_ok());
        assert!(validate_login_choice("gnome", LoginMode::Gdm).is_ok());
        assert!(validate_login_choice("xfce", LoginMode::Lightdm).is_ok());
        assert!(validate_login_choice("kde", LoginMode::Gdm).is_err());
        assert!(validate_login_choice("labwc", LoginMode::Sddm).is_err());
        // Autologin i prompt działają wszędzie (terminal ignoruje je później).
        for desktop in ["labwc", "kde", "gnome", "xfce", "terminal"] {
            assert!(validate_login_choice(desktop, LoginMode::Autologin).is_ok());
            assert!(validate_login_choice(desktop, LoginMode::Prompt).is_ok());
        }
        assert!(validate_login_choice("terminal", LoginMode::Lightdm).is_err());
        assert_eq!(de_default_login("kde"), Some(LoginMode::Sddm));
        assert_eq!(de_default_login("labwc"), None);
    }

    #[test]
    fn package_list_parsing_and_validation() {
        assert_eq!(
            parse_package_list("firefox, git,htop").unwrap(),
            vec!["firefox", "git", "htop"]
        );
        // Duplikaty i puste wpisy są pomijane.
        assert_eq!(parse_package_list("git,git,, ").unwrap(), vec!["git"]);
        assert_eq!(parse_package_list("").unwrap(), Vec::<String>::new());
        assert!(parse_package_list("firefox, zły pakiet").is_err());
        assert!(parse_package_list("-rf").is_err());
        assert!(parse_package_list("a/b").is_err());
        assert!(validate_package_name("libreoffice-fresh").is_ok());
        assert!(validate_package_name("gtk4").is_ok());
        assert!(validate_package_name("Firefox").is_err());
    }

    #[test]
    fn target_safety_rejects_root_disk() {
        // Także w kontenerze, w którym / jest overlay, a /dev jest filtrowane.
        let protected = BTreeSet::from(["nvme0n1".to_string(), "vda".to_string()]);
        assert!(check_protected(&BTreeSet::from(["nvme0n1".into()]), &protected).is_err());
        assert!(check_protected(&BTreeSet::from(["vdb".into()]), &protected).is_ok());
        assert_eq!(
            sysfs_name(Path::new("../../devices/pci/nvme/nvme0/nvme0n1/nvme0n1p3")),
            Some("nvme0n1p3")
        );
        assert_eq!(
            sysfs_name(Path::new("../../devices/virtio/block/vda/vda2")),
            Some("vda2")
        );
        assert_eq!(
            sysfs_name(Path::new("../../devices/virtual/block/dm-0")),
            Some("dm-0")
        );
    }

    #[test]
    fn user_plan_debug_hides_password() {
        let user = UserPlan {
            login: "jan".to_string(),
            password: "tajne-hasło".to_string(),
            root_password: Some("inne".to_string()),
            ..UserPlan::default()
        };
        let text = format!("{user:?}");
        assert!(!text.contains("tajne-hasło"));
        assert!(!text.contains("inne"));
    }
}
