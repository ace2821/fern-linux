//! Btrfs na partycji systemowej (12b): mkfs, układ subwoluminów, montowania
//! i włączenie quota. Układ wg docs/decyzje.md (2026-12-14):
//! `@`→`/`, `@home`→`/home`, `@var_cache`, `@var_log`, `@tmp` osobno,
//! `@snapshots` top-level (nie zagnieżdżony w `@`).

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use crate::installer_backend::{ensure_dir, run, Ctx, InstallPlan, Result};
use crate::partitioning::DiskLayout;

/// Subwoluminy: (nazwa btrfs, punkt montowania względem celu).
/// `@` jest montowany jako pierwszy na samym celu.
pub const SUBVOLUMES: [(&str, &str); 6] = [
    ("@", "/"),
    ("@home", "/home"),
    ("@var_cache", "/var/cache"),
    ("@var_log", "/var/log"),
    ("@tmp", "/tmp"),
    ("@snapshots", "/.snapshots"),
];

/// Formatowanie roota i przygotowanie drzewa montowań pod przyszły system.
pub fn setup(ctx: &Ctx, plan: &InstallPlan, layout: &DiskLayout) -> Result<()> {
    crate::installer_backend::assert_target_safe(&layout.disk, plan.test_mode)?;
    layout.revalidate()?;
    let root = layout.root.to_str().unwrap_or_default();
    let mountpoint = &plan.mountpoint;
    ensure_dir(mountpoint)?;

    // 1. mkfs.btrfs na partycji systemowej.
    run(ctx, "mkfs.btrfs", &["-f", "-L", "FERN", root])?;

    // 2. Tymczasowy mount top-level (subvolid=5), utworzenie subwoluminów.
    ctx.mount(root, mountpoint, Some("btrfs"), &["subvolid=5"])?;
    for (name, _) in SUBVOLUMES {
        let path = mountpoint.join(name);
        if path.exists() {
            ctx.log(&format!("Subwolumin {name}: już istnieje (pomijam)"));
            continue;
        }
        run(
            ctx,
            "btrfs",
            &["subvolume", "create", path.to_str().unwrap_or_default()],
        )?;
        ctx.log(&format!("Subwolumin {name}: utworzony"));
    }
    ctx.umount_path(mountpoint)?;

    // 3. Montowanie docelowego układu: @ jako cel, potem pozostałe.
    ctx.mount(root, mountpoint, Some("btrfs"), &["subvol=@"])?;
    for (name, relative) in SUBVOLUMES.iter().skip(1) {
        let target = mountpoint.join(relative.trim_start_matches('/'));
        ensure_dir(&target)?;
        ctx.mount(root, &target, Some("btrfs"), &[&format!("subvol={name}")])?;
    }

    // /tmp musi być świat-zapisywalne z bitem sticky (squashfs też to niesie,
    // ale subwolumin startuje z domyślnym 0755).
    fs::set_permissions(mountpoint.join("tmp"), fs::Permissions::from_mode(0o1777))?;

    // 4. Quota na partycji systemowej (wymóg właściciela).
    run(
        ctx,
        "btrfs",
        &["quota", "enable", mountpoint.to_str().unwrap_or_default()],
    )?;
    // Rescan działa w tle w jądrze; nie blokujemy instalacji jego czekaniem.
    ctx.log("Quota btrfs: włączona (rescan robi jądro w tle)");
    Ok(())
}

/// Lista subwoluminów obecnych na zamontowanym celu (do weryfikacji).
pub fn list_subvolumes(ctx: &Ctx, mountpoint: &Path) -> Result<Vec<String>> {
    let output = run(
        ctx,
        "btrfs",
        &["subvolume", "list", mountpoint.to_str().unwrap_or_default()],
    )?;
    Ok(output
        .stdout
        .lines()
        .filter_map(|line| {
            let mut rest: Vec<&str> = line.split_whitespace().collect();
            let pos = rest.iter().position(|field| *field == "path")?;
            rest.drain(0..=pos);
            Some(rest.join(" "))
        })
        .collect())
}

/// Czy quota jest włączona (qgroup show kończy się sukcesem tylko z quota).
pub fn quota_enabled(ctx: &Ctx, mountpoint: &Path) -> bool {
    run(
        ctx,
        "btrfs",
        &["qgroup", "show", mountpoint.to_str().unwrap_or_default()],
    )
    .is_ok()
}
