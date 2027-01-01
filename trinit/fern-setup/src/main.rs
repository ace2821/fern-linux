//! fern-setup: konfiguracja pierwszego bootu po instalacji Fern Linux.
//!
//! Uruchamiany przez usługę oneshot przed ekranem logowania. Kreator tworzy konto użytkownika, konfiguruje logowanie,
//! instaluje wybrane pakiety, aktualizuje system (migawka Triboot przez
//! hook `fpkg`) i zapisuje marker ukończenia. Wszystkie kroki są idempotentne.

mod gui;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Marker ukończenia setupu (atomowo: tmp + rename).
pub const MARKER_PATH: &str = "/var/lib/fern/setup.done";
/// Konfiguracja SDDM (greeter domyślny).
pub const SDDM_CONF: &str = "/etc/sddm.conf.d/fern.conf";
/// Konfiguracja greetd (fallback / opcja).
pub const GREETD_CONF: &str = "/etc/greetd/config.toml";

/// Sposób logowania wybrany w setupie.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginChoice {
    /// SDDM jako greeter (domyślnie, bez autologinu).
    Sddm,
    /// greetd + tuigreet.
    Greetd,
    /// Automatyczne wejście do pulpitu.
    Autologin,
}

impl LoginChoice {
    pub fn as_str(self) -> &'static str {
        match self {
            LoginChoice::Sddm => "sddm",
            LoginChoice::Greetd => "greetd",
            LoginChoice::Autologin => "autologin",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "sddm" => Some(LoginChoice::Sddm),
            "greetd" => Some(LoginChoice::Greetd),
            "autologin" => Some(LoginChoice::Autologin),
            _ => None,
        }
    }
}

/// Plan setupu zebrany z CLI (później z GUI).
#[derive(Debug, Clone)]
pub struct SetupPlan {
    pub user: String,
    pub password: String,
    pub root_password: Option<String>,
    pub login: LoginChoice,
    /// Profil DE: `labwc`, `plasma`, …
    pub desktop: String,
    /// Pakiety z oficjalnych repo.
    pub packages: Vec<String>,
    /// Pakiety z AUR (instalowane przez paru jako użytkownik).
    pub aur_packages: Vec<String>,
    /// Czy wykonać aktualizację systemu (`fpkg -Syu`).
    pub update: bool,
    /// Czy po setupie uruchomić sesję pulpitu.
    pub start_session: bool,
    pub marker: PathBuf,
    pub dry_run: bool,
}

impl SetupPlan {
    /// Parsuje argumenty CLI (bez nazwy programu).
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut plan = SetupPlan {
            user: String::new(),
            password: String::new(),
            root_password: None,
            login: LoginChoice::Sddm,
            desktop: "labwc".to_string(),
            packages: Vec::new(),
            aur_packages: Vec::new(),
            update: false,
            start_session: false,
            marker: PathBuf::from(MARKER_PATH),
            dry_run: false,
        };
        let mut iter = args.iter();
        while let Some(arg) = iter.next() {
            let mut value = || {
                iter.next()
                    .cloned()
                    .ok_or_else(|| format!("brak wartości dla {arg}"))
            };
            match arg.as_str() {
                "--user" => plan.user = value()?,
                "--password" => plan.password = value()?,
                "--root-password" => plan.root_password = Some(value()?),
                "--login" => {
                    let raw = value()?;
                    plan.login = LoginChoice::parse(&raw)
                        .ok_or_else(|| format!("nieznany login: {raw} (sddm|greetd|autologin)"))?;
                }
                "--desktop" => plan.desktop = value()?,
                "--packages" => plan.packages = split_list(&value()?),
                "--aur" => plan.aur_packages = split_list(&value()?),
                "--marker" => plan.marker = PathBuf::from(value()?),
                "--update" => plan.update = true,
                "--start-session" => plan.start_session = true,
                "--dry-run" => plan.dry_run = true,
                _ => return Err(format!("nieznany argument: {arg}")),
            }
        }
        plan.validate()?;
        Ok(plan)
    }

    /// Walidacja przed wykonaniem (defense in depth).
    pub fn validate(&self) -> Result<(), String> {
        validate_login(&self.user)?;
        if self.password.contains(['\n', '\r', '\0'])
            || self
                .root_password
                .as_deref()
                .is_some_and(|s| s.contains(['\n', '\r', '\0']))
        {
            return Err("hasło zawiera niedozwolony znak końca linii lub NUL".to_string());
        }
        if self.password.is_empty() && !self.dry_run {
            return Err("puste hasło użytkownika".to_string());
        }
        for package in self.packages.iter().chain(self.aur_packages.iter()) {
            if package.is_empty()
                || package.starts_with('-')
                || !package.chars().all(|ch| {
                    ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '+' | '@')
                })
            {
                return Err(format!("nieprawidłowa nazwa pakietu: {package:?}"));
            }
        }
        Ok(())
    }
}

/// Reguła loginu jak w instalatorze: `^[a-z_][a-z0-9_-]*$`, maks. 32, nie root.
pub fn validate_login(login: &str) -> Result<(), String> {
    let mut chars = login.chars();
    let Some(first) = chars.next() else {
        return Err("pusty login".to_string());
    };
    if !(first.is_ascii_lowercase() || first == '_') {
        return Err(format!(
            "login musi zaczynać się od małej litery lub _: {login:?}"
        ));
    }
    if login.len() > 32 {
        return Err(format!("login za długi (maks. 32): {login:?}"));
    }
    if !chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-' || ch == '_') {
        return Err(format!("niedozwolone znaki w loginie: {login:?}"));
    }
    if matches!(login, "root" | "live" | "admin") {
        return Err(format!("Nazwa {login} jest zarezerwowana."));
    }
    Ok(())
}

/// Dzieli listę po przecinku, przycina i usuwa puste pozycje.
pub fn split_list(text: &str) -> Vec<String> {
    text.split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect()
}

/// Komenda sesji pulpitu dla profilu DE.
pub fn session_command(desktop: &str) -> &'static str {
    match desktop {
        "plasma" | "kde" => "dbus-run-session /usr/bin/startplasma-wayland",
        "gnome" => "dbus-run-session /usr/bin/gnome-session",
        "xfce" => "dbus-run-session /usr/bin/startxfce4",
        "hyprland" => "dbus-run-session /usr/bin/Hyprland",
        "niri" => "dbus-run-session /usr/bin/niri-session",
        "cinnamon" => "dbus-run-session /usr/bin/cinnamon-session",
        _ => "/usr/bin/trinit --user",
    }
}

/// Zawartość `/etc/sddm.conf.d/fern.conf`.
pub fn sddm_config(plan: &SetupPlan) -> String {
    let mut text = String::from("[Theme]\nCurrent=fern\n\n[General]\n");
    text.push_str("HaltCommand=/usr/bin/trictl poweroff\n");
    text.push_str("RebootCommand=/usr/bin/trictl reboot\n");
    if plan.login == LoginChoice::Autologin {
        text.push_str(&format!(
            "\n[Autologin]\nUser={}\nSession={}\nRelogin=false\n",
            plan.user, plan.desktop
        ));
    }
    text
}

/// Zawartość `/etc/greetd/config.toml`.
pub fn greetd_config(plan: &SetupPlan) -> String {
    let mut text = format!(
        "[terminal]\nvt = 1\n\n[default_session]\ncommand = \"tuigreet --time --remember --cmd \\\"{}\\\"\"\nuser = \"greeter\"\n",
        session_command(&plan.desktop)
    );
    if plan.login == LoginChoice::Autologin {
        text.push_str(&format!(
            "\n[initial_session]\ncommand = \"{}\"\nuser = \"{}\"\n",
            session_command(&plan.desktop),
            plan.user
        ));
    }
    text
}

/// Zawartość markera ukończenia.
pub fn marker_content(plan: &SetupPlan) -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    format!(
        "version=1\nunix_time={seconds}\nuser={}\nlogin={}\ndesktop={}\n",
        plan.user,
        plan.login.as_str(),
        plan.desktop
    )
}

/// Atomowy zapis markera (tmp + fsync + rename + fsync katalogu).
pub fn write_marker(path: &Path, content: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    if let Some(parent) = path.parent() {
        if let Ok(dir) = std::fs::File::open(parent) {
            let _ = dir.sync_all();
        }
    }
    Ok(())
}

/// Wykonuje komendę (bez powłoki), dziedziczy stdio.
fn run(plan: &SetupPlan, program: &str, args: &[&str]) -> Result<(), String> {
    let display = format!("{program} {}", args.join(" "));
    if plan.dry_run {
        println!("[DRY-RUN] {display}");
        return Ok(());
    }
    let status = Command::new(program)
        .args(args)
        .status()
        .map_err(|error| format!("nie udało się uruchomić `{display}`: {error}"))?;
    if !status.success() {
        if matches!(program, "pacman" | "fpkg") {
            return Err("Nie udało się zainstalować pakietów. Sprawdź połączenie i nazwy aplikacji. Możesz wrócić i pominąć pobieranie.".into());
        }
        return Err(format!(
            "`{display}` zakończyło się kodem {:?}",
            status.code()
        ));
    }
    Ok(())
}

/// Wykonuje komendę z danymi na stdin (np. chpasswd; dane nie trafiają do argv).
fn run_with_input(
    plan: &SetupPlan,
    program: &str,
    args: &[&str],
    input: &str,
) -> Result<(), String> {
    let display = format!("{program} {}", args.join(" "));
    if plan.dry_run {
        println!("[DRY-RUN] {display} <<< (dane ukryte)");
        return Ok(());
    }
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|error| format!("nie udało się uruchomić `{display}`: {error}"))?;
    if let Some(stdin) = child.stdin.as_mut() {
        stdin
            .write_all(input.as_bytes())
            .map_err(|error| format!("zapis do `{display}`: {error}"))?;
    }
    let status = child
        .wait()
        .map_err(|error| format!("czekanie na `{display}`: {error}"))?;
    if !status.success() {
        return Err(format!(
            "`{display}` zakończyło się kodem {:?}",
            status.code()
        ));
    }
    Ok(())
}

/// Czy użytkownik istnieje (getent passwd).
fn user_exists(plan: &SetupPlan, user: &str) -> Result<bool, String> {
    if plan.dry_run {
        return Ok(false);
    }
    let status = Command::new("getent")
        .args(["passwd", user])
        .stdout(Stdio::null())
        .status()
        .map_err(|error| format!("getent: {error}"))?;
    Ok(status.success())
}

/// Tworzy konto (idempotentnie) i ustawia hasła.
fn create_user(plan: &SetupPlan) -> Result<(), String> {
    if user_exists(plan, &plan.user)? {
        if !plan.dry_run
            && !std::fs::read_to_string("/var/lib/fern/setup.pending")
                .is_ok_and(|name| name == plan.user)
        {
            return Err("To konto już istnieje. Wybierz inną nazwę użytkownika.".into());
        }
    } else {
        if !plan.dry_run {
            std::fs::create_dir_all("/var/lib/fern").map_err(|e| e.to_string())?;
            if Path::new("/var/lib/fern/setup.pending").exists() {
                return Err(
                    "Dokończ konfigurację na koncie utworzonym w poprzedniej próbie.".into(),
                );
            }
        }
        run(
            plan,
            "useradd",
            &[
                "-m",
                "-G",
                "wheel,seat,video,input,audio",
                "-s",
                "/bin/bash",
                &plan.user,
            ],
        )?;
        if !plan.dry_run {
            write_marker(Path::new("/var/lib/fern/setup.pending"), &plan.user)
                .map_err(|e| e.to_string())?;
        }
    }
    run_with_input(
        plan,
        "chpasswd",
        &[],
        &format!("{}:{}\n", plan.user, plan.password),
    )?;
    if let Some(root_password) = &plan.root_password {
        run_with_input(plan, "chpasswd", &[], &format!("root:{root_password}\n"))?;
    }
    Ok(())
}

/// Zapisuje konfigurację wybranego greetera (dokładnie jeden).
fn configure_login(plan: &SetupPlan) -> Result<(), String> {
    if plan.dry_run {
        println!(
            "[DRY-RUN] zapis konfiguracji logowania: {}",
            plan.login.as_str()
        );
        return Ok(());
    }
    match plan.login {
        LoginChoice::Sddm => {
            let sddm_dir = Path::new(SDDM_CONF)
                .parent()
                .ok_or_else(|| "zła ścieżka SDDM".to_string())?;
            std::fs::create_dir_all(sddm_dir).map_err(|error| error.to_string())?;
            std::fs::write(SDDM_CONF, sddm_config(plan)).map_err(|error| error.to_string())?;
            println!("zapisano {SDDM_CONF}");
        }
        LoginChoice::Greetd | LoginChoice::Autologin => {}
    }
    if plan.login != LoginChoice::Sddm {
        std::fs::write(GREETD_CONF, greetd_config(plan)).map_err(|error| error.to_string())?;
        println!("zapisano {GREETD_CONF}");
    }
    Ok(())
}

/// Instaluje pakiety z oficjalnych repo.
fn install_packages(plan: &SetupPlan) -> Result<(), String> {
    if plan.packages.is_empty() {
        return Ok(());
    }
    if !plan.dry_run && !plan.update && !Path::new("/var/lib/pacman/sync/extra.db").is_file() {
        return Err("Zaznacz aktualizację systemu, aby pobrać bazę pakietów.".into());
    }
    let mut args: Vec<&str> = vec!["-S", "--needed", "--noconfirm"];
    args.extend(plan.packages.iter().map(String::as_str));
    run(plan, "pacman", &args)
}

/// Instaluje pakiety AUR przez paru jako użytkownik (NIGDY jako root).
fn install_aur(plan: &SetupPlan) -> Result<(), String> {
    if plan.aur_packages.is_empty() {
        return Ok(());
    }
    if !plan.dry_run && !Path::new("/usr/bin/paru").exists() {
        return Err("brak /usr/bin/paru - AUR pominięty (zainstaluj paru)".to_string());
    }
    let mut args: Vec<&str> = vec!["-u", &plan.user, "--", "paru", "-S"];
    args.extend(plan.aur_packages.iter().map(String::as_str));
    run(plan, "runuser", &args)
}

/// Aktualizuje system przez fpkg (hook robi migawkę Triboot przed aktualizacją).
fn update_system(plan: &SetupPlan) -> Result<(), String> {
    if !plan.update {
        return Ok(());
    }
    run(plan, "fpkg", &["-Syu", "--noconfirm"])
}

/// Uruchamia sesję pulpitu (poza markerem; błąd tylko ostrzega).
pub fn start_session(plan: &SetupPlan) {
    if !plan.start_session || plan.dry_run {
        return;
    }
    let service = match plan.login {
        LoginChoice::Sddm => "sddm.service",
        LoginChoice::Greetd | LoginChoice::Autologin => "greetd.service",
    };
    // `start` dla pierwszego bootu; `restart`, gdy usługa już działa.
    if let Err(error) = run(plan, "trictl", &["start", service])
        .or_else(|_| run(plan, "trictl", &["restart", service]))
    {
        eprintln!("[ UWAGA] nie udało się wystartować sesji: {error}");
    }
}

/// Wykonuje cały setup. Zwraca `false`, gdy marker już istniał (pominięto).
pub fn run_setup(plan: &SetupPlan) -> Result<bool, String> {
    if plan.marker.exists() {
        println!("setup już wykonany ({}), pomijam", plan.marker.display());
        return Ok(false);
    }
    plan.validate()?;
    if !plan.dry_run && libc_geteuid() != 0 {
        return Err("setup wymaga uprawnień roota".to_string());
    }
    // Nie zostawiaj częściowo skonfigurowanego konta po utracie sieci.
    if !plan.dry_run
        && user_exists(plan, &plan.user)?
        && !std::fs::read_to_string("/var/lib/fern/setup.pending")
            .is_ok_and(|name| name == plan.user)
    {
        return Err("Ta nazwa użytkownika jest już zajęta.".into());
    }
    if plan.update || !plan.packages.is_empty() {
        run(plan, "pacman-key", &["--init"])?;
        let keyring = if cfg!(target_arch = "aarch64") {
            "archlinuxarm"
        } else {
            "archlinux"
        };
        run(plan, "pacman-key", &["--populate", keyring])?;
    }
    update_system(plan)?;
    install_packages(plan)?;
    create_user(plan)?;
    configure_login(plan)?;
    install_aur(plan)?;
    if plan.dry_run {
        println!("[DRY-RUN] zapis markera {}", plan.marker.display());
        println!("[DRY-RUN] marker:\n{}", marker_content(plan));
        return Ok(true);
    }
    write_marker(&plan.marker, &marker_content(plan)).map_err(|error| error.to_string())?;
    let _ = std::fs::remove_file("/var/lib/fern/setup.pending");
    println!("setup zakończony: {}", plan.marker.display());
    start_session(plan);
    Ok(true)
}

/// geteuid bez zewnętrznej zależności (std nie udostępnia).
fn libc_geteuid() -> u32 {
    // Bezpieczne: geteuid(2) nie może się nie udać i nie dotyka pamięci.
    extern "C" {
        fn geteuid() -> u32;
    }
    unsafe { geteuid() }
}

fn print_help() {
    println!(
        "fern-setup - konfiguracja pierwszego bootu Fern Linux\n\
         \n\
         Użycie: fern-setup --user LOGIN --password HASŁO [opcje]\n\
         \n\
         Opcje:\n\
           --root-password HASŁO   hasło roota\n\
           --login sddm|greetd|autologin  sposób logowania (domyślnie sddm)\n\
           --desktop PROFIL       labwc|plasma|gnome|xfce (domyślnie labwc)\n\
           --packages \"a,b\"       pakiety z repo do instalacji\n\
           --aur \"x,y\"            pakiety AUR (paru, jako użytkownik)\n\
           --update               wykonaj fpkg -Syu (z migawką Triboot)\n\
           --start-session        uruchom sesję pulpitu po setupie\n\
           --marker ŚCIEŻKA       marker ukończenia\n\
           --dry-run              pokaż plan bez zmian\n\
           -h, --help             ta pomoc"
    );
}

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        print_help();
        return std::process::ExitCode::SUCCESS;
    }
    if args.iter().any(|arg| arg == "--gui") {
        let code = gui::run(args.iter().any(|arg| arg == "--self-test"));
        return std::process::ExitCode::from(code.get());
    }
    let plan = match SetupPlan::parse(&args) {
        Ok(plan) => plan,
        Err(error) => {
            eprintln!("fern-setup: {error}");
            return std::process::ExitCode::from(2);
        }
    };
    match run_setup(&plan) {
        Ok(_) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("fern-setup: BŁĄD: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan() -> SetupPlan {
        SetupPlan {
            user: "fern".to_string(),
            password: "tajne".to_string(),
            root_password: None,
            login: LoginChoice::Sddm,
            desktop: "labwc".to_string(),
            packages: Vec::new(),
            aur_packages: Vec::new(),
            update: false,
            start_session: false,
            marker: std::env::temp_dir().join("fern-setup-test-marker"),
            dry_run: true,
        }
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn parsuje_minimalne_argumenty() {
        let parsed = SetupPlan::parse(&args(&["--user", "fern", "--password", "x"])).unwrap();
        assert_eq!(parsed.user, "fern");
        assert_eq!(parsed.login, LoginChoice::Sddm);
        assert_eq!(parsed.desktop, "labwc");
        assert!(parsed.packages.is_empty());
    }

    #[test]
    fn parsuje_wszystkie_opcje() {
        let parsed = SetupPlan::parse(&args(&[
            "--user",
            "ala",
            "--password",
            "x",
            "--root-password",
            "r",
            "--login",
            "autologin",
            "--desktop",
            "plasma",
            "--packages",
            "git, htop",
            "--aur",
            "paru-bin",
            "--update",
            "--start-session",
            "--dry-run",
        ]))
        .unwrap();
        assert_eq!(parsed.login, LoginChoice::Autologin);
        assert_eq!(parsed.desktop, "plasma");
        assert_eq!(parsed.packages, vec!["git", "htop"]);
        assert_eq!(parsed.aur_packages, vec!["paru-bin"]);
        assert!(parsed.update && parsed.start_session && parsed.dry_run);
    }

    #[test]
    fn odrzuca_nieznane_argumenty_i_brak_wartosci() {
        assert!(
            SetupPlan::parse(&args(&["--user", "fern", "--password", "x", "--bogus"])).is_err()
        );
        assert!(SetupPlan::parse(&args(&["--user"])).is_err());
        assert!(SetupPlan::parse(&args(&[
            "--user",
            "fern",
            "--password",
            "x",
            "--login",
            "zle"
        ]))
        .is_err());
    }

    #[test]
    fn odrzuca_flage_zamiast_pakietu_i_wielowierszowe_haslo() {
        let mut plan = plan();
        plan.packages.push("--help".into());
        assert!(plan.validate().is_err());
        plan.packages.clear();
        plan.password = "ok\nroot:inne".into();
        assert!(plan.validate().is_err());
    }

    #[test]
    fn waliduje_login_jak_instalator() {
        assert_eq!(validate_login("fern_1"), Ok(()));
        assert!(validate_login("root").is_err());
        assert!(validate_login("live").is_err());
        assert!(validate_login("Fern").is_err());
        assert!(validate_login("1fern").is_err());
        assert!(validate_login("").is_err());
    }

    #[test]
    fn sddm_config_ma_autologin_tylko_gdy_wybrany() {
        let mut p = plan();
        p.login = LoginChoice::Sddm;
        let text = sddm_config(&p);
        assert!(text.contains("Current=fern"));
        assert!(text.contains("HaltCommand=/usr/bin/trictl poweroff"));
        assert!(!text.contains("[Autologin]"));
        p.login = LoginChoice::Autologin;
        let text = sddm_config(&p);
        assert!(text.contains("[Autologin]"));
        assert!(text.contains("User=fern"));
    }

    #[test]
    fn greetd_config_sesji() {
        let mut p = plan();
        p.login = LoginChoice::Autologin;
        let text = greetd_config(&p);
        assert!(text.contains("[initial_session]"));
        assert!(text.contains("user = \"fern\""));
        assert!(text.contains("/usr/bin/trinit --user"));
        p.desktop = "plasma".to_string();
        assert!(greetd_config(&p).contains("startplasma-wayland"));
    }

    #[test]
    fn marker_zapisuje_sie_atomowo() {
        let dir = std::env::temp_dir().join(format!("fern-setup-marker-{}", std::process::id()));
        let path = dir.join("setup.done");
        write_marker(&path, "version=1\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "version=1\n");
        assert!(!dir
            .join(format!("setup.tmp-{}", std::process::id()))
            .exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn istniejacy_marker_pomija_setup() {
        let dir = std::env::temp_dir().join(format!("fern-setup-skip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let marker = dir.join("setup.done");
        std::fs::write(&marker, "x").unwrap();
        let mut p = plan();
        p.marker = marker;
        assert!(!run_setup(&p).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pl_lista_pakietow() {
        assert_eq!(split_list("a, b,,c "), vec!["a", "b", "c"]);
        assert!(split_list("").is_empty());
    }
}
