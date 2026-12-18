//! Konfiguracja użytkownika i podstaw systemu (12b):
//! useradd, hasła (stdin, nigdy argv), hostname, locale, timezone, klawiatura,
//! sudo dla grupy wheel. Wszystko w chroocie na zamontowanym celu.

use std::fs;
use std::path::Path;

use crate::installer_backend::BackendError;
use crate::installer_backend::{Ctx, InstallPlan, Result};
use crate::system_copy::{chroot_capture, chroot_run, chroot_run_with_input, mount_chroot};

/// Grupy sesji użytkownika (kopia users.conf Calamaresa + seat dla seatd).
/// Grupy nieistniejące w celu są pomijane (log).
pub const USER_GROUPS: [&str; 5] = ["wheel", "seat", "video", "input", "audio"];

/// Usługa getty dla profilu „tylko terminal” (bez greetd).
const GETTY_SERVICE: &str = "# FE Installer: konsola tekstowa na tty1 (profil terminal).\n\
[Unit]\n\
Description = \"Konsola logowania (tty1)\"\n\
After = [\"udev-trigger.service\"]\n\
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
    create_user(ctx, plan)?;
    set_passwords(ctx, plan)?;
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
        let enabled = trimmed.starts_with(locale);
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
    let text = fs::read_to_string(&locale_gen_path).unwrap_or_default();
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

fn create_user(ctx: &Ctx, plan: &InstallPlan) -> Result<()> {
    let target = &plan.mountpoint;
    let login = &plan.user.login;
    // Czy user już istnieje (idempotencja przy ponowieniu)?
    if chroot_capture(ctx, target, "id", &["-u", login]).is_ok() {
        ctx.log(&format!(
            "Użytkownik {login}: już istnieje (pomijam useradd)"
        ));
        return Ok(());
    }
    let groups = existing_groups(target);
    let groups_joined = groups.join(",");
    let fullname = if plan.user.fullname.trim().is_empty() {
        login.clone()
    } else {
        plan.user.fullname.trim().to_string()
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

fn set_passwords(ctx: &Ctx, plan: &InstallPlan) -> Result<()> {
    let target = &plan.mountpoint;
    let login = &plan.user.login;
    // Hasło użytkownika: puste = logowanie bez hasła (passwd -d).
    if plan.user.password.is_empty() {
        chroot_run(ctx, target, "passwd", &["-d", login])?;
        ctx.log(&format!("Hasło {login}: puste (logowanie bez hasła)"));
    } else {
        let input = format!("{login}:{}\n", plan.user.password);
        chroot_run_with_input(ctx, target, "chpasswd", &[], input.as_bytes())?;
        ctx.log(&format!("Hasło {login}: ustawione"));
    }
    // Root: hasło tylko gdy podane; inaczej konto zablokowane (sudo z wheel).
    match &plan.user.root_password {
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
/// Profil graficzny: bez zmian (greetd + tuigreet po usunięciu autologinu live).
fn apply_desktop_services(ctx: &Ctx, plan: &InstallPlan) -> Result<()> {
    if plan.desktop != "terminal" {
        return Ok(());
    }
    let target = &plan.mountpoint;
    let services = target.join("etc/fern/services");
    fs::create_dir_all(&services)?;
    // greetd wyłączony przez zmianę nazwy pliku bazowego (trinit czyta *.toml).
    let greetd = target.join("usr/lib/fern/services/greetd.toml");
    if greetd.exists() {
        fs::rename(&greetd, greetd.with_extension("toml.disabled"))?;
        ctx.log("Terminal: greetd wyłączony (.toml.disabled)");
    }
    fs::write(services.join("getty-tty1.toml"), GETTY_SERVICE)?;
    ctx.log("Terminal: getty na tty1 włączone");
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
}
