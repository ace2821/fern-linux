//! Wywołania narzędzi systemowych (`btrfs`, `mount`, `sync`, `uname`).
//!
//! Wszystko przez `Command` z argv — **nigdy** przez shell. Pomiary rozmiaru
//! idą z `LC_ALL=C` (etykiety pól po angielsku niezależnie od locale) i są
//! liczone **wyłącznie** parserami z `trinit-core::snapshot` — executor nie
//! ma własnego wzoru na rozmiar.
//!
//! Format rozmiaru (btrfs-progs v7.3, zweryfikowane na hoście):
//! `btrfs subvolume show -u` znaczy tam `--uuid` i **nie** nadaje się;
//! prawidłowo: najpierw `btrfs quota enable <top>` (idempotentne), potem
//! `btrfs subvolume show -b <ścieżka>` z polem `Usage exclusive` w bajtach.

use std::path::{Path, PathBuf};
use std::process::Command;

use trinit_core::snapshot::{parse_btrfs_subvolume_show_size_gib, parse_btrfs_usage_total_gib};

use super::{ExecError, ExecResult, GlobalOpts};

/// Domyślny punkt montowania top-level, gdy użytkownik nie podał `--top`.
pub const DEFAULT_TOP_MOUNT: &str = "/run/fern-snap/top";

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

/// `sync` całego systemu po kroku dyskowym (rc sprawdzany).
pub fn sync_disk() -> ExecResult<()> {
    run_checked("synchronizacja dysku", "sync", &[], false)?;
    Ok(())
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
        "mount",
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
    sync_disk()?;
    Ok(mountpoint)
}

/// Włącza quotę btrfs na zamontowanym top-level (idempotentne: drugie
/// włączenie też kończy się sukcesem). Bez quoty `subvolume show` nie ma
/// pól exclusive i rozmiaru migawki nie da się policzyć jedną definicją.
/// Pierwsze włączenie może robić rescan — informujemy o tym w logu.
pub fn ensure_quota_enabled(top: &Path) -> ExecResult<()> {
    println!(
        "[    ] włączam quotę btrfs na {} (idempotentnie; pierwsze włączenie może chwilę potrwać — rescan)",
        top.display()
    );
    run_checked(
        "quota btrfs",
        "btrfs",
        &["quota", "enable", &top.display().to_string()],
        true,
    )?;
    Ok(())
}

/// Rozmiar migawki w GiB: `btrfs subvolume show -b` (LC_ALL=C) policzony
/// wyłącznie parserem modelu. Uwaga: w btrfs-progs v7.3 `-u` znaczy
/// `--uuid` — celowo używamy `-b`.
pub fn snapshot_size_gib(path: &Path) -> ExecResult<f64> {
    let stage = "pomiar rozmiaru migawki";
    let output = run_checked(
        stage,
        "btrfs",
        &["subvolume", "show", "-b", &path.display().to_string()],
        true,
    )?;
    parse_btrfs_subvolume_show_size_gib(&output.stdout)
        .map_err(|error| ExecError::new(stage, format!("{error}")))
}

/// Całkowity rozmiar partycji btrfs (mianownik retencji):
/// `btrfs filesystem usage -b <top>` → parser modelu (pole `Device size`
/// z sekcji `Overall`). Nigdy `lsblk` — byłby zły przy wielu urządzeniach.
pub fn partition_total_gib(top: &Path) -> ExecResult<f64> {
    let stage = "pomiar rozmiaru partycji btrfs";
    let output = run_checked(
        stage,
        "btrfs",
        &["filesystem", "usage", "-b", &top.display().to_string()],
        true,
    )?;
    parse_btrfs_usage_total_gib(&output.stdout)
        .map_err(|error| ExecError::new(stage, format!("{error}")))
}

/// Czy subwolumin jest read-only? Najpierw `btrfs property get <path> ro`
/// (`ro=true/false`), w razie kłopotu parsujemy `subvolume show`.
pub fn subvolume_is_readonly(path: &Path) -> ExecResult<bool> {
    let stage = "sprawdzanie subwoluminu";
    let path_text = path.display().to_string();
    if let Ok(output) = run_cmd("btrfs", &["property", "get", &path_text, "ro"], true) {
        if output.success {
            for line in output.stdout.lines() {
                let line = line.trim();
                if line == "ro=true" {
                    return Ok(true);
                }
                if line == "ro=false" {
                    return Ok(false);
                }
            }
        }
    }
    let output = run_checked(stage, "btrfs", &["subvolume", "show", &path_text], true)?;
    for line in output.stdout.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Read-only:") {
            match rest.trim() {
                "true" => return Ok(true),
                "false" => return Ok(false),
                _ => {}
            }
        }
        if let Some(rest) = trimmed.strip_prefix("Flags:") {
            return Ok(rest.split_whitespace().any(|flag| flag == "readonly"));
        }
    }
    Err(ExecError::new(
        stage,
        format!(
            "nie udało się ustalić, czy subwolumin {} jest read-only \
             (`btrfs property get ro` i `subvolume show` bez odpowiedzi)",
            path.display()
        ),
    ))
}

/// Wersja jądra widzianego przez `uname -r` (do pola `kernel` w metadanych).
/// Gdyby `uname` padł, zwraca nazwę pliku kernela.
pub fn kernel_version(fallback_file: &str) -> String {
    if let Ok(output) = run_cmd("uname", &["-r"], false) {
        if output.success {
            let version = output.stdout.trim();
            if !version.is_empty() && !version.chars().any(|c| c.is_whitespace()) {
                return version.to_string();
            }
        }
    }
    fallback_file.to_string()
}
