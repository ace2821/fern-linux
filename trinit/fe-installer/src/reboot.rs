//! Zakończenie instalacji (12b): sync, odmontowanie celu i (opcjonalnie)
//! restart. Zasada twarda: NIGDY reboot w połowie kroków dyskowych ani po
//! błędzie — restart tylko po pełnym sukcesie i odmontowaniu.

use std::process::Command;

use crate::installer_backend::{run, Ctx, InstallPlan, Result};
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

/// Restart maszyny (po instalacji, wywoływany też przyciskiem GUI).
pub fn request_reboot() -> Result<()> {
    let status = Command::new("reboot").status().map_err(|error| {
        crate::installer_backend::BackendError::new(format!(
            "nie udało się uruchomić reboot: {error}"
        ))
    })?;
    if !status.success() {
        return Err(crate::installer_backend::BackendError::new(format!(
            "reboot zakończył się kodem {:?}",
            status.code()
        )));
    }
    Ok(())
}
