//! Gniazdo sterowania `/run/trinit/control.sock` (etap 5c).
//!
//! Serwer działa w osobnym wątku, ale **nie** dotyka stanu usług:
//! każde żądanie zamienia na `Event::Control` wysłane do głównej pętli
//! menedżera, a odpowiedź wraca kanałem zwrotnym. Dzięki temu cały stan
//! nadal należy do jednego wątku.
//!
//! Protokół (tekst, jedna komenda na połączenie):
//!
//! ```text
//! ping                        -> "pong" + OK
//! status [usługa]             -> linie stanu + OK
//! start|stop|restart <usługa> -> komunikat + OK albo ERR ...
//! reload                      -> komunikat + OK albo ERR ...
//! poweroff|reboot             -> komunikat + OK
//! ```
//!
//! Odpowiedź kończy się linią `OK` albo jedną linią `ERR <komunikat>`.
//!
//! Autoryzacja (sprawdzamy `SO_PEERCRED`): komendy mutujące
//! (start/stop/restart/reload/poweroff/reboot) tylko dla uid 0 albo
//! uid menedżera. Komendy tylko-do-odczytu (`ping`, `status`) może
//! wykonać każdy lokalny użytkownik — zwykły `trictl status` jako
//! nie-root po prostu działałby inaczej niż jako root tylko przez
//! błąd uprawnień (poprawione 2026-12-13, etap 12).

use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use crate::manager::Event;

/// Ile czekamy na odpowiedź głównej pętli.
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);
/// Maks. długość jednej komendy.
const MAX_LINE: usize = 8192;

/// Komendy tylko do odczytu: dozwolone dla każdego lokalnego użytkownika.
fn is_readonly(line: &str) -> bool {
    matches!(
        line.split_whitespace().next(),
        Some("ping") | Some("status")
    )
}

/// Dopuszczalny uid delegata (0 albo uid menedżera).
fn peer_allowed(stream: &UnixStream, manager_euid: u32) -> bool {
    match nix::sys::socket::getsockopt(&stream.as_fd(), nix::sys::socket::sockopt::PeerCredentials)
    {
        Ok(credentials) => {
            let uid = credentials.uid();
            uid == 0 || uid == manager_euid
        }
        // Nieudane sprawdzenie uprawnień = odmowa.
        Err(_) => false,
    }
}

fn handle_connection(mut stream: UnixStream, tx: mpsc::Sender<Event>, manager_euid: u32) {
    // Najpierw czytamy żądanie (z timeoutem), a dopiero potem sprawdzamy
    // uprawnienia: zamknięcie gniazda z nieprzeczytanymi danymi daje
    // klientowi RST zamiast czytelnego ERR.
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));

    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(clone) => clone,
        Err(_) => return,
    });
    let mut line = String::new();
    let read_result = reader.by_ref().take(MAX_LINE as u64).read_line(&mut line);
    match read_result {
        Ok(0) | Err(_) => {
            let _ = stream.write_all("ERR pusta komenda\n".as_bytes());
            return;
        }
        Ok(_) => {}
    }
    let line = line.trim().to_string();
    if line.is_empty() {
        let _ = stream.write_all("ERR pusta komenda\n".as_bytes());
        return;
    }

    if !peer_allowed(&stream, manager_euid) && !is_readonly(&line) {
        let _ = stream
            .write_all("ERR brak uprawnień do sterowania trinitd (wymagany root)\n".as_bytes());
        return;
    }

    let (reply_tx, reply_rx) = mpsc::channel::<String>();
    if tx
        .send(Event::Control {
            line,
            reply: reply_tx,
        })
        .is_err()
    {
        let _ = stream.write_all("ERR menedżer nie odpowiada\n".as_bytes());
        return;
    }
    match reply_rx.recv_timeout(REPLY_TIMEOUT) {
        Ok(reply) => {
            let _ = stream.write_all(reply.as_bytes());
        }
        Err(_) => {
            let _ = stream.write_all("ERR przekroczono czas oczekiwania na menedżera\n".as_bytes());
        }
    }
}

/// Uruchamia wątek serwera gniazda sterowania. Zwraca błąd, gdy nie da
/// się założyć gniazda (menedżer wtedy tylko ostrzega i działa dalej
/// bez sterowania — bywa przydatne na hoście bez /run/trinit).
pub fn spawn_server(
    socket_path: &Path,
    tx: mpsc::Sender<Event>,
    manager_euid: u32,
) -> std::io::Result<()> {
    if let Some(parent) = socket_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let _ = std::fs::remove_file(socket_path);
    let listener = UnixListener::bind(socket_path)?;
    // Świadomie 0666 (v0.1): connect() do socketa Uniksa wymaga prawa
    // zapisu do pliku socketa — bez tego zwykły użytkownik dostaje
    // EACCES już przy połączeniu, zanim autoryzacja w ogóle zadziała.
    // Ochrona jest per-klient powyżej (mutacje tylko root), nie trybem pliku.
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(socket_path, std::fs::Permissions::from_mode(0o666));
    }

    thread::Builder::new()
        .name("trinitd-control".to_string())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else {
                    continue;
                };
                let tx = tx.clone();
                let _ = thread::Builder::new()
                    .name("trinitd-control-conn".to_string())
                    .spawn(move || handle_connection(stream, tx, manager_euid));
            }
        })?;
    Ok(())
}
