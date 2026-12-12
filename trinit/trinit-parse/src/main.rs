//! `trinit-parse` — narzędzie diagnostyczne.
//!
//! Pokazuje po ludzku, jak Trinit rozumie dany plik `.service`. Służy do
//! sprawdzania parsera i do odpowiadania na pytanie „dlaczego ta usługa
//! się nie uruchamia?”. Nic nie uruchamia i niczego nie zmienia.
//!
//! Użycie:
//!
//! ```text
//! trinit-parse /usr/lib/systemd/system/NetworkManager.service
//! trinit-parse plik1.service plik2.service
//! ```

use std::time::Duration;

use trinit_core::unit::service::{Unit, DEFAULT_RESTART_SEC};

/// Ile ostrzeżeń pokazujemy bez przewijania ekranu.
const MAX_WARNINGS: usize = 15;

fn main() {
    let paths: Vec<String> = std::env::args().skip(1).collect();

    if paths.is_empty() {
        eprintln!("użycie: trinit-parse <plik.service> [kolejny plik...]");
        std::process::exit(2);
    }

    let mut errors = 0;
    for (index, path) in paths.iter().enumerate() {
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
