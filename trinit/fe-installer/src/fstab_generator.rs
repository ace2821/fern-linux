//! Generator `/etc/fstab` (12b) po UUID: btrfs z subwoluminami + ESP vfat.
//! fstab piszemy dopiero po mkfs (UUID-y istnieją) i po skopiowaniu systemu
//! (katalogi /home, /var/cache… są już na swoich subwoluminach).

use std::fs;
use std::path::Path;

use crate::btrfs_subvolumes::SUBVOLUMES;
use crate::installer_backend::BackendError;
use crate::installer_backend::{capture, command_exists, Ctx, InstallPlan, Result};
use crate::partitioning::DiskLayout;

/// Odczyt UUID partycji (`blkid`, fallback `lsblk`).
pub fn uuid_of(ctx: &Ctx, device: &Path) -> Result<String> {
    let device_str = device
        .to_str()
        .ok_or_else(|| BackendError::new("ścieżka urządzenia nie jest UTF-8"))?;
    let output = if command_exists("blkid") {
        capture(ctx, "blkid", &["-s", "UUID", "-o", "value", device_str])?
    } else {
        capture(ctx, "lsblk", &["-n", "-o", "UUID", device_str])?
    };
    let uuid = output.stdout.trim().to_string();
    if uuid.is_empty() {
        return Err(BackendError::new(format!(
            "nie udało się odczytać UUID urządzenia {device_str}"
        )));
    }
    Ok(uuid)
}

/// Treść fstab: root btrfs z subwoluminami i ESP. Czysta funkcja (testy).
pub fn fstab_content(root_uuid: &str, esp_uuid: &str) -> String {
    let mut text = String::new();
    text.push_str("# /etc/fstab wygenerowany przez FE Installer (Fern Linux)\n");
    text.push_str("# <urządzenie> <punkt> <typ> <opcje> <dump> <fsck>\n");
    for (name, mountpoint) in SUBVOLUMES {
        text.push_str(&format!(
            "UUID={root_uuid} {mountpoint} btrfs subvol={name},defaults 0 0\n"
        ));
    }
    text.push_str(&format!("UUID={esp_uuid} /boot/efi vfat umask=0077 0 2\n"));
    text
}

/// Zapis fstab na cel (katalogi montowań muszą istnieć).
pub fn write_fstab(ctx: &Ctx, plan: &InstallPlan, layout: &DiskLayout) -> Result<()> {
    layout.revalidate()?;
    let root_uuid = uuid_of(ctx, &layout.root)?;
    let esp_uuid = uuid_of(ctx, &layout.esp)?;
    ctx.log(&format!("UUID root: {root_uuid}"));
    ctx.log(&format!("UUID ESP: {esp_uuid}"));

    let target = &plan.mountpoint;
    for (_, mountpoint) in SUBVOLUMES {
        let path = target.join(mountpoint.trim_start_matches('/'));
        if !path.exists() {
            fs::create_dir_all(&path)?;
        }
    }
    fs::create_dir_all(target.join("boot/efi"))?;
    fs::create_dir_all(target.join("etc"))?;
    let content = fstab_content(&root_uuid, &esp_uuid);
    let fstab_path = target.join("etc/fstab");
    fs::write(&fstab_path, &content)?;
    ctx.log(&format!("Zapisano {}", fstab_path.display()));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fstab_has_all_subvolumes_and_esp() {
        let text = fstab_content("11111111-2222-3333-4444-555555555555", "AAAA-BBBB");
        for (name, mountpoint) in SUBVOLUMES {
            assert!(
                text.contains(&format!(
                    "UUID=11111111-2222-3333-4444-555555555555 {mountpoint} btrfs subvol={name}"
                )),
                "brak wpisu subwolumenu {name} w:\n{text}"
            );
        }
        assert!(text.contains("UUID=AAAA-BBBB /boot/efi vfat umask=0077 0 2"));
        // Każdy punkt montowania dokładnie raz.
        let lines: Vec<&str> = text.lines().filter(|line| !line.starts_with('#')).collect();
        assert_eq!(lines.len(), SUBVOLUMES.len() + 1);
    }

    #[test]
    fn fstab_root_is_at_and_snapshots_top_level() {
        let text = fstab_content("R", "E");
        assert!(text.contains("UUID=R / btrfs subvol=@,"));
        assert!(text.contains("UUID=R /.snapshots btrfs subvol=@snapshots,"));
    }
}
