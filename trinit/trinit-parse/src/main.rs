//! `trinit-parse` — narzędzie diagnostyczne.
//!
//! Dwa tryby:
//!
//! ```text
//! trinit-parse <plik.service|plik.toml>   # pokaż, jak rozumiemy usługę
//! trinit-parse --plan <katalog|pliki>     # pokaż fale startu
//! ```
//!
//! Nic nie uruchamia i niczego nie zmienia. Nie wymaga uprawnień roota.

use std::path::{Path, PathBuf};
use std::time::Duration;

use trinit_core::compat;
use trinit_core::graph;
use trinit_core::unit::ini;
use trinit_core::unit::service::{Unit, DEFAULT_RESTART_SEC};

/// Ile ostrzeżeń pokazujemy bez przewijania ekranu.
const MAX_WARNINGS: usize = 15;

/// Ile brakujących nazw pokazujemy w planie.
const MAX_MISSING: usize = 15;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.is_empty() {
        print_usage();
        std::process::exit(2);
    }

    if args[0] == "--compat" {
        let verbose = args.iter().any(|arg| arg == "--verbose");
        let mut targets: Vec<String> = args[1..]
            .iter()
            .filter(|arg| *arg != "--verbose")
            .cloned()
            .collect();
        if targets.is_empty() {
            targets.push("/usr/lib/systemd/system".to_string());
        }
        if let Err(message) = print_compat(&targets, verbose) {
            eprintln!("błąd: {message}");
            std::process::exit(1);
        }
        return;
    }

    if args[0] == "--plan" {
        let targets = &args[1..];
        if targets.is_empty() {
            eprintln!("użycie: trinit-parse --plan <katalog|pliki...>");
            std::process::exit(2);
        }
        if let Err(message) = print_plan(targets) {
            eprintln!("błąd: {message}");
            std::process::exit(1);
        }
        return;
    }

    let mut errors = 0;
    for (index, path) in args.iter().enumerate() {
        if index > 0 {
            println!();
        }
        match Unit::load_any(path) {
            Ok(unit) => print_unit(&unit),
            Err(error) => {
                eprintln!("błąd: {path}: {error}");
                errors += 1;
            }
        }
    }

    if errors > 0 {
        std::process::exit(1);
    }
}

fn print_usage() {
    println!("użycie:");
    println!("  trinit-parse <plik.service|plik.toml>   # model jednej usługi");
    println!("  trinit-parse --plan <katalog|pliki...>  # fale startu");
    println!("  trinit-parse --compat [katalog]         # zmierz zgodność z systemd");
}

/// Wczytuje usługi z podanych ścieżek (pliki albo katalogi) i pokazuje plan.
fn print_plan(targets: &[String]) -> Result<(), String> {
    let files = collect_files(targets)?;

    if files.is_empty() {
        return Err("nie znaleziono plików .service ani .toml".to_string());
    }

    let mut units = Vec::new();
    for file in &files {
        match Unit::load_any(file) {
            Ok(unit) => units.push(unit),
            Err(error) => return Err(format!("{}: {error}", file.display())),
        }
    }

    let plan = graph::build_plan(&units).map_err(|error| error.to_string())?;

    println!(
        "Plan startu: {} usług w {} falach",
        plan.unit_count(),
        plan.waves.len()
    );

    for (index, wave) in plan.waves.iter().enumerate() {
        println!();
        println!("Fala {} (równolegle, {}):", index + 1, wave.len());
        for name in wave {
            println!("  {name}");
        }
    }

    if !plan.warnings.is_empty() {
        println!();
        println!("Ostrzeżenia ({}):", plan.warnings.len());
        for warning in plan.warnings.iter().take(MAX_WARNINGS) {
            println!("  - {warning}");
        }
        if plan.warnings.len() > MAX_WARNINGS {
            println!("  ... i {} więcej", plan.warnings.len() - MAX_WARNINGS);
        }
    }

    if !plan.missing.is_empty() {
        println!();
        println!(
            "Nieznane nazwy ({}) — pomijam je w grafie:",
            plan.missing.len()
        );
        for name in plan.missing.iter().take(MAX_MISSING) {
            println!("  - {name}");
        }
        if plan.missing.len() > MAX_MISSING {
            println!("  ... i {} więcej", plan.missing.len() - MAX_MISSING);
        }
    }

    Ok(())
}

/// Mierzy zgodność z pakietami systemd — to miara, nie obietnica.
fn print_compat(targets: &[String], verbose: bool) -> Result<(), String> {
    let files = collect_files(targets)?;
    // Liczą się tylko pliki definicji najwyższego poziomu — podkatalogi
    // typu `sysinit.target.wants/` to symlinki włączeń, nie osobne usługi
    // (bez tego ta sama usługa liczyłaby się kilka razy).
    let top_dirs: Vec<PathBuf> = targets
        .iter()
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
        .collect();
    let service_files: Vec<_> = files
        .into_iter()
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("service"))
        .filter(|path| {
            top_dirs.is_empty()
                || targets
                    .iter()
                    .any(|target| Path::new(target) == path.as_path())
                || path
                    .parent()
                    .map(|parent| top_dirs.iter().any(|dir| dir == parent))
                    .unwrap_or(false)
        })
        .collect();

    if service_files.is_empty() {
        return Err("nie znaleziono plików .service".to_string());
    }

    let mut pairs = Vec::new();
    for file in &service_files {
        let ini = match ini::load_file(file) {
            Ok(ini) => ini,
            Err(error) => return Err(format!("{}: {error}", file.display())),
        };
        let name = file
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("nieznana.service")
            .to_string();
        let unit = trinit_core::unit::service::Unit::from_ini(name, &ini);
        pairs.push((ini, unit));
    }

    let report = compat::analyze(&pairs);

    println!("Zgodność z pakietami systemd (miara, nie obietnica)");
    println!("  zbadane pliki:   {}", report.total);
    println!(
        "  pełna:           {} ({:.1}%)",
        report.full,
        percent(report.full, report.total)
    );
    println!(
        "  częściowa:       {} ({:.1}%)",
        report.partial,
        percent(report.partial, report.total)
    );
    println!(
        "  niezgodna:       {} ({:.1}%)",
        report.unsupported,
        percent(report.unsupported, report.total)
    );
    println!();
    println!(
        "  ocena:           {:.1}%   (pełna=1, częściowa=0,5, niezgodna=0)",
        report.score_percent()
    );
    println!(
        "  piaskownica:     {} usług używa Protect*/Private* itd. (ignorujemy, nie liczy się)",
        report.hardened
    );
    println!();
    println!("Transakcja bootu (multi-user.target — usługi, które naprawdę startują):");
    println!("  w transakcji:   {} usług", report.boot_total);
    println!(
        "  pełna:           {} ({:.1}%)",
        report.boot_full,
        percent(report.boot_full, report.boot_total)
    );
    println!(
        "  częściowa:       {} ({:.1}%)",
        report.boot_partial,
        percent(report.boot_partial, report.boot_total)
    );
    println!(
        "  niezgodna:       {} ({:.1}%)",
        report.boot_unsupported,
        percent(report.boot_unsupported, report.boot_total)
    );
    println!(
        "  ocena bootu:     {:.1}%   (główna miara zgodności dla większości pakietów)",
        report.boot_score_percent()
    );

    if verbose {
        println!();
        println!("Szczegóły transakcji bootu (multi-user.target, tylko częściowe/niezgodne):");
        let all_units: Vec<Unit> = pairs.iter().map(|(_, unit)| unit.clone()).collect();
        let boot_names: std::collections::BTreeSet<String> =
            graph::units_for_target(&all_units, "multi-user.target")
                .into_iter()
                .map(|unit| unit.name)
                .collect();
        let mut shown = 0usize;
        for entry in &report.entries {
            if entry.level == compat::Level::Full || !boot_names.contains(&entry.name) {
                continue;
            }
            let gaps: Vec<String> = entry.gaps.iter().map(|gap| gap.label()).collect();
            println!(
                "  [{}] {}: {}",
                entry.level.label(),
                entry.name,
                gaps.join(", ")
            );
            shown += 1;
        }
        if shown == 0 {
            println!("  (wszystkie usługi transakcji są w pełni zgodne)");
        }
    }

    if !report.reasons.is_empty() {
        println!();
        println!("Powody częściowej/braku zgodności:");
        let mut reasons: Vec<_> = report.reasons.iter().collect();
        reasons.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        for (reason, count) in reasons.iter().take(12) {
            println!("  {count:4}x {reason}");
        }
    }

    Ok(())
}

fn percent(part: usize, total: usize) -> f64 {
    if total == 0 {
        0.0
    } else {
        part as f64 * 100.0 / total as f64
    }
}

/// Zbiera pliki usług z argumentów. Katalogi są czytane płytko (bez
/// podkatalogów), wystarczająco dla `/usr/lib/systemd/system`.
fn collect_files(targets: &[String]) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();

    for target in targets {
        let path = Path::new(target);
        if path.is_dir() {
            collect_from_dir(path, &mut files)?;
        } else if path.is_file() {
            files.push(path.to_path_buf());
        } else {
            return Err(format!(
                "nie ma takiego pliku ani katalogu: {}",
                path.display()
            ));
        }
    }

    files.sort();
    files.dedup();
    Ok(files)
}

/// Czyta katalog i podkatalogi (np. `services/system`, `services/user`).
fn collect_from_dir(dir: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = std::fs::read_dir(dir)
        .map_err(|error| format!("nie mogę czytać {}: {error}", dir.display()))?;

    for entry in entries.filter_map(|entry| entry.ok()) {
        let path = entry.path();
        if path.is_dir() {
            collect_from_dir(&path, files)?;
        } else if is_unit_file(&path) {
            files.push(path);
        }
    }
    Ok(())
}

fn is_unit_file(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("service") | Some("toml")
    )
}

fn print_unit(unit: &Unit) {
    println!("Plik:             {}", unit.name);
    println!(
        "Opis:             {}",
        unit.description.as_deref().unwrap_or("(brak)")
    );
    println!("Typ:              {}", unit.service.service_type.as_str());
    println!("ExecStart:        {}", exec_line(unit));
    println!("ExecStop:         {}", exec_stop_line(unit));
    println!(
        "Uruchamiany jako: {}",
        unit.service.user.as_deref().unwrap_or("root (domyślnie)")
    );
    println!(
        "Grupa:            {}",
        unit.service.group.as_deref().unwrap_or("(domyślna)")
    );
    println!(
        "Katalog roboczy:  {}",
        unit.service
            .working_directory
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "(domyślny)".to_string())
    );
    println!(
        "Restart:          {}, po {}",
        unit.service.restart.as_str(),
        format_duration(unit.service.restart_sec)
    );
    println!(
        "Pozostaje po wyjściu: {}",
        yes_no(unit.service.remain_after_exit)
    );
    println!("Warunki:          {}", conditions_line(unit));
    println!(
        "Watchdog:         {}",
        match &unit.service.watchdog_sec {
            Some(duration) => format_duration(*duration),
            None => "(brak)".to_string(),
        }
    );
    println!(
        "Sukces też dla:   {}",
        if unit.service.success_exit_status.is_empty() {
            "(tylko kod 0)".to_string()
        } else {
            unit.service
                .success_exit_status
                .iter()
                .map(i32::to_string)
                .collect::<Vec<_>>()
                .join(" ")
        }
    );
    println!("Środowisko:       {}", environment_line(unit));
    println!("Pliki środowiska: {}", environment_files_line(unit));

    println!("Zależności:");
    println!("  After:    {}", list(&unit.after));
    println!("  Before:   {}", list(&unit.before));
    println!("  Requires: {}", list(&unit.requires));
    println!("  Wants:    {}", list(&unit.wants));

    println!("Install:");
    println!("  WantedBy: {}", list(&unit.install.wanted_by));

    if !unit.warnings.is_empty() {
        println!("Ostrzeżenia ({}):", unit.warnings.len());
        for warning in unit.warnings.iter().take(MAX_WARNINGS) {
            println!("  - {warning}");
        }
        if unit.warnings.len() > MAX_WARNINGS {
            println!("  ... i {} więcej", unit.warnings.len() - MAX_WARNINGS);
        }
    }
}

fn exec_line(unit: &Unit) -> String {
    match &unit.service.exec_start {
        None => "(brak — usługa nie ma czego uruchomić)".to_string(),
        Some(cmd) => {
            let flags = flags(cmd);
            if flags.is_empty() {
                cmd.as_line()
            } else {
                format!("{}   [flagi: {flags}]", cmd.as_line())
            }
        }
    }
}

fn exec_stop_line(unit: &Unit) -> String {
    match &unit.service.exec_stop {
        None => "(brak)".to_string(),
        Some(cmd) => cmd.as_line(),
    }
}

fn flags(cmd: &trinit_core::unit::service::ExecCommand) -> String {
    let mut flags = Vec::new();
    if cmd.ignore_failure {
        flags.push("ignoruj błąd");
    }
    if cmd.argv0_from_first_arg {
        flags.push("argv[0] z pierwszego argumentu");
    }
    if cmd.full_privileges {
        flags.push("pełne uprawnienia");
    }
    if cmd.no_env_expand {
        flags.push("bez rozwijania $ZMIENNYCH");
    }
    flags.join(", ")
}

fn conditions_line(unit: &Unit) -> String {
    let mut parts: Vec<String> = unit
        .conditions
        .iter()
        .map(|c| format!("{}={}", c.directive, c.value.trim()))
        .collect();
    parts.extend(
        unit.asserts
            .iter()
            .map(|c| format!("{}={}", c.directive, c.value.trim())),
    );
    if parts.is_empty() {
        "(brak)".to_string()
    } else {
        parts.join(" ")
    }
}

fn environment_line(unit: &Unit) -> String {
    if unit.service.environment.is_empty() {
        return "(brak)".to_string();
    }
    unit.service
        .environment
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn environment_files_line(unit: &Unit) -> String {
    if unit.service.environment_files.is_empty() {
        return "(brak)".to_string();
    }
    unit.service
        .environment_files
        .iter()
        .map(|file| {
            let path = file.path.display();
            if file.optional {
                format!("-{path}")
            } else {
                path.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn list(items: &[String]) -> String {
    if items.is_empty() {
        "(brak)".to_string()
    } else {
        items.join(" ")
    }
}

fn yes_no(value: bool) -> &'static str {
    if value {
        "tak"
    } else {
        "nie"
    }
}

/// Czytelny czas: `100ms`, `2s`, `1min 30s`.
fn format_duration(duration: Duration) -> String {
    if duration == DEFAULT_RESTART_SEC {
        return format!("{}ms (domyślnie)", duration.as_millis());
    }
    let millis = duration.as_millis();
    if millis.is_multiple_of(1000) {
        let seconds = millis / 1000;
        return format!("{seconds}s");
    }
    format!("{millis}ms")
}
