//! `trinitd` — menedżer usług Trinita.
//!
//! Uruchamiany przez PID 1 (`trinit`) w docelowym systemie. Na hoście można
//! go użyć do testów:
//!
//! ```text
//! trinitd <katalog z usługami> [--log-dir <katalog>]
//! ```
//!
//! Menedżer startuje usługi według planu (fala po fali, w fali równolegle)
//! i kończy pracę, gdy wszystkie uruchomione procesy się zakończą. Na
//! `Ctrl+C`/`SIGTERM` zatrzymuje je po dobroci.
//!
//! W etapie 5a obsługiwany jest tylko `Type=simple`. Reszta typów jest
//! pomijana z komunikatem — to nie błąd, tylko jeszcze niezrobiona część.

mod manager;

use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    let mut dir: Option<PathBuf> = None;
    let mut log_dir: Option<PathBuf> = None;
    let mut index = 0;

    while index < args.len() {
        match args[index].as_str() {
            "--help" | "-h" => {
                print_help();
                return;
            }
            "--version" | "-V" => {
                println!("trinitd {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "--log-dir" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    eprintln!("trinitd: `--log-dir` wymaga katalogu");
                    std::process::exit(2);
                };
                log_dir = Some(PathBuf::from(value));
            }
            value if value.starts_with('-') => {
                eprintln!("trinitd: nieznana opcja `{value}`");
                print_help();
                std::process::exit(2);
            }
            value => {
                if dir.is_some() {
                    eprintln!("trinitd: podaj tylko jeden katalog z usługami");
                    std::process::exit(2);
                }
                dir = Some(PathBuf::from(value));
            }
        }
        index += 1;
    }

    let Some(dir) = dir else {
        eprintln!("trinitd: brak katalogu z usługami");
        print_help();
        std::process::exit(2);
    };

    match manager::run(&dir, manager::Options { log_dir }) {
        Ok(summary) => {
            if !summary.is_success() {
                std::process::exit(1);
            }
        }
        Err(error) => {
            eprintln!("trinitd: {error}");
            std::process::exit(1);
        }
    }
}

fn print_help() {
    println!(
        "trinitd {} — menedżer usług Trinita",
        env!("CARGO_PKG_VERSION")
    );
    println!();
    println!("użycie:");
    println!("  trinitd <katalog z usługami> [--log-dir <katalog>]");
    println!();
    println!("opcje:");
    println!("  --log-dir <katalog>  gdzie zapisywać logi usług");
    println!("                       (domyślnie: katalog tymczasowy procesu)");
    println!("  --help               ta pomoc");
    println!("  --version            wersja");
    println!();
    println!("Etap 5a: tylko `Type=simple`. Reszta typów jest pomijana.");
    println!("Podgląd planu bez uruchamiania: trinit-parse --plan <katalog>.");
}
