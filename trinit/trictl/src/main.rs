//! `trictl` — sterowanie Trinitem z konsoli.
//!
//! Docelowy zestaw komend (ustalony z właścicielem projektu):
//!
//! ```text
//! trictl status            # co działa, co padło
//! trictl start <usługa>    # uruchom jedną usługę
//! trictl stop <usługa>     # zatrzymaj jedną usługę
//! trictl restart <usługa>  # restart jednej usługi
//! trictl poweroff          # grzeczne wyłączenie
//! trictl reboot            # restart komputera
//! trictl --version
//! ```
//!
//! **Na razie to szkielet.** Rozmowa z menedżerem przez gniazdo Unix
//! `/run/trinit/control.sock` powstaje w etapie 5. Do tego czasu żadna
//! komenda nic nie zmienia — wypisuje tylko, że jeszcze nie działa.
//!
//! Podgląd plików i planu startu to osobne narzędzie: `trinit-parse`.

fn main() {
    let mut args = std::env::args().skip(1);
    let command = args.next();
    // Kopia nazwy do komunikatów — `match` pożycza `command`.
    let command_name = command.clone().unwrap_or_default();

    match command.as_deref() {
        Some("--version") | Some("-V") => {
            println!("trictl {}", env!("CARGO_PKG_VERSION"));
        }
        Some("status") => {
            println!("trictl: menedżer usług jeszcze nie działa (etap 5).");
            println!("Podgląd usług: trinit-parse <plik>  lub  trinit-parse --plan <katalog>");
        }
        Some("start") | Some("stop") | Some("restart") => {
            let service = args.next().unwrap_or_else(|| "<usługa>".to_string());
            println!(
                "trictl: komenda `{command_name}` dla `{service}` jeszcze nie działa (etap 5)."
            );
        }
        Some("poweroff") | Some("reboot") => {
            println!("trictl: `{command_name}` jeszcze nie działa — PID 1 powstaje w etapie 6.");
        }
        Some(other) => {
            eprintln!("trictl: nieznana komenda `{other}`");
            print_help();
            std::process::exit(2);
        }
        None => print_help(),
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
    println!("  trictl poweroff | reboot");
    println!("  trictl --version");
    println!();
    println!("Podgląd plików i planu startu: trinit-parse (osobne narzędzie).");
}
