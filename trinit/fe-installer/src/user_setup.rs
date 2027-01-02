//! Konfiguracja użytkownika i podstaw systemu (12b):
//! useradd, hasła (stdin, nigdy argv), hostname, locale, timezone, klawiatura,
//! sudo dla grupy wheel. Wszystko w chroocie na zamontowanym celu.

use std::fs;
use std::path::{Path, PathBuf};

use crate::installer_backend::BackendError;
use crate::installer_backend::{Ctx, InstallPlan, LoginMode, Result};
use crate::system_copy::{chroot_capture, chroot_run, chroot_run_with_input, mount_chroot};

/// Grupy sesji użytkownika (kopia users.conf Calamaresa + seat dla seatd).
/// Grupy nieistniejące w celu są pomijane (log).
pub const USER_GROUPS: [&str; 5] = ["wheel", "seat", "video", "input", "audio"];

/// Użytkownik greetera greetd (istnieje w systemie live i w celu).
const GREETER_USER: &str = "greeter";

/// Usługa greetd zapisywana jako nadpisanie, gdy w systemie docelowym
/// brakuje pliku bazowego (spójna z `services/system/greetd.toml`, bez
/// guardu na `/run/archiso` — w zainstalowanym systemie go nie ma).
const GREETD_SERVICE: &str = "# FE Installer: greetd na tty1 (ekran logowania).\n\
[Unit]\n\
Description = \"Ekran logowania greetd\"\n\
After = [\"dbus.service\", \"udev-trigger.service\", \"seatd.service\"]\n\
Requires = [\"seatd.service\"]\n\
\n\
[Service]\n\
Type = \"simple\"\n\
ExecStart = \"/usr/bin/greetd\"\n\
Tty = \"/dev/tty1\"\n\
Restart = \"on-failure\"\n\
RestartSec = 1\n\
\n\
[Install]\n\
WantedBy = [\"multi-user.target\"]\n";

/// Komenda sesji użytkownika dla profilu DE (uruchamiana przez greetd
/// albo tuigreet). labwc/domyślny profil Fern startuje przez
/// `trinit --user` (menedżer sesji + usługi użytkownika); pozostałe
/// środowiska uruchamiają własny start sesji.
pub fn session_command(desktop: &str) -> &'static str {
    // Ścieżki bezwzględne: sesja greetd ma ograniczone PATH.
    match desktop {
        "gnome" => "dbus-run-session /usr/bin/gnome-session",
        "kde" => "dbus-run-session /usr/bin/startplasma-wayland",
        "xfce" => "dbus-run-session /usr/bin/startxfce4",
        "cinnamon" => "dbus-run-session /usr/bin/cinnamon-session",
        "hyprland" => "dbus-run-session /usr/bin/Hyprland",
        "niri" => "dbus-run-session /usr/bin/niri-session",
        _ => "/usr/bin/trinit --user",
    }
}

/// Komenda greetera tuigreet uruchamiająca sesję `session`.
pub fn tuigreet_command(session: &str) -> String {
    format!(
        "tuigreet --time --remember --debug /tmp/tuigreet.log \
         --env WLR_RENDERER_ALLOW_SOFTWARE=1 --cmd \"{session}\""
    )
}

/// Zawartość `/etc/greetd/config.toml` dla wybranego sposobu logowania.
///
/// - autologin: `[initial_session]` z komendą sesji DE (bez promptu),
/// - prompt: `[default_session]` z tuigreet,
/// - greeter środowiska: konfiguracja promptu jako fallback (greetd
///   zostaje wyłączony dopiero, gdy pakiet greetera jest realnie w celu).
pub fn greetd_config(login: &str, desktop: &str, mode: LoginMode) -> String {
    let session = session_command(desktop);
    // Cudzysłowy w komendzie sesji muszą być escapowane w TOML-u
    // (`--cmd \"…\"`), inaczej greetd nie sparsuje configu.
    let greeter = tuigreet_command(session).replace('"', "\\\"");
    let default_session = format!(
        "[default_session]\n\
         command = \"{greeter}\"\n\
         user = \"{GREETER_USER}\"\n"
    );
    match mode {
        // Autologin: initial_session startuje od razu (bez promptu);
        // default_session to zapas na wypadek wylogowania się użytkownika
        // (bez niego greetd nie ma czego uruchomić po zakończeniu sesji).
        LoginMode::Autologin => format!(
            "# Wygenerowane przez FE Installer: autologin do pulpitu.\n\
             [terminal]\n\
             vt = 1\n\
             \n\
             [initial_session]\n\
             command = \"{session}\"\n\
             user = \"{login}\"\n\
             \n\
             {default_session}"
        ),
        _ => format!(
            "# Wygenerowane przez FE Installer: greetd + tuigreet.\n\
             [terminal]\n\
             vt = 1\n\
             \n\
             {default_session}"
        ),
    }
}

/// Usługa getty dla profilu „tylko terminal” (bez greetd).
const GETTY_SERVICE: &str = "# FE Installer: konsola tekstowa na tty1 (profil terminal).\n\
[Unit]\n\
Description = \"Konsola logowania (tty1)\"\n\
After = [\"udev-trigger.service\", \"firstboot-setup.service\"]\n\
\n\
[Service]\n\
Type = \"simple\"\n\
ExecStart = \"/usr/bin/agetty --noclear tty1 38400 linux\"\n\
Restart = \"always\"\n\
RestartSec = 1\n\
\n\
[Install]\n\
WantedBy = [\"multi-user.target\"]\n";

/// Pełna konfiguracja po skopiowaniu systemu. Montuje bindy chrootowe
/// (zostają do końca instalacji, odmontowanie w `reboot::finish`).
pub fn configure(ctx: &Ctx, plan: &InstallPlan) -> Result<()> {
    let target = &plan.mountpoint;
    mount_chroot(ctx, target)?;
    remove_live_account(ctx, plan)?;

    // --- pliki bez chrootu ---
    write_hostname(ctx, plan)?;
    write_locale(ctx, plan)?;
    write_keymap(ctx, plan)?;
    write_timezone(ctx, plan)?;

    // --- w chroocie ---
    // locale-gen (potrzebuje locale.gen z wpisu powyżej)
    chroot_run(ctx, target, "locale-gen", &[])?;
    if let Some(user) = &plan.user {
        create_user(ctx, plan, user)?;
        set_passwords(ctx, plan, user)?;
        if plan.desktop != "terminal" {
            write_greetd_config(ctx, plan, user)?;
        }
    } else {
        chroot_run(ctx, target, "passwd", &["-l", "root"])?;
    }
    write_sudoers(ctx, plan)?;
    apply_desktop_services(ctx, plan)?;

    // Bindy chrootowe (/proc, /sys, /dev, /run) zostają do końca instalacji:
    // pacman, mkinitcpio i GRUB działają w chroocie. Odmontowanie robi
    // `reboot::finish` (albo zostają przy błędzie, do diagnostyki).
    Ok(())
}

/// Usunięcie konta `live` z celu (userdel czyści passwd/shadow/grupy;
/// samo skasowanie /home/live w kroku kopiowania nie wystarcza).
fn remove_live_account(ctx: &Ctx, plan: &InstallPlan) -> Result<()> {
    let target = &plan.mountpoint;
    if chroot_capture(ctx, target, "id", &["-u", "live"]).is_ok() {
        chroot_run(ctx, target, "userdel", &["live"])?;
        let _ = chroot_run(ctx, target, "groupdel", &["live"]);
        ctx.log("Konto live: usunięte z celu (userdel)");
    }
    Ok(())
}

fn write_hostname(ctx: &Ctx, plan: &InstallPlan) -> Result<()> {
    let target = &plan.mountpoint;
    fs::write(target.join("etc/hostname"), format!("{}\n", plan.hostname))?;
    let hosts = format!(
        "127.0.0.1 localhost\n::1 localhost\n127.0.1.1 {}.localdomain {}\n",
        plan.hostname, plan.hostname
    );
    fs::write(target.join("etc/hosts"), hosts)?;
    ctx.log(&format!("Hostname: {}", plan.hostname));
    Ok(())
}

/// Odkomentowanie wpisu locale w locale.gen (czysta funkcja — testy).
pub fn uncomment_locale(text: &str, locale: &str) -> String {
    let mut lines = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_start_matches('#');
        let enabled = trimmed.split_whitespace().next() == Some(locale);
        if enabled && line.starts_with('#') {
            lines.push(trimmed.to_string());
        } else {
            lines.push(line.to_string());
        }
    }
    let mut result = lines.join("\n");
    result.push('\n');
    result
}

fn write_locale(ctx: &Ctx, plan: &InstallPlan) -> Result<()> {
    let target = &plan.mountpoint;
    let locale_gen_path = target.join("etc/locale.gen");
    let text = fs::read_to_string(&locale_gen_path)?;
    let mut text = uncomment_locale(&text, &plan.locale);
    // en_US.UTF-8 jako zapas dla narzędzi oczekujących angielskiego locale.
    text = uncomment_locale(&text, "en_US.UTF-8");
    fs::write(&locale_gen_path, text)?;
    fs::write(
        target.join("etc/locale.conf"),
        format!("LANG={}\n", plan.locale),
    )?;
    ctx.log(&format!("Locale: {}", plan.locale));
    Ok(())
}

fn write_keymap(ctx: &Ctx, plan: &InstallPlan) -> Result<()> {
    fs::write(
        plan.mountpoint.join("etc/vconsole.conf"),
        format!("KEYMAP={}\n", plan.keymap),
    )?;
    ctx.log(&format!("Klawiatura konsoli: {}", plan.keymap));
    Ok(())
}

fn write_timezone(ctx: &Ctx, plan: &InstallPlan) -> Result<()> {
    let target = &plan.mountpoint;
    let tz_path = Path::new("/usr/share/zoneinfo").join(&plan.timezone);
    if !target
        .join(tz_path.strip_prefix("/").unwrap_or(tz_path.as_path()))
        .exists()
    {
        return Err(BackendError::new(format!(
            "nieznana strefa czasowa {}",
            plan.timezone
        )));
    }
    let localtime = target.join("etc/localtime");
    if localtime.symlink_metadata().is_ok() {
        fs::remove_file(&localtime)?;
    }
    std::os::unix::fs::symlink(tz_path, &localtime)?;
    // RTC zwykle w UTC; błąd hwclock nie przerywa instalacji.
    let _ = chroot_run(ctx, target, "hwclock", &["--systohc", "--utc"]);
    ctx.log(&format!("Strefa czasowa: {}", plan.timezone));
    Ok(())
}

/// Grupy z pliku /etc/group celu, które istnieją spośród USER_GROUPS.
fn existing_groups(target: &Path) -> Vec<String> {
    let text = fs::read_to_string(target.join("etc/group")).unwrap_or_default();
    let present: Vec<&str> = text
        .lines()
        .filter_map(|line| line.split(':').next())
        .collect();
    USER_GROUPS
        .iter()
        .filter(|group| present.contains(group))
        .map(|group| group.to_string())
        .collect()
}

fn create_user(
    ctx: &Ctx,
    plan: &InstallPlan,
    user: &crate::installer_backend::UserPlan,
) -> Result<()> {
    let target = &plan.mountpoint;
    let login = &user.login;
    // Czy user już istnieje (idempotencja przy ponowieniu)?
    if chroot_capture(ctx, target, "id", &["-u", login]).is_ok() {
        ctx.log(&format!(
            "Użytkownik {login}: już istnieje (pomijam useradd)"
        ));
        return Ok(());
    }
    let groups = existing_groups(target);
    let groups_joined = groups.join(",");
    let fullname = if user.fullname.trim().is_empty() {
        login.clone()
    } else {
        user.fullname.trim().to_string()
    };
    let mut args: Vec<&str> = vec!["-m", "-s", "/bin/bash", "-c", &fullname];
    if !groups_joined.is_empty() {
        args.push("-G");
        args.push(&groups_joined);
    }
    args.push(login);
    chroot_run(ctx, target, "useradd", &args)?;
    ctx.log(&format!(
        "Użytkownik {login}: utworzony (grupy: {groups_joined})"
    ));
    Ok(())
}

fn set_passwords(
    ctx: &Ctx,
    plan: &InstallPlan,
    user: &crate::installer_backend::UserPlan,
) -> Result<()> {
    let target = &plan.mountpoint;
    let login = &user.login;
    // Hasło użytkownika: puste = logowanie bez hasła (passwd -d).
    if user.password.is_empty() {
        chroot_run(ctx, target, "passwd", &["-d", login])?;
        ctx.log(&format!("Hasło {login}: puste (logowanie bez hasła)"));
    } else {
        let input = format!("{login}:{}\n", user.password);
        chroot_run_with_input(ctx, target, "chpasswd", &[], input.as_bytes())?;
        ctx.log(&format!("Hasło {login}: ustawione"));
    }
    // Root: hasło tylko gdy podane; inaczej konto zablokowane (sudo z wheel).
    match &user.root_password {
        Some(password) if !password.is_empty() => {
            let input = format!("root:{password}\n");
            chroot_run_with_input(ctx, target, "chpasswd", &[], input.as_bytes())?;
            ctx.log("Hasło root: ustawione");
        }
        _ => {
            chroot_run(ctx, target, "passwd", &["-l", "root"])?;
            ctx.log("Root: konto zablokowane (sudo przez grupę wheel)");
        }
    }
    Ok(())
}

fn write_sudoers(ctx: &Ctx, plan: &InstallPlan) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let target = &plan.mountpoint;
    let dir = target.join("etc/sudoers.d");
    fs::create_dir_all(&dir)?;
    let path = dir.join("10-wheel");
    fs::write(&path, "%wheel ALL=(ALL:ALL) ALL\n")?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o440))?;
    ctx.log("sudo: grupa wheel (plik /etc/sudoers.d/10-wheel)");
    Ok(())
}

/// Profil „tylko terminal”: bez greetd, getty na tty1.
fn apply_desktop_services(ctx: &Ctx, plan: &InstallPlan) -> Result<()> {
    if plan.desktop != "terminal" {
        return Ok(());
    }
    let target = &plan.mountpoint;
    let services = target.join("etc/fern/services");
    fs::create_dir_all(&services)?;
    disable_service(ctx, target, "greetd")?;
    fs::write(services.join("getty-tty1.toml"), GETTY_SERVICE)?;
    ctx.log("Terminal: getty na tty1 włączone");
    Ok(())
}

/// Zapis `/etc/greetd/config.toml` wg wybranego sposobu logowania
/// (autologin/prompt; greeter DE dostaje prompt jako fallback).
fn write_greetd_config(
    ctx: &Ctx,
    plan: &InstallPlan,
    user: &crate::installer_backend::UserPlan,
) -> Result<()> {
    let path = plan.mountpoint.join("etc/greetd/config.toml");
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, greetd_config(&user.login, &plan.desktop, plan.login))?;
    ctx.log(&format!(
        "Logowanie: {} (greetd config: {})",
        plan.login.label(),
        path.display()
    ));
    Ok(())
}

// ---------------------------------------------------------------------------
// Wybór greetera: greetd (autologin/prompt) albo display manager DE
// ---------------------------------------------------------------------------

fn base_service(target: &Path, name: &str) -> PathBuf {
    target
        .join("usr/lib/fern/services")
        .join(format!("{name}.toml"))
}

fn override_service(target: &Path, name: &str) -> PathBuf {
    target
        .join("etc/fern/services")
        .join(format!("{name}.toml"))
}

/// Trinit czyta tylko *.toml. Zachowujemy definicje na wypadek
/// ponowienia instalacji z innym wyborem logowania.
fn disable_service(ctx: &Ctx, target: &Path, name: &str) -> Result<()> {
    for path in [base_service(target, name), override_service(target, name)] {
        if path.exists() {
            fs::rename(&path, path.with_extension("toml.disabled"))?;
            ctx.log(&format!("{name}: wyłączony ({})", path.display()));
        }
    }
    Ok(())
}

/// Włączenie greetd: przywrócenie pliku bazowego, a gdy go brak (np. ISO
/// nie instaluje greetd.toml) — nadpisanie w `/etc/fern/services`.
fn enable_greetd(ctx: &Ctx, target: &Path) -> Result<()> {
    let base = base_service(target, "greetd");
    let base_disabled = base.with_extension("toml.disabled");
    if !base.exists() && base_disabled.exists() {
        fs::rename(&base_disabled, &base)?;
        ctx.log("greetd: włączony (przywrócony plik bazowy)");
    }
    let over = override_service(target, "greetd");
    let over_disabled = over.with_extension("toml.disabled");
    if base.exists() {
        // Plik bazowy wystarcza; nadpisania z poprzednich przebiegów precz.
        for path in [&over, &over_disabled] {
            if path.exists() {
                fs::remove_file(path)?;
            }
        }
        return Ok(());
    }
    if !over.exists() {
        let text = if over_disabled.exists() {
            fs::read_to_string(&over_disabled)?
        } else {
            GREETD_SERVICE.to_string()
        };
        if let Some(parent) = over.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&over, text)?;
        if over_disabled.exists() {
            fs::remove_file(&over_disabled)?;
        }
        ctx.log("greetd: włączony (nadpisanie /etc/fern/services/greetd.toml)");
    }
    Ok(())
}

/// Usługa trinit dla greetera środowiska (tty1, po seatd/dbus).
fn dm_service(description: &str, binary: &str) -> String {
    format!(
        "# FE Installer: greeter środowiska ({description}) zamiast greetd.\n\
         # tty1 należy do tego greetera (greetd i getty są wyłączone).\n\
         [Unit]\n\
         Description = \"{description}\"\n\
         After = [\"dbus.service\", \"udev-trigger.service\", \"seatd.service\"]\n\
         Requires = [\"seatd.service\"]\n\
         \n\
         [Service]\n\
         Type = \"simple\"\n\
         ExecStart = \"/usr/bin/{binary}\"\n\
         Tty = \"/dev/tty1\"\n\
         Restart = \"on-failure\"\n\
         RestartSec = 1\n\
         \n\
         [Install]\n\
         WantedBy = [\"multi-user.target\"]\n"
    )
}

/// Domknięcie logowania po instalacji pakietów DE: dokładnie jeden
/// greeter (greetd albo SDDM/GDM/LightDM) i tty1 tylko dla niego.
/// Greeter środowiska tylko wtedy, gdy jego program jest realnie w celu;
/// inaczej zostaje greetd + tuigreet (czytelne ostrzeżenie w logu).
pub fn finalize_login(ctx: &Ctx, plan: &InstallPlan) -> Result<()> {
    let target = &plan.mountpoint;

    // Usługa bazowa również zajmuje tty1, nawet po usunięciu nadpisania.
    for name in ["sddm", "gdm", "lightdm"] {
        disable_service(ctx, target, name)?;
    }
    if plan.desktop == "terminal" {
        return disable_service(ctx, target, "greetd");
    }

    let getty = override_service(target, "getty-tty1");
    if getty.exists() {
        fs::remove_file(&getty)?;
        ctx.log("getty-tty1: usunięty (tty1 dla greetera)");
    }
    let Some(binary) = plan.login.dm_binary() else {
        enable_greetd(ctx, target)?;
        return Ok(());
    };

    if target.join("usr/bin").join(binary).exists() {
        disable_service(ctx, target, "greetd")?;
        let (name, description) = match plan.login {
            LoginMode::Sddm => ("sddm", "SDDM (greeter KDE Plasma)"),
            LoginMode::Gdm => ("gdm", "GDM (greeter GNOME)"),
            _ => ("lightdm", "LightDM (greeter XFCE)"),
        };
        let path = override_service(target, name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, dm_service(description, binary))?;
        ctx.log(&format!(
            "Greeter środowiska: {name} na tty1 (greetd wyłączony)"
        ));
    } else {
        ctx.log(&format!(
            "UWAGA: brak /usr/bin/{binary} w profilu DE {} — zostawiam greetd + tuigreet",
            plan.desktop
        ));
        enable_greetd(ctx, target)?;
    }
    Ok(())
}

/// GUI przekazuje profil do fern-setup. Tylko przy jawnym koncie CLI
/// oznaczamy konfigurację jako ukończoną po weryfikacji celu.
pub fn mark_setup_done(plan: &InstallPlan) -> Result<()> {
    let dir = plan.mountpoint.join("var/lib/fern");
    fs::create_dir_all(&dir)?;
    let Some(user) = &plan.user else {
        if dir.join("setup.done").try_exists()? {
            return Err(BackendError::new("Nieoczekiwany znacznik konfiguracji"));
        }
        fs::write(dir.join("desktop"), &plan.desktop)?;
        return Ok(());
    };
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let contents = format!(
        "version=1\nunix_time={seconds}\nuser={}\nlogin={}\ndesktop={}\n",
        user.login,
        plan.login.as_str(),
        plan.desktop
    );
    let tmp = dir.join("setup.done.tmp");
    fs::write(&tmp, contents)?;
    fs::rename(tmp, dir.join("setup.done"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uncomment_locale_only_selected() {
        let text = "#en_US.UTF-8 UTF-8\n#pl_PL.UTF-8 UTF-8\n#de_DE.UTF-8 UTF-8\n";
        let result = uncomment_locale(text, "pl_PL.UTF-8");
        assert!(result.contains("\npl_PL.UTF-8 UTF-8"));
        assert!(result.contains("#de_DE.UTF-8 UTF-8"));
        assert!(!result.contains("#pl_PL.UTF-8"));
    }

    #[test]
    fn locale_prefix_does_not_enable_another_variant() {
        let text = "#pl_PL.UTF-8 UTF-8\n#pl_PL ISO-8859-2\n";
        assert_eq!(
            uncomment_locale(text, "pl_PL"),
            "#pl_PL.UTF-8 UTF-8\npl_PL ISO-8859-2\n"
        );
    }

    #[test]
    fn uncomment_locale_idempotent() {
        let text = "pl_PL.UTF-8 UTF-8\n";
        let once = uncomment_locale(text, "pl_PL.UTF-8");
        let twice = uncomment_locale(&once, "pl_PL.UTF-8");
        assert_eq!(once, twice);
    }

    #[test]
    fn groups_are_session_groups() {
        for group in ["wheel", "seat", "video", "input", "audio"] {
            assert!(USER_GROUPS.contains(&group));
        }
    }

    #[test]
    fn autologin_config_starts_user_session_first() {
        let text = greetd_config("jan", "labwc", LoginMode::Autologin);
        assert!(text.contains("[initial_session]"));
        assert!(text.contains("command = \"/usr/bin/trinit --user\""));
        assert!(text.contains("user = \"jan\""));
        // initial_session jest przed default_session: przy boocie nie ma promptu.
        let initial = text.find("[initial_session]").unwrap();
        let default = text.find("[default_session]").unwrap();
        assert!(initial < default, "{text}");
        // Zapas po wylogowaniu: greeter, ale nie przed sesją użytkownika.
        assert!(text[default..].contains("tuigreet"), "{text}");
    }

    #[test]
    fn prompt_config_uses_tuigreet_with_session() {
        let text = greetd_config("jan", "labwc", LoginMode::Prompt);
        assert!(text.contains("[default_session]"));
        assert!(text.contains("tuigreet"));
        // W TOML-u cudzysłowy wewnętrzne są escapowane.
        assert!(text.contains("--cmd \\\"/usr/bin/trinit --user\\\""));
        assert!(text.contains("user = \"greeter\""));
        assert!(!text.contains("[initial_session]"), "{text}");
    }

    #[test]
    fn session_commands_match_desktop() {
        assert_eq!(session_command("labwc"), "/usr/bin/trinit --user");
        assert_eq!(
            session_command("gnome"),
            "dbus-run-session /usr/bin/gnome-session"
        );
        assert_eq!(
            session_command("kde"),
            "dbus-run-session /usr/bin/startplasma-wayland"
        );
        assert_eq!(
            session_command("xfce"),
            "dbus-run-session /usr/bin/startxfce4"
        );
        let gnome = greetd_config("jan", "gnome", LoginMode::Prompt);
        assert!(gnome.contains("/usr/bin/gnome-session"), "{gnome}");
        let kde = greetd_config("jan", "kde", LoginMode::Autologin);
        assert!(kde.contains("/usr/bin/startplasma-wayland"), "{kde}");
    }

    #[test]
    fn display_manager_mode_falls_back_to_prompt_config() {
        for mode in [LoginMode::Sddm, LoginMode::Gdm, LoginMode::Lightdm] {
            let text = greetd_config("jan", "kde", mode);
            assert!(text.contains("tuigreet"), "{text}");
            assert!(!text.contains("[initial_session]"), "{text}");
        }
    }

    #[test]
    fn generated_configs_have_escaped_quotes() {
        // Każda linia `command = "…"` musi być poprawnym stringiem TOML:
        // bez nieescapowanych cudzysłowów wewnątrz.
        for desktop in ["labwc", "gnome", "kde", "xfce", "niri"] {
            for mode in LoginMode::ALL {
                let text = greetd_config("jan", desktop, mode);
                for line in text.lines().filter(|line| line.starts_with("command = ")) {
                    let value = line.trim_start_matches("command = ");
                    assert!(value.starts_with('"') && value.ends_with('"'), "{line}");
                    let inner = &value[1..value.len() - 1];
                    assert!(!inner.replace("\\\"", "").contains('"'), "{line}");
                }
            }
        }
    }

    #[test]
    fn dm_service_takes_tty1() {
        let text = dm_service("SDDM (greeter KDE Plasma)", "sddm");
        assert!(text.contains("ExecStart = \"/usr/bin/sddm\""));
        assert!(text.contains("Tty = \"/dev/tty1\""));
        assert!(text.contains("WantedBy = [\"multi-user.target\"]"));
    }

    #[test]
    fn finalize_login_keeps_single_greeter() {
        let dir = crate::installer_backend::temp_dir_for_tests("finalize-login");
        let target = dir.join("target");
        fs::create_dir_all(target.join("usr/lib/fern/services")).unwrap();
        fs::create_dir_all(target.join("etc/fern/services")).unwrap();
        fs::create_dir_all(target.join("usr/bin")).unwrap();
        fs::write(target.join("usr/lib/fern/services/greetd.toml"), "[Unit]\n").unwrap();
        fs::write(target.join("etc/fern/services/getty-tty1.toml"), "[Unit]\n").unwrap();

        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ctx = Ctx::new(None, cancel, None, false, true);
        let mut plan = InstallPlan {
            partitioning: crate::disk_plan::Mode::Erase,
            target_disk: std::path::PathBuf::from("/dev/vdb"),
            bootloader: crate::installer_backend::Bootloader::Grub,
            user: Some(crate::installer_backend::UserPlan {
                login: "jan".to_string(),
                ..crate::installer_backend::UserPlan::default()
            }),
            hostname: "fern-linux".to_string(),
            locale: "pl_PL.UTF-8".to_string(),
            keymap: "pl".to_string(),
            timezone: "UTC".to_string(),
            desktop: "kde".to_string(),
            packages: Vec::new(),
            login: LoginMode::Sddm,
            additional_packages: Vec::new(),
            source_squashfs: std::path::PathBuf::from("/srv/airootfs.sfs"),
            mountpoint: target.clone(),
            log_path: std::path::PathBuf::from("/tmp/fe.log"),
            triboot_efi_source: std::path::PathBuf::from("/usr/share/triboot/tribootx64.efi"),
            test_mode: true,
            reboot_after: false,
        };

        // Brak SDDM w celu: zostaje greetd, getty z tty1 usunięty.
        finalize_login(&ctx, &plan).unwrap();
        assert!(target.join("usr/lib/fern/services/greetd.toml").exists());
        assert!(!target.join("etc/fern/services/getty-tty1.toml").exists());
        assert!(!target.join("etc/fern/services/sddm.toml").exists());

        // SDDM jest: greetd wyłączony, SDDM przejmuje tty1.
        fs::write(target.join("usr/bin/sddm"), "").unwrap();
        finalize_login(&ctx, &plan).unwrap();
        assert!(!target.join("usr/lib/fern/services/greetd.toml").exists());
        let sddm = fs::read_to_string(target.join("etc/fern/services/sddm.toml")).unwrap();
        assert!(sddm.contains("Tty = \"/dev/tty1\""));

        fs::write(base_service(&target, "sddm"), "[Unit]\n").unwrap();
        // Powrót do autologinu: SDDM usunięty, greetd przywrócony.
        plan.login = LoginMode::Autologin;
        finalize_login(&ctx, &plan).unwrap();
        assert!(target.join("usr/lib/fern/services/greetd.toml").exists());
        assert!(!target.join("etc/fern/services/sddm.toml").exists());

        assert!(!base_service(&target, "sddm").exists());
        assert!(base_service(&target, "sddm")
            .with_extension("toml.disabled")
            .exists());
        assert!(!target.join("var/lib/fern/setup.done").exists());
        let account = plan.user.take();
        mark_setup_done(&plan).unwrap();
        assert!(!target.join("var/lib/fern/setup.done").exists());
        assert_eq!(
            fs::read_to_string(target.join("var/lib/fern/desktop")).unwrap(),
            "kde"
        );
        plan.user = account;
        mark_setup_done(&plan).unwrap();
        let marker = fs::read_to_string(target.join("var/lib/fern/setup.done")).unwrap();
        assert!(marker.contains("user=jan\nlogin=autologin\ndesktop=kde\n"));
        let _ = fs::remove_dir_all(&dir);
    }
}
