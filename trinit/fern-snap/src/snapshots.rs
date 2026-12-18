//! Operacje na migawkach: create / list / delete / prune / promote / hook-pre.
//!
//! Atomowość `create` (kolejność kroków = kolejne etapy błędów):
//! 1. preflight: blokada (K-2), dziennik promocji (K-1), układ subwoluminów
//!    (S-7), wolne miejsce na btrfs i ESP (W-4), para kernel/initramfs (W-3),
//! 2. `sync` PRZED snapshotem (S-1, świadomie bez fsfreeze),
//! 3. rezerwacja id (`O_EXCL`, retry sufiksu) i
//!    `btrfs subvolume snapshot -r @ → @snapshots/<id>`,
//! 4. quota enable + oczekiwanie rescanu + pomiar wyłącznie parserem modelu,
//! 5. metadane do stagingu, publikacja atomowa tuż przed wpisem (W-1),
//! 6. kopie kernela i initramfs na ESP tylko dla Triboota (W-4),
//! 7. **jako ostatni krok** wpisy bootloadera (Triboot `.conf`, domyślny
//!    wpis `@`, fragment GRUBa),
//! 8. auto-prune po sukcesie (logowane, nie wywraca udanego create).
//!
//! Błąd w dowolnym kroku po utworzeniu migawki usuwa wyłącznie to, co ta
//! operacja utworzyła (K-2), a błędy sprzątania są zawsze dopisywane do
//! raportu (S-3). Każdy krok jest wypisywany po polsku na stdout.
//!
//! Opis migawki (`--description`) zapisujemy w `@snapshots/.meta/<id>.desc`,
//! bo ścisły format metadanych z modelu nie ma pola opisu (nieznane pola
//! w `.meta/<id>.toml` byłyby odrzucane przez parser modelu).

use std::path::{Path, PathBuf};

use trinit_core::snapshot::{
    plan_retention, subvolume_path_for, Bootloader, FernConfig, OnError, RetentionContext,
    SnapshotMeta, SnapshotReason,
};

use super::btrfs::{
    btrfs_checked, ensure_quota_enabled, ensure_top_mounted, free_mib, kernel_version,
    partition_total_gib, rename_subvolume_path, run_cmd, snapshot_size_gib, subvolume_identity,
    sync_disk, sync_filesystem, BTRFS, ESP_MARGIN_MIB, MIN_BTRFS_FREE_MIB,
};
use super::entries::{
    copy_snapshot_esp_files, find_kernel_files, regenerate_default_entry, regenerate_grub_fragment,
    remove_snapshot_esp_files, resolve_root_uuid, write_triboot_entry, ESP_ENTRIES_DIR,
};
use super::journal::{PromoteStage, PromotionJournal, PromotionState};
use super::lock;
use super::pacman::targets_are_large;
use super::{
    atomic_write, is_valid_snapshot_id, parse_root_subvol, utc_now, ExecError, ExecResult,
    GlobalOpts, RootSubvol,
};

/// Wynik tworzenia migawki: utworzona (id) albo pominięta, bo migawki
/// są wyłączone w `fern.toml` a powód to `pre-update` (hook/fpkg).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreateOutcome {
    Created(String),
    SkippedDisabled,
}

/// Zebrane migawki z `@snapshots/.meta/` (poprawne + uszkodzone).
#[derive(Debug, Default)]
pub struct CollectedSnapshots {
    /// Migawki z poprawnymi metadanymi i istniejącym subwoluminem
    /// (oraz kopiami ESP, gdy bootloader = triboot), posortowane po dacie
    /// i id.
    pub valid: Vec<SnapshotMeta>,
    /// (id z nazwy pliku/katalogu, komunikat błędu) — do raportu, nigdy
    /// nie wywraca listowania. Obejmuje też migawki niepełne (W-1).
    pub damaged: Vec<(String, String)>,
}

/// Wczytuje `fern.toml` z `path`.
///
/// Brak pliku = wartości domyślne + głośne ostrzeżenie (system po instalacji
/// pakietu ma plik ze skryptu `.install`, ale świeży obraz testowy może nie).
/// Błąd składni/zakresu = błąd etapu „wczytywanie konfiguracji".
/// Ostrzeżenia parsera dla przyszłych sekcji wypisujemy jako `[ UWAGA]`.
pub fn load_config_file(path: &Path) -> ExecResult<FernConfig> {
    let stage = "wczytywanie konfiguracji";
    if !path.exists() {
        eprintln!(
            "[ UWAGA] brak pliku {} — używam domyślnej konfiguracji migawki",
            path.display()
        );
        return Ok(FernConfig::default());
    }
    let config = FernConfig::load(path)
        .map_err(|error| ExecError::new(stage, format!("{}: {error}", path.display())))?;
    for warning in &config.warnings {
        eprintln!("[ UWAGA] {warning}");
    }
    Ok(config)
}

/// Jak `load_config_file`, ale do decyzji fail-closed/fail-open w `fpkg`:
/// brak pliku lub błąd parsowania = domyślny `fail-closed` (i ostrzeżenie).
pub fn load_config_for_decision(path: &Path) -> FernConfig {
    match load_config_file(path) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("[ UWAGA] {error} — przyjmuję domyślnie fail-closed");
            FernConfig::default()
        }
    }
}

/// Id migawki aktualnie bootowanej (łagodne, do oznaczania na liście).
pub fn booted_snapshot_id(opts: &GlobalOpts) -> Option<String> {
    let cmdline = std::fs::read_to_string(&opts.cmdline_path).ok()?;
    match parse_root_subvol(&cmdline) {
        RootSubvol::Snapshot(id) => Some(id),
        _ => None,
    }
}

/// Id migawki aktualnie bootowanej do decyzji o usuwaniu (S-5): przy
/// niejednoznacznym `rootflags`/nieczytelnym cmdline zwraca błąd zamiast
/// zakładać boot z `@`.
pub fn strict_booted_snapshot_id(opts: &GlobalOpts) -> ExecResult<Option<String>> {
    let cmdline = std::fs::read_to_string(&opts.cmdline_path).map_err(|error| {
        ExecError::new(
            "zabezpieczenie migawki bootowanej",
            format!(
                "nie udało się przeczytać {}: {error} — odmawiam (nie wiem, czy system \
                 nie bootuje z migawki)",
                opts.cmdline_path.display()
            ),
        )
    })?;
    match parse_root_subvol(&cmdline) {
        RootSubvol::Absent | RootSubvol::At => Ok(None),
        RootSubvol::Snapshot(id) => Ok(Some(id)),
        RootSubvol::Unknown(value) => Err(ExecError::new(
            "zabezpieczenie migawki bootowanej",
            format!(
                "niejednoznaczny `rootflags=subvol={value}` w {} — nie umiem ustalić, \
                 czy system bootuje z migawki; odmawiam usunięcia/promocji",
                opts.cmdline_path.display()
            ),
        )),
    }
}

/// Ścieżka metadanych migawki w top-level.
pub fn meta_path(top: &Path, id: &str) -> PathBuf {
    top.join("@snapshots")
        .join(".meta")
        .join(format!("{id}.toml"))
}

/// Ścieżka pliku opisu migawki w top-level.
fn desc_path(top: &Path, id: &str) -> PathBuf {
    top.join("@snapshots")
        .join(".meta")
        .join(format!("{id}.desc"))
}

/// Ścieżka pliku rezerwacji id (K-2: atomowa rezerwacja przed snapshotem).
fn reserve_path(top: &Path, id: &str) -> PathBuf {
    top.join("@snapshots")
        .join(".meta")
        .join(format!("{id}.reserve"))
}

/// Ścieżka stagingu metadanych (W-1: publikacja atomowa przed wpisem).
fn staging_path(top: &Path, id: &str) -> PathBuf {
    top.join("@snapshots")
        .join(".meta")
        .join(format!("{id}.toml.staging"))
}

/// Czyta opis migawki z `.meta/<id>.desc` (gdy istnieje).
fn read_description(top: &Path, id: &str) -> Option<String> {
    let text = std::fs::read_to_string(desc_path(top, id)).ok()?;
    let text = text.trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

/// Zapisuje opis migawki jako plik prywatny (0600, N-1).
fn write_description(top: &Path, id: &str, description: &str) -> ExecResult<()> {
    atomic_write(
        &desc_path(top, id),
        format!("{description}\n").as_bytes(),
        0o600,
    )
    .map_err(|error| error.with_stage("zapis opisu migawki"))
}

/// Czyści i waliduje opis (N-2): odrzuca znaki kontrolne (ESC, nowe linie,
/// taby) zamiast je później wypisywać w `list`.
fn clean_description(text: &str) -> Result<String, ExecError> {
    if let Some(bad) = text.chars().find(|c| c.is_control()) {
        return Err(ExecError::new(
            "argumenty",
            format!(
                "--description zawiera znak kontrolny (U+{:04X}) — odrzucam, \
                 żeby nie przedostał się do list i logów",
                bad as u32
            ),
        ));
    }
    Ok(text.trim().to_string())
}

/// Zbiera migawki z `@snapshots/.meta/*.toml` + osierocone subwoluminy.
///
/// W-1: migawka jest „poprawna" tylko gdy istnieje jej subwolumin, a dla
/// bootloadera Triboot także kopie kernela/initramfs na ESP. Wszystko inne
/// trafia do raportu jako uszkodzone/osierocone, nie wywraca listowania.
pub fn collect_snapshots(opts: &GlobalOpts, top: &Path) -> ExecResult<CollectedSnapshots> {
    let stage = "listowanie migawki";
    let snapshots_dir = top.join("@snapshots");
    if !snapshots_dir.is_dir() {
        return Err(ExecError::new(
            stage,
            format!(
                "katalog {} nie istnieje — układ partycji nie ma subwoluminu @snapshots",
                snapshots_dir.display()
            ),
        ));
    }
    let meta_dir = snapshots_dir.join(".meta");
    let mut collected = CollectedSnapshots::default();
    let mut known_ids: Vec<String> = Vec::new();

    if meta_dir.is_dir() {
        let mut files: Vec<PathBuf> = Vec::new();
        let read = std::fs::read_dir(&meta_dir)
            .map_err(|error| ExecError::new(stage, format!("{}: {error}", meta_dir.display())))?;
        for entry in read.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "toml") {
                files.push(path);
            }
        }
        files.sort();
        for path in files {
            let stem = path
                .file_stem()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            match SnapshotMeta::load(&path) {
                Ok(meta) => {
                    known_ids.push(stem.clone());
                    if meta.id != stem {
                        collected.damaged.push((
                            stem.clone(),
                            format!(
                                "id `{}` w metadanych nie zgadza się z nazwą pliku `{stem}.toml`",
                                meta.id
                            ),
                        ));
                        continue;
                    }
                    let subvol = snapshots_dir.join(&meta.id);
                    if !subvol.is_dir() {
                        collected.damaged.push((
                            meta.id.clone(),
                            "metadane są, ale subwolumin @snapshots/<id> nie istnieje".to_string(),
                        ));
                        continue;
                    }
                    if meta.bootloader == Bootloader::Triboot {
                        let kernel_dir = opts.esp.join("EFI/fern/kernels").join(&meta.id);
                        let has_kernel = std::fs::read_dir(&kernel_dir)
                            .map(|entries| {
                                entries.flatten().any(|entry| {
                                    entry.file_name().to_string_lossy().starts_with("vmlinuz-")
                                })
                            })
                            .unwrap_or(false);
                        let has_initrd = std::fs::read_dir(&kernel_dir)
                            .map(|entries| {
                                entries.flatten().any(|entry| {
                                    entry.file_name().to_string_lossy().starts_with("initramfs")
                                })
                            })
                            .unwrap_or(false);
                        if !has_kernel || !has_initrd {
                            collected.damaged.push((
                                meta.id.clone(),
                                format!(
                                    "brak kopii kernela/initramfs na ESP ({}) dla bootloadera triboot",
                                    kernel_dir.display()
                                ),
                            ));
                            continue;
                        }
                    }
                    collected.valid.push(meta);
                }
                Err(error) => {
                    known_ids.push(stem.clone());
                    collected.damaged.push((stem, error.to_string()));
                }
            }
        }
    }

    // Osierocone subwoluminy: katalog w @snapshots bez (czytelnych) metadanych.
    if let Ok(read) = std::fs::read_dir(&snapshots_dir) {
        let mut dirs: Vec<String> = Vec::new();
        for entry in read.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == ".meta" {
                continue;
            }
            dirs.push(name);
        }
        dirs.sort();
        for name in dirs {
            if !known_ids.contains(&name) {
                collected.damaged.push((
                    name.clone(),
                    format!(
                        "subwolumin @snapshots/{name} bez pliku metadanych \
                         (@snapshots/.meta/{name}.toml) — osierocona migawka"
                    ),
                ));
            }
        }
    }

    collected.valid.sort_by(|a, b| {
        a.created_at
            .cmp(&b.created_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(collected)
}

/// Preflight układu subwoluminów (S-7): `@home`, `@var_cache`, `@var_log`,
/// `@tmp` muszą być osobnymi subwoluminami top-level (zwykły katalog
/// w `@` byłby cofany rollbackiem!), a `fstab` w `@` powinien je montować
/// przez `subvol=`. Błąd etapu przy złym układzie.
fn preflight_layout(top: &Path) -> ExecResult<()> {
    let stage = "preflight układu subwoluminów";
    for name in ["@home", "@var_cache", "@var_log", "@tmp"] {
        let path = top.join(name);
        let identity = subvolume_identity(&path).map_err(|error| {
            ExecError::new(
                stage,
                format!(
                    "{} nie jest osobnym subwoluminem btrfs ({}). Układ musi mieć \
                     subwoluminy osobnymi, inaczej rollback @ cofałby /home itd.",
                    path.display(),
                    error.message
                ),
            )
        })?;
        if identity.top_level_id != Some(5) {
            return Err(ExecError::new(
                stage,
                format!(
                    "{} nie jest subwoluminem top-level (Top level ID: {:?}, oczekiwano 5)",
                    path.display(),
                    identity.top_level_id
                ),
            ));
        }
    }

    let fstab = top.join("@/etc/fstab");
    if !fstab.exists() {
        eprintln!(
            "[ UWAGA] preflight układu: brak {} — nie mogę sprawdzić wpisów montowania",
            fstab.display()
        );
        return Ok(());
    }
    let text = std::fs::read_to_string(&fstab).map_err(|error| {
        ExecError::new(
            stage,
            format!("nie udało się wczytać {}: {error}", fstab.display()),
        )
    })?;
    for name in ["@home", "@var_cache", "@var_log", "@tmp"] {
        let marker = format!("subvol={name}");
        if !text.contains(&marker) {
            return Err(ExecError::new(
                stage,
                format!(
                    "{} nie ma wpisu z `{marker}` — subwolumin nie byłby montowany \
                     pod właściwą ścieżką",
                    fstab.display()
                ),
            ));
        }
    }
    Ok(())
}

/// Preflight wolnego miejsca (W-4) PRZED snapshotem: minimum na partycji
/// btrfs (metadane migawki + transakcja) i miejsce na kopię kernela
/// i initramfs na ESP (tylko dla Triboota).
fn preflight_space(
    opts: &GlobalOpts,
    top: &Path,
    boot_dir: &Path,
    kernel_file: &str,
    initrd_file: &str,
) -> ExecResult<()> {
    let stage = "preflight wolnego miejsca";
    let free_top = free_mib(top)?;
    if free_top < MIN_BTRFS_FREE_MIB {
        return Err(ExecError::new(
            stage,
            format!(
                "na partycji btrfs zostało {free_top} MiB wolnego, a minimum to \
                 {MIN_BTRFS_FREE_MIB} MiB (migawka + transakcja pacmana)"
            ),
        ));
    }
    if opts.bootloader == Bootloader::Grub {
        return Ok(());
    }
    let file_mib = |file: &str| -> ExecResult<u64> {
        std::fs::metadata(boot_dir.join(file))
            .map(|meta| meta.len().div_ceil(1024 * 1024))
            .map_err(|error| {
                ExecError::new(
                    stage,
                    format!(
                        "nie udało się zmierzyć {}/{}: {error}",
                        boot_dir.display(),
                        file
                    ),
                )
            })
    };
    let needed = file_mib(kernel_file)? + file_mib(initrd_file)? + ESP_MARGIN_MIB;
    let free_esp = free_mib(&opts.esp)?;
    if free_esp < needed {
        return Err(ExecError::new(
            stage,
            format!(
                "na ESP ({}) zostało {free_esp} MiB, a na kopię kernela i initramfs \
                 potrzeba {needed} MiB (łącznie z marginesem {ESP_MARGIN_MIB} MiB). \
                 Usuń stare migawki (fern-snap prune/delete)",
                opts.esp.display()
            ),
        ));
    }
    Ok(())
}

/// Rezerwuje unikalne id migawki (K-2): plik `.reserve` z `O_EXCL`.
/// Przy kolizji nazwy katalogu albo rezerwacji przechodzi do `-2`, `-3`, ...
/// Zwraca (id, ścieżkę rezerwacji).
fn reserve_snapshot_id(
    top: &Path,
    timestamp: &str,
    reason: SnapshotReason,
) -> ExecResult<(String, PathBuf)> {
    let stage = "rezerwacja id migawki";
    let base = format!("{timestamp}-{}", reason.as_str());
    let meta_dir = top.join("@snapshots").join(".meta");
    std::fs::create_dir_all(&meta_dir)
        .map_err(|error| ExecError::new(stage, format!("{}: {error}", meta_dir.display())))?;
    let mut suffix: u32 = 1;
    loop {
        let candidate = if suffix == 1 {
            base.clone()
        } else {
            format!("{base}-{suffix}")
        };
        if top.join("@snapshots").join(&candidate).exists() {
            suffix += 1;
            continue;
        }
        let reserve = reserve_path(top, &candidate);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&reserve)
        {
            Ok(_) => return Ok((candidate, reserve)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                suffix += 1;
                continue;
            }
            Err(error) => {
                return Err(ExecError::new(
                    stage,
                    format!("nie udało się zarezerwować {}: {error}", reserve.display()),
                ));
            }
        }
    }
}

/// Stan częściowego tworzenia (do sprzątania po błędzie).
#[derive(Default)]
struct CreateState {
    reserve: Option<PathBuf>,
    snapshot_created: bool,
    meta_toml: Option<PathBuf>,
    meta_desc: Option<PathBuf>,
    esp_kernel_dir: Option<PathBuf>,
    triboot_entry: Option<PathBuf>,
    grub_written: bool,
}

/// Tworzy migawkę. Opis komunikatów i kolejność kroków — patrz dokumentacja
/// modułu. Zwraca `Created(id)` albo `SkippedDisabled` (tylko `pre-update`
/// przy `enabled = false`).
pub fn create_snapshot(
    opts: &GlobalOpts,
    reason: SnapshotReason,
    description: Option<&str>,
) -> ExecResult<CreateOutcome> {
    super::require_root("create")?;
    let description = match description {
        Some(text) => Some(clean_description(text)?),
        None => None,
    };
    let _lock = lock::acquire(opts)?;
    let top = ensure_top_mounted(opts)?;
    journal_guard(&top, None)?;

    let config = load_config_file(&opts.config)?;
    if !config.snapshots.enabled {
        if reason == SnapshotReason::PreUpdate {
            println!(
                "[ UWAGA] migawki wyłączone w {} — pomijam tworzenie migawki przed aktualizacją",
                opts.config.display()
            );
            return Ok(CreateOutcome::SkippedDisabled);
        }
        eprintln!(
            "[ UWAGA] migawki wyłączone w {}, ale powód to `{}` — tworzę migawkę mimo to (jawne polecenie)",
            opts.config.display(),
            reason.as_str()
        );
    }

    let at_path = top.join("@");
    if !at_path.is_dir() {
        return Err(ExecError::new(
            "przygotowanie",
            format!("subwolumin @ nie istnieje w top-level {}", top.display()),
        ));
    }
    if !top.join("@snapshots").is_dir() {
        return Err(ExecError::new(
            "przygotowanie",
            format!(
                "subwolumin @snapshots nie istnieje w top-level {} (utwórz go przy zakładaniu układu partycji)",
                top.display()
            ),
        ));
    }
    preflight_layout(&top)?;

    // Wczesna kontrola kernela (W-3) PRZED zrobieniem migawki.
    let hint = kernel_version("linux");
    let boot_dir = at_path.join("boot");
    let (kernel_file, initrd_file) = find_kernel_files(&boot_dir, Some(&hint))
        .map_err(|message| ExecError::new("wykrywanie kernela w @/boot", message))?;
    let kernel_version = kernel_version(&kernel_file);

    preflight_space(opts, &top, &boot_dir, &kernel_file, &initrd_file)?;

    let now = utc_now()?;
    let (id, reserve) = reserve_snapshot_id(&top, &now.id_timestamp, reason)?;
    let mut state = CreateState {
        reserve: Some(reserve),
        ..CreateState::default()
    };

    let steps = create_steps(
        opts,
        &top,
        &id,
        reason,
        description.as_deref(),
        &kernel_file,
        &initrd_file,
        &kernel_version,
        &now.created_at,
        &mut state,
    );
    match steps {
        Ok(_) => {
            println!(
                "[  OK  ] migawka {id} utworzona ({}, subwolumin @snapshots/{id})",
                reason.as_str()
            );
            // Auto-prune po udanym create (W-4) — błąd tylko ostrzega,
            // migawka już jest opublikowana.
            if let Err(error) = prune_locked(opts, &top, &config, true) {
                eprintln!("[ UWAGA] auto-prune po create nie powiódł się: {error}");
            }
            Ok(CreateOutcome::Created(id))
        }
        Err(error) => Err(cleanup_after_failed_create(opts, &top, &id, &state, error)),
    }
}

/// Kroki tworzenia migawki (po rezerwacji id; każdy błąd sprząta wywołujący).
#[allow(clippy::too_many_arguments)]
fn create_steps(
    opts: &GlobalOpts,
    top: &Path,
    id: &str,
    reason: SnapshotReason,
    description: Option<&str>,
    kernel_file: &str,
    initrd_file: &str,
    kernel_version: &str,
    created_at: &str,
    state: &mut CreateState,
) -> ExecResult<SnapshotMeta> {
    let source = top.join("@");
    let destination = top.join("@snapshots").join(id);

    // S-1: sync PRZED snapshotem (spójność danych na dysku; bez fsfreeze).
    // S-10: syncfs systemu plików, który migawkujemy (@ na btrfs), zamiast
    // globalnego `sync` całego systemu.
    println!("[    ] synchronizuję dane przed migawką (syncfs @; bez fsfreeze) …");
    sync_filesystem(top).map_err(|error| error.with_stage("synchronizacja przed migawką"))?;

    println!(
        "[    ] tworzę migawkę {id} (powód: {}) subwoluminu @ …",
        reason.as_str()
    );
    match btrfs_checked(
        "tworzenie migawki btrfs",
        &[
            "subvolume",
            "snapshot",
            "-r",
            &source.display().to_string(),
            &destination.display().to_string(),
        ],
    ) {
        Ok(_) => {
            // Tylko NASZ udany snapshot wolno później sprzątać (K-2).
            state.snapshot_created = true;
        }
        Err(error) => {
            if destination.exists() {
                eprintln!(
                    "[ UWAGA] katalog {} istnieje mimo błędu snapshotu, ale NIE został \
                     utworzony przez tę operację — zostawiam go",
                    destination.display()
                );
            }
            return Err(error);
        }
    }
    // S-10: snapshot żyje na btrfs top-level — syncfs tego systemu plików.
    sync_filesystem(top).map_err(|error| error.with_stage("tworzenie migawki btrfs"))?;

    ensure_quota_enabled(top)?;
    let size_gib = snapshot_size_gib(&destination)?;
    println!("    rozmiar migawki: {size_gib:.3} GiB (exclusive, wg parsera modelu)");

    let meta = SnapshotMeta {
        id: id.to_string(),
        created_at: created_at.to_string(),
        reason,
        bootloader: opts.bootloader,
        kernel: kernel_version.to_string(),
        size_gib,
        subvolume_path: subvolume_path_for(id),
        package_changes: Vec::new(),
    };
    let meta_text = meta
        .to_toml_string()
        .map_err(|error| ExecError::new("metadane migawki", error.to_string()))?;

    // W-1: metadane najpierw do stagingu (0600), publikacja atomowa
    // dopiero tuż przed wpisem bootloadera.
    let staging = staging_path(top, id);
    atomic_write(&staging, meta_text.as_bytes(), 0o600)
        .map_err(|error| error.with_stage("zapis metadanych"))?;
    println!("    metadane zapisane do stagingu: {}", staging.display());

    if let Some(text) = description {
        if !text.is_empty() {
            write_description(top, id, text)?;
            state.meta_desc = Some(desc_path(top, id));
        }
    }

    copy_snapshot_esp_files(
        opts,
        id,
        &destination.join("boot"),
        kernel_file,
        initrd_file,
    )?;
    if opts.bootloader == Bootloader::Triboot {
        state.esp_kernel_dir = Some(opts.esp.join("EFI/fern/kernels").join(id));
    }

    // Publikacja metadanych (atomowo) i commit: wpisy bootloadera.
    let meta_file = meta_path(top, id);
    std::fs::rename(&staging, &meta_file).map_err(|error| {
        ExecError::new(
            "publikacja metadanych",
            format!("{} → {}: {error}", staging.display(), meta_file.display()),
        )
    })?;
    state.meta_toml = Some(meta_file);
    // S-10: rename metadanych musi być trwały, zanim opublikujemy wpis.
    sync_filesystem(&top.join("@snapshots"))
        .map_err(|error| error.with_stage("publikacja metadanych"))?;

    let root_uuid = resolve_root_uuid(opts, top)?;
    state.triboot_entry = Some(write_triboot_entry(
        opts,
        &meta,
        kernel_file,
        initrd_file,
        &root_uuid,
    )?);
    // S-2: wpis migawki musi być trwały na ESP, zanim przełączymy wpis
    // domyślny (kolejność commitu: kopie → sync ESP → wpis → sync ESP →
    // wpis domyślny → sync ESP).
    sync_filesystem(&opts.esp).map_err(|error| error.with_stage("synchronizacja ESP"))?;

    let collected = collect_snapshots(opts, top)?;
    let fragment = regenerate_grub_fragment(opts, top, &collected.valid)?;
    state.grub_written = true;
    println!("    wygenerowano fragment GRUBa: {}", fragment.display());
    if opts.bootloader == Bootloader::Triboot {
        let default_entry = regenerate_default_entry(opts, top, &root_uuid, false)?;
        println!(
            "    domyślny wpis Triboota dla @: {}",
            default_entry.display()
        );
        // S-2: domyślny wpis jest ostatnim krokiem commitu — syncfs ESP.
        sync_filesystem(&opts.esp).map_err(|error| error.with_stage("synchronizacja ESP"))?;
    }

    if let Some(reserve) = state.reserve.take() {
        let _ = std::fs::remove_file(reserve);
    }
    Ok(meta)
}

/// Sprzątanie po nieudanym `create`: usuwa wyłącznie to, co powstało
/// w tej operacji, i dokleja błędy sprzątania do raportu (S-3).
fn cleanup_after_failed_create(
    opts: &GlobalOpts,
    top: &Path,
    id: &str,
    state: &CreateState,
    original: ExecError,
) -> ExecError {
    eprintln!("[ UWAGA] sprzątam nieopublikowaną migawkę {id} po błędzie …");
    let mut problems: Vec<String> = Vec::new();

    if let Some(entry) = &state.triboot_entry {
        if entry.exists() {
            if let Err(error) = std::fs::remove_file(entry) {
                problems.push(format!("wpis {}: {error}", entry.display()));
            }
        }
    }
    if let Some(dir) = &state.esp_kernel_dir {
        if dir.exists() {
            if let Err(error) = std::fs::remove_dir_all(dir) {
                problems.push(format!("katalog ESP {}: {error}", dir.display()));
            }
        }
    }
    for path in [&state.meta_toml, &state.meta_desc].into_iter().flatten() {
        if path.exists() {
            if let Err(error) = std::fs::remove_file(path) {
                problems.push(format!("plik {}: {error}", path.display()));
            }
        }
    }
    let staging = staging_path(top, id);
    if staging.exists() {
        if let Err(error) = std::fs::remove_file(&staging) {
            problems.push(format!("staging {}: {error}", staging.display()));
        }
    }
    if state.snapshot_created {
        let destination = top.join("@snapshots").join(id);
        if destination.exists() {
            match btrfs_checked(
                "sprzątanie migawki",
                &["subvolume", "delete", &destination.display().to_string()],
            ) {
                Ok(_) => {}
                Err(error) => problems.push(format!(
                    "usunięcie subwoluminu {}: {}",
                    destination.display(),
                    error.message
                )),
            }
        }
    }
    if let Some(reserve) = &state.reserve {
        if let Err(error) = std::fs::remove_file(reserve) {
            problems.push(format!("rezerwacja {}: {error}", reserve.display()));
        }
    }
    if state.grub_written {
        match collect_snapshots(opts, top) {
            Ok(collected) => {
                if let Err(error) = regenerate_grub_fragment(opts, top, &collected.valid) {
                    problems.push(format!("regeneracja fragmentu GRUB: {error}"));
                }
            }
            Err(error) => problems.push(format!("regeneracja fragmentu GRUB: {error}")),
        }
    }
    // S-3/S-10: synchronizacja po sprzątaniu też nie może być cicha, a każdy
    // system plików (btrfs + ESP) synchronizujemy osobno zamiast globalnego sync.
    if let Err(error) = sync_filesystem(top) {
        problems.push(format!(
            "synchronizacja btrfs po sprzątaniu: {}",
            error.message
        ));
    }
    if opts.esp.is_dir() {
        if let Err(error) = sync_filesystem(&opts.esp) {
            problems.push(format!(
                "synchronizacja ESP po sprzątaniu: {}",
                error.message
            ));
        }
    }

    if problems.is_empty() {
        original
    } else {
        ExecError::new(
            original.stage.clone(),
            format!(
                "{}; UWAGA: sprzątanie niepełne ({}). Ręcznie sprawdź @snapshots/{id} \
                 i katalogi na ESP",
                original.message,
                problems.join("; ")
            ),
        )
    }
}

// ---------------------------------------------------------------------------
// Dziennik promocji (K-1).
// ---------------------------------------------------------------------------

/// Wykrywa niedokończoną promocję i albo ją raportuje (błąd z komendami
/// naprawczymi), albo pozwala dokończyć, gdy `allow_id` pasuje.
///
/// Zwraca `Ok(Some(journal))` tylko, gdy `allow_id` wskazuje tę samą
/// migawkę (wywołujący promocji może wznowić); w każdym innym przypadku
/// niedokończona promocja to błąd.
fn journal_guard(top: &Path, allow_id: Option<&str>) -> ExecResult<Option<PromotionJournal>> {
    let Some(journal) = PromotionJournal::read(top)? else {
        return Ok(None);
    };
    let state = PromotionState::inspect(top, &journal);
    if allow_id == Some(journal.id.as_str()) {
        return Ok(Some(journal));
    }
    let commands = state.repair_commands(&journal, top).join("\n");
    Err(ExecError::new(
        "niedokończona promocja",
        format!(
            "wykryto niedokończoną promocję migawki {} (etap: {}, stan: {}).\n\
             Najpierw ją zakończ albo cofnij:\n{commands}",
            journal.id,
            journal.stage.as_str(),
            state.describe()
        ),
    ))
}

// ---------------------------------------------------------------------------
// List / delete / prune.
// ---------------------------------------------------------------------------

/// `fern-snap list`.
pub fn cmd_list(opts: &GlobalOpts) -> ExecResult<()> {
    let top = ensure_top_mounted(opts)?;
    let collected = collect_snapshots(opts, &top)?;
    let booted = booted_snapshot_id(opts);
    println!("Migawki Fern Linux (@snapshots w {}):", top.display());
    if collected.valid.is_empty() && collected.damaged.is_empty() {
        println!("  (brak migawki)");
    }
    for meta in &collected.valid {
        let mut line = format!(
            "  {}  {}  powód: {}  {:.3} GiB  kernel: {}",
            meta.id,
            meta.created_at,
            meta.reason.as_str(),
            meta.size_gib,
            meta.kernel
        );
        if let Some(description) = read_description(&top, &meta.id) {
            line.push_str(&format!("  opis: {description}"));
        }
        if booted.as_deref() == Some(meta.id.as_str()) {
            line.push_str("  [bootowana teraz]");
        }
        println!("{line}");
    }
    for (id, error) in &collected.damaged {
        println!("  [USZKODZONA] {id}: {error}");
    }
    if !collected.damaged.is_empty() {
        println!(
            "({} migawki poprawne, {} uszkodzonych/osieroconych — uszkodzone wymagają ręcznej interwencji)",
            collected.valid.len(),
            collected.damaged.len()
        );
    }
    Ok(())
}

/// Sprawdza id podane przez użytkownika (ochrona przed `../` w ścieżkach).
fn validate_user_id(id: &str) -> ExecResult<()> {
    if is_valid_snapshot_id(id) {
        Ok(())
    } else {
        Err(ExecError::new(
            "argumenty",
            format!(
                "niepoprawne id migawki `{id}` (dozwolone: litery, cyfry, `-`, `_`, maks. 64 znaki)"
            ),
        ))
    }
}

/// Weryfikuje tożsamość subwoluminu migawki przed kasowaniem/promocją
/// (W-6): brak symlinka (sprawdza `subvolume_identity`) i zgodność nazwy
/// z id.
fn verify_snapshot_subvolume(path: &Path, id: &str) -> ExecResult<()> {
    let identity = subvolume_identity(path)?;
    if identity.name != id {
        return Err(ExecError::new(
            "weryfikacja subwoluminu",
            format!(
                "{} ma nazwę subwoluminu `{}`, a metadane mówią o migawce `{id}` — odmawiam",
                path.display(),
                identity.name
            ),
        ));
    }
    Ok(())
}

/// Usuwa subwolumin migawki (z weryfikacją tożsamości) i jej metadane oraz
/// wpisy na ESP. Każde usunięcie jest logowane.
fn delete_snapshot_everywhere(opts: &GlobalOpts, top: &Path, id: &str) -> ExecResult<()> {
    let path = top.join("@snapshots").join(id);
    if path.exists() {
        verify_snapshot_subvolume(&path, id)?;
        println!("    usuwam subwolumin {} …", path.display());
        btrfs_checked(
            "usuwanie subwoluminu migawki",
            &["subvolume", "delete", &path.display().to_string()],
        )?;
    } else {
        eprintln!("[ UWAGA] subwolumin @snapshots/{id} nie istnieje (osierocone metadane?)");
    }
    let meta = meta_path(top, id);
    if meta.exists() {
        println!("    usuwam plik {}", meta.display());
        std::fs::remove_file(&meta).map_err(|error| {
            ExecError::new(
                "usuwanie metadanych",
                format!("{}: {error}", meta.display()),
            )
        })?;
    }
    let desc = desc_path(top, id);
    if desc.exists() {
        println!("    usuwam plik {}", desc.display());
        std::fs::remove_file(&desc).map_err(|error| {
            ExecError::new(
                "usuwanie metadanych",
                format!("{}: {error}", desc.display()),
            )
        })?;
    }
    remove_snapshot_esp_files(opts, id)?;
    // S-10: subwolumin i metadane żyją na btrfs; ESP synchronizuje
    // remove_snapshot_esp_files u siebie.
    sync_filesystem(top).map_err(|error| error.with_stage("usuwanie migawki"))?;
    println!("[  OK  ] usunięto migawkę {id}");
    Ok(())
}

/// `fern-snap delete <id>`.
pub fn cmd_delete(opts: &GlobalOpts, id: &str) -> ExecResult<()> {
    validate_user_id(id)?;
    super::require_root("delete")?;
    let _lock = lock::acquire(opts)?;
    let top = ensure_top_mounted(opts)?;
    journal_guard(&top, None)?;
    if strict_booted_snapshot_id(opts)?.as_deref() == Some(id) {
        return Err(ExecError::new(
            "zabezpieczenie",
            format!(
                "migawka {id} jest aktualnie bootowana (rootflags w {}) — odmowa usunięcia",
                opts.cmdline_path.display()
            ),
        ));
    }
    if !top.join("@snapshots").join(id).exists()
        && !meta_path(&top, id).exists()
        && !opts
            .esp
            .join(ESP_ENTRIES_DIR)
            .join(format!("{id}.conf"))
            .exists()
    {
        return Err(ExecError::new(
            "usuwanie migawki",
            format!("nie ma takiej migawki `{id}`"),
        ));
    }
    println!("Usuwam migawkę {id} …");
    delete_snapshot_everywhere(opts, &top, id)?;
    let collected = collect_snapshots(opts, &top)?;
    let fragment = regenerate_grub_fragment(opts, &top, &collected.valid)?;
    println!("    wygenerowano fragment GRUBa: {}", fragment.display());
    // S-10: syncfs btrfs zamiast globalnego sync (ESP już zsynchronizowane).
    sync_filesystem(&top)?;
    Ok(())
}

/// `fern-snap prune` — retencja wg modelu.
pub fn cmd_prune(opts: &GlobalOpts) -> ExecResult<()> {
    super::require_root("prune")?;
    let _lock = lock::acquire(opts)?;
    let top = ensure_top_mounted(opts)?;
    journal_guard(&top, None)?;
    let config = load_config_file(&opts.config)?;
    if !config.snapshots.enabled {
        println!(
            "[ UWAGA] migawki wyłączone w {} — retencja niczego nie usuwa",
            opts.config.display()
        );
        return Ok(());
    }
    prune_locked(opts, &top, &config, true)
}

/// Retencja bez zakładania blokady (wołający ją trzyma: prune/crate).
///
/// `measure_live`: przelicza rozmiary migawki na żywo (`show -b` per migawka
/// przez parser modelu, W-2) zamiast ufać zapisanemu `size_gib`.
///
/// Twarde zabezpieczenia W-2 (poza modelem): nigdy nie usuwa migawki
/// bootowanej, najnowszej ani ostatniej pozostałej. Uszkodzone migawki
/// **nie** są kasowane automatycznie (raport + instrukcja `delete`) —
/// uszkodzony plik metadanych może należeć do jedynej migawki ratunkowej.
///
/// S-4: błąd usunięcia nie przerywa planu; fragment GRUB jest regenerowany
/// zawsze na wyjściu, a na końcu zwracany jest błąd zbiorczy.
fn prune_locked(
    opts: &GlobalOpts,
    top: &Path,
    config: &FernConfig,
    measure_live: bool,
) -> ExecResult<()> {
    let collected = collect_snapshots(opts, top)?;
    let booted = strict_booted_snapshot_id(opts)?;
    let mut list = collected.valid.clone();

    if measure_live {
        ensure_quota_enabled(top)?;
        for meta in &mut list {
            let path = top.join("@snapshots").join(&meta.id);
            match snapshot_size_gib(&path) {
                Ok(size) => {
                    if (size - meta.size_gib).abs() > 1e-9 {
                        println!(
                            "    rozmiar migawki {} na żywo: {:.3} GiB (zapisany: {:.3} GiB)",
                            meta.id, size, meta.size_gib
                        );
                    }
                    meta.size_gib = size;
                }
                Err(error) => eprintln!(
                    "[ UWAGA] nie udało się zmierzyć migawki {} na żywo: {}",
                    meta.id, error.message
                ),
            }
        }
    }

    let total_gib = partition_total_gib(top)?;
    let now = utc_now()?;
    let context = RetentionContext {
        booted_id: booted.clone(),
        today: now.today.clone(),
        btrfs_partition_total_gib: total_gib,
    };
    let plan = plan_retention(&config.snapshots, &list, &context)
        .map_err(|error| ExecError::new("planowanie retencji", error.to_string()))?;

    if plan.is_empty_removal() {
        println!(
            "Retencja: nic do usunięcia ({} migawki w granicach: max_count={}, max_age_days={}, max_disk_percent={})",
            list.len(),
            config.snapshots.max_count,
            config.snapshots.max_age_days,
            config.snapshots.max_disk_percent
        );
    }

    // W-2: ochrona najnowszej i ostatniej migawki niezależnie od powodu.
    let newest = list
        .iter()
        .max_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.id.cmp(&b.id))
        })
        .map(|meta| meta.id.clone());
    let mut remaining = list.len();
    let mut errors: Vec<String> = Vec::new();

    for id in &plan.remove_order {
        if booted.as_deref() == Some(id.as_str()) {
            println!("    pomijam {id}: migawka bootowana (ochrona)");
            continue;
        }
        if newest.as_deref() == Some(id.as_str()) {
            println!("    pomijam {id}: najnowsza migawka (ochrona)");
            continue;
        }
        if remaining <= 1 {
            println!("    pomijam {id}: ostatnia migawka (ochrona)");
            continue;
        }
        let reason = plan
            .decisions
            .iter()
            .find(|decision| &decision.snapshot_id == id)
            .map(|decision| decision.reason.as_str())
            .unwrap_or("nieznany powód");
        println!("Usuwam migawkę {id} (retencja: {reason}) …");
        match delete_snapshot_everywhere(opts, top, id) {
            Ok(()) => remaining -= 1,
            Err(error) => {
                eprintln!("[ UWAGA] nie udało się usunąć {id}: {error}");
                errors.push(format!("{id}: {}", error.message));
            }
        }
    }

    for (id, error) in &collected.damaged {
        println!(
            "  [USZKODZONA] {id}: {error} (nieusunięta automatycznie — ręcznie: fern-snap delete {id})"
        );
    }

    // S-4: zawsze regenerujemy wpisy, nawet gdy coś się nie udało.
    let remaining_snapshots = collect_snapshots(opts, top)?;
    let fragment = regenerate_grub_fragment(opts, top, &remaining_snapshots.valid)?;
    println!("    wygenerowano fragment GRUBa: {}", fragment.display());
    // S-10: retencja zmienia tylko btrfs (subwoluminy, metadane, GRUB);
    // ESP synchronizują operacje usuwania wpisów.
    sync_filesystem(top)?;

    if errors.is_empty() {
        Ok(())
    } else {
        Err(ExecError::new(
            "retencja",
            format!(
                "część migawki nie została usunięta ({}); wpisy GRUB zregenerowane",
                errors.join("; ")
            ),
        ))
    }
}

// ---------------------------------------------------------------------------
// Promote (K-1, K-3, W-7, W-8).
// ---------------------------------------------------------------------------

/// `fern-snap promote <id>` — trwały rollback.
///
/// Sekwencja: sprawdzenie migawki (istnienie, tożsamość, ro, nie bootowana)
/// → raport skutków (W-8) → dziennik intencji (K-1) → `mv @ → @failed-<ts>`
/// → snapshot (rw) migawki → `@` → domyślny wpis Triboota i kopie kernela
/// bieżącego `@` (K-3) → usunięcie źródłowej migawki ro i jej wpisów
/// → zarejestrowanie `@failed` jako pełnej migawki („cofnij cofnięcie")
/// → regeneracja fragmentu GRUB → usunięcie dziennika.
///
/// Po utworzeniu nowego `@` każdy błąd raportuje stan końcowy (W-7)
/// i zostawia dziennik, żeby ponowne `promote <id>` mogło dokończyć.
pub fn cmd_promote(opts: &GlobalOpts, id: &str) -> ExecResult<()> {
    validate_user_id(id)?;
    super::require_root("promote")?;
    let _lock = lock::acquire(opts)?;
    let top = ensure_top_mounted(opts)?;
    let at_path = top.join("@");
    let journal = journal_guard(&top, Some(id))?;

    let mut resume: Option<(PromotionJournal, PromotionState)> = None;
    if let Some(journal) = journal {
        let state = PromotionState::inspect(&top, &journal);
        println!(
            "[ UWAGA] wznawiam niedokończoną promocję {id} (etap: {}, stan: {})",
            journal.stage.as_str(),
            state.describe()
        );
        match journal.stage {
            PromoteStage::Prepared if state.at_exists => {}
            PromoteStage::Renamed
                if !state.at_exists && state.failed_exists && state.snapshot_exists => {}
            PromoteStage::Created if state.at_exists => {}
            _ => {
                let commands = state.repair_commands(&journal, &top).join("\n");
                return Err(ExecError::new(
                    "niedokończona promocja",
                    format!(
                        "stan nie pozwala bezpiecznie wznowić (etap: {}, stan: {}).\n\
                         Możliwe naprawy:\n{commands}",
                        journal.stage.as_str(),
                        state.describe()
                    ),
                ));
            }
        }
        resume = Some((journal, state));
    } else if !at_path.is_dir() {
        return Err(ExecError::new(
            "promocja",
            format!(
                "subwolumin @ nie istnieje w top-level {}, a nie ma dziennika promocji do wznowienia",
                top.display()
            ),
        ));
    }

    // S-7: ten sam preflight układu co przy create (zły układ = błąd etapu).
    preflight_layout(&top)?;

    let resuming_created = matches!(
        resume.as_ref().map(|(journal, _)| journal.stage),
        Some(PromoteStage::Created)
    );

    // Metadane źródłowej migawki (przy wznowieniu po utworzeniu @ może już
    // ich nie być — wtedy dane pochodzą z dziennika).
    let mut meta: Option<SnapshotMeta> = None;
    if !resuming_created {
        let collected = collect_snapshots(opts, &top)?;
        let found = collected.valid.iter().find(|meta| meta.id == id).cloned();
        meta = match found {
            Some(meta) => Some(meta),
            None => {
                if collected
                    .damaged
                    .iter()
                    .any(|(damaged_id, _)| damaged_id == id)
                {
                    return Err(ExecError::new(
                        "promocja",
                        format!(
                            "metadane migawki {id} są uszkodzone albo migawka jest niepełna — \
                             odmowa promocji (napraw plik {} albo usuń migawkę poleceniem delete)",
                            meta_path(&top, id).display()
                        ),
                    ));
                }
                return Err(ExecError::new(
                    "promocja",
                    format!("nie ma migawki o id `{id}`"),
                ));
            }
        };
    }

    let snapshot_path = top.join("@snapshots").join(id);
    if !resuming_created {
        if !snapshot_path.exists() {
            return Err(ExecError::new(
                "promocja",
                format!(
                    "subwolumin migawki {} nie istnieje",
                    snapshot_path.display()
                ),
            ));
        }
        verify_snapshot_subvolume(&snapshot_path, id)?;
        if !super::btrfs::subvolume_is_readonly(&snapshot_path)? {
            return Err(ExecError::new(
                "promocja",
                format!(
                    "migawka {id} nie jest read-only — odmowa promocji \
                     (promujemy wyłącznie migawki utworzone przez fern-snap create)"
                ),
            ));
        }
        // W-7: promocja bootowanej migawki to pewny konflikt z żywym rootem.
        if strict_booted_snapshot_id(opts)?.as_deref() == Some(id) {
            return Err(ExecError::new(
                "promocja",
                format!(
                    "migawka {id} jest aktualnie bootowana (rootflags w {}) — odmawiam \
                     promocji; uruchom rollback z innego systemu",
                    opts.cmdline_path.display()
                ),
            ));
        }
        report_promotion_effects(opts, &top, &snapshot_path)?;
    }

    // Wybór nazwy @failed (unikalnej) i zapis dziennika PRZED rename.
    let now = utc_now()?;
    let failed_name = match resume.as_ref() {
        Some((journal, _)) => journal.failed_name.clone(),
        None => {
            let mut name = format!("@failed-{}", now.id_timestamp);
            let mut suffix: u32 = 2;
            while top.join(&name).exists() {
                name = format!("@failed-{}-{}", now.id_timestamp, suffix);
                suffix += 1;
            }
            name
        }
    };
    let failed_path = top.join(&failed_name);

    let mut journal = match resume.take() {
        Some((journal, _)) => journal,
        None => {
            let journal = PromotionJournal {
                id: id.to_string(),
                failed_name: failed_name.clone(),
                stage: PromoteStage::Prepared,
            };
            journal.write(&top)?;
            journal
        }
    };

    // Etap 1: rename @ → @failed (jeśli jeszcze nie przeniesiono).
    // Przy wznowieniu po etapie Created oba katalogi istnieją legalnie
    // (nowy @ + zachowany @failed) — wtedy NIE próbujemy rename ponownie.
    let rename_done = matches!(journal.stage, PromoteStage::Renamed | PromoteStage::Created);
    if at_path.exists() && !rename_done {
        if failed_path.exists() {
            return Err(ExecError::new(
                "promocja: rename @",
                format!(
                    "{} już istnieje, a @ też istnieje — niejednoznaczny stan; sprawdź ręcznie",
                    failed_path.display()
                ),
            ));
        }
        println!(
            "Promocja migawki {id}: przenoszę bieżący @ → {failed_name} \
             (stary system zostaje jako kopia bezpieczeństwa) …"
        );
        if let Err(error) = rename_subvolume_path("promocja: rename @", &at_path, &failed_path) {
            let _ = PromotionJournal::remove(&top);
            return Err(error);
        }
        journal.stage = PromoteStage::Renamed;
        journal.write(&top)?;
    } else if !at_path.exists() && !failed_path.exists() {
        return Err(ExecError::new(
            "promocja",
            format!(
                "brak @ i brak {}, a dziennik mówi o etapie {}",
                failed_path.display(),
                journal.stage.as_str()
            ),
        ));
    }

    // Etap 2: nowy @ jako kopia rw migawki (jeśli jeszcze nie utworzono).
    if !at_path.exists() {
        println!("    tworzę nowy @ jako kopię (rw) migawki {id} …");
        match run_cmd(
            BTRFS,
            &[
                "subvolume",
                "snapshot",
                &snapshot_path.display().to_string(),
                &at_path.display().to_string(),
            ],
            true,
        ) {
            Ok(output) if output.success => {}
            Ok(output) => {
                let detail = format!(
                    "`btrfs subvolume snapshot` zakończył się kodem {:?}: {}",
                    output.code,
                    output.stderr.trim()
                );
                return Err(rollback_promote_rename(&failed_path, &at_path, detail));
            }
            Err(error) => {
                return Err(rollback_promote_rename(
                    &failed_path,
                    &at_path,
                    error.message.clone(),
                ));
            }
        }
        // Promocja dotyka całego @ (btrfs), dziennika i wpisów ESP —
        // świadomie zostaje globalny sync (S-10 dozwala go dla rollbacku @).
        sync_disk()?;
        journal.stage = PromoteStage::Created;
        journal.write(&top)?;
    } else if journal.stage != PromoteStage::Created {
        journal.stage = PromoteStage::Created;
        journal.write(&top)?;
    }

    // Etap 3: porządki po punkcie bez powrotu. Każdy błąd raportuje stan
    // końcowy i zostawia dziennik (W-7).
    let finish = finish_promotion(opts, &top, id, &failed_name);
    match finish {
        Ok(()) => {}
        Err((stage, message)) => {
            return Err(ExecError::new(
                stage,
                format!(
                    "{message}\nPROMOCJA WYKONANA: nowy @ istnieje, {} istnieje. \
                     Dokończ porządki: fern-snap promote {id} (dziennik zachowany: {})",
                    failed_name,
                    PromotionJournal::path(&top).display()
                ),
            ));
        }
    }

    PromotionJournal::remove(&top)?;
    // Koniec rollbacku całego @: globalny sync (btrfs + ESP + dziennik).
    sync_disk()?;
    println!(
        "[  OK  ] promocja migawki {id} zakończona: nowy @ to kopia migawki; \
         poprzedni system zachowany jako {failed_name}"
    );
    println!("    Uruchom ponownie system, aby wystartował nowy @ (wpis domyślny wskazuje @).");

    // Raport zmian pakietów — prosto z metadanych migawki.
    if let Some(meta) = &meta {
        report_package_changes(meta);
    }
    Ok(())
}

/// Wypisuje zmiany pakietów zapisane w metadanych migawki (uczciwie: puste,
/// gdy ich nie ma).
fn report_package_changes(meta: &SnapshotMeta) {
    if meta.package_changes.is_empty() {
        println!(
            "Zmiany pakietów zapisane w metadanych migawki {}: brak \
             (migawka utworzona bez transakcji pacmana; pole wypełni faza fpkg)",
            meta.id
        );
    } else {
        println!("Zmiany pakietów zapisane w metadanych migawki {}:", meta.id);
        for change in &meta.package_changes {
            match (&change.old_version, &change.new_version) {
                (Some(old), Some(new)) => println!("  {}: {old} → {new}", change.name),
                (None, Some(new)) => println!("  {}: zainstalowano {new}", change.name),
                (Some(old), None) => println!("  {}: usunięto (był {old})", change.name),
                (None, None) => println!("  {}: (nieprawidłowy wpis)", change.name),
            }
        }
    }
}

/// PID działającego procesu `pacman` (odczyt z `/proc`), jeśli jest.
fn running_pacman_pid() -> Option<u32> {
    let entries = std::fs::read_dir("/proc").ok()?;
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        else {
            continue;
        };
        let comm = std::fs::read_to_string(entry.path().join("comm")).unwrap_or_default();
        if comm.trim() == "pacman" {
            return Some(pid);
        }
    }
    None
}

/// Usuwa nieaktualną blokadę pacmana (`var/lib/pacman/db.lck`) z nowego `@`.
///
/// Blokada zapisana w migawce to zawsze inny inode niż żywa blokada
/// działającego pacmana (migawka powstaje w trakcie transakcji, a po jej
/// zakończeniu pacman usuwa swoją blokadę), więc po promocji jest martwa
/// i blokowałaby każdą kolejną operację pacmana na nowym systemie.
/// Działającego pacmana tylko ostrzegamy - promocja jest już po punkcie bez
/// powrotu i musi się bezpiecznie dokończyć. Błąd usunięcia też nie przerywa
/// promocji (ostrzeżenie, zwracamy `false`).
fn remove_stale_pacman_lock(at: &Path) -> bool {
    let lock = at.join("var/lib/pacman/db.lck");
    if std::fs::symlink_metadata(&lock).is_err() {
        return false;
    }
    if let Some(pid) = running_pacman_pid() {
        eprintln!(
            "[ UWAGA] działa proces pacmana (pid {pid}); blokada w migawce to inny inode niż \
             żywa blokada - usuwam ją z nowego @"
        );
    }
    match std::fs::remove_file(&lock) {
        Ok(()) => {
            println!(
                "    usunięto nieaktualną blokadę pacmana z migawki (nowy @): {}",
                lock.display()
            );
            true
        }
        Err(error) => {
            eprintln!(
                "[ UWAGA] nie udało się usunąć nieaktualnej blokady pacmana {}: {error} \
                 (promocja jest kontynuowana)",
                lock.display()
            );
            false
        }
    }
}

/// Końcówka promocji po utworzeniu nowego `@`: domyślny wpis i kopie kernela
/// bieżącego `@`, usunięcie źródłowej migawki, rejestracja `@failed` jako
/// pełnej migawki, regeneracja fragmentu GRUB.
///
/// Zwraca `Err((etap, opis))` przy pierwszym problemie; dziennik zostaje.
fn finish_promotion(
    opts: &GlobalOpts,
    top: &Path,
    id: &str,
    failed_name: &str,
) -> Result<(), (String, String)> {
    // Blokada pacmana przechwycona w migawce jest w nowym @ martwa - usuwamy
    // ją, zanim system z niej wystartuje.
    remove_stale_pacman_lock(&top.join("@"));
    let root_uuid = resolve_root_uuid(opts, top).map_err(|error| (error.stage, error.message))?;

    // K-3: bieżący kernel @ na ESP + domyślny wpis @.
    if opts.bootloader == Bootloader::Triboot {
        let entry = regenerate_default_entry(opts, top, &root_uuid, true)
            .map_err(|error| (error.stage, error.message))?;
        println!(
            "    zregenerowano domyślny wpis Triboota dla @: {}",
            entry.display()
        );
    } else {
        println!("    bootloader grub — kopie kernela @ na ESP pominięte (GRUB czyta z btrfs)");
    }

    // Źródłowa migawka ro: treść żyje teraz w nowym @.
    let snapshot_path = top.join("@snapshots").join(id);
    if snapshot_path.exists() {
        println!("    usuwam źródłową migawkę ro {id} (jej treść to nowy @) …");
        btrfs_checked(
            "promocja: usuwanie źródłowej migawki",
            &["subvolume", "delete", &snapshot_path.display().to_string()],
        )
        .map_err(|error| (error.stage, error.message))?;
        if meta_path(top, id).exists() {
            std::fs::remove_file(meta_path(top, id)).map_err(|error| {
                (
                    "promocja: usuwanie metadanych".to_string(),
                    error.to_string(),
                )
            })?;
        }
        if desc_path(top, id).exists() {
            let _ = std::fs::remove_file(desc_path(top, id));
        }
        remove_snapshot_esp_files(opts, id).map_err(|error| (error.stage, error.message))?;
    }

    // „Cofnij cofnięcie": @failed rejestrujemy jako pełną migawkę.
    let failed_ts = failed_name.trim_start_matches("@failed-");
    let failed_id = format!("{failed_ts}-failed");
    let failed_path = top.join(failed_name);
    let failed_snapshot_path = top.join("@snapshots").join(&failed_id);
    if failed_path.is_dir()
        && !failed_snapshot_path.exists()
        && !meta_path(top, &failed_id).exists()
    {
        register_failed_snapshot(opts, top, &failed_id, &failed_path, &root_uuid)
            .map_err(|error| (error.stage, error.message))?;
    } else if failed_snapshot_path.exists() {
        println!("    @failed już zarejestrowany jako migawka {failed_id}");
    }

    // Fragment GRUB po zmianie listy.
    let collected = collect_snapshots(opts, top).map_err(|error| (error.stage, error.message))?;
    let fragment = regenerate_grub_fragment(opts, top, &collected.valid)
        .map_err(|error| (error.stage, error.message))?;
    println!("    wygenerowano fragment GRUBa: {}", fragment.display());
    Ok(())
}

/// Rejestruje `@failed` jako pełną migawkę ro (subwolumin
/// `@snapshots/<ts>-failed`, metadane, kopie ESP, wpis Triboota), żeby
/// dało się cofnąć cofnięcie przez ponowną promocję. Fragment GRUB
/// regeneruje wywołujący.
fn register_failed_snapshot(
    opts: &GlobalOpts,
    top: &Path,
    failed_id: &str,
    failed_path: &Path,
    root_uuid: &str,
) -> ExecResult<()> {
    let stage = "rejestracja @failed jako migawki";
    println!("    rejestruję @failed jako migawkę {failed_id} (cofnięcie cofnięcia) …");
    let destination = top.join("@snapshots").join(failed_id);
    btrfs_checked(
        stage,
        &[
            "subvolume",
            "snapshot",
            "-r",
            &failed_path.display().to_string(),
            &destination.display().to_string(),
        ],
    )?;
    // Część promocji (rollback całego @) — zostaje globalny sync (S-10).
    sync_disk()?;

    let hint = kernel_version("linux");
    let (kernel_file, initrd_file) = find_kernel_files(&failed_path.join("boot"), Some(&hint))
        .map_err(|message| ExecError::new(stage, message))?;
    let size_gib = snapshot_size_gib(&destination).map_err(|error| error.with_stage(stage))?;
    let now = utc_now()?;
    let meta = SnapshotMeta {
        id: failed_id.to_string(),
        created_at: now.created_at,
        reason: SnapshotReason::Manual,
        bootloader: opts.bootloader,
        kernel: kernel_version(&kernel_file),
        size_gib,
        subvolume_path: subvolume_path_for(failed_id),
        package_changes: Vec::new(),
    };
    let text = meta
        .to_toml_string()
        .map_err(|error| ExecError::new(stage, error.to_string()))?;
    atomic_write(&meta_path(top, failed_id), text.as_bytes(), 0o600)
        .map_err(|error| error.with_stage(stage))?;

    copy_snapshot_esp_files(
        opts,
        failed_id,
        &destination.join("boot"),
        &kernel_file,
        &initrd_file,
    )?;
    write_triboot_entry(opts, &meta, &kernel_file, &initrd_file, root_uuid)?;
    println!(
        "    zarejestrowano migawkę {failed_id} (promocja jej = powrót do poprzedniego systemu)"
    );
    Ok(())
}

/// Próbuje cofnąć rename `@ → @failed-...` po nieudanym utworzeniu nowego `@`.
fn rollback_promote_rename(failed_path: &Path, at_path: &Path, detail: String) -> ExecError {
    let stage = "promocja: tworzenie nowego @ z migawki";
    let result = run_cmd(
        "/usr/bin/mv",
        &[
            &failed_path.display().to_string(),
            &at_path.display().to_string(),
        ],
        false,
    );
    match result {
        Ok(output) if output.success => ExecError::new(
            stage,
            format!(
                "{detail}; przywrócono poprzedni @ z {} (promocja przerwana, system bez zmian)",
                failed_path.display()
            ),
        ),
        Ok(output) => ExecError::new(
            stage,
            format!(
                "{detail}; NIE udało się przywrócić @ (rename zwrotny kod {:?}: {}). \
                 Ręcznie: mv {} {}",
                output.code,
                output.stderr.trim(),
                failed_path.display(),
                at_path.display()
            ),
        ),
        Err(error) => ExecError::new(
            stage,
            format!(
                "{detail}; NIE udało się przywrócić @: {}. Ręcznie: mv {} {}",
                error.message,
                failed_path.display(),
                at_path.display()
            ),
        ),
    }
}

/// Porównuje plik w bieżącym `@` i w migawce: „równe"/„RÓŻNE"/„brak".
fn compare_file_state(top: &Path, snapshot_path: &Path, relative: &str) -> String {
    let current = top.join("@").join(relative);
    let snapshot = snapshot_path.join(relative);
    match (std::fs::read(&current), std::fs::read(&snapshot)) {
        (Ok(a), Ok(b)) => {
            if a == b {
                "równe".to_string()
            } else {
                "RÓŻNE".to_string()
            }
        }
        (Err(_), Err(_)) => "brak po obu stronach".to_string(),
        (Err(_), Ok(_)) => "brak w bieżącym, jest w migawce".to_string(),
        (Ok(_), Err(_)) => "jest w bieżącym, brak w migawce".to_string(),
    }
}

/// Odcisk sha256 pliku (przez `sha256sum`), albo „brak".
fn sha256_of(path: &Path) -> String {
    if !path.exists() {
        return "brak".to_string();
    }
    match run_cmd("/usr/bin/sha256sum", &[&path.display().to_string()], true) {
        Ok(output) if output.success => output
            .stdout
            .split_whitespace()
            .next()
            .unwrap_or("brak")
            .to_string(),
        _ => "nie udało się policzyć".to_string(),
    }
}

/// Raport skutków promocji (W-8): pełny diff `[snapshots]`, machine-id,
/// odciski kluczy hosta SSH i stała notka o zakresie cofanych danych.
/// Żadnych wartości sekretów w wyjściu.
fn report_promotion_effects(opts: &GlobalOpts, top: &Path, snapshot_path: &Path) -> ExecResult<()> {
    println!("Raport przed promocją:");
    let current_config_path = if opts.config_explicit {
        opts.config.clone()
    } else {
        top.join("@/etc/fern.toml")
    };
    let snapshot_config_path = snapshot_path.join("etc/fern.toml");
    match (
        FernConfig::load(&current_config_path).ok(),
        FernConfig::load(&snapshot_config_path).ok(),
    ) {
        (Some(current), Some(snapshot)) => {
            let a = &current.snapshots;
            let b = &snapshot.snapshots;
            let mut diffs: Vec<String> = Vec::new();
            if a.enabled != b.enabled {
                diffs.push(format!("enabled: {} → {}", a.enabled, b.enabled));
            }
            if a.max_count != b.max_count {
                diffs.push(format!("max_count: {} → {}", a.max_count, b.max_count));
            }
            if a.max_age_days != b.max_age_days {
                diffs.push(format!(
                    "max_age_days: {} → {}",
                    a.max_age_days, b.max_age_days
                ));
            }
            if a.max_disk_percent != b.max_disk_percent {
                diffs.push(format!(
                    "max_disk_percent: {} → {}",
                    a.max_disk_percent, b.max_disk_percent
                ));
            }
            if a.on_error != b.on_error {
                diffs.push(format!("on_error: {} → {}", a.on_error, b.on_error));
            }
            if diffs.is_empty() {
                println!("  [snapshots] fern.toml: bez zmian");
            } else {
                for diff in &diffs {
                    println!("  [snapshots] {diff}");
                }
                if a.enabled != b.enabled {
                    eprintln!(
                        "[ UWAGA] UWAGA: po promocji zmieni się [snapshots].enabled \
                         (bieżący: {}, w migawce: {})",
                        a.enabled, b.enabled
                    );
                }
            }
        }
        _ => println!(
            "  [snapshots] nie dało się porównać fern.toml (brak pliku po którejś stronie: {} / {})",
            current_config_path.display(),
            snapshot_config_path.display()
        ),
    }

    println!(
        "  machine-id: {}",
        compare_file_state(top, snapshot_path, "etc/machine-id")
    );

    // Klucze hosta SSH: tylko odciski publicznych części, bez sekretów.
    let mut ssh_keys: Vec<String> = Vec::new();
    for dir in [top.join("@/etc/ssh"), snapshot_path.join("etc/ssh")] {
        if let Ok(read) = std::fs::read_dir(&dir) {
            for entry in read.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with("ssh_host_")
                    && name.ends_with("_key.pub")
                    && !ssh_keys.contains(&name)
                {
                    ssh_keys.push(name);
                }
            }
        }
    }
    ssh_keys.sort();
    if ssh_keys.is_empty() {
        println!("  klucze hosta SSH: brak kluczy publicznych po obu stronach");
    }
    for name in ssh_keys {
        let before = sha256_of(&top.join("@/etc/ssh").join(&name));
        let after = sha256_of(&snapshot_path.join("etc/ssh").join(&name));
        let state = if before == after {
            "ten sam odcisk"
        } else {
            "RÓŻNY odcisk"
        };
        println!("  klucz hosta SSH {name}: {state} (przed: {before}, po: {after})");
    }

    println!(
        "  Uwaga: promocja cofa całe /etc (w tym konfigurację sieci i klucze), \
         /var/lib (w tym bazę pacmana); /var/cache i /var/log zostają poza rollbackiem."
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Hook alpm.
// ---------------------------------------------------------------------------

/// `fern-snap hook-pre` — tryb dla hooka alpm (`NeedsTargets`).
///
/// Czyta ze stdin listę pakietów transakcji (po jednej nazwie w linii;
/// `extra_targets` z argumentów dokładamy dla ręcznego testowania).
/// Duża transakcja = krytyczny pakiet albo >= `LARGE_TRANSACTION_PACKAGE_COUNT`
/// pakietów. Mała transakcja = cisza sukcesu. Duża = migawka `pre-update`;
/// jej błąd kończy się kodem ≠ 0 według `on_error` z fern.toml
/// (fail-closed domyślnie — hook z `AbortOnFail` przerywa transakcję).
pub fn cmd_hook_pre(opts: &GlobalOpts, extra_targets: &[String]) -> i32 {
    let mut targets: Vec<String> = Vec::new();
    if !extra_targets.is_empty() {
        targets.extend(extra_targets.iter().cloned());
    }
    // stdin: hook alpm zawsze daje potok (NeedsTargets); ręcznie podajemy
    // cele argumentami albo potokiem (echo … | fern-snap hook-pre).
    // Na terminalu nie czytamy (nie blokujemy ręcznego wołania do EOF).
    let stdin_text = {
        use std::io::{IsTerminal, Read};
        if std::io::stdin().is_terminal() {
            String::new()
        } else {
            let mut buffer = String::new();
            match std::io::stdin().read_to_string(&mut buffer) {
                Ok(_) => buffer,
                Err(error) => {
                    eprintln!(
                        "[ FAIL ] hook-pre: nie udało się wczytać listy pakietów ze stdin: {error}"
                    );
                    return 1;
                }
            }
        }
    };
    for line in stdin_text.lines() {
        let line = line.trim();
        if !line.is_empty() {
            targets.push(line.to_string());
        }
    }

    // Konfiguracja decyduje o enabled/on_error PRZED kosztowną migawką.
    let config = match load_config_file(&opts.config) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("[ FAIL ] hook-pre: {error} — przerywam transakcję (fail-closed domyślnie)");
            return 1;
        }
    };

    if !targets_are_large(&targets) {
        println!(
            "[    ] hook-pre: transakcja bez krytycznych pakietów ({} cel(ów)) — bez migawki",
            targets.len()
        );
        return 0;
    }
    let critical: Vec<&String> = targets
        .iter()
        .filter(|t| super::pacman::is_critical_package(t))
        .collect();
    if critical.is_empty() {
        println!(
            "[    ] hook-pre: duża transakcja ({} pakietów) — robię migawkę pre-update …",
            targets.len()
        );
    } else {
        println!(
            "[    ] hook-pre: transakcja z pakietami krytycznymi ({}) — robię migawkę pre-update …",
            critical
                .iter()
                .map(|name| name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
    }

    if !config.snapshots.enabled {
        println!(
            "[ UWAGA] hook-pre: migawki wyłączone w {} — pomijam migawkę",
            opts.config.display()
        );
        return 0;
    }

    let description = format!("hook alpm: {}", targets.join(", "));
    let description = if description.chars().count() > 200 {
        let truncated: String = description.chars().take(197).collect();
        format!("{truncated}…")
    } else {
        description
    };
    match create_snapshot(opts, SnapshotReason::PreUpdate, Some(&description)) {
        Ok(CreateOutcome::Created(id)) => {
            println!("[  OK  ] hook-pre: utworzono migawkę pre-update {id}");
            0
        }
        Ok(CreateOutcome::SkippedDisabled) => 0,
        Err(error) => match config.snapshots.on_error {
            OnError::FailClosed => {
                eprintln!(
                    "[ FAIL ] hook-pre: {error} — przerywam transakcję (fail-closed z {})",
                    opts.config.display()
                );
                1
            }
            OnError::FailOpen => {
                eprintln!(
                    "[ UWAGA] hook-pre: {error} — kontynuuję transakcję BEZ migawki (fail-open z {})",
                    opts.config.display()
                );
                0
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opis_bez_znakow_kontrolnych() {
        assert_eq!(
            clean_description("  przed testem  ").unwrap(),
            "przed testem"
        );
        assert!(clean_description("zły \u{1b}[31m opis").is_err());
        assert!(clean_description("nowa\nlinia").is_err());
    }

    #[test]
    fn promocja_usuwa_martwa_blokade_pacmana() {
        let dir = std::env::temp_dir().join(format!(
            "fern-snap-dblock-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0)
        ));
        let lock = dir.join("var/lib/pacman/db.lck");
        std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
        std::fs::write(&lock, b"").unwrap();
        assert!(remove_stale_pacman_lock(&dir));
        assert!(!lock.exists());
        // Idempotentne: bez pliku nic się nie dzieje.
        assert!(!remove_stale_pacman_lock(&dir));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn sciezki_metadanych() {
        let top = Path::new("/mnt/top");
        assert_eq!(
            meta_path(top, "abc"),
            PathBuf::from("/mnt/top/@snapshots/.meta/abc.toml")
        );
        assert_eq!(
            staging_path(top, "abc"),
            PathBuf::from("/mnt/top/@snapshots/.meta/abc.toml.staging")
        );
        assert_eq!(
            reserve_path(top, "abc"),
            PathBuf::from("/mnt/top/@snapshots/.meta/abc.reserve")
        );
    }
}
