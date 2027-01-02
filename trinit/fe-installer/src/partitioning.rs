//! Partycjonowanie wybranego dysku (12b): wipefs, GPT (sgdisk albo sfdisk)
//! i mkfs.vfat na ESP. Partycjonowanie NIGDY nie dotyka innego dysku niż ten
//! z planu instalacji; przed każdym zapisem ponawiamy walidację celu
//! (`installer_backend::assert_target_safe`).

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::FileTypeExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::installer_backend::BackendError;
use crate::installer_backend::{
    self, assert_target_safe, command_exists, run, run_with_input, Ctx, InstallPlan, Result,
};

/// Domyślny rozmiar ESP dla GRUB (GRUB czyta btrfs sam, kernel nie musi
/// leżeć na ESP).
pub const ESP_SIZE_MIB: u64 = 512;

/// Rozmiar ESP zależny od bootloadera. Triboot (fork systemd-boot) nie ma
/// sterownika btrfs w firmware, więc na ESP trzyma kopie jądra i initramfs
/// per migawka — 512 MiB by się zapełniło. Decyzja: 1 GiB dla Triboota
/// (`docs/decyzje.md`, 2026-12-16).
pub fn esp_size_mib(bootloader: &installer_backend::Bootloader) -> u64 {
    match bootloader {
        installer_backend::Bootloader::Grub => ESP_SIZE_MIB,
        installer_backend::Bootloader::Triboot => 1024,
    }
}

/// Wynik partycjonowania: cały dysk + dwie partycje.
#[derive(Clone, Debug)]
pub struct DiskLayout {
    pub disk: PathBuf,
    pub esp_index: u32,
    root_index: u32,
    pub esp: PathBuf,
    pub root: PathBuf,
}

impl DiskLayout {
    /// Czy ścieżki nadal wyglądają na ten sam dysk (ponowna walidacja
    /// przed kolejnymi krokami destrukcyjnymi).
    pub fn revalidate(&self) -> Result<()> {
        for (index, part) in [(self.esp_index, &self.esp), (self.root_index, &self.root)] {
            if part != &partition_path(&self.disk, index)
                || !fs::symlink_metadata(part)?.file_type().is_block_device()
                || !is_partition_of(part, &self.disk, index)?
            {
                return Err(BackendError::new(format!(
                    "nie można potwierdzić pochodzenia partycji {}",
                    part.display()
                )));
            }
        }
        Ok(())
    }
}

/// Porównujemy katalogi sysfs, także gdy urządzenie to loop lub NVMe.
fn is_partition_of(part: &Path, disk: &Path, index: u32) -> Result<bool> {
    let sysfs = |path: &Path| -> Result<PathBuf> {
        let name = path
            .file_name()
            .ok_or_else(|| BackendError::new("brak nazwy urządzenia"))?;
        Ok(fs::canonicalize(Path::new("/sys/class/block").join(name))?)
    };
    let part = sysfs(part)?;
    let parent = sysfs(disk)?;
    Ok(part.parent() == Some(parent.as_path())
        && fs::read_to_string(part.join("partition"))?.trim() == index.to_string())
}

/// Wymazanie dysku, utworzenie GPT (ESP + root) i mkfs.vfat na ESP.
/// Root (btrfs) formatuje `btrfs_subvolumes::setup` po zamontowaniu top-level.
pub fn prepare_disk(ctx: &Ctx, plan: &InstallPlan) -> Result<DiskLayout> {
    let disk = &plan.target_disk;
    // Twarda walidacja: to naprawdę wybrany dysk, nie live/system/swap.
    assert_target_safe(disk, plan.test_mode)?;
    ctx.log(&format!(
        "Partycjonowanie: {}",
        installer_backend::describe_disk(disk)
    ));
    let disk_str = path_str(disk)?;
    if let crate::disk_plan::Mode::Keep(selection) = &plan.partitioning {
        return prepare_selected(ctx, selection);
    }
    let esp_mib = esp_size_mib(&plan.bootloader);

    // 1. Wyczyszczenie sygnatur (GPT, MBR, fs, raid...).
    // Obraz-plik w trybie testowym nie jest „całym dyskiem” dla wipefs,
    // więc wymuszamy (--force) usunięcie zagnieżdżonej tablicy.
    if plan.test_mode {
        run(ctx, "wipefs", &["--force", "-a", disk_str])?;
    } else {
        run(ctx, "wipefs", &["-a", disk_str])?;
    }
    // 2. Tablica GPT.
    if command_exists("sgdisk") {
        run(ctx, "sgdisk", &["--zap-all", disk_str])?;
        run(
            ctx,
            "sgdisk",
            &[
                "-n",
                &format!("1:1MiB:+{esp_mib}MiB"),
                "-t",
                "1:ef00",
                "-c",
                "1:FERNESP",
                disk_str,
            ],
        )?;
        run(
            ctx,
            "sgdisk",
            &["-n", "2:0:0", "-t", "2:8300", "-c", "2:FERNROOT", disk_str],
        )?;
    } else if command_exists("sfdisk") {
        let script = gpt_script(esp_mib);
        run_with_input(
            ctx,
            "sfdisk",
            &["--wipe", "always", disk_str],
            script.as_bytes(),
        )?;
    } else {
        return Err(BackendError::new(
            "brak sgdisk i sfdisk — nie ma czym partycjonować",
        ));
    }

    // 3. Powiadomienie jądra o nowej tablicy i czekanie na węzły.
    reread_partitions(ctx, disk);
    let esp = partition_path(disk, 1);
    let root = partition_path(disk, 2);
    wait_for_path(&esp, Duration::from_secs(10))?;
    wait_for_path(&root, Duration::from_secs(10))?;

    // 4. Ponowna walidacja po zmianie tablicy, przed mkfs.
    assert_target_safe(disk, plan.test_mode)?;

    let layout = DiskLayout {
        disk: disk.clone(),
        esp_index: 1,
        root_index: 2,
        esp,
        root,
    };
    layout.revalidate()?;
    // 5. ESP: FAT32. Root: btrfs w btrfs_subvolumes::setup.
    run(
        ctx,
        "mkfs.vfat",
        &["-F", "32", "-n", "FERNESP", path_str(&layout.esp)?],
    )?;

    ctx.log(&format!(
        "Partycje: ESP={} root={}",
        layout.esp.display(),
        layout.root.display()
    ));
    Ok(layout)
}

/// Oddzielna ścieżka bez czyszczenia dysku. Przed zapisem ponownie
/// porównujemy cały układ, a po zapisie sprawdzamy również stare partycje.
fn prepare_selected(ctx: &Ctx, selection: &crate::disk_plan::Selection) -> Result<DiskLayout> {
    use crate::disk_plan::Table;
    let disk = &selection.table.disk;
    let script = selection.script()?;
    let unchanged = || -> Result<()> {
        if Table::scan(disk)? != selection.table {
            return Err(BackendError::new(
                "Układ dysku zmienił się od potwierdzenia. Przerwano instalację.",
            ));
        }
        Ok(())
    };
    unchanged()?;
    if let Some(n) = selection.esp {
        let path = selection.table.path(n);
        let mount = Path::new("/run/fern-check-esp");
        ctx.mount(
            path_str(&path)?,
            mount,
            Some("vfat"),
            &["ro", "nodev", "noexec", "nosuid"],
        )?;
        let result = crate::bootloader::check_shared_esp(ctx, mount, selection.dual);
        ctx.umount_path(mount)?;
        result?;
        unchanged()?;
    }
    if !script.is_empty() {
        let mut args = vec![
            "--lock=yes",
            "--wipe",
            "never",
            "--wipe-partitions",
            "never",
        ];
        if !selection.empty_disk() {
            args.push("--append");
        }
        args.push(path_str(disk)?);
        ctx.log(&format!("Nowe partycje GPT: {script}"));
        run_with_input(ctx, "sfdisk", &args, script.as_bytes())?;
        reread_partitions(ctx, disk);
    }
    let after = Table::scan(disk)?;
    let (esp_index, root_index) = selection.check_result(&after)?;
    let layout = DiskLayout {
        disk: disk.clone(),
        esp_index,
        root_index,
        esp: after.path(esp_index),
        root: after.path(root_index),
    };
    layout.revalidate()?;
    if selection.esp.is_none() {
        run(
            ctx,
            "mkfs.vfat",
            &["-F", "32", "-n", "FERNESP", path_str(&layout.esp)?],
        )?;
    }
    ctx.log(&format!(
        "EFI: {}. Do formatowania Btrfs: {}",
        layout.esp.display(),
        layout.root.display()
    ));
    Ok(layout)
}

/// Skrypt GPT dla `sfdisk` (gdy brak sgdisk): ESP 512 MiB od 1 MiB, root reszta.
pub fn gpt_script(esp_mib: u64) -> String {
    // 1 sektor = 512 B; start 2048 = 1 MiB.
    let esp_sectors = esp_mib * 1024 * 1024 / 512;
    format!(
        "label: gpt\n\
         start=2048, size={esp_sectors}, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, name=\"FERNESP\"\n\
         type=0FC63DAF-8483-4772-8E79-3D69D8477DE4, name=\"FERNROOT\"\n"
    )
}

/// Ścieżka partycji `index` (1-based) dla dysku `disk`:
/// `/dev/sda` → `/dev/sda1`, `/dev/nvme0n1` → `/dev/nvme0n1p1`,
/// `/dev/mmcblk0` → `/dev/mmcblk0p1`.
pub fn partition_path(disk: &Path, index: u32) -> PathBuf {
    let name = disk
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let ends_with_digit = name
        .chars()
        .last()
        .map(|c| c.is_ascii_digit())
        .unwrap_or(false);
    let mut new_name = OsString::from(name);
    if ends_with_digit {
        new_name.push("p");
    }
    new_name.push(index.to_string());
    disk.with_file_name(new_name)
}

/// `partprobe`/`partx` (jeśli jest) + krótkie odczekanie na udev.
fn reread_partitions(ctx: &Ctx, disk: &Path) {
    let disk_str = disk.display().to_string();
    if command_exists("partprobe") {
        if let Err(error) = run(ctx, "partprobe", &[&disk_str]) {
            ctx.log(&format!("UWAGA: partprobe: {error}"));
        }
    } else if command_exists("partx") {
        if let Err(error) = run(ctx, "partx", &["-u", &disk_str]) {
            ctx.log(&format!("UWAGA: partx -u: {error}"));
        }
    }
    if command_exists("udevadm") {
        let _ = run(ctx, "udevadm", &["settle", "--timeout=5"]);
    }
}

/// Czekanie aż węzeł partycji pojawi się w /dev (udev może mieć opóźnienie).
fn wait_for_path(path: &Path, timeout: Duration) -> Result<()> {
    let started = std::time::Instant::now();
    while started.elapsed() < timeout {
        if path.exists() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(BackendError::new(format!(
        "partycja {} nie pojawiła się w ciągu {:.0} s",
        path.display(),
        timeout.as_secs_f64()
    )))
}

fn path_str(path: &Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| BackendError::new(format!("ścieżka nie jest UTF-8: {}", path.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partition_names() {
        assert_eq!(
            partition_path(Path::new("/dev/sda"), 1),
            PathBuf::from("/dev/sda1")
        );
        assert_eq!(
            partition_path(Path::new("/dev/vdb"), 2),
            PathBuf::from("/dev/vdb2")
        );
        assert_eq!(
            partition_path(Path::new("/dev/nvme0n1"), 1),
            PathBuf::from("/dev/nvme0n1p1")
        );
        assert_eq!(
            partition_path(Path::new("/dev/mmcblk0"), 2),
            PathBuf::from("/dev/mmcblk0p2")
        );
    }

    #[test]
    fn gpt_script_has_both_partitions() {
        let script = gpt_script(512);
        assert!(script.contains("label: gpt"));
        assert!(script.contains("size=1048576"));
        assert!(script.contains("FERNESP"));
        assert!(script.contains("FERNROOT"));
        assert!(script.contains("C12A7328-F81F-11D2-BA4B-00A0C93EC93B"));
    }

    #[test]
    fn esp_wiekszy_dla_triboota() {
        use crate::installer_backend::Bootloader;
        assert_eq!(esp_size_mib(&Bootloader::Grub), 512);
        assert_eq!(esp_size_mib(&Bootloader::Triboot), 1024);
    }
}
