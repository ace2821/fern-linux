//! Executor wpisów bootloadera: tekst wpisów z generatorów modelu
//! (`trinit-core::snapshot::entries`) zapisujemy na ESP / do katalogu GRUBa.
//!
//! K-3: domyślny wpis Triboota dla bieżącego `@` (kernel+initramfs na ESP
//! w `EFI/fern/boot/`, wpis `loader/entries/fern.conf` z `subvol=@`) jest
//! regenerowany przy promocji, żeby po aktualizacji kernela nie bootować
//! starych plików z ESP przy nowych modułach.
//!
//! GRUB: fragment `40_fern-snapshots` trafia domyślnie do `/boot/grub.d/`
//! (WŁAŚCIWE miejsce docelowe, nie ESP). GRUB go nie czyta sam:
//! wymagane jest podpięcie przez `grub-mkconfig`/`custom.d` (README pakietu).
//!
//! W-3: para kernel/initramfs jest wybierana po zgodności wersji
//! z podpowiedzią (`uname -r` albo `kernel` z metadanych migawki);
//! fallback-initramfs nigdy nie jest domyślny, niejednoznaczność = błąd.

use std::path::{Path, PathBuf};

use trinit_core::snapshot::{grub_menuentry, triboot_entry, SnapshotMeta};

use super::btrfs::{kernel_version, sync_filesystem};
use super::{copy_atomic, parse_root_uuid, ExecError, ExecResult, GlobalOpts};

/// Nazwa fragmentu GRUBa z wpisami migawki.
pub const GRUB_FRAGMENT_NAME: &str = "40_fern-snapshots";

/// Katalog na kopie kernela bieżącego `@` na ESP (ścieżka względem ESP).
pub const ESP_CURRENT_BOOT_DIR: &str = "EFI/fern/boot";

/// Katalog wpisów Triboota na ESP (ścieżka względem ESP).
///
/// Triboot czyta `\loader\loader.conf` i `\loader\entries\*.conf`
/// z KORZENIA ESP (`src/boot/boot.c:1664` i `:1758`), niezależnie od
/// katalogu binarki — nie z `EFI/fern/`. Kopie kerneli zostają
/// w `EFI/fern/...`; wpisy wskazują je ścieżkami ESP-absolutnymi.
pub const ESP_ENTRIES_DIR: &str = "loader/entries";

/// Znajduje parę kernel/initramfs w katalogu `boot_dir` subwoluminu.
///
/// W-3: kernel wybieramy po zgodności wersji:
/// - zbieramy `vmlinuz-<pkg>` i `initramfs-<pkg>.img` (fallback pomijamy),
/// - `version_hint` (np. `uname -r` = `7.3.8-zen1-1-zen` albo kernel z meta)
///   dopasowuje kernel, którego flavor (`<pkg>` po `linux-`) jest końcówką
///   wersji (`-zen` ↔ `linux-zen`); kernel `linux` pasuje tylko, gdy nie ma
///   innych,
/// - dokładnie jeden kandydat albo błąd (nigdy zgadywanie),
/// - initramfs musi istnieć dokładnie jako `initramfs-<pkg>.img`; fallback
///   (`initramfs-<pkg>-fallback.img`) nie jest nigdy wybierany.
///
/// Zwraca (nazwa pliku kernela, nazwa pliku initramfs).
pub fn find_kernel_files(
    boot_dir: &Path,
    version_hint: Option<&str>,
) -> Result<(String, String), String> {
    let entries = std::fs::read_dir(boot_dir)
        .map_err(|error| format!("katalog {}: {error}", boot_dir.display()))?;
    let mut kernels: Vec<String> = Vec::new();
    let mut initrds: Vec<String> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(pkg) = name.strip_prefix("vmlinuz-") {
            kernels.push(pkg.to_string());
        }
        if let Some(rest) = name.strip_prefix("initramfs-") {
            if let Some(pkg) = rest.strip_suffix(".img") {
                if !pkg.contains("fallback") {
                    initrds.push(pkg.to_string());
                }
            }
        }
    }
    kernels.sort();
    initrds.sort();
    if kernels.is_empty() {
        return Err(format!(
            "w {} nie ma pliku vmlinuz-* — migawka bez kernela nie byłaby bootowalna",
            boot_dir.display()
        ));
    }

    let chosen = if kernels.len() == 1 {
        kernels[0].clone()
    } else {
        let hint = match version_hint {
            Some(hint) => hint,
            None => {
                return Err(format!(
                    "w {} jest kilka kerneli ({}) i brak podpowiedzi wersji, żeby wybrać \
                     jednoznacznie",
                    boot_dir.display(),
                    kernels.join(", ")
                ));
            }
        };
        let candidates: Vec<&String> = kernels
            .iter()
            .filter(|pkg| {
                let flavor = pkg.strip_prefix("linux-").unwrap_or("");
                !flavor.is_empty() && hint.ends_with(&format!("-{flavor}"))
            })
            .collect();
        match candidates.as_slice() {
            [one] => (*one).clone(),
            [] => {
                return Err(format!(
                    "w {} jest kilka kerneli ({}) i żaden nie pasuje do wersji `{hint}` \
                     (oczekiwano kernela, którego flavor jest końcówką wersji)",
                    boot_dir.display(),
                    kernels.join(", ")
                ));
            }
            many => {
                return Err(format!(
                    "w {} jest kilka kerneli pasujących do wersji `{hint}` ({}) — \
                     niejednoznaczny wybór",
                    boot_dir.display(),
                    many.iter()
                        .map(|pkg| pkg.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
        }
    };

    if !initrds.iter().any(|pkg| pkg == &chosen) {
        return Err(format!(
            "w {} brak initramfs-{chosen}.img dla kernela vmlinuz-{chosen} \
             (fallback-initramfs nie jest wybierany domyślnie; dostępne: {})",
            boot_dir.display(),
            if initrds.is_empty() {
                "brak".to_string()
            } else {
                initrds.join(", ")
            }
        ));
    }
    Ok((
        format!("vmlinuz-{chosen}"),
        format!("initramfs-{chosen}.img"),
    ))
}

/// Ustala UUID partycji systemowej do wpisów bootloadera:
/// jawne `--root-uuid`, potem `root=UUID=` z cmdline, potem `fstab` w `@`.
pub fn resolve_root_uuid(opts: &GlobalOpts, top: &Path) -> ExecResult<String> {
    let stage = "wpisy bootloadera";
    if let Some(uuid) = &opts.root_uuid {
        let uuid = uuid.trim();
        if uuid.is_empty() || uuid.chars().any(|c| c.is_whitespace()) {
            return Err(ExecError::new(
                stage,
                format!("--root-uuid jest puste albo ma spacją: `{uuid}`"),
            ));
        }
        return Ok(uuid.to_string());
    }
    if let Ok(cmdline) = std::fs::read_to_string(&opts.cmdline_path) {
        if let Some(uuid) = parse_root_uuid(&cmdline) {
            return Ok(uuid);
        }
    }
    let fstab = top.join("@/etc/fstab");
    if let Ok(text) = std::fs::read_to_string(&fstab) {
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() >= 4 && fields[1] == "/" {
                if let Some(uuid) = fields[0].strip_prefix("UUID=") {
                    return Ok(uuid.to_string());
                }
            }
        }
    }
    Err(ExecError::new(
        stage,
        format!(
            "nie udało się ustalić UUID partycji systemowej (brak --root-uuid, \
             brak root=UUID= w {} i brak UUID dla / w {})",
            opts.cmdline_path.display(),
            fstab.display()
        ),
    ))
}

/// Zapisuje wpis Triboota dla jednej migawki na ESP
/// (`loader/entries/<id>.conf`; ścieżki ESP-absolutne, patrz README).
pub fn write_triboot_entry(
    opts: &GlobalOpts,
    meta: &SnapshotMeta,
    kernel_file: &str,
    initrd_file: &str,
    root_uuid: &str,
) -> ExecResult<PathBuf> {
    let stage = "wpisy bootloadera (Triboot)";
    let esp_kernel_path = format!("/EFI/fern/kernels/{}/{}", meta.id, kernel_file);
    let esp_initrd_path = format!("/EFI/fern/kernels/{}/{}", meta.id, initrd_file);
    let content = triboot_entry(meta, root_uuid, &esp_kernel_path, &esp_initrd_path)
        .map_err(|error| ExecError::new(stage, error.to_string()))?;
    let entry_dir = opts.esp.join(ESP_ENTRIES_DIR);
    std::fs::create_dir_all(&entry_dir)
        .map_err(|error| ExecError::new(stage, format!("{}: {error}", entry_dir.display())))?;
    let entry_file = entry_dir.join(format!("{}.conf", meta.id));
    super::atomic_write(&entry_file, content.as_bytes(), 0o644)
        .map_err(|error| error.with_stage(stage))?;
    Ok(entry_file)
}

/// Kopiuje kernel i initramfs bieżącego `@` na ESP i pisze domyślny wpis
/// Triboota `entries/fern.conf` (subvol=@). K-3.
///
/// `force = false`: pomija kopiowanie, gdy pliki docelowe już istnieją
/// o tym samym rozmiarze (tanie sprawdzenie przy create);
/// `force = true`: zawsze kopiuje (promocja).
pub fn regenerate_default_entry(
    opts: &GlobalOpts,
    top: &Path,
    root_uuid: &str,
    force: bool,
) -> ExecResult<PathBuf> {
    let stage = "domyślny wpis Triboota dla @";
    let boot_dir = top.join("@/boot");
    let hint = kernel_version("linux");
    let (kernel_file, initrd_file) = find_kernel_files(&boot_dir, Some(&hint))
        .map_err(|message| ExecError::new(stage, message))?;

    let esp_boot_dir = opts.esp.join(ESP_CURRENT_BOOT_DIR);
    std::fs::create_dir_all(&esp_boot_dir)
        .map_err(|error| ExecError::new(stage, format!("{}: {error}", esp_boot_dir.display())))?;
    for file in [&kernel_file, &initrd_file] {
        let source = boot_dir.join(file);
        let destination = esp_boot_dir.join(file);
        let source_size = std::fs::metadata(&source)
            .map_err(|error| ExecError::new(stage, format!("{}: {error}", source.display())))?
            .len();
        let destination_size = std::fs::metadata(&destination)
            .map(|m| m.len())
            .unwrap_or(u64::MAX);
        if force || source_size != destination_size {
            copy_atomic(&source, &destination, 0o644).map_err(|error| error.with_stage(stage))?;
            println!("    skopiowano na ESP: {ESP_CURRENT_BOOT_DIR}/{file}");
        }
        // S-2: wpis domyślny przełączamy dopiero, gdy pliki, na które
        // wskazuje, naprawdę są na ESP (kopiowanie mogło zostać pominięte
        // tylko przy zgodnym rozmiarze, ale i to weryfikujemy).
        let copied_size = std::fs::metadata(&destination)
            .map_err(|error| ExecError::new(stage, format!("{}: {error}", destination.display())))?
            .len();
        if copied_size != source_size {
            return Err(ExecError::new(
                stage,
                format!(
                    "{} ma {copied_size} B, a źródło {} ma {source_size} B — \
                     nie przełączam wpisu domyślnego",
                    destination.display(),
                    source.display()
                ),
            ));
        }
    }

    let entry_dir = opts.esp.join(ESP_ENTRIES_DIR);
    std::fs::create_dir_all(&entry_dir)
        .map_err(|error| ExecError::new(stage, format!("{}: {error}", entry_dir.display())))?;
    let content = format!(
        "title Fern Linux\n\
         linux /{ESP_CURRENT_BOOT_DIR}/{kernel_file}\n\
         initrd /{ESP_CURRENT_BOOT_DIR}/{initrd_file}\n\
         options root=UUID={root_uuid} rootflags=subvol=@ rw init=/usr/bin/trinit\n"
    );
    let entry_file = entry_dir.join("fern.conf");
    super::atomic_write(&entry_file, content.as_bytes(), 0o644)
        .map_err(|error| error.with_stage(stage))?;
    Ok(entry_file)
}

/// Regeneruje statyczny fragment GRUBa ze wszystkimi migawkami + wpisem
/// domyślnym `@`. Migawki, których subwolumin nie ma pary kernel/initramfs,
/// pomijamy z ostrzeżeniem (nie wywracamy całej regeneracji).
pub fn regenerate_grub_fragment(
    opts: &GlobalOpts,
    top: &Path,
    snapshots: &[SnapshotMeta],
) -> ExecResult<PathBuf> {
    let stage = "wpisy bootloadera (GRUB)";
    let root_uuid = resolve_root_uuid(opts, top)?;
    let grub_dir = opts.grub_dir();
    std::fs::create_dir_all(&grub_dir)
        .map_err(|error| ExecError::new(stage, format!("{}: {error}", grub_dir.display())))?;

    let mut text = String::new();
    text.push_str("# Fern Linux — migawki (generowane przez fern-snap, nie edytuj ręcznie)\n");
    text.push_str("# Ten fragment musi być wciągnięty do grub.cfg (grub-mkconfig/custom.d).\n");
    text.push_str("# Wpis domyślny wskazuje bieżący system (@).\n");

    let hint = kernel_version("linux");
    match find_kernel_files(&top.join("@/boot"), Some(&hint)) {
        Ok((kernel_file, initrd_file)) => {
            text.push_str("menuentry 'Fern Linux' {\n");
            text.push_str(&format!(
                "    linux /@/boot/{kernel_file} root=UUID={root_uuid} rootflags=subvol=@ rw init=/usr/bin/trinit\n"
            ));
            text.push_str(&format!("    initrd /@/boot/{initrd_file}\n"));
            text.push_str("}\n\n");
        }
        Err(message) => {
            eprintln!("[ UWAGA] pomijam domyślny wpis GRUB dla @: {message}");
        }
    }

    text.push_str("# Migawki (wybór bootuje subwolumin read-only):\n");
    for meta in snapshots {
        let boot_dir = top.join(format!("@snapshots/{}/boot", meta.id));
        match find_kernel_files(&boot_dir, Some(&meta.kernel)) {
            Ok((kernel_file, initrd_file)) => {
                let kernel_path = format!("/{}/boot/{}", meta.subvolume_path, kernel_file);
                let initrd_path = format!("/{}/boot/{}", meta.subvolume_path, initrd_file);
                match grub_menuentry(meta, &root_uuid, &kernel_path, Some(&initrd_path)) {
                    Ok(entry) => text.push_str(&entry),
                    Err(error) => {
                        eprintln!("[ UWAGA] pomijam wpis GRUB migawki {}: {error}", meta.id);
                    }
                }
            }
            Err(message) => {
                eprintln!("[ UWAGA] pomijam wpis GRUB migawki {}: {message}", meta.id);
            }
        }
    }

    let fragment = grub_dir.join(GRUB_FRAGMENT_NAME);
    super::atomic_write(&fragment, text.as_bytes(), 0o644)
        .map_err(|error| error.with_stage(stage))?;
    Ok(fragment)
}

/// Usuwa wpis Triboota i kopie kernela migawki z ESP. Loguje każde usunięcie
/// (nic po cichu, także kasowania). Brak plików to nie błąd.
pub fn remove_snapshot_esp_files(opts: &GlobalOpts, id: &str) -> ExecResult<()> {
    let mut removed = false;
    let entry = opts.esp.join(ESP_ENTRIES_DIR).join(format!("{id}.conf"));
    if entry.exists() {
        println!("    usuwam wpis Triboota {}", entry.display());
        std::fs::remove_file(&entry).map_err(|error| {
            ExecError::new(
                "usuwanie wpisów bootloadera",
                format!("{}: {error}", entry.display()),
            )
        })?;
        removed = true;
    }
    let kernel_dir = opts.esp.join("EFI/fern/kernels").join(id);
    if kernel_dir.exists() {
        println!("    usuwam kopie kernela na ESP {}", kernel_dir.display());
        std::fs::remove_dir_all(&kernel_dir).map_err(|error| {
            ExecError::new(
                "usuwanie kopii kernela na ESP",
                format!("{}: {error}", kernel_dir.display()),
            )
        })?;
        removed = true;
    }
    if removed {
        // S-2: usunięcie też musi być trwałe na ESP (syncfs ze sprawdzeniem rc).
        sync_filesystem(&opts.esp)
            .map_err(|error| error.with_stage("usuwanie wpisów bootloadera"))?;
    }
    Ok(())
}

/// Kopiuje kernel+initramfs migawki na ESP (`EFI/fern/kernels/<id>/`), gdy
/// wybrany bootloader to Triboot. Dla GRUB-a kopie są zbędne (GRUB czyta
/// kernel z btrfs) i etap jest pomijany, co odnotowuje komunikat.
pub fn copy_snapshot_esp_files(
    opts: &GlobalOpts,
    id: &str,
    snapshot_boot_dir: &Path,
    kernel_file: &str,
    initrd_file: &str,
) -> ExecResult<()> {
    let stage = "kopie kernela i initramfs na ESP";
    if opts.bootloader == trinit_core::snapshot::Bootloader::Grub {
        println!("    bootloader grub — pomijam kopie kernela na ESP (GRUB czyta z btrfs)");
        return Ok(());
    }
    if !opts.esp.is_dir() {
        return Err(ExecError::new(
            stage,
            format!(
                "katalog ESP {} nie istnieje lub nie jest katalogiem (zamontuj ESP pod --esp)",
                opts.esp.display()
            ),
        ));
    }
    let esp_kernel_dir = opts.esp.join("EFI/fern/kernels").join(id);
    std::fs::create_dir_all(&esp_kernel_dir)
        .map_err(|error| ExecError::new(stage, format!("{}: {error}", esp_kernel_dir.display())))?;
    copy_atomic(
        &snapshot_boot_dir.join(kernel_file),
        &esp_kernel_dir.join(kernel_file),
        0o644,
    )
    .map_err(|error| error.with_stage(stage))?;
    copy_atomic(
        &snapshot_boot_dir.join(initrd_file),
        &esp_kernel_dir.join(initrd_file),
        0o644,
    )
    .map_err(|error| error.with_stage(stage))?;
    println!("    skopiowano kernel i initramfs na ESP: EFI/fern/kernels/{id}/");
    // S-2: kopie muszą być trwałe na ESP, zanim powstanie wpis migawki.
    sync_filesystem(&opts.esp).map_err(|error| error.with_stage(stage))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn katalog_z(files: &[&str]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "fern-snap-kernels-{}-{}",
            std::process::id(),
            files.len() as u64 * 7919
                + std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.subsec_nanos() as u64)
                    .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        for file in files {
            std::fs::write(dir.join(file), b"x").unwrap();
        }
        dir
    }

    #[test]
    fn jeden_kernel_daje_parę() {
        let dir = katalog_z(&[
            "vmlinuz-linux",
            "initramfs-linux.img",
            "initramfs-linux-fallback.img",
        ]);
        let (kernel, initrd) = find_kernel_files(&dir, Some("6.12.4-arch1-1")).unwrap();
        assert_eq!(kernel, "vmlinuz-linux");
        assert_eq!(initrd, "initramfs-linux.img");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn kilka_kerneli_wybiera_po_flavorze() {
        let dir = katalog_z(&[
            "vmlinuz-linux",
            "vmlinuz-linux-zen",
            "initramfs-linux.img",
            "initramfs-linux-zen.img",
            "initramfs-linux-zen-fallback.img",
        ]);
        let (kernel, initrd) = find_kernel_files(&dir, Some("7.3.8-zen1-1-zen")).unwrap();
        assert_eq!(kernel, "vmlinuz-linux-zen");
        assert_eq!(initrd, "initramfs-linux-zen.img");
        // Wersja bez flavoru przy dwóch kernelach = niejednoznaczne.
        assert!(find_kernel_files(&dir, Some("6.12.4-arch1-1")).is_err());
        // Brak podpowiedzi przy dwóch kernelach = błąd.
        assert!(find_kernel_files(&dir, None).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn brak_initramfs_dla_kernela_to_błąd_bez_fallbacku() {
        let dir = katalog_z(&["vmlinuz-linux-zen", "initramfs-linux-zen-fallback.img"]);
        let error = find_kernel_files(&dir, Some("7.3.8-zen1-1-zen")).unwrap_err();
        assert!(error.contains("initramfs-linux-zen.img"), "błąd: {error}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn brak_kernela_to_błąd() {
        let dir = katalog_z(&["initramfs-linux.img"]);
        assert!(find_kernel_files(&dir, None).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
