//! `fern-snap` — CLI executora migawki btrfs Fern Linux (uruchamiany jako root).
//!
//! Komendy:
//! ```text
//! fern-snap create [--reason pre-update|manual|install|pre-install] [--description TEKST]
//! fern-snap list
//! fern-snap delete <id>
//! fern-snap prune
//! fern-snap promote <id>
//! fern-snap hook-pre        (tryb hooka alpm; cele transakcji ze stdin)
//! ```
//!
//! Flagi globalne (przed lub po podkomendzie):
//! `--top <katalog>` (domyślnie montuje top-level spod `/run/fern-snap/top`),
//! `--esp <katalog>` (domyślnie `/boot/efi`),
//! `--config <plik>` (domyślnie `/etc/fern.toml`),
//! `--target-root <katalog>`, `--grub-dir <katalog>`,
//! `--root-uuid <uuid>`, `--bootloader grub|triboot`, `--cmdline <plik>`.

use fern_snap::snapshots::{
    cmd_delete, cmd_hook_pre, cmd_list, cmd_promote, cmd_prune, create_snapshot, CreateOutcome,
};
use fern_snap::{extract_global_opts, parse_reason, ExecResult};
use trinit_core::snapshot::SnapshotReason;

fn print_help() {
    println!(
        "fern-snap {version} — migawki btrfs Fern Linux (system @, nigdy /home)\n\
         \n\
         Użycie:\n\
         \x20 fern-snap create [--reason pre-update|manual|install|pre-install] [--description TEKST]\n\
         \x20 fern-snap list                 lista migawki (uszkodzone zgłaszane, nie wywracają)\n\
         \x20 fern-snap delete <id>          usuwa migawkę (subwolumin + metadane + wpisy)\n\
         \x20 fern-snap prune                retencja wg fern.toml (10 / 14 dni / 20%)\n\
         \x20 fern-snap promote <id>          trwały rollback: migawka → nowy @\n\
         \x20 fern-snap hook-pre             tryb hooka alpm (cele transakcji ze stdin)\n\
         \n\
         Flagi globalne:\n\
         \x20 --top <katalog>       zamontowany top-level btrfs (domyślnie montuje spod /run/fern-snap/top)\n\
         \x20 --esp <katalog>       ESP (domyślnie /boot/efi)\n\
         \x20 --config <plik>       fern.toml (domyślnie /etc/fern.toml)\n\
         \x20 --target-root <katalog>, --grub-dir <katalog>, --root-uuid <uuid>, --bootloader grub|triboot\n\
         \n\
         Kody wyjścia: 0 = sukces/pominięto zgodnie z konfiguracją, 1 = błąd operacji, 2 = błąd użycia.",
        version = env!("CARGO_PKG_VERSION")
    );
}

/// Błąd użycia (kod 2) z podpowiedzą pomocy.
fn usage_error(message: &str) -> ! {
    eprintln!("fern-snap: {message}");
    eprintln!(
        "Użycie: fern-snap <create|list|delete|prune|promote|hook-pre> [opcje] (fern-snap --help)"
    );
    std::process::exit(2);
}

/// Parsuje argumenty `create` po nazwie podkomendy.
fn parse_create_args(args: &[String]) -> (SnapshotReason, Option<String>) {
    let mut reason = SnapshotReason::Manual;
    let mut description: Option<String> = None;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if arg == "--reason" || arg.starts_with("--reason=") {
            let value = if let Some(value) = arg.strip_prefix("--reason=") {
                value.to_string()
            } else {
                index += 1;
                match args.get(index) {
                    Some(value) => value.clone(),
                    None => usage_error("brakuje wartości po --reason"),
                }
            };
            reason = match parse_reason(&value) {
                Ok(reason) => reason,
                Err(message) => usage_error(&message),
            };
        } else if arg == "--description" || arg.starts_with("--description=") {
            let value = if let Some(value) = arg.strip_prefix("--description=") {
                value.to_string()
            } else {
                index += 1;
                match args.get(index) {
                    Some(value) => value.clone(),
                    None => usage_error("brakuje wartości po --description"),
                }
            };
            description = Some(value);
        } else {
            usage_error(&format!("nieznany argument dla create: `{arg}`"));
        }
        index += 1;
    }
    (reason, description)
}

/// Dokładnie jeden argument pozycyjny (id migawki) dla delete/promote.
fn parse_single_id(args: &[String], command: &str) -> String {
    match args {
        [id] if !id.starts_with('-') => id.clone(),
        [] => usage_error(&format!(
            "brakuje id migawki (użycie: fern-snap {command} <id>)"
        )),
        _ => usage_error(&format!(
            "oczekiwano dokładnie jednego id migawki (użycie: fern-snap {command} <id>)"
        )),
    }
}

/// Wykonuje wynik operacji: błąd formatujemy z etapem na stderr, kod 1.
fn finish(result: ExecResult<()>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}

fn main() {
    fern_snap::setup_environment();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (opts, rest) = match extract_global_opts(&args, true) {
        Ok(parsed) => parsed,
        Err(message) => usage_error(&message),
    };
    let Some(command) = rest.first().map(String::as_str) else {
        eprintln!("fern-snap: brakuje podkomendy");
        print_help();
        std::process::exit(2);
    };
    let command_args: &[String] = &rest[1..];

    let code = match command {
        "-h" | "--help" | "help" => {
            print_help();
            0
        }
        "-V" | "--version" => {
            println!("fern-snap {}", env!("CARGO_PKG_VERSION"));
            0
        }
        "create" => {
            let (reason, description) = parse_create_args(command_args);
            match create_snapshot(&opts, reason, description.as_deref()) {
                Ok(CreateOutcome::Created(_)) => 0,
                Ok(CreateOutcome::SkippedDisabled) => 0,
                Err(error) => {
                    eprintln!("{error}");
                    1
                }
            }
        }
        "list" => {
            if !command_args.is_empty() {
                usage_error("list nie przyjmuje argumentów");
            }
            finish(cmd_list(&opts))
        }
        "delete" => {
            let id = parse_single_id(command_args, "delete");
            finish(cmd_delete(&opts, &id))
        }
        "prune" => {
            if !command_args.is_empty() {
                usage_error("prune nie przyjmuje argumentów");
            }
            finish(cmd_prune(&opts))
        }
        "promote" => {
            let id = parse_single_id(command_args, "promote");
            finish(cmd_promote(&opts, &id))
        }
        // Cele transakcji: stdin (hook) + ewentualne argumenty ręczne.
        "hook-pre" => cmd_hook_pre(&opts, command_args),
        other => usage_error(&format!("nieznana podkomenda `{other}`")),
    };
    std::process::exit(code);
}
