//! Helper smoke-testu QEMU: po N sekundach wysyła SIGTERM do PID 1.
//!
//! Budowanie: `rustc -O scripts/qemu/poweroff-after.rs -o poweroff-after`
//! (tylko std; sygnał wysyłamy przez `/bin/kill`, którego używamy też
//! jako zwykłego narzędzia systemowego).

use std::process::Command;

fn main() {
    let mut args = std::env::args().skip(1);
    let secs: u64 = args.next().and_then(|value| value.parse().ok()).unwrap_or(20);
    // Drugi argument: TERM (domyślnie, poweroff) albo USR1 (reboot).
    let signal = args.next().unwrap_or_else(|| "TERM".to_string());
    let signal = if signal == "USR1" { "USR1" } else { "TERM" };
    println!("poweroff-after: czekam {secs} s, potem SIG{signal} do PID 1");
    std::thread::sleep(std::time::Duration::from_secs(secs));
    let flag = format!("-{signal}");
    let status = Command::new("/bin/kill")
        .args([flag.as_str(), "1"])
        .status();
    match status {
        Ok(status) => println!("poweroff-after: kill -{} 1 -> {status}", flag.trim_start_matches('-')),
        Err(error) => println!("poweroff-after: nie mogę uruchomić /bin/kill: {error}"),
    }
}
