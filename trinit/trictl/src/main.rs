//! `trictl` — sterowanie Trinitem z konsoli (etap 5c).
//!
//! Komendy (ustalone z właścicielem, `docs/komendy.md`):
//!
//! ```text
//! trictl status            # co działa, co padło
//! trictl start <usługa>    # uruchom jedną usługę
//! trictl stop <usługa>     # zatrzymaj jedną usługę
//! trictl restart <usługa>  # restart jednej usługi
//! trictl reload            # przeładuj usługi notify-reload (SIGUSR1)
//! trictl poweroff          # grzeczne wyłączenie
//! trictl reboot            # restart komputera
//! trictl --version
//! ```
//!
//! `trictl` łączy się z gniazdem sterowania `trinitd`
//! (domyślnie `/run/trinit/control.sock`, zmienna
//! `TRINIT_CONTROL_SOCK` je nadpisuje — przydatne w testach).
//! Podgląd plików i planu startu to osobne narzędzie: `trinit-parse`.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

/// Domyślna ścieżka gniazda sterowania menedżera.
const DEFAULT_SOCKET: &str = "/run/trinit/control.sock";

fn socket_path() -> PathBuf {
    match std::env::var("TRINIT_CONTROL_SOCK") {
        Ok(value) if !value.trim().is_empty() => PathBuf::from(value),
        _ => PathBuf::from(DEFAULT_SOCKET),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first().map(String::as_str) else {
        print_help();
        return;
    };

    // Komendy bez połączenia z menedżerem.
    match command {
        "--version" | "-V" => {
            println!("trictl {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        "--help" | "-h" => {
            print_help();
            return;
        }
        _ => {}
    }

    let request = match command {
        "status" => "status".to_string(),
        "start" | "stop" | "restart" => {
            let Some(service) = args.get(1) else {
                eprintln!("trictl: brakuje nazwy usługi (użycie: trictl {command} <usługa>)");
                std::process::exit(2);
            };
            format!("{command} {service}")
        }
        "reload" | "poweroff" | "reboot" => command.to_string(),
        other => {
            eprintln!("trictl: nieznana komenda `{other}`");
            print_help();
            std::process::exit(2);
        }
    };

    std::process::exit(run(&request));
}

/// Wysyła jedną komendę i wypisuje odpowiedź. Zwraca kod wyjścia.
fn run(request: &str) -> i32 {
    let path = socket_path();
    let mut stream = match UnixStream::connect(&path) {
        Ok(stream) => stream,
        Err(error) => {
            eprintln!(
                "trictl: nie mogę połączyć się z trinitd pod {} ({error}).",
                path.display()
            );
            eprintln!("Czy menedżer usług działa? (trinitd <katalog-usług>)");
            return 1;
        }
    };

    if let Err(error) = writeln!(stream, "{request}") {
        eprintln!("trictl: nie mogę wysłać komendy: {error}");
        return 1;
    }
    let _ = stream.shutdown(std::net::Shutdown::Write);

    let mut response = String::new();
    if let Err(error) = stream.read_to_string(&mut response) {
        eprintln!("trictl: nie mogę odczytać odpowiedzi: {error}");
        return 1;
    }

    let mut lines: Vec<&str> = response.lines().collect();
    let last = lines.last().copied().unwrap_or("");
    if let Some(message) = last.strip_prefix("ERR ") {
        eprintln!("trictl: {message}");
        return 1;
    }
    if last == "OK" {
        lines.pop();
        for line in lines {
            println!("{line}");
        }
        0
    } else if response.is_empty() {
        eprintln!("trictl: menedżer nic nie odpowiedział");
        1
    } else {
        // Nieoczekiwany format — pokaż surowo, ale zgłoś błąd.
        print!("{response}");
        eprintln!("trictl: nieoczekiwana odpowiedź menedżera");
        1
    }
}

fn print_help() {
    println!("trictl {} — sterowanie Trinitem", env!("CARGO_PKG_VERSION"));
    println!();
    println!("użycie:");
    println!("  trictl status");
    println!("  trictl start <usługa>");
    println!("  trictl stop <usługa>");
    println!("  trictl restart <usługa>");
    println!("  trictl reload");
    println!("  trictl poweroff | reboot");
    println!("  trictl --version");
    println!();
    println!(
        "Gniazdo: {} (zmienna TRINIT_CONTROL_SOCK je zmienia)",
        DEFAULT_SOCKET
    );
    println!("Podgląd plików i planu startu: trinit-parse (osobne narzędzie).");
}
