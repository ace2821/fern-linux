//! Helper smoke-testu QEMU: po N sekundach wysyła SIGTERM do PID 1.
//!
//! Budowanie: `rustc -O scripts/qemu/poweroff-after.rs -o poweroff-after`
//! (tylko std; sygnał wysyłamy przez `/bin/kill`, którego używamy też
//! jako zwykłego narzędzia systemowego).

use std::process::Command;

fn main() {
    let secs: u64 = std::env::args()
        .nth(1)
        .and_then(|value| value.parse().ok())
        .unwrap_or(20);
    println!("poweroff-after: czekam {secs} s, potem SIGTERM do PID 1");
    std::thread::sleep(std::time::Duration::from_secs(secs));
    let status = Command::new("/bin/kill")
        .args(["-TERM", "1"])
        .status();
    match status {
        Ok(status) => println!("poweroff-after: kill -TERM 1 -> {status}"),
        Err(error) => println!("poweroff-after: nie mogę uruchomić /bin/kill: {error}"),
    }
}
