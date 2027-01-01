//! Kopiowanie systemu z nośnika live i praca w chroocie (12b):
//! unsquashfs → czyszczenie śladów live → bindy chrootowe → pacman DE →
//! mkinitcpio. Nigdy nie kopiujemy żywego `/` (overlay/tmpfs), tylko squashfs.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::installer_backend::{
    capture, ensure_dir, remove_file_if_exists, run, run_timeout, run_with_input, Ctx, InstallPlan,
    Result,
};
use crate::installer_backend::{BackendError, ErrorKind};

/// Wykluczenia kopiowania (te same co Calamares `unpackfs.conf` + live user).
/// Ścieżki bez wiodącego `/`, jak w squashfs.
pub const COPY_EXCLUDES: [&str; 4] = [
    "home/live",
    "root/packages",
    "root/fern-files",
    "var/cache/pacman/pkg",
];

/// Limit czasu mkinitcpio (jak Calamares shellprocess: 600 s).
pub const MKINITCPIO_TIMEOUT: Duration = Duration::from_secs(600);

/// Docelowe HOOKS initramfsa instalowanego systemu (bez hooków archiso
/// z obrazu live; docs/fe-installer-architektura.md §3.1 pkt 7).
pub const TARGET_HOOKS: &str =
    "base udev plymouth microcode modconf keyboard keymap consolefont block filesystems fsck";

/// Dekompresja squashfs z nośnika live na zamontowany cel.
pub fn copy_root(ctx: &Ctx, plan: &InstallPlan) -> Result<()> {
    let source = &plan.source_squashfs;
    if !source.exists() {
        return Err(BackendError::new(format!(
            "brak squashfs źródłowego {}",
            source.display()
        )));
    }
    let target = &plan.mountpoint;
    let source_str = source
        .to_str()
        .ok_or_else(|| BackendError::new("ścieżka squashfs nie jest UTF-8"))?;
    let target_str = target
        .to_str()
        .ok_or_else(|| BackendError::new("ścieżka celu nie jest UTF-8"))?;

    let mut args: Vec<&str> = vec![
        "-f",
        "-no-progress",
        "-d",
        target_str,
        "-excludes",
        source_str,
    ];
    args.extend(COPY_EXCLUDES);
    run(ctx, "unsquashfs", &args)?;

    // Sanity: to naprawdę system Fern, a nie pusty katalog.
    for required in ["usr/bin/trinit", "etc/pacman.conf", "usr/lib/fern/services"] {
        if !target.join(required).exists() {
            return Err(BackendError::new(format!(
                "po kopiowaniu brak {required} na celu — zły squashfs?"
            )));
        }
    }
    ctx.log("Kopia systemu: OK");
    Ok(())
}

/// Czyszczenie śladów sesji live w skopiowanym systemie:
/// user live + NOPASSWD, machine-id, klucze SSH hosta, logi, autologin greetd.
pub fn clean_live_traces(ctx: &Ctx, plan: &InstallPlan) -> Result<()> {
    let target = &plan.mountpoint;
    ctx.log("Czyszczenie śladów live…");

    // 1. Użytkownik live i jego sudo bez hasła.
    remove_dir_if_exists(&target.join("home/live"));
    remove_file_if_exists(&target.join("etc/sudoers.d/live"));
    // 2. machine-id: Trinit wygeneruje przy pierwszym boocie (przed dbus).
    remove_file_if_exists(&target.join("etc/machine-id"));
    remove_file_if_exists(&target.join("var/lib/dbus/machine-id"));
    // 3. Klucze hosta SSH z live.
    if let Ok(entries) = fs::read_dir(target.join("etc/ssh")) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("ssh_host_") {
                remove_file_if_exists(&entry.path());
            }
        }
    }
    // 4. Historia roota.
    remove_file_if_exists(&target.join("root/.bash_history"));
    // 5. Logi live (katalogi zostają, zawartość znika).
    clear_dir_contents(&target.join("var/log"))?;
    // 6. Autologin live w greetd → zwykły ekran logowania (tuigreet).
    fix_greetd_autologin(ctx, &target.join("etc/greetd/config.toml"))?;
    // 7. Autologin getty z live (jeśli build go dodał).
    remove_file_if_exists(&target.join("etc/systemd/system/getty@tty1.service.d/autologin.conf"));
    // 8. Drop-in mkinitcpio z archiso: nadpisuje HOOKS hookami live
    // (memdisk/archiso*), przez co zainstalowany system czeka 30 s na
    // nośnik instalacyjny i ląduje w awaryjnej powłoce initramfs.
    remove_file_if_exists(&target.join("etc/mkinitcpio.conf.d/archiso.conf"));
    ctx.log("Ślady live: wyczyszczone");
    Ok(())
}

/// Usunięcie `[initial_session]` z greetd/config.toml (autologin `live`).
pub fn strip_initial_session(text: &str) -> String {
    let mut result = String::new();
    let mut skipping = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            skipping = trimmed == "[initial_session]";
        }
        if !skipping {
            result.push_str(line);
            result.push('\n');
        }
    }
    result
}

fn fix_greetd_autologin(ctx: &Ctx, path: &Path) -> Result<()> {
    let Ok(text) = fs::read_to_string(path) else {
        return Ok(());
    };
    if !text.contains("[initial_session]") {
        return Ok(());
    }
    let new_text = strip_initial_session(&text);
    fs::write(path, new_text)?;
    ctx.log(&format!(
        "greetd: usunięto autologin live z {}",
        path.display()
    ));
    Ok(())
}

fn remove_dir_if_exists(path: &Path) {
    if path.exists() {
        let _ = fs::remove_dir_all(path);
    }
}

/// Usunięcie zawartości katalogu (sam katalog zostaje).
fn clear_dir_contents(path: &Path) -> Result<()> {
    let Ok(entries) = fs::read_dir(path) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let entry_path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            let _ = fs::remove_dir_all(&entry_path);
        } else {
            let _ = fs::remove_file(&entry_path);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Chroot
// ---------------------------------------------------------------------------

/// Bind-mounty potrzebne pacmanowi/mkinitcpio/GRUB-owi w chroocie.
/// Kolejność ma znaczenie przy odmontowaniu (odwrotna).
pub fn mount_chroot(ctx: &Ctx, target: &Path) -> Result<()> {
    let dev = target.join("dev");
    let proc = target.join("proc");
    let sys = target.join("sys");
    let run_dir = target.join("run");
    for dir in [&dev, &proc, &sys, &run_dir] {
        ensure_dir(dir)?;
    }
    ctx.bind_mount(Path::new("/dev"), &dev, true)?;
    ctx.mount("proc", &proc, Some("proc"), &[])?;
    ctx.mount("sysfs", &sys, Some("sysfs"), &[])?;
    ctx.bind_mount(Path::new("/run"), &run_dir, true)?;
    Ok(())
}

/// Odmontowanie bindów chrootowych (odwrotna kolejność).
pub fn unmount_chroot(ctx: &Ctx, target: &Path) -> Result<()> {
    let mut first_error = None;
    for dir in ["run", "sys", "proc", "dev"] {
        let path = target.join(dir);
        if let Err(error) = ctx.umount_recursive(&path) {
            if first_error.is_none() {
                first_error = Some(error);
            }
        }
    }
    match first_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// Komenda w chroocie (argv bez powłoki), stdout przechwycony.
pub fn chroot_capture(ctx: &Ctx, target: &Path, program: &str, args: &[&str]) -> Result<String> {
    let target_str = target
        .to_str()
        .ok_or_else(|| BackendError::new("ścieżka celu nie jest UTF-8"))?;
    let mut all: Vec<&str> = vec![target_str, program];
    all.extend(args);
    Ok(capture(ctx, "chroot", &all)?.stdout)
}

/// Komenda w chroocie z logiem na żywo.
pub fn chroot_run(ctx: &Ctx, target: &Path, program: &str, args: &[&str]) -> Result<()> {
    let target_str = target
        .to_str()
        .ok_or_else(|| BackendError::new("ścieżka celu nie jest UTF-8"))?;
    let mut all: Vec<&str> = vec![target_str, program];
    all.extend(args);
    run(ctx, "chroot", &all)?;
    Ok(())
}

/// Komenda w chroocie z limitem czasu.
pub fn chroot_run_timeout(
    ctx: &Ctx,
    target: &Path,
    program: &str,
    args: &[&str],
    timeout: Duration,
) -> Result<()> {
    let target_str = target
        .to_str()
        .ok_or_else(|| BackendError::new("ścieżka celu nie jest UTF-8"))?;
    let mut all: Vec<&str> = vec![target_str, program];
    all.extend(args);
    run_timeout(ctx, "chroot", &all, timeout)?;
    Ok(())
}

/// Komenda w chroocie z danymi na stdin (np. chpasswd; dane nie są logowane).
pub fn chroot_run_with_input(
    ctx: &Ctx,
    target: &Path,
    program: &str,
    args: &[&str],
    input: &[u8],
) -> Result<()> {
    let target_str = target
        .to_str()
        .ok_or_else(|| BackendError::new("ścieżka celu nie jest UTF-8"))?;
    let mut all: Vec<&str> = vec![target_str, program];
    all.extend(args);
    run_with_input(ctx, "chroot", &all, input)?;
    Ok(())
}

/// Czy zawartość resolv.conf wskazuje działający (nie-loopback) DNS?
///
/// W live `/etc/resolv.conf` bywa symlinkiem do stubu systemd-resolved
/// (`127.0.0.53`), którego w chrootcie nikt nie obsługuje - pacman nie
/// rozwiąże wtedy nazw mirrorów. Loopback odrzucamy, chyba że nie ma
/// żadnego innego wpisu (wtedy i tak lepiej niż nic).
fn resolv_conf_usable(content: &str) -> bool {
    content.lines().any(|line| {
        let Some(rest) = line.trim_start().strip_prefix("nameserver") else {
            return false;
        };
        let Ok(server) = rest.trim().parse::<std::net::IpAddr>() else {
            return false;
        };
        !server.is_loopback()
    })
}

/// Wybiera działający resolv.conf: /etc/resolv.conf, potem pliki generowane
/// przez NetworkManager/systemd-resolved, na końcu DNS z `nmcli`.
fn working_resolv_conf(ctx: &Ctx) -> Vec<u8> {
    let candidates = [
        "/etc/resolv.conf",
        "/run/NetworkManager/no-stub-resolv.conf",
        "/run/NetworkManager/resolv.conf",
        "/run/systemd/resolve/resolv.conf",
    ];
    for path in candidates {
        let Ok(content) = fs::read(path) else {
            continue;
        };
        let text = String::from_utf8_lossy(&content);
        if resolv_conf_usable(&text) {
            ctx.log(&format!("resolv.conf: używam {path}"));
            return content;
        }
    }
    if let Ok(output) = capture(ctx, "nmcli", &["-g", "IP4.DNS", "device", "show"]) {
        let mut text = String::new();
        for token in output.stdout.split(|c: char| c.is_whitespace() || c == '|') {
            let token = token.trim();
            if let Ok(server) = token.parse::<std::net::IpAddr>() {
                if !server.is_loopback() {
                    text.push_str(&format!("nameserver {server}\n"));
                }
            }
        }
        if !text.is_empty() {
            ctx.log("resolv.conf: zbudowany z DNS NetworkManagera");
            return text.into_bytes();
        }
    }
    ctx.log("[ UWAGA] resolv.conf: nie znaleziono działającego DNS - zostawiam oryginał");
    fs::read("/etc/resolv.conf").unwrap_or_default()
}

/// Przygotowanie pacmana w chroocie: resolv.conf, mirrorlist, keyring
/// i synchronizacja baz (`-Sy`). Wymaga sieci (preflight to sprawdza).
fn prepare_pacman(ctx: &Ctx, target: &Path) -> Result<()> {
    // resolv.conf: w celu bywa wiszącym symlinkiem; NM nadpisze po starcie.
    let resolv = working_resolv_conf(ctx);
    let target_resolv = target.join("etc/resolv.conf");
    if target_resolv.symlink_metadata().is_ok() {
        remove_file_if_exists(&target_resolv);
    }
    if !resolv.is_empty() {
        fs::write(&target_resolv, &resolv)?;
    }
    // mirrorlist: kopia z live, jeśli w celu brak/pusty.
    let target_mirrorlist = target.join("etc/pacman.d/mirrorlist");
    let mirrorlist_empty = fs::metadata(&target_mirrorlist)
        .map(|meta| meta.len() == 0)
        .unwrap_or(true);
    if mirrorlist_empty && Path::new("/etc/pacman.d/mirrorlist").exists() {
        fs::copy("/etc/pacman.d/mirrorlist", &target_mirrorlist)?;
        ctx.log("mirrorlist: skopiowano z live");
    }

    // Keyring celu (squashfs nie niesie zaufanych kluczy).
    chroot_run(ctx, target, "pacman-key", &["--init"])?;
    let keyring = if cfg!(target_arch = "aarch64") {
        "archlinuxarm"
    } else {
        "archlinux"
    };
    chroot_run(ctx, target, "pacman-key", &["--populate", keyring])?;
    chroot_run(ctx, target, "pacman", &["-Sy", "--noconfirm"])
        .map_err(|error| error.into_reversible())?;
    Ok(())
}

/// Instalacja pakietów DE i dodatkowych programów w chroocie (prawdziwy
/// chroot, nie pacman --root). Puste obie listy = środowisko jest już
/// w squashfs (labwc/terminal) → no-op.
///
/// Pakiety DE są wymagane (błąd odwracalny). Dodatkowe programy są
/// opcjonalne: błąd (sieć/repozytorium/pakiet) trafia do logu z czytelnym
/// komunikatem i NIE przerywa instalacji systemu bazowego.
pub fn install_desktop_packages(ctx: &Ctx, plan: &InstallPlan) -> Result<()> {
    if plan.packages.is_empty() && plan.additional_packages.is_empty() {
        ctx.log(&format!(
            "Pakiety DE: brak dodatkowych dla profilu {} (jest w ISO)",
            plan.desktop
        ));
        return Ok(());
    }
    let target = &plan.mountpoint;
    if let Err(error) = prepare_pacman(ctx, target) {
        // Synchronizacja może stracić sieć już po wymazaniu dysku.
        // Tylko dodatkowe programy można wtedy pominąć.
        if plan.packages.is_empty() && error.kind == ErrorKind::Reversible {
            ctx.log(&format!("UWAGA: pomijam dodatkowe programy, synchronizacja pacmana nie powiodła się: {error}"));
            return Ok(());
        }
        return Err(error);
    }

    if !plan.packages.is_empty() {
        ctx.log(&format!(
            "Pakiety DE do instalacji w chroocie: {}",
            plan.packages.join(" ")
        ));
        let mut args: Vec<&str> = vec!["-S", "--noconfirm", "--needed"];
        args.extend(plan.packages.iter().map(String::as_str));
        chroot_run(ctx, target, "pacman", &args).map_err(|error| error.into_reversible())?;
    }

    if !plan.additional_packages.is_empty() {
        ctx.log(&format!(
            "Dodatkowe programy do instalacji w chroocie: {}",
            plan.additional_packages.join(" ")
        ));
        let mut args: Vec<&str> = vec!["-S", "--noconfirm", "--needed"];
        args.extend(plan.additional_packages.iter().map(String::as_str));
        match chroot_run(ctx, target, "pacman", &args) {
            Ok(()) => ctx.log(&format!(
                "Dodatkowe programy: zainstalowane ({})",
                plan.additional_packages.join(" ")
            )),
            Err(error) if error.is_cancelled() => return Err(error),
            // Odwracalne: system bazowy jest gotowy, pakiety można doinstalować
            // później (wymaga sieci). Nie przerywamy instalacji.
            Err(error) => ctx.log(&format!(
                "UWAGA: nie udało się zainstalować dodatkowych programów ({}): {error}. \
                 System bazowy jest gotowy — doinstaluj je później poleceniem pacman -S.",
                plan.additional_packages.join(" ")
            )),
        }
    }
    Ok(())
}

/// mkinitcpio w chroocie po dopisaniu btrfs do MODULES (idempotentnie).
pub fn build_initramfs(ctx: &Ctx, plan: &InstallPlan) -> Result<()> {
    let target = &plan.mountpoint;
    ensure_kernel(ctx, plan)?;
    normalize_mkinitcpio_conf(ctx, &target.join("etc/mkinitcpio.conf"))?;
    ctx.log("mkinitcpio -P (może potrwać kilka minut)…");
    chroot_run_timeout(ctx, target, "mkinitcpio", &["-P"], MKINITCPIO_TIMEOUT)?;
    // Weryfikacja: initramfs powstał.
    let boot = target.join("boot");
    let has_initramfs = fs::read_dir(&boot)
        .map(|entries| {
            entries.flatten().any(|entry| {
                let name = entry.file_name().to_string_lossy().to_string();
                name.starts_with("initramfs-") && name.ends_with(".img")
            })
        })
        .unwrap_or(false);
    if !has_initramfs {
        return Err(BackendError::new(
            "mkinitcpio nie utworzył initramfs-*.img w /boot",
        ));
    }
    Ok(())
}

/// Katalog z jądrem na nośniku live: `<install_dir>/boot/<arch>/`
/// wyliczony ze ścieżki squashfs (`…/fern/x86_64/airootfs.sfs`).
pub fn live_boot_dir(plan: &InstallPlan) -> Option<PathBuf> {
    let arch_dir = plan.source_squashfs.parent()?;
    let install_dir = arch_dir.parent()?;
    let candidate = install_dir.join("boot").join(arch_dir.file_name()?);
    if candidate.is_dir() {
        Some(candidate)
    } else {
        None
    }
}

/// Uzupełnienie jądra w `/boot` celu. Squashfs archiso NIE zawiera jądra
/// (żywy system bootuje je z nośnika), a mkinitcpio preset i GRUB go
/// wymagają. Kopiujemy pierwsze `vmlinuz-*` z nośnika live.
pub fn ensure_kernel(ctx: &Ctx, plan: &InstallPlan) -> Result<()> {
    let boot = plan.mountpoint.join("boot");
    ensure_dir(&boot)?;
    let has_kernel = fs::read_dir(&boot)?
        .flatten()
        .any(|entry| entry.file_name().to_string_lossy().starts_with("vmlinuz-"));
    if has_kernel {
        return Ok(());
    }
    let source_dir = live_boot_dir(plan).ok_or_else(|| {
        BackendError::new(format!(
            "brak jądra w {} i nie znalazłem katalogu boot na nośniku live",
            boot.display()
        ))
    })?;
    let mut kernels: Vec<PathBuf> = fs::read_dir(&source_dir)?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().starts_with("vmlinuz-"))
                .unwrap_or(false)
        })
        .collect();
    kernels.sort();
    let kernel = kernels.first().ok_or_else(|| {
        BackendError::new(format!(
            "brak pliku vmlinuz-* w {} (nośnik live bez jądra?)",
            source_dir.display()
        ))
    })?;
    let dest = boot.join(kernel.file_name().unwrap_or_default());
    fs::copy(kernel, &dest)?;
    ctx.log(&format!(
        "Jądro: skopiowano {} → {} (squashfs nie niesie /boot)",
        kernel.display(),
        dest.display()
    ));
    Ok(())
}

/// Normalizacja mkinitcpio.conf celu:
/// - HOOKS przepisane na `TARGET_HOOKS` (live ma hooki archiso, które na
///   zainstalowanym dysku czekają 30 s na nośnik i lądują w awaryjnej powłoce),
/// - `btrfs` dopisane do MODULES (root jest btrfs).
///
/// Idempotentne: druga linia nie zmienia pliku.
pub fn normalize_mkinitcpio_conf(_ctx: &Ctx, path: &Path) -> Result<()> {
    let text = fs::read_to_string(path)
        .map_err(|error| BackendError::new(format!("brak {}: {error}", path.display())))?;
    let mut modules_found = false;
    let mut hooks_found = false;
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        if line.trim_start().starts_with("MODULES=") {
            modules_found = true;
            if line.contains("btrfs") {
                lines.push(line.to_string());
            } else if let (Some(start), Some(end)) = (line.find('('), line.rfind(')')) {
                let mut inside = line[start + 1..end].trim().to_string();
                if !inside.is_empty() {
                    inside.push(' ');
                }
                inside.push_str("btrfs");
                lines.push(format!(
                    "{}({}){}",
                    &line[..start],
                    inside,
                    &line[end + 1..]
                ));
            } else {
                lines.push(line.to_string());
            }
        } else if line.trim_start().starts_with("HOOKS=") {
            hooks_found = true;
            lines.push(format!("HOOKS=({TARGET_HOOKS})"));
        } else {
            lines.push(line.to_string());
        }
    }
    if !modules_found {
        lines.push("MODULES=(btrfs)".to_string());
    }
    if !hooks_found {
        lines.push(format!("HOOKS=({TARGET_HOOKS})"));
    }
    let mut new_text = lines.join("\n");
    new_text.push('\n');
    fs::write(path, new_text)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excludes_cover_calamares_and_live_user() {
        assert!(COPY_EXCLUDES.contains(&"home/live"));
        assert!(COPY_EXCLUDES.contains(&"var/cache/pacman/pkg"));
    }

    #[test]
    fn strips_initial_session_section() {
        let text = "[terminal]\nvt = 1\n\n[initial_session]\ncommand = \"/usr/bin/trinit --user\"\nuser = \"live\"\n\n[default_session]\ncommand = \"tuigreet\"\nuser = \"greeter\"\n";
        let stripped = strip_initial_session(text);
        assert!(!stripped.contains("initial_session"));
        assert!(!stripped.contains("live"));
        assert!(stripped.contains("[terminal]"));
        assert!(stripped.contains("[default_session]"));
        assert!(stripped.contains("tuigreet"));
    }

    #[test]
    fn resolv_conf_stub_loopback_nie_jest_uzywalny() {
        assert!(!resolv_conf_usable(
            "nameserver 127.0.0.53\noptions edns0\n"
        ));
        assert!(!resolv_conf_usable("nameserver ::1\n"));
        assert!(!resolv_conf_usable(""));
        assert!(resolv_conf_usable("nameserver 10.0.2.3\n"));
        assert!(resolv_conf_usable(
            "nameserver 127.0.0.53\nnameserver 192.168.1.1\n"
        ));
    }

    #[test]
    fn mkinitcpio_conf_normalized_once() {
        let dir = crate::installer_backend::temp_dir_for_tests("mkinitcpio");
        let path = dir.join("mkinitcpio.conf");
        fs::write(
            &path,
            "HOOKS=(base udev archiso archiso_loop_mnt memdisk)\nMODULES=(virtio_blk)\n",
        )
        .unwrap();
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ctx = Ctx::new(None, cancel, None, false, true);
        normalize_mkinitcpio_conf(&ctx, &path).unwrap();
        normalize_mkinitcpio_conf(&ctx, &path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("btrfs").count(), 1, "{text}");
        assert!(text.contains("MODULES=(virtio_blk btrfs)"));
        assert!(text.contains(&format!("HOOKS=({TARGET_HOOKS})")));
        assert!(
            !text.contains("archiso"),
            "hooki live muszą zniknąć: {text}"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
