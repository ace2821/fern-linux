//! `trinitd` — menedżer usług Trinita.
//!
//! Uruchamiany przez PID 1 (`trinit`) w docelowym systemie. Na hoście można
//! go użyć do testów:
//!
//! ```text
//! trinitd <katalog z usługami> [--override-dir <katalog>]... [--log-dir <katalog>] [--target <target>]
//! ```
//!
//! Menedżer startuje usługi według planu (fala po fali, w fali równolegle)
//! i kończy pracę, gdy wszystkie uruchomione procesy się zakończą. Na
//! `Ctrl+C`/`SIGTERM` zatrzymuje je po dobroci; `SIGUSR1` przekazuje
//! usługom `Type=notify-reload`.
//!
//! Etap 5b: typy simple/exec/idle/oneshot/forking/notify/notify-reload/dbus,
//! `User=`/`Group=`, `Restart=`, watchdog, warunki, BindsTo/OnFailure.

#[path = "../../console.rs"]
mod console;
mod control;
mod manager;

use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    let mut dir: Option<PathBuf> = None;
    let mut override_dirs: Vec<PathBuf> = Vec::new();
    let mut log_dir: Option<PathBuf> = None;
    let mut target: Option<String> = None;
    let mut control_sock: Option<PathBuf> = None;
    let mut control_enabled = true;
    let mut stay_alive = false;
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
            "--control-sock" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    eprintln!("trinitd: `--control-sock` wymaga ścieżki");
                    std::process::exit(2);
                };
                control_sock = Some(PathBuf::from(value));
            }
            "--override-dir" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    eprintln!("trinitd: `--override-dir` wymaga katalogu");
                    std::process::exit(2);
                };
                override_dirs.push(PathBuf::from(value));
            }
            "--stay-alive" => {
                stay_alive = true;
            }
            "--no-control-sock" => {
                control_enabled = false;
            }
            "--log-dir" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    eprintln!("trinitd: `--log-dir` wymaga katalogu");
                    std::process::exit(2);
                };
                log_dir = Some(PathBuf::from(value));
            }
            "--target" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    eprintln!("trinitd: `--target` wymaga nazwy targetu");
                    std::process::exit(2);
                };
                target = Some(value.clone());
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

    match manager::run(
        &dir,
        manager::Options {
            override_dirs,
            log_dir,
            target,
            control_sock,
            control_enabled,
            stay_alive,
        },
    ) {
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
    println!(
        "  trinitd <katalog z usługami> [--override-dir <katalog>]... [--log-dir <katalog>] [--target <target>]"
    );
    println!();
    println!("opcje:");
    println!("  --target <target>    startuj tylko transakcję targetu, np.");
    println!("                       multi-user.target (WantedBy + Requires/Wants)");
    println!("  --override-dir <katalog>  katalog nadpisań (można powtarzać): jednostka");
    println!("                       o tej samej nazwie zastępuje wersję z wcześniejszego");
    println!("                       katalogu w całości; brak katalogu nie jest błędem");
    println!(
        "  --control-sock <ścieżka>  gniazdo sterowania (domyślnie: /run/trinit/control.sock)"
    );
    println!("  --stay-alive       zostań przy życiu po zrealizowaniu planu (pod PID 1)");
    println!("  --no-control-sock    bez gniazda sterowania");
    println!("  --log-dir <katalog>  gdzie zapisywać logi usług");
    println!("                       (domyślnie: katalog tymczasowy procesu)");
    println!("  --help               ta pomoc");
    println!("  --version            wersja");
    println!();
    println!("Sygnały: SIGTERM/SIGINT = stop, SIGUSR1 = reload (notify-reload).");
    println!("Podgląd planu bez uruchamiania: trinit-parse --plan <katalog>.");
}
