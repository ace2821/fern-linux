//! Operacje na migawkach: create / list / delete / prune / promote / hook-pre.
//!
//! Atomowość `create` (kolejność kroków = kolejne etapy błędów):
//! 1. `btrfs subvolume snapshot -r @ → @snapshots/<id>` + sync,
//! 2. quota enable (idempotentnie) + pomiar rozmiaru wyłącznie parserem modelu,
//! 3. zapis metadanych `.meta/<id>.toml` (tmp + fsync + rename),
//! 4. kopie kernela i initramfs na ESP (`EFI/fern/kernels/<id>/`, tmp + rename),
//! 5. **jako ostatni krok** wpisy bootloadera (Triboot `.conf` + fragment GRUBa).
//!
//! Błąd w dowolnym kroku po utworzeniu migawki usuwa ją razem z metadanymi,
//! kopiami na ESP i wpisem — nie zostaje połowicznego stanu. Każdy krok jest
//! wypisywany po polsku na stdout; błędy niosą nazwę etapu.
//!
//! Opis migawki (`--description`) zapisujemy w `@snapshots/.meta/<id>.desc`,
//! bo ścisły format metadanych z modelu nie ma pola opisu (nieznane pola
//! w `.meta/<id>.toml` byłyby odrzucane przez parser modelu).

use std::io::Write;
use std::path::{Path, PathBuf};

use trinit_core::snapshot::{
    grub_menuentry, plan_retention, subvolume_path_for, triboot_entry, FernConfig, OnError,
    RetentionAction, RetentionContext, SnapshotMeta, SnapshotReason,
};

use super::btrfs::{
    ensure_quota_enabled, ensure_top_mounted, kernel_version, partition_total_gib, run_checked,
    run_cmd, snapshot_size_gib, subvolume_is_readonly, sync_disk,
};
use super::pacman::{is_critical_package, targets_are_large};
use super::{
    is_valid_snapshot_id, parse_booted_snapshot_id, parse_root_uuid, snapshot_id_base,
    unique_snapshot_id, utc_now, ExecError, ExecResult, GlobalOpts,
};

/// Wynik tworzenia migawki: utworzona (id) albo pominięta, bo migawki
/// są wyłączone w `fern.toml` i powód to `pre-update` (hook/fpkg).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreateOutcome {
    Created(String),
    SkippedDisabled,
}

/// Zebrane migawki z `@snapshots/.meta/` (poprawne + uszkodzone).
#[derive(Debug, Default)]
pub struct CollectedSnapshots {
    /// Migawki z poprawnymi metadanymi, posortowane po dacie i id.
    pub valid: Vec<SnapshotMeta>,
    /// (id ze nazwy pliku/katalogu, komunikat błędu) — do raportu, nigdy
    /// nie wywraca listowania.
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

/// Id migawki aktualnie bootowanej — z `/proc/cmdline`
/// (`rootflags=subvol=@snapshots/<id>`), `None` przy boocie z `@`.
pub fn booted_snapshot_id(opts: &GlobalOpts) -> Option<String> {
    let cmdline = std::fs::read_to_string(&opts.cmdline_path).ok()?;
    parse_booted_snapshot_id(&cmdline)
}

/// Zapisuje plik atomowo: tmp w tym samym katalogu + fsync + rename
/// + fsync katalogu (best effort — katalogi ESP/FAT bywają kapryśne).
fn atomic_write(path: &Path, data: &[u8]) -> ExecResult<()> {
    let stage = "atomowy zapis pliku";
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let tmp_name = format!(".tmp-{}-{}", std::process::id(), path_display_name(path));
    let tmp = parent.join(tmp_name);
    let result = (|| -> ExecResult<()> {
        let mut file = std::fs::File::create(&tmp)
            .map_err(|error| ExecError::new(stage, format!("{}: {error}", tmp.display())))?;
        file.write_all(data)
            .and_then(|()| file.sync_all())
            .map_err(|error| ExecError::new(stage, format!("zapis {}: {error}", tmp.display())))?;
        drop(file);
        std::fs::rename(&tmp, path).map_err(|error| {
            ExecError::new(
                stage,
                format!(
                    "przeniesienie {} → {}: {error}",
                    tmp.display(),
                    path.display()
                ),
            )
        })?;
        if let Ok(dir) = std::fs::File::open(parent) {
            let _ = dir.sync_all();
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Nazwa pliku do tmp (bez katalogów, bezpieczna w nazwie pliku).
fn path_display_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "plik".to_string())
}

/// Kopiuje plik atomowo (jak `atomic_write`, ale ze ścieżki źródłowej).
fn copy_atomic(source: &Path, destination: &Path) -> ExecResult<()> {
    let data = std::fs::read(source).map_err(|error| {
        ExecError::new(
            "kopiowanie pliku",
            format!("nie udało się wczytać {}: {error}", source.display()),
        )
    })?;
    atomic_write(destination, &data)
}

/// Znajduje pliki kernela i initramfs w katalogu `boot` subwoluminu `@`.
/// Zwraca (nazwa pliku kernela, nazwa pliku initramfs).
/// Gdy jest kilka kerneli, bierzemy pierwszy w kolejności alfabetycznej
/// (świadome uproszczenie — wybór kernela to osobny projekt instalatora).
pub fn find_kernel_files(boot_dir: &Path) -> Result<(String, String), String> {
    let entries = std::fs::read_dir(boot_dir)
        .map_err(|error| format!("katalog {}: {error}", boot_dir.display()))?;
    let mut kernels: Vec<String> = Vec::new();
    let mut initrds: Vec<String> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("vmlinuz-") {
            kernels.push(name.clone());
        }
        if name.starts_with("initramfs") && name.ends_with(".img") {
            initrds.push(name.clone());
        }
    }
    kernels.sort();
    initrds.sort();
    let kernel = kernels.into_iter().next().ok_or_else(|| {
        format!(
            "w {} nie ma pliku vmlinuz-* — migawka bez kernela nie byłaby bootowalna",
            boot_dir.display()
        )
    })?;
    let suffix = kernel.trim_start_matches("vmlinuz-");
    let preferred = format!("initramfs-{suffix}.img");
    let initrd = if initrds.iter().any(|name| name == &preferred) {
        preferred
    } else {
        initrds.into_iter().next().ok_or_else(|| {
            format!(
                "w {} nie ma pliku initramfs*.img pasującego do {kernel} \
                 (oczekiwano {preferred})",
                boot_dir.display()
            )
        })?
    };
    Ok((kernel, initrd))
}

/// Ścieżka metadanych migawki w top-level.
fn meta_path(top: &Path, id: &str) -> PathBuf {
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

/// Zbiera migawki z `@snapshots/.meta/*.toml` + osierocone subwoluminy
/// (katalog w `@snapshots/` bez metadanych zgłaszamy jako uszkodzone).
/// Uszkodzone metadane trafiają do raportu, nie wywracają listowania.
pub fn collect_snapshots(top: &Path) -> ExecResult<CollectedSnapshots> {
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
                    if meta.id != stem {
                        collected.damaged.push((
                            stem.clone(),
                            format!(
                                "id `{}` w metadanych nie zgadza się z nazwą pliku `{stem}.toml`",
                                meta.id
                            ),
                        ));
                    } else {
                        known_ids.push(meta.id.clone());
                        collected.valid.push(meta);
                    }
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

/// Stan częściowego tworzenia (do sprzątania po błędzie).
#[derive(Default)]
struct CreateState {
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
    let top = ensure_top_mounted(opts)?;
    let at_path = top.join("@");
    if !at_path.is_dir() {
        return Err(ExecError::new(
            "przygotowanie",
            format!("subwolumin @ nie istnieje w top-level {}", top.display()),
        ));
    }
    let snapshots_dir = top.join("@snapshots");
    if !snapshots_dir.is_dir() {
        return Err(ExecError::new(
            "przygotowanie",
            format!(
                "subwolumin @snapshots nie istnieje w top-level {} (utwórz go przy zakładaniu układu partycji)",
                top.display()
            ),
        ));
    }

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

    // Wczesna kontrola kernela PRZED zrobieniem migawki (tania porażka).
    let (kernel_file, initrd_file) = find_kernel_files(&at_path.join("boot"))
        .map_err(|message| ExecError::new("wykrywanie kernela w @/boot", message))?;
    let kernel_version = kernel_version(&kernel_file);

    let now = utc_now()?;
    let base_id = snapshot_id_base(&now, reason);
    let id = unique_snapshot_id(&base_id, |candidate| {
        snapshots_dir.join(candidate).exists() || meta_path(&top, candidate).exists()
    });

    let mut state = CreateState::default();
    let steps = create_steps(
        opts,
        &top,
        &id,
        reason,
        description,
        &kernel_file,
        &initrd_file,
        &kernel_version,
        &now.created_at,
        &mut state,
    );
    match steps {
        Ok(_) => {
            if let Some(text) = description {
                let text = clean_description(text);
                if !text.is_empty() {
                    println!("    opis: {text}");
                }
            }
            println!(
                "[  OK  ] migawka {id} utworzona ({}, subwolumin @snapshots/{id})",
                reason.as_str()
            );
            Ok(CreateOutcome::Created(id))
        }
        Err(error) => Err(cleanup_after_failed_create(opts, &top, &id, &state, error)),
    }
}

/// Czyści jednowierszowy opis (bez nowych linii — plik `.desc` to jedna linia).
fn clean_description(text: &str) -> String {
    text.chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

/// Kroki tworzenia migawki (po utworzeniu migawki każdy błąd sprząta wywołujący).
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
    println!(
        "[    ] tworzę migawkę {id} (powód: {}) subwoluminu @ …",
        reason.as_str()
    );
    let snapshot_result = run_checked(
        "tworzenie migawki btrfs",
        "btrfs",
        &[
            "subvolume",
            "snapshot",
            "-r",
            &source.display().to_string(),
            &destination.display().to_string(),
        ],
        true,
    );
    match snapshot_result {
        Ok(_) => {
            state.snapshot_created = true;
        }
        Err(error) => {
            if destination.exists() {
                state.snapshot_created = true;
            }
            return Err(error);
        }
    }
    sync_disk()?;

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

    let meta_dir = top.join("@snapshots").join(".meta");
    std::fs::create_dir_all(&meta_dir).map_err(|error| {
        ExecError::new(
            "zapis metadanych",
            format!("{}: {error}", meta_dir.display()),
        )
    })?;
    let meta_file = meta_path(top, id);
    atomic_write(&meta_file, meta_text.as_bytes())
        .map_err(|error| error.with_stage("zapis metadanych"))?;
    state.meta_toml = Some(meta_file);
    println!(
        "    zapisano metadane: {}",
        state
            .meta_toml
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default()
    );

    if let Some(text) = description {
        let text = clean_description(text);
        if !text.is_empty() {
            let desc_file = desc_path(top, id);
            atomic_write(&desc_file, format!("{text}\n").as_bytes())
                .map_err(|error| error.with_stage("zapis opisu migawki"))?;
            state.meta_desc = Some(desc_file);
        }
    }
    sync_disk()?;

    // Kopie kernela i initramfs na ESP (dla Triboota) — PRZED wpisami.
    let stage = "kopie kernela i initramfs na ESP";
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
    state.esp_kernel_dir = Some(esp_kernel_dir.clone());
    let snapshot_boot = destination.join("boot");
    copy_atomic(
        &snapshot_boot.join(kernel_file),
        &esp_kernel_dir.join(kernel_file),
    )
    .map_err(|error| error.with_stage(stage))?;
    copy_atomic(
        &snapshot_boot.join(initrd_file),
        &esp_kernel_dir.join(initrd_file),
    )
    .map_err(|error| error.with_stage(stage))?;
    println!("    skopiowano kernel i initramfs na ESP: EFI/fern/kernels/{id}/");
    sync_disk()?;

    // OSTATNI krok (commit): wpisy bootloadera.
    let root_uuid = resolve_root_uuid(opts, top)?;
    let entry_file = write_triboot_entry(opts, &meta, kernel_file, initrd_file, &root_uuid)?;
    state.triboot_entry = Some(entry_file);
    let collected = collect_snapshots(top)?;
    regenerate_grub_fragment(opts, top, &collected.valid)?;
    state.grub_written = true;
    println!("    zapisano wpisy bootloadera (Triboot .conf + fragment GRUBa)");

    sync_disk()?;
    Ok(meta)
}

/// Sprzątanie po nieudanym `create`: usuwa wszystko, co powstało, i dokleja
/// do błędu informację o etapie. Błędy sprzątania raportujemy głośno.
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
        if let Err(error) = std::fs::remove_file(entry) {
            if entry.exists() {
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
        let _ = std::fs::remove_file(path);
    }
    if state.snapshot_created {
        let destination = top.join("@snapshots").join(id);
        if destination.exists() {
            match run_cmd(
                "btrfs",
                &["subvolume", "delete", &destination.display().to_string()],
                true,
            ) {
                Ok(output) if output.success => {}
                Ok(output) => problems.push(format!(
                    "usunięcie subwoluminu {} (kod {:?}): {}",
                    destination.display(),
                    output.code,
                    output.stderr.trim()
                )),
                Err(error) => problems.push(format!("usunięcie subwoluminu: {error}")),
            }
        }
    }
    // Fragment GRUBa regenerujemy bez nieudanej migawki (gdy zdążył powstać).
    if state.grub_written {
        match collect_snapshots(top) {
            Ok(collected) => {
                if let Err(error) = regenerate_grub_fragment(opts, top, &collected.valid) {
                    problems.push(format!("regeneracja fragmentu GRUB: {error}"));
                }
            }
            Err(error) => problems.push(format!("regeneracja fragmentu GRUB: {error}")),
        }
    }
    let _ = sync_disk();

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

/// Rozwiązuje UUID partycji systemowej do wpisów bootloadera:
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
/// (`EFI/fern/entries/<id>.conf`, ścieżki ESP-absolutne, patrz raport).
fn write_triboot_entry(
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
    let entry_dir = opts.esp.join("EFI/fern/entries");
    std::fs::create_dir_all(&entry_dir)
        .map_err(|error| ExecError::new(stage, format!("{}: {error}", entry_dir.display())))?;
    let entry_file = entry_dir.join(format!("{}.conf", meta.id));
    atomic_write(&entry_file, content.as_bytes()).map_err(|error| error.with_stage(stage))?;
    Ok(entry_file)
}

/// Regeneruje statyczny fragment GRUBa ze wszystkimi migawkami + wpisem
/// domyślnym `@`. Migawki, których subwolumin nie ma kernela w `/boot`,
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
    text.push_str("# Wpis domyślny wskazuje bieżący system (@).\n");

    match find_kernel_files(&top.join("@/boot")) {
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
        match find_kernel_files(&boot_dir) {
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

    let fragment = grub_dir.join("40_fern-snapshots");
    atomic_write(&fragment, text.as_bytes()).map_err(|error| error.with_stage(stage))?;
    Ok(fragment)
}

/// `fern-snap list`.
pub fn cmd_list(opts: &GlobalOpts) -> ExecResult<()> {
    let top = ensure_top_mounted(opts)?;
    let collected = collect_snapshots(&top)?;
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

/// Przenosi katalog subwoluminu (rename w VFS) poleceniem `mv`.
/// `btrfs subvolume rename` nie istnieje w btrfs-progs v7.3 (zweryfikowane
/// na hoście: „unknown token 'rename'") — przeniesienie subwoluminu w obrębie
/// tego samego zamontowanego btrfs to zwykłe `rename(2)`, jak zaleca ArchWiki.
fn rename_subvolume_path(stage: &str, from: &Path, to: &Path) -> ExecResult<()> {
    run_checked(
        stage,
        "mv",
        &[&from.display().to_string(), &to.display().to_string()],
        false,
    )?;
    Ok(())
}

/// Usuwa subwolumin migawki przez `btrfs`. Metadane/wpisy ESP kasuje
/// `remove_meta_and_esp`. Odmawia usunięcia migawki aktualnie bootowanej.
fn delete_subvolume(opts: &GlobalOpts, top: &Path, id: &str) -> ExecResult<()> {
    if booted_snapshot_id(opts).as_deref() == Some(id) {
        return Err(ExecError::new(
            "zabezpieczenie",
            format!(
                "migawka {id} jest aktualnie bootowana (rootflags w {}) — odmowa usunięcia",
                opts.cmdline_path.display()
            ),
        ));
    }
    let path = top.join("@snapshots").join(id);
    if path.exists() {
        println!("    usuwam subwolumin {path} …", path = path.display());
        run_checked(
            "usuwanie subwoluminu migawki",
            "btrfs",
            &["subvolume", "delete", &path.display().to_string()],
            true,
        )?;
    } else {
        eprintln!("[ UWAGA] subwolumin @snapshots/{id} nie istnieje (osierocone metadane?)");
    }
    Ok(())
}

/// Usuwa pliki metadanych i wpisy/kopie na ESP dla jednej migawki.
/// Każde usunięcie wypisywane po polsku (nic po cichu, także kasowania).
fn remove_meta_and_esp(opts: &GlobalOpts, top: &Path, id: &str) -> ExecResult<()> {
    for path in [meta_path(top, id), desc_path(top, id)] {
        if path.exists() {
            println!("    usuwam plik {}", path.display());
            std::fs::remove_file(&path).map_err(|error| {
                ExecError::new(
                    "usuwanie metadanych",
                    format!("{}: {error}", path.display()),
                )
            })?;
        }
    }
    let entry = opts.esp.join("EFI/fern/entries").join(format!("{id}.conf"));
    if entry.exists() {
        println!("    usuwam wpis Triboota {}", entry.display());
        std::fs::remove_file(&entry).map_err(|error| {
            ExecError::new(
                "usuwanie wpisów bootloadera",
                format!("{}: {error}", entry.display()),
            )
        })?;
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
    }
    Ok(())
}

/// Usuwa migawkę w całości (subwolumin + metadane + wpisy ESP).
/// Fragment GRUBa regeneruje wywołujący.
fn delete_snapshot_everywhere(opts: &GlobalOpts, top: &Path, id: &str) -> ExecResult<()> {
    delete_subvolume(opts, top, id)?;
    remove_meta_and_esp(opts, top, id)?;
    sync_disk()?;
    println!("[  OK  ] usunięto migawkę {id}");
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

/// `fern-snap delete <id>`.
pub fn cmd_delete(opts: &GlobalOpts, id: &str) -> ExecResult<()> {
    validate_user_id(id)?;
    let top = ensure_top_mounted(opts)?;
    if !top.join("@snapshots").join(id).exists()
        && !meta_path(&top, id).exists()
        && !opts
            .esp
            .join("EFI/fern/entries")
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
    let collected = collect_snapshots(&top)?;
    let fragment = regenerate_grub_fragment(opts, &top, &collected.valid)?;
    println!("    wygenerowano fragment GRUBa: {}", fragment.display());
    sync_disk()?;
    Ok(())
}

/// `fern-snap prune` — retencja wg modelu.
///
/// Uszkodzone migawki **nie** są kasowane automatycznie (tylko raportowane
/// z instrukcją ręcznego `delete`) — uszkodzony plik metadanych może należeć
/// do jedynej migawki ratunkowej, a „nic po cichu" wygrywa z automatyką.
/// Migawka bootowana jest dodatkowo chroniona modelem retencji.
pub fn cmd_prune(opts: &GlobalOpts) -> ExecResult<()> {
    let top = ensure_top_mounted(opts)?;
    let config = load_config_file(&opts.config)?;
    if !config.snapshots.enabled {
        println!(
            "[ UWAGA] migawki wyłączone w {} — retencja niczego nie usuwa",
            opts.config.display()
        );
        return Ok(());
    }
    let collected = collect_snapshots(&top)?;
    let total_gib = partition_total_gib(&top)?;
    let now = utc_now()?;
    let context = RetentionContext {
        booted_id: booted_snapshot_id(opts),
        today: now.today.clone(),
        btrfs_partition_total_gib: total_gib,
    };
    let plan = plan_retention(&config.snapshots, &collected.valid, &context)
        .map_err(|error| ExecError::new("planowanie retencji", error.to_string()))?;

    if plan.is_empty_removal() {
        println!(
            "Retencja: nic do usunięcia ({} migawki w granicach: max_count={}, max_age_days={}, max_disk_percent={})",
            collected.valid.len(),
            config.snapshots.max_count,
            config.snapshots.max_age_days,
            config.snapshots.max_disk_percent
        );
    } else {
        for id in &plan.remove_order {
            let reason = plan
                .decisions
                .iter()
                .find(|decision| &decision.snapshot_id == id)
                .map(|decision| decision.reason.as_str())
                .unwrap_or("nieznany powód");
            let action_text = plan
                .decisions
                .iter()
                .find(|decision| &decision.snapshot_id == id)
                .map(|decision| decision.action)
                .unwrap_or(RetentionAction::Remove);
            if action_text == RetentionAction::Remove {
                println!("Usuwam migawkę {id} (retencja: {reason}) …");
                delete_snapshot_everywhere(opts, &top, id)?;
            }
        }
    }

    for (id, error) in &collected.damaged {
        println!("  [USZKODZONA] {id}: {error} (nieusunięta automatycznie — ręcznie: fern-snap delete {id})");
    }

    // Po usunięciach fragment GRUBa musi odpowiadać stanowi na dysku.
    let remaining = collect_snapshots(&top)?;
    let fragment = regenerate_grub_fragment(opts, &top, &remaining.valid)?;
    println!("    wygenerowano fragment GRUBa: {}", fragment.display());
    sync_disk()?;
    Ok(())
}

/// Wczytuje `fern.toml` do porównania w `promote` (brak/błąd = `None` + ostrzeżenie).
fn load_config_for_compare(path: &Path, label: &str) -> Option<FernConfig> {
    if !path.exists() {
        eprintln!("[ UWAGA] brak pliku {label} ({})", path.display());
        return None;
    }
    match FernConfig::load(path) {
        Ok(config) => Some(config),
        Err(error) => {
            eprintln!(
                "[ UWAGA] nie udało się wczytać {label} ({}): {error}",
                path.display()
            );
            None
        }
    }
}

/// `fern-snap promote <id>` — trwały rollback.
///
/// Sekwencja: sprawdzenie migawki (istnienie, ro) → porównanie `fern.toml`
/// → rename `@` → `@failed-<znacznik>` → snapshot (rw) migawki → `@`
/// → usunięcie źródłowej migawki ro i jej wpisów → regeneracja wpisów.
/// Błąd po rename `@` próbuje cofnąć rename; porażka cofnięcia jest
/// raportowana z ręczną instrukcją powrotu.
pub fn cmd_promote(opts: &GlobalOpts, id: &str) -> ExecResult<()> {
    validate_user_id(id)?;
    let top = ensure_top_mounted(opts)?;
    let at_path = top.join("@");
    if !at_path.is_dir() {
        return Err(ExecError::new(
            "promocja",
            format!("subwolumin @ nie istnieje w top-level {}", top.display()),
        ));
    }

    let collected = collect_snapshots(&top)?;
    let meta = match collected.valid.iter().find(|meta| meta.id == id) {
        Some(meta) => meta.clone(),
        None => {
            if collected
                .damaged
                .iter()
                .any(|(damaged_id, _)| damaged_id == id)
            {
                return Err(ExecError::new(
                    "promocja",
                    format!(
                        "metadane migawki {id} są uszkodzone — odmowa promocji \
                         (napraw plik {} albo usuń migawkę poleceniem delete)",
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
    let snapshot_path = top.join("@snapshots").join(id);
    if !snapshot_path.exists() {
        return Err(ExecError::new(
            "promocja",
            format!(
                "subwolumin migawki {} nie istnieje",
                snapshot_path.display()
            ),
        ));
    }
    if !subvolume_is_readonly(&snapshot_path)? {
        return Err(ExecError::new(
            "promocja",
            format!(
                "migawka {id} nie jest read-only — odmowa promocji \
                 (promujemy wyłącznie migawki utworzone przez fern-snap create)"
            ),
        ));
    }

    // Porównanie fern.toml: bieżący (z @) kontra ten zapisany w migawce.
    let current_config_path = if opts.config_explicit {
        opts.config.clone()
    } else {
        at_path.join("etc/fern.toml")
    };
    let snapshot_config_path = snapshot_path.join("etc/fern.toml");
    let current_config = load_config_for_compare(&current_config_path, "bieżący fern.toml");
    let snapshot_config =
        load_config_for_compare(&snapshot_config_path, "fern.toml zapisany w migawce");
    if let (Some(current), Some(snapshot)) = (&current_config, &snapshot_config) {
        if current.snapshots.enabled != snapshot.snapshots.enabled {
            eprintln!(
                "[ UWAGA] UWAGA: bieżący fern.toml ma [snapshots].enabled = {}, \
                 a fern.toml migawki {} ma enabled = {}. Po promocji system \
                 przejmie ustawienie z migawki.",
                current.snapshots.enabled, id, snapshot.snapshots.enabled
            );
        }
    }

    let now = utc_now()?;
    let mut failed_name = format!("@failed-{}", now.id_timestamp);
    let mut suffix: u32 = 2;
    while top.join(&failed_name).exists() {
        failed_name = format!("@failed-{}-{}", now.id_timestamp, suffix);
        suffix += 1;
    }
    let failed_path = top.join(&failed_name);

    println!(
        "Promocja migawki {id}: przenoszę bieżący @ → {failed_name} \
         (stary system zostaje jako kopia bezpieczeństwa) …"
    );
    rename_subvolume_path("promocja: rename @", &at_path, &failed_path)?;

    // Od teraz porażka musi próbować cofnąć rename.
    let new_snapshot = run_cmd(
        "btrfs",
        &[
            "subvolume",
            "snapshot",
            &snapshot_path.display().to_string(),
            &at_path.display().to_string(),
        ],
        true,
    );
    match &new_snapshot {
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
    sync_disk()?;
    println!("    utworzono nowy @ jako kopię (rw) migawki {id}");

    // Źródłowa migawka ro: jej treść żyje teraz w nowym @ — usuwamy ją.
    // Gdy system bootuje właśnie z niej, usunięcie może się nie powieść
    // (zajęty root); wtedy zostaje jako kopia zapasowa z instrukcją.
    let booted = booted_snapshot_id(opts);
    let mut source_kept = false;
    if booted.as_deref() == Some(id) {
        eprintln!(
            "[ UWAGA] system bootuje z migawki {id}, którą właśnie promujesz — \
             próbuję usunąć źródłową migawkę ro …"
        );
    }
    match run_cmd(
        "btrfs",
        &["subvolume", "delete", &snapshot_path.display().to_string()],
        true,
    ) {
        Ok(output) if output.success => {
            remove_meta_and_esp(opts, &top, id).map_err(|error| {
                ExecError::new(
                    error.stage,
                    format!(
                        "{} (nowy @ już istnieje; metadane/ESP migawki {id} do ręcznego sprzątnięcia)",
                        error.message
                    ),
                )
            })?;
        }
        Ok(output) => {
            source_kept = true;
            eprintln!(
                "[ UWAGA] nie udało się usunąć źródłowej migawki ro {id} (kod {:?}): {} — \
                 zostaje w @snapshots jako kopia zapasowa; po reboocie usuń ją poleceniem: \
                 fern-snap delete {id}",
                output.code,
                output.stderr.trim()
            );
        }
        Err(error) => {
            source_kept = true;
            eprintln!(
                "[ UWAGA] nie udało się usunąć źródłowej migawki ro {id}: {} — \
                 zostaje w @snapshots jako kopia zapasowa; po reboocie usuń ją poleceniem: \
                 fern-snap delete {id}",
                error.message
            );
        }
    }

    let remaining = collect_snapshots(&top)?;
    regenerate_grub_fragment(opts, &top, &remaining.valid).map_err(|error| {
        ExecError::new(
            error.stage.clone(),
            format!(
                "{} (promocja wykonana: nowy @ istnieje; fragment GRUBa wymaga ręcznej regeneracji)",
                error.message
            ),
        )
    })?;
    sync_disk()?;

    println!(
        "[  OK  ] promocja migawki {id} zakończona: nowy @ to kopia migawki; \
         poprzedni system zachowany jako {failed_name}"
    );
    if source_kept {
        println!("    Uwaga: źródłowa migawka {id} została jako kopia zapasowa (patrz wyżej).");
    }
    println!("    Uruchom ponownie system, aby wystartował nowy @ (wpis domyślny wskazuje @).");

    // Raport zmian pakietów — prosto z metadanych migawki.
    if meta.package_changes.is_empty() {
        println!(
            "Zmiany pakietów zapisane w metadanych migawki {id}: brak \
             (migawka utworzona bez transakcji pacmana albo zmiany nie były zapisywane)"
        );
    } else {
        println!("Zmiany pakietów zapisane w metadanych migawki {id}:");
        for change in &meta.package_changes {
            match (&change.old_version, &change.new_version) {
                (Some(old), Some(new)) => println!("  {}: {old} → {new}", change.name),
                (None, Some(new)) => println!("  {}: zainstalowano {new}", change.name),
                (Some(old), None) => println!("  {}: usunięto (był {old})", change.name),
                (None, None) => println!("  {}: (nieprawidłowy wpis)", change.name),
            }
        }
    }
    Ok(())
}

/// Próbuje cofnąć rename `@ → @failed-...` po nieudanym utworzeniu nowego `@`.
fn rollback_promote_rename(failed_path: &Path, at_path: &Path, detail: String) -> ExecError {
    let stage = "promocja: tworzenie nowego @ z migawki";
    match run_cmd(
        "mv",
        &[
            &failed_path.display().to_string(),
            &at_path.display().to_string(),
        ],
        false,
    ) {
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
    let critical: Vec<&String> = targets.iter().filter(|t| is_critical_package(t)).collect();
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
