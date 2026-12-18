//! Zakończenie instalacji (12b): sync, odmontowanie celu i (opcjonalnie)
//! restart. Zasada twarda: NIGDY reboot w połowie kroków dyskowych ani po
//! błędzie — restart tylko po pełnym sukcesie i odmontowaniu.
//!
//! Mechanizm restartu zależy od PID 1:
//! - `trinit`  → `trictl reboot` (system po instalacji, także chroot celu),
//! - `systemd` → `systemctl reboot` (live ISO),
//! - inny init → `reboot -f` (bezpośredni syscall przez binarkę) jako fallback.

use std::process::Command;

use crate::installer_backend::{run, BackendError, Ctx, InstallPlan, Result};
use crate::system_copy::unmount_chroot;

/// Zamknięcie udanej instalacji: odmontowanie bindów chrootowych, sync,
/// odmontowanie celu, opcjonalny reboot (CLI `--reboot`, nigdy w teście).
pub fn finish(ctx: &Ctx, plan: &InstallPlan) -> Result<()> {
    ctx.log("== Zakończenie: sync + odmontowanie ==");
    // Bindy chrootowe (jeśli jeszcze są) przed właściwym drzewem celu.
    if ctx
        .mounted_paths()
        .iter()
        .any(|path| path == &plan.mountpoint.join("proc"))
    {
        if let Err(error) = unmount_chroot(ctx, &plan.mountpoint) {
            ctx.log(&format!("UWAGA: bindy chrootowe: {error}"));
        }
    }
    run(ctx, "sync", &[])?;
    // Zamknięcie dziennika celu: otwarty plik w /var/log blokuje umount.
    ctx.close_target_log();
    ctx.umount_all()?;
    ctx.log("Cel odmontowany.");

    if plan.reboot_after {
        if plan.test_mode || ctx.test_mode() {
            ctx.log("Tryb testowy: nie restartuję maszyny.");
        } else {
            request_reboot()?;
        }
    }
    Ok(())
}

/// Mechanizm restartu wybrany na podstawie nazwy PID 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RebootMechanism {
    /// Trinit jako PID 1 → `trictl reboot`.
    Trictl,
    /// Systemd jako PID 1 (live ISO) → `systemctl reboot`.
    Systemctl,
    /// Inny/nieznany init → `reboot -f` (bezpośredni syscall).
    Fallback,
}

/// Komenda restartu do uruchomienia (program + argumenty).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RebootCommand {
    pub program: &'static str,
    pub args: &'static [&'static str],
}

/// Wybór mechanizmu na podstawie zawartości `/proc/1/comm` (czysty string,
/// żeby dało się to przetestować bez mockowania systemu plików).
pub fn reboot_mechanism(pid1: &str) -> RebootMechanism {
    match pid1.trim() {
        "trinit" => RebootMechanism::Trictl,
        "systemd" => RebootMechanism::Systemctl,
        _ => RebootMechanism::Fallback,
    }
}

/// Komenda dla wybranego mechanizmu.
pub fn reboot_command(mechanism: RebootMechanism) -> RebootCommand {
    match mechanism {
        RebootMechanism::Trictl => RebootCommand {
            program: "trictl",
            args: &["reboot"],
        },
        RebootMechanism::Systemctl => RebootCommand {
            program: "systemctl",
            args: &["reboot"],
        },
        RebootMechanism::Fallback => RebootCommand {
            program: "reboot",
            args: &["-f"],
        },
    }
}

/// Nazwa PID 1 z `/proc/1/comm`; przy błędzie odczytu pusty string
/// (traktowany jak nieznany init → fallback).
fn pid1_name() -> String {
    std::fs::read_to_string("/proc/1/comm")
        .map(|name| name.trim().to_string())
        .unwrap_or_default()
}

/// Restart maszyny (po instalacji, wywoływany też przyciskiem GUI).
pub fn request_reboot() -> Result<()> {
    reboot_with_pid1(&pid1_name())
}

/// Restart z jawnie podaną nazwą PID 1 (testowalne bez uruchamiania komend).
pub fn reboot_with_pid1(pid1: &str) -> Result<()> {
    let command = reboot_command(reboot_mechanism(pid1));
    let display = format!("{} {}", command.program, command.args.join(" "));
    let status = Command::new(command.program)
        .args(command.args)
        .status()
        .map_err(|error| {
            BackendError::new(format!(
                "nie udało się uruchomić restartu (`{display}`): {error}. \
                 Spróbuj ręcznie: `trictl reboot` lub `trictl poweroff`."
            ))
        })?;
    if !status.success() {
        return Err(BackendError::new(format!(
            "restart nie powiódł się: `{display}` zakończył się kodem {:?}. \
             Spróbuj ręcznie: `trictl reboot` lub `trictl poweroff`.",
            status.code()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pierwszy token PID 1 → mechanizm → komenda (czytelnie w asercji).
    fn command_for(pid1: &str) -> String {
        let command = reboot_command(reboot_mechanism(pid1));
        format!("{} {}", command.program, command.args.join(" "))
    }

    #[test]
    fn trinit_jako_pid1_uzywa_trictl() {
        assert_eq!(reboot_mechanism("trinit"), RebootMechanism::Trictl);
        assert_eq!(command_for("trinit"), "trictl reboot");
    }

    #[test]
    fn systemd_jako_pid1_uzywa_systemctl() {
        assert_eq!(reboot_mechanism("systemd"), RebootMechanism::Systemctl);
        assert_eq!(command_for("systemd"), "systemctl reboot");
    }

    #[test]
    fn inny_init_dostaje_fallback_reboot_f() {
        for pid1 in ["bash", "init", "runit", "openrc-init", "", "nieznany"] {
            assert_eq!(reboot_mechanism(pid1), RebootMechanism::Fallback);
            assert_eq!(command_for(pid1), "reboot -f");
        }
    }

    #[test]
    fn biale_znaki_z_proc_1_comm_nie_zmieniaja_wyboru() {
        assert_eq!(command_for("trinit\n"), "trictl reboot");
        assert_eq!(command_for("systemd\n"), "systemctl reboot");
        assert_eq!(command_for("  systemd  "), "systemctl reboot");
    }

    #[test]
    fn nazwa_pid1_jest_dopasowana_dokladnie() {
        // Podłańcuchy ani inna wielkość liter nie mogą wybrać złej komendy.
        assert_eq!(reboot_mechanism("trinitd"), RebootMechanism::Fallback);
        assert_eq!(reboot_mechanism("Systemd"), RebootMechanism::Fallback);
        assert_eq!(reboot_mechanism("systemd-udevd"), RebootMechanism::Fallback);
    }
}
