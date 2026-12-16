//! Wywołania narzędzi systemowych (`btrfs`, `mount`, `sync`, `mv`, `df`).
//!
//! Wszystko przez `Command` z argv — **nigdy** przez shell, a programy po
//! ścieżkach absolutnych (W-5: root nie może zostać przechwycony przez
//! podmieniony `PATH`). Pomiary rozmiaru idą z `LC_ALL=C` (etykiety pól po
//! angielsku niezależnie od locale) i są liczone **wyłącznie** parserami
//! z `trinit-core::snapshot` — executor nie ma własnego wzoru na rozmiar.
//!
//! Format rozmiaru (btrfs-progs v7.3, zweryfikowane na hoście):
//! `btrfs subvolume show -u` znaczy tam `--uuid` i **nie** nadaje się;
//! prawidłowo: najpierw `btrfs quota enable <top>` (idempotentne), potem
//! `btrfs subvolume show -b <ścieżka>` z polem `Usage exclusive` w bajtach.

use std::path::{Path, PathBuf};
use std::process::Command;

use trinit_core::snapshot::{parse_btrfs_subvolume_show_size_gib, parse_btrfs_usage_total_gib};

use super::{ExecError, ExecResult, GlobalOpts};

/// Absolutne ścieżki narzędzi (Arch Linux, pakiet bazowy/util-linux/btrfs-progs).
pub const BTRFS: &str = "/usr/bin/btrfs";
const MOUNT: &str = "/usr/bin/mount";
const SYNC: &str = "/usr/bin/sync";
const MV: &str = "/usr/bin/mv";
const DF: &str = "/usr/bin/df";
const UNAME: &str = "/usr/bin/uname";

/// Domyślny punkt montowania top-level, gdy użytkownik nie podał `--top`.
pub const DEFAULT_TOP_MOUNT: &str = "/run/fern-snap/top";

/// Minimalny wolny zapas na partycji btrfs przed utworzeniem migawki
/// (preflight W-4). Migawka CoW zajmuje mało, ale transakcja pacmana po niej
/// pisze nowe wersje plików; 64 MiB to ostrożne minimum na metadane migawki
/// i wpisy, a nie próba oszacowania całej aktualizacji.
pub const MIN_BTRFS_FREE_MIB: u64 = 64;

/// Margines wolnego miejsca na ESP ponad kopie kernela i initramfs (preflight).
pub const ESP_MARGIN_MIB: u64 = 1;

/// Wynik uruchomionego procesu pomocniczego.
#[derive(Debug, Clone)]
pub struct CmdOutput {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl CmdOutput {
    /// Jedna linia stderr nadająca się do komunikatu błędu.
    fn stderr_trimmed(&self) -> String {
        let text = self.stderr.trim();
        if text.is_empty() {
            String::new()
        } else {
            format!(": {text}")
        }
    }
}

/// Uruchamia program z argv (opcjonalnie `LC_ALL=C`) i zbiera wyjście.
/// Błąd uruchomienia (brak programu itp.) dostaje etap „uruchamianie poleceń".
pub fn run_cmd(program: &str, args: &[&str], lc_all_c: bool) -> ExecResult<CmdOutput> {
    let mut command = Command::new(program);
    command.args(args);
    if lc_all_c {
        command.env("LC_ALL", "C");
    }
    let output = command.output().map_err(|error| {
        ExecError::new(
            "uruchamianie poleceń",
            format!("nie udało się uruchomić `{program}`: {error}"),
        )
    })?;
    Ok(CmdOutput {
        success: output.status.success(),
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

/// Jak `run_cmd`, ale niezerowy kod zakończenia zamienia w błąd z etykietą
/// etapu i stderr narzędzia (po polsku, z nazwą etapu).
pub fn run_checked(
    stage: &str,
    program: &str,
    args: &[&str],
    lc_all_c: bool,
) -> ExecResult<CmdOutput> {
    let output = run_cmd(program, args, lc_all_c).map_err(|error| error.with_stage(stage))?;
    if output.success {
        Ok(output)
    } else {
        let code = output
            .code
            .map(|c| c.to_string())
            .unwrap_or_else(|| "?".to_string());
        Err(ExecError::new(
            stage,
            format!(
                "`{program} {}` zakończył się kodem {code}{}",
                args.join(" "),
                output.stderr_trimmed()
            ),
        ))
    }
}

/// `btrfs` z podanymi argumentami (LC_ALL=C), błąd z nazwą etapu.
pub fn btrfs_checked(stage: &str, args: &[&str]) -> ExecResult<CmdOutput> {
    run_checked(stage, BTRFS, args, true)
}

/// `sync` całego systemu po kroku dyskowym (rc sprawdzany).
///
/// Zostaje tam, gdzie operacja naprawdę dotyczy wielu systemów plików
/// naraz (promocja/rollback całego `@`); wszędzie indziej używamy
/// `sync_filesystem` (S-10).
pub fn sync_disk() -> ExecResult<()> {
    run_checked("synchronizacja dysku", SYNC, &[], false)?;
    Ok(())
}

/// Synchronizuje KONKRETNY system plików, na którym leży `path`:
/// `sync -f <ścieżka>` (GNU coreutils = `syncfs(2)`), ze sprawdzeniem kodu
/// wyjścia.
///
/// S-2: na FAT/vfat `fsync` katalogu zwraca błąd, a rename nie jest trwały
/// bez `syncfs`; dlatego po rename synchronizujemy cały system plików
/// katalogu docelowego i propagujemy błąd etapu. W przeciwieństwie do
/// `sync_disk` nie czekamy na pozostałe systemy plików (S-10).
pub fn sync_filesystem(path: &Path) -> ExecResult<()> {
    let text = path.display().to_string();
    run_checked("synchronizacja systemu plików", SYNC, &["-f", &text], false)?;
    Ok(())
}

/// `df -Pk <path>`: (wolne KiB, dostępne KiB). Dwa pola, bo ESP/FAT bywa
/// raportowane różnie; preflight bierze mniejsze z „available".
fn df_space(path: &Path) -> ExecResult<(u64, u64)> {
    let path_text = path.display().to_string();
    let output = run_checked(
        "sprawdzanie wolnego miejsca",
        DF,
        &["-Pk", &path_text],
        true,
    )?;
    let mut lines = output.stdout.lines();
    let _header = lines.next();
    let row = lines.next().ok_or_else(|| {
        ExecError::new(
            "sprawdzanie wolnego miejsca",
            format!("`df -Pk {path_text}` nie zwrócił wiersza danych"),
        )
    })?;
    let fields: Vec<&str> = row.split_whitespace().collect();
    // Filesystem 1024-blocks Used Available Capacity Mounted on
    let parse = |index: usize, label: &str| -> ExecResult<u64> {
        fields
            .get(index)
            .and_then(|value| value.parse::<u64>().ok())
            .ok_or_else(|| {
                ExecError::new(
                    "sprawdzanie wolnego miejsca",
                    format!(
                        "`df -Pk {path_text}`: nie umiem odczytać pola {label} z wiersza `{row}`"
                    ),
                )
            })
    };
    let free_kib = parse(3, "Available")?;
    let blocks_kib = parse(1, "1024-blocks")?;
    Ok((blocks_kib, free_kib))
}

/// Wolne miejsce na ścieżce w MiB (preflight ESP/partycji).
pub fn free_mib(path: &Path) -> ExecResult<u64> {
    let (_, available_kib) = df_space(path)?;
    Ok(available_kib / 1024)
}

/// Czy `path` jest zamontowanym top-level btrfs (subvolid=5 / subvol=/)?
/// Odpowiada na podstawie `/proc/mounts`.
pub fn is_top_level_mount(path: &Path) -> bool {
    let mounts = match std::fs::read_to_string("/proc/mounts") {
        Ok(mounts) => mounts,
        Err(_) => return false,
    };
    let wanted = path.display().to_string();
    for line in mounts.lines() {
        let mut fields = line.split_whitespace();
        let _device = fields.next();
        let Some(mountpoint) = fields.next() else {
            continue;
        };
        if mountpoint != wanted {
            continue;
        }
        let Some(options) = fields.nth(1) else {
            continue;
        };
        if options
            .split(',')
            .any(|opt| opt == "subvolid=5" || opt == "subvol=/")
        {
            return true;
        }
    }
    false
}

/// Ustala katalog top-level btrfs.
///
/// Z `--top`: używa wskazanego katalogu (musi istnieć — testy wskazują tu
/// świadomie zamontowany top-level).
/// Bez `--top`: montuje urządzenie z `root=` z `/proc/cmdline` opcją
/// `subvolid=5` pod `/run/fern-snap/top` (jeżeli już tam jest top-level,
/// nie montuje drugi raz). Każdy krok z weryfikacją rc.
pub fn ensure_top_mounted(opts: &GlobalOpts) -> ExecResult<PathBuf> {
    if let Some(top) = &opts.top {
        if !top.is_dir() {
            return Err(ExecError::new(
                "przygotowanie",
                format!(
                    "katalog top-level {} nie istnieje lub nie jest katalogiem \
                     (wskazano --top)",
                    top.display()
                ),
            ));
        }
        return Ok(top.clone());
    }

    let mountpoint = PathBuf::from(DEFAULT_TOP_MOUNT);
    if is_top_level_mount(&mountpoint) {
        return Ok(mountpoint);
    }
    std::fs::create_dir_all(&mountpoint).map_err(|error| {
        ExecError::new(
            "montowanie top-level btrfs",
            format!(
                "nie udało się utworzyć katalogu {}: {error}",
                mountpoint.display()
            ),
        )
    })?;

    let cmdline = std::fs::read_to_string(&opts.cmdline_path).map_err(|error| {
        ExecError::new(
            "montowanie top-level btrfs",
            format!(
                "nie udało się wczytać {}: {error}",
                opts.cmdline_path.display()
            ),
        )
    })?;
    let device = super::parse_root_device(&cmdline).ok_or_else(|| {
        ExecError::new(
            "montowanie top-level btrfs",
            format!(
                "w {} nie ma `root=...` — nie wiem, skąd zamontować top-level; \
                 podaj katalog jawnie przez --top",
                opts.cmdline_path.display()
            ),
        )
    })?;

    println!(
        "[    ] montuję top-level btrfs: mount -o subvolid=5 {device} {}",
        mountpoint.display()
    );
    run_checked(
        "montowanie top-level btrfs",
        MOUNT,
        &[
            "-o",
            "subvolid=5",
            &device,
            &mountpoint.display().to_string(),
        ],
        false,
    )?;
    if !is_top_level_mount(&mountpoint) {
        return Err(ExecError::new(
            "montowanie top-level btrfs",
            format!(
                "po montażu {} nie jest top-level btrfs (subvolid=5) według /proc/mounts",
                mountpoint.display()
            ),
        ));
    }
    // S-10: po montażu wystarczy syncfs tego systemu plików.
    sync_filesystem(&mountpoint)?;
    Ok(mountpoint)
}

/// Włącza quotę btrfs na zamontowanym top-level (idempotentne: drugie
/// włączenie też kończy się sukcesem), a potem **czeka na zakończenie
/// rescana** (`btrfs quota rescan -w`). Bez quoty `subvolume show` nie ma
/// pól exclusive, a tuż po włączeniu qgroupi są jeszcze niepoliczone
/// (w teście E2E rozmiar świeżej migawki wyszedł 0.000 GiB) — dopiero po
/// rescanie rozmiar jest prawdziwy. Pierwszy rescan dużego systemu może
/// potrwać; informujemy o tym w logu.
pub fn ensure_quota_enabled(top: &Path) -> ExecResult<()> {
    let top_text = top.display().to_string();
    println!(
        "[    ] włączam quotę btrfs na {top_text} (idempotentnie; pierwsze włączenie może chwilę potrwać — rescan)"
    );
    btrfs_checked("quota btrfs", &["quota", "enable", &top_text])?;
    println!("[    ] czekam na zakończenie rescana quoty (btrfs quota rescan -w) …");
    btrfs_checked(
        "quota btrfs (rescan)",
        &["quota", "rescan", "-w", &top_text],
    )?;
    Ok(())
}

/// Rozmiar migawki w GiB: `btrfs subvolume show -b` (LC_ALL=C) policzony
/// wyłącznie parserem modelu. Uwaga: w btrfs-progs v7.3 `-u` znaczy
/// `--uuid` — celowo używamy `-b`.
pub fn snapshot_size_gib(path: &Path) -> ExecResult<f64> {
    let stage = "pomiar rozmiaru migawki";
    let output = btrfs_checked(
        stage,
        &["subvolume", "show", "-b", &path.display().to_string()],
    )?;
    parse_btrfs_subvolume_show_size_gib(&output.stdout)
        .map_err(|error| ExecError::new(stage, format!("{error}")))
}

/// Całkowity rozmiar partycji btrfs (mianownik retencji):
/// `btrfs filesystem usage -b <top>` → parser modelu (pole `Device size`
/// z sekcji `Overall`). Nigdy `lsblk` — byłby zły przy wielu urządzeniach.
pub fn partition_total_gib(top: &Path) -> ExecResult<f64> {
    let stage = "pomiar rozmiaru partycji btrfs";
    let output = btrfs_checked(
        stage,
        &["filesystem", "usage", "-b", &top.display().to_string()],
    )?;
    parse_btrfs_usage_total_gib(&output.stdout)
        .map_err(|error| ExecError::new(stage, format!("{error}")))
}

/// Tożsamość subwoluminu odczytana z `btrfs subvolume show`.
#[derive(Debug, Clone)]
pub struct SubvolumeIdentity {
    /// Wartość pola `Name:` (np. `@` albo id migawki).
    pub name: String,
    /// Wartość pola `Top level ID:` (5 dla subwoluminów top-level).
    pub top_level_id: Option<u64>,
    /// Czy subwolumin jest read-only (z `Flags: readonly`).
    pub readonly: bool,
}

/// Sprawdza, że `path` to **prawdziwy subwolumin btrfs** (nie symlink,
/// nie zwykły katalog) i zwraca jego tożsamość.
///
/// Najpierw `symlink_metadata` (W-6: `btrfs subvolume delete` podążyłby za
/// symlinkiem), potem `btrfs subvolume show`. Błąd po polsku z etapem.
pub fn subvolume_identity(path: &Path) -> ExecResult<SubvolumeIdentity> {
    let stage = "weryfikacja subwoluminu";
    let link_meta = std::fs::symlink_metadata(path)
        .map_err(|error| ExecError::new(stage, format!("{}: {error}", path.display())))?;
    if link_meta.file_type().is_symlink() {
        return Err(ExecError::new(
            stage,
            format!(
                "{} jest symlinkiem, a nie subwoluminem btrfs — odmawiam",
                path.display()
            ),
        ));
    }
    if !link_meta.is_dir() {
        return Err(ExecError::new(
            stage,
            format!("{} nie jest katalogiem subwoluminu", path.display()),
        ));
    }
    let output = btrfs_checked(stage, &["subvolume", "show", &path.display().to_string()])?;
    let mut name = None;
    let mut top_level_id = None;
    let mut readonly = false;
    for line in output.stdout.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Name:") {
            name = Some(rest.trim().to_string());
        } else if let Some(rest) = trimmed.strip_prefix("Top level ID:") {
            top_level_id = rest.trim().parse().ok();
        } else if let Some(rest) = trimmed.strip_prefix("Flags:") {
            readonly = rest.split_whitespace().any(|flag| flag == "readonly");
        }
    }
    let name = name.ok_or_else(|| {
        ExecError::new(
            stage,
            format!(
                "`btrfs subvolume show {}` nie zwrócił pola Name:",
                path.display()
            ),
        )
    })?;
    Ok(SubvolumeIdentity {
        name,
        top_level_id,
        readonly,
    })
}

/// Czy subwolumin jest read-only? Z tożsamości subwoluminu
/// (`btrfs subvolume show` → `Flags: readonly`), z fallbackiem na
/// `btrfs property get <path> ro`.
pub fn subvolume_is_readonly(path: &Path) -> ExecResult<bool> {
    let identity = subvolume_identity(path)?;
    if identity.readonly {
        return Ok(true);
    }
    let output = run_cmd(
        BTRFS,
        &["property", "get", &path.display().to_string(), "ro"],
        true,
    )?;
    if output.success {
        for line in output.stdout.lines() {
            if line.trim() == "ro=true" {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Wersja jądra widzianego przez `uname -r` (do pola `kernel` w metadanych
/// i parowania kernel/initramfs). Gdyby `uname` padł, zwraca nazwę pliku.
pub fn kernel_version(fallback_file: &str) -> String {
    if let Ok(output) = run_cmd(UNAME, &["-r"], false) {
        if output.success {
            let version = output.stdout.trim();
            if !version.is_empty() && !version.chars().any(|c| c.is_whitespace()) {
                return version.to_string();
            }
        }
    }
    fallback_file.to_string()
}

/// Przenosi katalog subwoluminu (rename w VFS) poleceniem `mv`.
/// `btrfs subvolume rename` nie istnieje w btrfs-progs v7.3 (zweryfikowane
/// na hoście: „unknown token 'rename'") — przeniesienie subwoluminu w obrębie
/// tego samego zamontowanego btrfs to zwykłe `rename(2)`, jak zaleca ArchWiki.
pub fn rename_subvolume_path(stage: &str, from: &Path, to: &Path) -> ExecResult<()> {
    run_checked(
        stage,
        MV,
        &[&from.display().to_string(), &to.display().to_string()],
        false,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Katalog tymczasowy unikalny dla testu (bez zewnętrznych bibliotek).
    fn katalog_tmp(prefix: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "{prefix}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// `sync -f` na zwykłym katalogu (S-2/S-10) kończy się sukcesem.
    #[test]
    fn sync_filesystem_dziala_na_katalogu() {
        let dir = katalog_tmp("fern-snap-sync");
        sync_filesystem(&dir).unwrap();
        // I na pliku w tym katalogu (syncfs otwiera ścieżkę, nie wymaga katalogu).
        let file = dir.join("plik");
        std::fs::write(&file, b"x").unwrap();
        sync_filesystem(&file).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Brak ścieżki to błąd etapu, a nie ciche pominięcie.
    #[test]
    fn sync_filesystem_brak_sciezki_to_blad() {
        let missing = std::env::temp_dir().join(format!(
            "fern-snap-sync-missing-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&missing);
        let error = sync_filesystem(&missing).unwrap_err();
        assert_eq!(error.stage, "synchronizacja systemu plików");
        assert!(!error.message.is_empty());
    }
}
