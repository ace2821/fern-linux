//! `fpkg` — przykrywka pacmana Fern Linux (przezroczysta 1:1).
//!
//! Wszystkie argumenty trafiają do `pacman` bez zmian (binarka podmienia
//! obraz procesu przez `exec`), **poza** trzema podkomendami Fern:
//! ```text
//! fpkg snapshot [opis]   → fern-snap create --reason manual
//! fpkg snapshots         → fern-snap list
//! fpkg rollback <id>     → fern-snap promote <id>
//! ```
//! Flagi globalne executora (`--top`, `--esp`, `--config`, …) wolno podać
//! tylko **przed** podkomendą; są wyciągane i przekazywane do `fern-snap`.
//! Od pierwszego nie-globalnego argumentu reszta idzie do pacmana jak jest.
//!
//! Dla transakcji przed dużym upgrade'em (pełne `-Syu`/`-Syyu`/`-Su` albo
//! krytyczny cel: linux*/glibc/trinit/fpkg/fern-snap) `fpkg` najpierw woła
//! `fern-snap create --reason pre-update`. Błąd migawki jest fail-closed
//! według `[snapshots].on_error` z fern.toml: przy fail-closed `fpkg`
//! kończy się kodem ≠ 0 i **nie** uruchamia pacmana; przy fail-open głośno
//! ostrzega i kontynuuje. Siatką bezpieczeństwa dla gołego `pacman` jest
//! hook alpm (`fern-snap hook-pre`, pakiet w `packaging/fern-snap/`).

use std::os::unix::process::CommandExt;
use std::process::Command;

use fern_snap::pacman::analyze_pacman_args;
use fern_snap::snapshots::load_config_for_decision;
use fern_snap::{extract_global_opts, invoke_fern_snap, GlobalOpts};
use trinit_core::snapshot::OnError;

fn print_help() {
    println!(
        "fpkg {version} — przykrywka pacmana Fern Linux\n\
         \n\
         Użycie:\n\
         \x20 fpkg [opcje globalne fern-snap] snapshot [opis]   ręczna migawka przed zmianami\n\
         \x20 fpkg [opcje globalne fern-snap] snapshots         lista migawki\n\
         \x20 fpkg [opcje globalne fern-snap] rollback <id>     trwały rollback do migawki\n\
         \x20 fpkg <argumenty pacmana>                          jak pacman, plus migawka przed dużą aktualizacją\n\
         \n\
         Podkomendy Fern rozpoznawane są tylko jako PIERWSZY argument po flagach globalnych;\n\
         wszystko inne jest przekazywane do pacmana 1:1 (włącznie z --help).\n\
         Flagi testowe --top/--esp/--target-root są w trybie fpkg odrzucane.\n\
         Metadane migawki nie zapisują jeszcze listy zmian pakietów (faza fpkg w toku).",
        version = env!("CARGO_PKG_VERSION")
    );
}

fn usage_error(message: &str) -> ! {
    eprintln!("fpkg: {message}");
    eprintln!("Użycie: fpkg snapshot [opis] | fpkg snapshots | fpkg rollback <id> | fpkg <argumenty pacmana>");
    std::process::exit(2);
}

/// Woła `fern-snap create --reason <reason>` z przekazanymi opcjami globalnymi.
fn fern_snap_create(opts: &GlobalOpts, reason: &str, description: Option<&str>) -> i32 {
    let mut args = vec![
        "create".to_string(),
        "--reason".to_string(),
        reason.to_string(),
    ];
    if let Some(description) = description {
        args.push("--description".to_string());
        args.push(description.to_string());
    }
    invoke_fern_snap(opts, &args)
}

fn main() {
    fern_snap::setup_environment();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (opts, rest) = match extract_global_opts(&args, false) {
        Ok(parsed) => parsed,
        Err(message) => usage_error(&message),
    };

    // S-6: w trybie fpkg nie wolno przestawiać ścieżek executora na dowolne
    // (sudo fpkg poszerzałoby uprawnienia poza katalog instalacyjny).
    if opts.top.is_some()
        || opts.target_root.is_some()
        || opts.esp.as_path() != std::path::Path::new("/boot/efi")
    {
        eprintln!(
            "fpkg: flagi testowe --top/--esp/--target-root są niedozwolone w trybie fpkg \
             (przykrywka pacmana działa na prawdziwym systemie); użyj fern-snap bezpośrednio w testach"
        );
        std::process::exit(2);
    }

    // Bez argumentów: zachowujemy się jak pacman bez argumentów (pomoc, kod 1).
    if rest.is_empty() {
        exec_pacman(&rest);
    }

    match rest[0].as_str() {
        "help" => {
            print_help();
            std::process::exit(0);
        }
        "snapshot" => {
            let description = rest[1..].join(" ");
            let description = if description.trim().is_empty() {
                None
            } else {
                Some(description)
            };
            std::process::exit(fern_snap_create(&opts, "manual", description.as_deref()));
        }
        "snapshots" => {
            if rest.len() > 1 {
                usage_error("snapshots nie przyjmuje argumentów");
            }
            std::process::exit(invoke_fern_snap(&opts, &["list".to_string()]));
        }
        "rollback" => {
            let Some(id) = rest.get(1) else {
                usage_error("brakuje id migawki (użycie: fpkg rollback <id>)");
            };
            if rest.len() > 2 {
                usage_error("rollback przyjmuje dokładnie jedno id migawki");
            }
            std::process::exit(invoke_fern_snap(
                &opts,
                &["promote".to_string(), id.clone()],
            ));
        }
        _ => {}
    }

    // Tryb pacmana: migawka tylko przed dużą aktualizacją.
    let analysis = analyze_pacman_args(&rest);
    if analysis.is_large_update {
        let powód = if analysis.full_upgrade && !analysis.critical_targets.is_empty() {
            format!(
                "pełny upgrade oraz pakiety krytyczne: {}",
                analysis.critical_targets.join(", ")
            )
        } else if analysis.full_upgrade {
            "pełny upgrade (-Syu/-Syyu/-Su)".to_string()
        } else {
            format!(
                "pakiety krytyczne: {}",
                analysis.critical_targets.join(", ")
            )
        };
        eprintln!("[fpkg] duża aktualizacja ({powód}) — tworzę migawkę przed aktualizacją …");
        let description = format!("fpkg przed aktualizacją: {powód}");
        let code = fern_snap_create(&opts, "pre-update", Some(&description));
        if code != 0 {
            let config = load_config_for_decision(&opts.config);
            match config.snapshots.on_error {
                OnError::FailClosed => {
                    eprintln!(
                        "[fpkg] BŁĄD: nie udało się utworzyć migawki przed aktualizacją — \
                         przerywam (fail-closed z {}); pacman NIE zostanie uruchomiony",
                        opts.config.display()
                    );
                    std::process::exit(1);
                }
                OnError::FailOpen => {
                    eprintln!(
                        "[ UWAGA] [fpkg] migawka przed aktualizacją się nie powiodła (kod {code}) — \
                         kontynuuję aktualizację BEZ migawki (fail-open)"
                    );
                }
            }
        }
    }

    exec_pacman(&rest);
}

/// Podmienia obraz procesu na `pacman` z tymi samymi argumentami (1:1).
/// Zwraca się tylko przy błędzie uruchomienia.
fn exec_pacman(args: &[String]) -> ! {
    let error = Command::new("pacman").args(args).exec();
    eprintln!("[fpkg] nie udało się uruchomić pacman: {error}");
    std::process::exit(127);
}
