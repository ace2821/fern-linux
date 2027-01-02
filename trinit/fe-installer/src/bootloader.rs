//! Bootloader (12b): GRUB (grub-install + grub-mkconfig) albo Triboot
//! (fork systemd-boot: binarka na ESP + loader.conf + wpisy + kopie jądra).
//!
//! Format Triboota wg docs/triboot-rekon-repo.md / triboot-rekon-triboot-format.md:
//! - konfiguracja: `loader/loader.conf` i wpisy `loader/entries/*.conf`
//!   w KORZENIU ESP (nie `EFI/fern/`), binarka `EFI/fern/tribootx64.efi`,
//! - ścieżki `linux`/`initrd` w wpisach są BEZWZGLĘDNE WZGLĘDEM KORZENIA ESP
//!   (np. `/EFI/fern/boot/vmlinuz-linux-zen`), nie względem katalogu wpisu,
//! - firmware nie czyta btrfs, więc jądro i initramfs muszą leżeć na ESP.
//!
//! Wspólny wymóg obu: `init=/usr/bin/trinit` w parametrach jądra.

use std::fs;
use std::path::{Path, PathBuf};

use crate::fstab_generator::uuid_of;
use crate::installer_backend::BackendError;
use crate::installer_backend::{command_exists, ensure_dir, run, Ctx, InstallPlan, Result};
use crate::partitioning::DiskLayout;
use crate::system_copy::chroot_run;

#[cfg(target_arch = "aarch64")]
const GRUB_TARGET: &str = "--target=arm64-efi";
#[cfg(not(target_arch = "aarch64"))]
const GRUB_TARGET: &str = "--target=x86_64-efi";
const GRUB_PATH: &str = if cfg!(target_arch = "aarch64") {
    "EFI/fern/grubaa64.efi"
} else {
    "EFI/fern/grubx64.efi"
};
const GRUB_FALLBACK: &str = if cfg!(target_arch = "aarch64") {
    "BOOTAA64.EFI"
} else {
    "BOOTX64.EFI"
};

/// Parametr jądra uruchamiający własny init Fern Linux.
pub const INIT_PARAM_VALUE: &str = "init=/usr/bin/trinit";

/// Instalacja bootloadera wybranego w planie + weryfikacja.
pub fn install(ctx: &Ctx, plan: &InstallPlan, layout: &DiskLayout) -> Result<()> {
    layout.revalidate()?;
    let esp_mount = plan.mountpoint.join("boot/efi");
    ctx.mount(
        layout.esp.to_str().unwrap_or_default(),
        &esp_mount,
        Some("vfat"),
        &[],
    )?;
    match plan.bootloader {
        crate::installer_backend::Bootloader::Grub => install_grub(ctx, plan, layout),
        crate::installer_backend::Bootloader::Triboot => install_triboot(ctx, plan, layout),
    }
}

// ---------------------------------------------------------------------------
// GRUB
// ---------------------------------------------------------------------------

/// Treść /etc/default/grub po aktualizacji: jedna linia
/// GRUB_CMDLINE_LINUX_DEFAULT (nadpisywana w całości, idempotentnie),
/// zachowane pozostałe linie i uzupełnione brakujące klucze bazowe.
pub fn grub_default_content(current: &str, cmdline: &str) -> String {
    let desired = format!("GRUB_CMDLINE_LINUX_DEFAULT=\"{cmdline}\"");
    let mut lines: Vec<String> = Vec::new();
    let mut replaced = false;
    for line in current.lines() {
        // Pakiet z Arch Linux ustawia własną nazwę. Przy dual boocie
        // użytkownik musi odróżnić wpis Fern od istniejącego Archa.
        if line.trim_start().starts_with("GRUB_DISTRIBUTOR=") {
            continue;
        }
        if line.trim_start().starts_with("GRUB_CMDLINE_LINUX_DEFAULT=") {
            if !replaced {
                lines.push(desired.clone());
                replaced = true;
            }
        } else {
            lines.push(line.to_string());
        }
    }
    if !replaced {
        lines.push(desired);
    }
    for (key, value) in [
        ("GRUB_DEFAULT", "0".to_string()),
        ("GRUB_TIMEOUT", "3".to_string()),
        // Skrypt 10_linux dopisuje nazwę jądra do nazwy dystrybucji.
        ("GRUB_DISTRIBUTOR", "\"Fern\"".to_string()),
    ] {
        if !lines
            .iter()
            .any(|line| line.trim_start().starts_with(&format!("{key}=")))
        {
            lines.push(format!("{key}={value}"));
        }
    }
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

fn install_grub(ctx: &Ctx, plan: &InstallPlan, layout: &DiskLayout) -> Result<()> {
    let target = &plan.mountpoint;
    let shared = matches!(&plan.partitioning,crate::disk_plan::Mode::Keep(s) if s.esp.is_some());
    if shared {
        let esp = target.join("boot/efi");
        if esp.join("EFI/fern").try_exists()? {
            return Err(BackendError::new("Katalog EFI/fern już istnieje"));
        }
        let entries = other_loaders(&esp)?;
        if !entries.is_empty() {
            let uuid = uuid_of(ctx, &layout.esp)?;
            let custom = target.join("etc/grub.d/40_custom");
            let mut file = fs::OpenOptions::new().append(true).open(custom)?;
            use std::io::Write;
            file.write_all(chain_entries(&entries, &uuid)?.as_bytes())?;
        }
    }
    let grub_default = target.join("etc/default/grub");
    let current = fs::read_to_string(&grub_default).unwrap_or_default();
    let cmdline = "loglevel=3 quiet splash init=/usr/bin/trinit";
    fs::write(&grub_default, grub_default_content(&current, cmdline))?;
    ctx.log(&format!(
        "GRUB: /etc/default/grub zaktualizowany ({cmdline})"
    ));

    let mut args = vec![
        GRUB_TARGET,
        "--efi-directory=/boot/efi",
        "--bootloader-id=fern",
    ];
    if plan.test_mode || shared {
        // Chroot ma osobny sysfs. Na współdzielonej ESP rejestrujemy Fern
        // dopiero po weryfikacji grub.cfg, przez efibootmgr systemu live.
        args.push("--no-nvram");
    }
    match chroot_run(ctx, target, "grub-install", &args) {
        Ok(()) => {}
        Err(error) if !plan.test_mode && !shared => {
            ctx.log(&format!(
                "UWAGA: grub-install z NVRAM nie udał się ({error}); ponawiam --no-nvram"
            ));
            args.push("--no-nvram");
            chroot_run(ctx, target, "grub-install", &args)?;
        }
        Err(error) => return Err(error),
    }

    // Fallback dla firmware: \EFI\BOOT\BOOTX64.EFI (gdy NVRAM nie ma wpisu).
    if !shared {
        copy_grub_fallback(ctx, plan)?;
    }

    chroot_run(ctx, target, "grub-mkconfig", &["-o", "/boot/grub/grub.cfg"])?;

    // Weryfikacja z retry: grub-mkconfig sam dokłada rootflags=subvol=@ dla btrfs.
    let cfg_path = target.join("boot/grub/grub.cfg");
    let mut cfg = fs::read_to_string(&cfg_path).unwrap_or_default();
    if !cfg.contains("rootflags=subvol=@") {
        ctx.log("GRUB: brak rootflags=subvol=@ w grub.cfg — dopisuję ręcznie i generuję ponownie");
        let current = fs::read_to_string(&grub_default).unwrap_or_default();
        let cmdline = format!("{cmdline} rootflags=subvol=@");
        fs::write(&grub_default, grub_default_content(&current, &cmdline))?;
        chroot_run(ctx, target, "grub-mkconfig", &["-o", "/boot/grub/grub.cfg"])?;
        cfg = fs::read_to_string(&cfg_path).unwrap_or_default();
    }
    if !cfg.contains(INIT_PARAM_VALUE) {
        return Err(BackendError::new(
            "grub.cfg nie zawiera init=/usr/bin/trinit",
        ));
    }
    if !cfg.contains("root=UUID=") {
        return Err(BackendError::new("grub.cfg nie zawiera root=UUID="));
    }
    if !cfg.contains("rootflags=subvol=@") {
        return Err(BackendError::new("grub.cfg nie zawiera rootflags=subvol=@"));
    }
    if shared {
        if matches!(&plan.partitioning,crate::disk_plan::Mode::Keep(s) if s.dual)
            && !cfg.contains("chainloader '/EFI/")
        {
            return Err(BackendError::new("Brak wpisu drugiego systemu w grub.cfg"));
        }
        let loader = format!("\\{}", GRUB_PATH.replace('/', "\\"));
        run(
            ctx,
            "efibootmgr",
            &[
                "--create",
                "--disk",
                layout.disk.to_str().unwrap_or_default(),
                "--part",
                &layout.esp_index.to_string(),
                "--label",
                "Fern Linux",
                "--loader",
                &loader,
            ],
        )?;
    }
    ctx.log("GRUB: zainstalowany i zweryfikowany");
    Ok(())
}

/// Kopia GRUB-a do ścieżki fallback firmware.
fn copy_grub_fallback(ctx: &Ctx, plan: &InstallPlan) -> Result<()> {
    let efi_dir = plan.mountpoint.join("boot/efi");
    let source = efi_dir.join(GRUB_PATH);
    let fallback_dir = efi_dir.join("EFI/BOOT");
    if !source.is_file() || fs::metadata(&source)?.len() == 0 {
        return Err(BackendError::new(format!(
            "brak poprawnego {GRUB_PATH} — nie można utworzyć {GRUB_FALLBACK}"
        )));
    }
    ensure_dir(&fallback_dir)?;
    fs::copy(&source, fallback_dir.join(GRUB_FALLBACK))?;
    ctx.log(&format!("GRUB: fallback EFI/BOOT/{GRUB_FALLBACK}"));
    Ok(())
}

// ---------------------------------------------------------------------------
// Triboot
// ---------------------------------------------------------------------------

/// Treść wpisu Triboota (format systemd-boot). `kernel`/`initrd` to ścieżki
/// bezwzględne względem korzenia ESP (z wiodącym `/`).
pub fn triboot_entry(title: &str, kernel: &str, initrd: &str, root_uuid: &str) -> String {
    format!(
        "title {title}\n\
         linux {kernel}\n\
         initrd {initrd}\n\
         options root=UUID={root_uuid} rw rootflags=subvol=@ init=/usr/bin/trinit\n"
    )
}

/// Nazwa pliku wpisu Triboota w katalogu entries.
pub const TRIBOOT_ENTRY_NAME: &str = "fern.conf";

/// Treść loader.conf Triboota. `default` wskazuje nazwę pliku wpisu.
pub fn triboot_loader_conf() -> String {
    format!("timeout 3\ndefault {TRIBOOT_ENTRY_NAME}\neditor no\n")
}

fn install_triboot(ctx: &Ctx, plan: &InstallPlan, layout: &DiskLayout) -> Result<()> {
    let target = &plan.mountpoint;
    let esp = target.join("boot/efi");
    let efi_source = &plan.triboot_efi_source;
    if !efi_source.exists() {
        return Err(BackendError::new(format!(
            "brak binarki Triboota {} (pakiet triboot nie zainstalowany?)",
            efi_source.display()
        )));
    }
    let fern_dir = esp.join("EFI/fern");
    let boot_dir = fern_dir.join("boot");
    // Konfiguracja Triboota leży w KORZENIU ESP (`loader/...`), nie pod
    // EFI/fern: boot.c czyta `\loader\loader.conf` i `\loader\entries`
    // (potwierdzone bootem z dysku przez Triboota). Ścieżki linux/initrd
    // w wpisach są bezwzględne względem korzenia ESP.
    let loader_dir = esp.join("loader");
    let entries_dir = loader_dir.join("entries");
    for dir in [&fern_dir, &boot_dir, &loader_dir, &entries_dir] {
        ensure_dir(dir)?;
    }

    // 1. Binarka + fallback firmware.
    fs::copy(efi_source, fern_dir.join("tribootx64.efi"))?;
    ensure_dir(&esp.join("EFI/BOOT"))?;
    fs::copy(efi_source, esp.join("EFI/BOOT/BOOTX64.EFI"))?;

    // 2. Jądro + initramfs z celu na ESP (firmware nie czyta btrfs).
    let (kernel_src, initrd_src) = find_kernel_and_initrd(target)?;
    let kernel_name = kernel_src
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "vmlinuz-linux".to_string());
    let initrd_name = initrd_src
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "initramfs-linux.img".to_string());
    fs::copy(&kernel_src, boot_dir.join(&kernel_name))?;
    fs::copy(&initrd_src, boot_dir.join(&initrd_name))?;

    // 3. loader.conf w korzeniu ESP: loader/loader.conf.
    fs::write(loader_dir.join("loader.conf"), triboot_loader_conf())?;

    // 4. Wpis: ścieżki bezwzględne względem korzenia ESP.
    let root_uuid = uuid_of(ctx, &layout.root)?;
    let entry = triboot_entry(
        "Fern Linux",
        &format!("/EFI/fern/boot/{kernel_name}"),
        &format!("/EFI/fern/boot/{initrd_name}"),
        &root_uuid,
    );
    fs::write(entries_dir.join(TRIBOOT_ENTRY_NAME), entry)?;
    ctx.log(&format!(
        "Triboot: wpis ESP/loader/entries/{TRIBOOT_ENTRY_NAME} (root UUID {root_uuid})"
    ));

    // 5. Wpis NVRAM (best effort — w trybie testowym pomijamy).
    if !plan.test_mode && command_exists("efibootmgr") {
        let disk = layout.disk.to_str().unwrap_or_default();
        if let Err(error) = run(
            ctx,
            "efibootmgr",
            &[
                "-c",
                "-d",
                disk,
                "-p",
                "1",
                "-L",
                "Fern",
                "-l",
                "\\EFI\\fern\\tribootx64.efi",
            ],
        ) {
            ctx.log(&format!(
                "UWAGA: efibootmgr: {error} (fallback BOOTX64.EFI)"
            ));
        }
    }
    ctx.log("Triboot: zainstalowany");
    Ok(())
}

/// Najstarszy `vmlinuz-*` i `initramfs-*.img` z /boot celu (posortowane).
fn find_kernel_and_initrd(target: &Path) -> Result<(PathBuf, PathBuf)> {
    let boot = target.join("boot");
    let entries = fs::read_dir(&boot)
        .map_err(|error| BackendError::new(format!("brak {}: {error}", boot.display())))?;
    let mut kernels: Vec<PathBuf> = Vec::new();
    let mut initrds: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("vmlinuz-") {
            kernels.push(entry.path());
        } else if name.starts_with("initramfs-") && name.ends_with(".img") {
            initrds.push(entry.path());
        }
    }
    kernels.sort();
    initrds.sort();
    let kernel = kernels
        .first()
        .cloned()
        .ok_or_else(|| BackendError::new("brak jądra vmlinuz-* w /boot celu"))?;
    let initrd = initrds
        .first()
        .cloned()
        .ok_or_else(|| BackendError::new("brak initramfs-*.img w /boot celu"))?;
    Ok((kernel, initrd))
}

// ---------------------------------------------------------------------------
// Weryfikacja
// ---------------------------------------------------------------------------

/// Weryfikacja artefaktów bootloadera na celu (bez rebootu przy błędzie).
pub fn verify(ctx: &Ctx, plan: &InstallPlan) -> Result<()> {
    let target = &plan.mountpoint;
    match plan.bootloader {
        crate::installer_backend::Bootloader::Grub => {
            let cfg_path = target.join("boot/grub/grub.cfg");
            let cfg = fs::read_to_string(&cfg_path).map_err(|error| {
                BackendError::new(format!("brak {}: {error}", cfg_path.display()))
            })?;
            if !cfg.contains(INIT_PARAM_VALUE) {
                return Err(BackendError::new("GRUB: grub.cfg bez init=/usr/bin/trinit"));
            }
            if !target.join("boot/efi").join(GRUB_PATH).exists() {
                return Err(BackendError::new(format!("GRUB: brak {GRUB_PATH} na ESP")));
            }
            ctx.log("Weryfikacja GRUB: OK");
        }
        crate::installer_backend::Bootloader::Triboot => {
            let entry = target
                .join("boot/efi/loader/entries")
                .join(TRIBOOT_ENTRY_NAME);
            let text = fs::read_to_string(&entry)
                .map_err(|error| BackendError::new(format!("brak {}: {error}", entry.display())))?;
            if !text.contains(INIT_PARAM_VALUE) {
                return Err(BackendError::new("Triboot: wpis bez init=/usr/bin/trinit"));
            }
            if !text.contains("linux /EFI/") || !text.contains("initrd /EFI/") {
                return Err(BackendError::new(
                    "Triboot: ścieżki linux/initrd muszą być bezwzględne względem korzenia ESP",
                ));
            }
            if !target.join("boot/efi/EFI/fern/tribootx64.efi").exists() {
                return Err(BackendError::new("Triboot: brak tribootx64.efi na ESP"));
            }
            ctx.log("Weryfikacja Triboot: OK");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grub_default_replaces_line_idempotently() {
        let current = "GRUB_DEFAULT=0\nGRUB_CMDLINE_LINUX_DEFAULT=\"quiet\"\nGRUB_TIMEOUT=5\n";
        let once = grub_default_content(current, "loglevel=3 quiet splash init=/usr/bin/trinit");
        let twice = grub_default_content(&once, "loglevel=3 quiet splash init=/usr/bin/trinit");
        assert_eq!(once, twice);
        assert_eq!(once.matches("GRUB_CMDLINE_LINUX_DEFAULT=").count(), 1);
        assert!(once.contains("init=/usr/bin/trinit"));
        assert!(once.contains("GRUB_TIMEOUT=5"));
    }

    #[test]
    fn grub_menu_distinguishes_fern_from_arch() {
        let config = grub_default_content("GRUB_DISTRIBUTOR=Arch", "quiet");
        assert!(config.contains("GRUB_DISTRIBUTOR=\"Fern\""));
        assert!(!config.contains("=Arch"));
    }

    #[test]
    fn grub_default_adds_missing_keys() {
        let text = grub_default_content("", "quiet");
        assert!(text.contains("GRUB_DEFAULT=0"));
        assert!(text.contains("GRUB_TIMEOUT=3"));
        assert!(text.contains("GRUB_DISTRIBUTOR=\"Fern\""));
    }

    #[test]
    fn triboot_entry_uses_esp_absolute_paths() {
        let entry = triboot_entry(
            "Fern Linux",
            "/EFI/fern/boot/vmlinuz-linux-zen",
            "/EFI/fern/boot/initramfs-linux-zen.img",
            "1111-2222",
        );
        assert!(entry.contains("linux /EFI/fern/boot/vmlinuz-linux-zen"));
        assert!(entry.contains("initrd /EFI/fern/boot/initramfs-linux-zen.img"));
        assert!(entry.contains("root=UUID=1111-2222"));
        assert!(entry.contains("rootflags=subvol=@"));
        assert!(entry.contains("init=/usr/bin/trinit"));
    }

    #[test]
    fn loader_conf_defaults_to_fern_entry() {
        let conf = triboot_loader_conf();
        assert!(conf.contains(&format!("default {TRIBOOT_ENTRY_NAME}")));
        assert!(conf.contains("timeout 3"));
    }
}

/// Wspólna ESP jest sprawdzana tylko do odczytu przed zapisem GPT.
pub fn check_shared_esp(ctx: &Ctx, esp: &Path, dual: bool) -> Result<()> {
    let writable = fs::read_to_string("/proc/mounts")?.lines().any(|line| {
        let mut fields = line.split_whitespace().skip(1);
        fields.next() == Some("/sys/firmware/efi/efivars")
            && fields.next() == Some("efivarfs")
            && fields
                .next()
                .is_some_and(|s| s.split(',').any(|flag| flag == "rw"))
    });
    if !writable {
        return Err(BackendError::new(
            "Uruchom instalator w trybie UEFI z dostępnymi zmiennymi EFI.",
        ));
    }
    run(ctx, "efibootmgr", &[])?;
    if esp.join("EFI/fern").try_exists()? {
        return Err(BackendError::new(
            "Na EFI istnieje już katalog Fern. Nie nadpisano go.",
        ));
    }
    let out = crate::installer_backend::capture(
        ctx,
        "df",
        &["--output=avail", "-k", esp.to_str().unwrap_or_default()],
    )?;
    if out
        .stdout
        .lines()
        .last()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or_default()
        < 16384
    {
        return Err(BackendError::new(
            "Na partycji EFI potrzeba 16 MiB wolnego miejsca.",
        ));
    }
    if dual && other_loaders(esp)?.is_empty() {
        return Err(BackendError::new(
            "Nie znaleziono programu rozruchowego innego systemu na wybranej partycji EFI.",
        ));
    }
    Ok(())
}

fn other_loaders(esp: &Path) -> Result<Vec<(String, String)>> {
    let mut entries = Vec::new();
    let dir = esp.join("EFI");
    if !dir.try_exists()? {
        return Ok(entries);
    }
    let suffix = if cfg!(target_arch = "aarch64") {
        "aa64"
    } else {
        "x64"
    };
    let names = [
        format!("shim{suffix}.efi"),
        format!("grub{suffix}.efi"),
        format!("systemd-boot{suffix}.efi"),
        format!("refind_{suffix}.efi"),
    ];
    for item in fs::read_dir(dir)? {
        let item = item?;
        let Some(name) = item.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !item.file_type()?.is_dir()
            || !safe_efi_component(&name)
            || name.eq_ignore_ascii_case("fern")
        {
            continue;
        }
        if name.eq_ignore_ascii_case("Microsoft") && item.path().join("Boot/bootmgfw.efi").is_file()
        {
            entries.push((
                "Windows Boot Manager".into(),
                format!("/EFI/{name}/Boot/bootmgfw.efi"),
            ));
        } else if let Some(loader) = names
            .iter()
            .find(|loader| item.path().join(loader).is_file())
        {
            entries.push((name.clone(), format!("/EFI/{name}/{loader}")));
        }
    }
    if entries.is_empty() && esp.join("EFI/BOOT").join(GRUB_FALLBACK).is_file() {
        entries.push(("UEFI".into(), format!("/EFI/BOOT/{GRUB_FALLBACK}")));
    }
    entries.sort();
    Ok(entries)
}

fn safe_efi_component(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._- ".contains(&c))
}

fn chain_entries(entries: &[(String, String)], uuid: &str) -> Result<String> {
    if uuid.is_empty() || !uuid.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-') {
        return Err(BackendError::new("Nieprawidłowy UUID partycji EFI"));
    }
    let mut config = String::new();
    for (name, path) in entries {
        if !safe_efi_component(name)
            || !path.starts_with("/EFI/")
            || !path[1..].split('/').all(safe_efi_component)
        {
            return Err(BackendError::new("Nieprawidłowa ścieżka programu EFI"));
        }
        config.push_str(&format!("\nmenuentry '{name}' {{\n    search --no-floppy --fs-uuid --set=root {uuid}\n    chainloader '{path}'\n}}\n"));
    }
    Ok(config)
}

#[cfg(test)]
mod shared_tests {
    use super::*;
    #[test]
    fn windows_entry_uses_shared_efi() {
        let path = "/EFI/Microsoft/Boot/bootmgfw.efi";
        let cfg =
            chain_entries(&[("Windows Boot Manager".into(), path.into())], "ABCD-1234").unwrap();
        assert!(cfg.contains("search --no-floppy --fs-uuid --set=root ABCD-1234"));
        assert!(cfg.contains(&format!("chainloader '{path}'")));
    }
    #[test]
    fn untrusted_efi_names_never_become_grub_commands() {
        for name in ["..", "'", "$x", "a\nb", "a;b", "abc/evil"] {
            assert!(!safe_efi_component(name))
        }
        assert!(chain_entries(&[], "ABCD-1234\nexit").is_err());
    }
}
