//! `trinitctl` — sterowanie Trinitem z konsoli.
//!
//! **Szkielet.** Docelowo:
//!
//! ```text
//! trinitctl status            # co działa, co padło
//! trinitctl start <usługa>    # uruchom jedną usługę
//! trinitctl stop <usługa>     # zatrzymaj jedną usługę
//! trinitctl poweroff          # grzeczne wyłączenie komputera
//! trinitctl reboot            # restart
//! ```
//!
//! Rozmowa odbywa się przez gniazdo Unix `/run/trinit/control.sock`
//! (etap 5). Do tego czasu program tylko wypisuje pomoc.

use trinit_core::unit::ini;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    match args.first().map(String::as_str) {
        Some("--version") | Some("-V") => {
            println!("trinitctl {}", env!("CARGO_PKG_VERSION"));
        }
        Some("parse") => {
            // Tymczasowa podkomenda do sprawdzania parsera na żywym pliku.
            // Właściwe narzędzie `trinit-parse` powstanie w etapie 2.
            let Some(path) = args.get(1) else {
                eprintln!("użycie: trinitctl parse <plik.service>");
                std::process::exit(2);
            };
            match ini::load_file(path) {
                Ok(file) => {
                    println!("sekcje: {}", file.section_names().join(", "));
                    for section in &file.sections {
                        println!("[{}] ({} wpisów)", section.name, section.entries.len());
                        for entry in &section.entries {
                            println!("  {} = {}", entry.key, entry.value);
                        }
                    }
                }
                Err(e) => {
                    eprintln!("błąd: {e}");
                    std::process::exit(1);
                }
            }
        }
        _ => {
            println!("trinitctl 0.1 — szkielet");
            println!("Dostępne: --version, parse <plik.service>");
        }
    }
}
