//! Menedżer usług Trinita.
//!
//! **Szkielet.** Prawdziwa logika (graf zależności, równoległy start,
//! restarty, logi, gniazdo sterowania) powstaje w etapach 4–5 planu.
//!
//! Docelowo `trinitd` jest uruchamiany przez PID 1 (`trinit`) i sam nie
//! jest PID 1 — dzięki temu jego błąd nie zabija systemu.

fn main() {
    println!("trinitd 0.1 — menedżer usług (szkielet, jeszcze nic nie robi)");
    println!("Prawdziwy menedżer powstaje w etapie 5 (PLAN.md).");
}
