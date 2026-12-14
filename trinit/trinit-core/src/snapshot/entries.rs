//! Generatory wpisów bootloadera dla migawki — czysty tekst.
//!
//! Obie funkcje zwracają gotowy tekst wpisu; zapis na dysk/ESP robi
//! executor. Format Triboot jest zgodny z systemd-boot (`.conf`:
//! `title`/`linux`/`initrd`/`options`) — zweryfikowano na klonie
//! `build/triboot-src` (gałąź `triboot`, `README-triboot.md`):
//! fork `ace2821/triboot` zmienia tylko branding, parsowanie wpisów
//! jest upstreamowe 1:1 (patrz `docs/triboot-rekon-triboot-format.md`).
//!
//! Wspólna zasada wyboru migawki: wpis niesie `rootflags=subvol=@snapshots/<id>`
//! (oraz `init=/usr/bin/trinit`), a właściwy subwolumin podstawia hook
//! initramfs po odczytaniu linii poleceń jądra.
//!
//! Różnica GRUB vs Triboot:
//! - GRUB czyta kernel z btrfs, więc wpis wskazuje kernel **wewnątrz**
//!   subwoluminu migawki (zero duplikacji),
//! - Triboot/systemd-boot kernela z btrfs nie czyta, więc executor musi
//!   wcześniej położyć kopie kernela i initramfs migawki na ESP
//!   i podać tu ich ścieżki z ESP.

use super::{invalid, SnapshotError, SnapshotMeta, SnapshotReason};

/// Nazwa argumentu ścieżki nie może być pusta ani zawierać spacji,
/// znaków sterujących albo cudzysłowów — wpis bootloadera nie ma quote'owania.
fn wymagaj_czystej_sciezki(wartosc: &str, nazwa_pola: &str) -> Result<(), SnapshotError> {
    let czysta = !wartosc.is_empty()
        && wartosc
            .chars()
            .all(|c| !c.is_whitespace() && !c.is_control() && c != '"' && c != '\'');
    if !czysta {
        return Err(invalid(format!(
            "{nazwa_pola} musi być niepustą ścieżką bez spacji i cudzysłowów, jest: `{wartosc}`"
        )));
    }
    Ok(())
}

/// Polskojęzyczna etykieta powodu migawki do tytułu wpisu.
fn etykieta_powod(reason: SnapshotReason) -> &'static str {
    match reason {
        SnapshotReason::PreUpdate => "przed aktualizacją",
        SnapshotReason::Manual => "ręczna",
        SnapshotReason::Install => "instalacja",
        SnapshotReason::PreInstall => "przed instalacją",
    }
}

/// Tytuł wpisu, ten sam dla obu bootloaderów.
fn tytul(snapshot: &SnapshotMeta) -> String {
    format!(
        "Fern Linux (migawka {} — {})",
        snapshot.id,
        etykieta_powod(snapshot.reason)
    )
}

/// Wpis GRUB (`menuentry`) dla migawki.
///
/// `kernel_path` i `initrd_path` to ścieżki **wewnątrz subwoluminu migawki**,
/// np. `/@snapshots/<id>/boot/vmlinuz-linux-zen`. Wpis niesie
/// `rootflags=subvol=@snapshots/<id>` i `init=/usr/bin/trinit`.
pub fn grub_menuentry(
    snapshot: &SnapshotMeta,
    root_uuid: &str,
    kernel_path: &str,
    initrd_path: Option<&str>,
) -> Result<String, SnapshotError> {
    snapshot.validate()?;
    wymagaj_czystej_sciezki(root_uuid, "UUID partycji systemowej (root=UUID=...)")?;

    let expected_prefix = format!("/{}/", snapshot.subvolume_path);
    if !kernel_path.starts_with(&expected_prefix) {
        return Err(invalid(format!(
            "ścieżka kernela GRUB musi leżeć w subwoluminie migawki \
             (powinna zaczynać się od `{expected_prefix}`), jest: `{kernel_path}`"
        )));
    }
    wymagaj_czystej_sciezki(kernel_path, "ścieżka kernela GRUB")?;
    if let Some(initrd) = initrd_path {
        if !initrd.starts_with(&expected_prefix) {
            return Err(invalid(format!(
                "ścieżka initrd GRUB musi leżeć w subwoluminie migawki \
                 (powinna zaczynać się od `{expected_prefix}`), jest: `{initrd}`"
            )));
        }
        wymagaj_czystej_sciezki(initrd, "ścieżka initrd GRUB")?;
    }

    let mut lines = vec![
        format!("menuentry '{}' {{", tytul(snapshot)),
        format!(
            "    linux {kernel_path} root=UUID={root_uuid} \
             rootflags=subvol={} ro init=/usr/bin/trinit",
            snapshot.subvolume_path
        ),
    ];
    if let Some(initrd) = initrd_path {
        lines.push(format!("    initrd {initrd}"));
    }
    lines.push("}".to_string());
    Ok(lines.join("\n") + "\n")
}

/// Wpis Triboot/systemd-boot (plik `.conf`) dla migawki.
///
/// `esp_kernel_path` i `esp_initrd_path` to ścieżki kopii kernela
/// i initramfs migawki **na ESP** (np. `/fern/<id>/vmlinuz-linux-zen`),
/// bo ten bootloader nie czyta kernela z btrfs. Wpis niesie
/// `rootflags=subvol=@snapshots/<id>` i `init=/usr/bin/trinit`.
pub fn triboot_entry(
    snapshot: &SnapshotMeta,
    root_uuid: &str,
    esp_kernel_path: &str,
    esp_initrd_path: &str,
) -> Result<String, SnapshotError> {
    snapshot.validate()?;
    wymagaj_czystej_sciezki(root_uuid, "UUID partycji systemowej (root=UUID=...)")?;
    wymagaj_czystej_sciezki(esp_kernel_path, "ścieżka kernela na ESP")?;
    wymagaj_czystej_sciezki(esp_initrd_path, "ścieżka initrd na ESP")?;
    if !esp_kernel_path.starts_with('/') {
        return Err(invalid(format!(
            "ścieżka kernela na ESP powinna zaczynać się od `/` (ścieżka na partycji ESP), \
             jest: `{esp_kernel_path}`"
        )));
    }
    if !esp_initrd_path.starts_with('/') {
        return Err(invalid(format!(
            "ścieżka initrd na ESP powinna zaczynać się od `/` (ścieżka na partycji ESP), \
             jest: `{esp_initrd_path}`"
        )));
    }

    Ok(format!(
        "title {}\n\
         linux {esp_kernel_path}\n\
         initrd {esp_initrd_path}\n\
         options root=UUID={root_uuid} rootflags=subvol={} ro init=/usr/bin/trinit\n",
        tytul(snapshot),
        snapshot.subvolume_path
    ))
}

#[cfg(test)]
mod tests {
    use super::super::model::subvolume_path_for;
    use super::*;
    use crate::snapshot::Bootloader;

    fn migawka(bootloader: Bootloader) -> SnapshotMeta {
        let id = "20261214-183000".to_string();
        SnapshotMeta {
            subvolume_path: subvolume_path_for(&id),
            id,
            created_at: "2026-12-14T18:30:00+01:00".to_string(),
            reason: SnapshotReason::PreUpdate,
            bootloader,
            kernel: "6.12.4-1-zen".to_string(),
            size_gib: 1.5,
            package_changes: Vec::new(),
        }
    }

    #[test]
    fn grub_ma_rootflags_i_trinit() {
        let meta = migawka(Bootloader::Grub);
        let wpis = match grub_menuentry(
            &meta,
            "1111-2222",
            "/@snapshots/20261214-183000/boot/vmlinuz-linux-zen",
            Some("/@snapshots/20261214-183000/boot/initramfs-linux-zen.img"),
        ) {
            Ok(wpis) => wpis,
            Err(error) => panic!("wpis GRUB powinien powstać: {error}"),
        };
        assert!(wpis.contains("menuentry"), "wpis:\n{wpis}");
        assert!(
            wpis.contains("rootflags=subvol=@snapshots/20261214-183000"),
            "wpis:\n{wpis}"
        );
        assert!(wpis.contains("init=/usr/bin/trinit"), "wpis:\n{wpis}");
        assert!(wpis.contains("root=UUID=1111-2222"), "wpis:\n{wpis}");
        assert!(
            wpis.contains("/@snapshots/20261214-183000/boot/vmlinuz-linux-zen"),
            "wpis:\n{wpis}"
        );
    }

    #[test]
    fn triboot_ma_rootflags_i_trinit() {
        let meta = migawka(Bootloader::Triboot);
        let wpis = match triboot_entry(
            &meta,
            "1111-2222",
            "/fern/20261214-183000/vmlinuz-linux-zen",
            "/fern/20261214-183000/initramfs-linux-zen.img",
        ) {
            Ok(wpis) => wpis,
            Err(error) => panic!("wpis Triboot powinien powstać: {error}"),
        };
        assert!(wpis.contains("title Fern Linux"), "wpis:\n{wpis}");
        assert!(
            wpis.contains("linux /fern/20261214-183000/vmlinuz-linux-zen"),
            "wpis:\n{wpis}"
        );
        assert!(
            wpis.contains("initrd /fern/20261214-183000/initramfs-linux-zen.img"),
            "wpis:\n{wpis}"
        );
        assert!(
            wpis.contains("rootflags=subvol=@snapshots/20261214-183000"),
            "wpis:\n{wpis}"
        );
        assert!(wpis.contains("init=/usr/bin/trinit"), "wpis:\n{wpis}");
        assert!(wpis.contains("root=UUID=1111-2222"), "wpis:\n{wpis}");
    }

    #[test]
    fn grub_odrzuca_kernel_spoza_migawki() {
        let meta = migawka(Bootloader::Grub);
        let wynik = grub_menuentry(&meta, "1111-2222", "/boot/vmlinuz-linux-zen", None);
        assert!(wynik.is_err());
        let message = match wynik {
            Ok(wpis) => panic!("oczekiwano błędu, a jest wpis:\n{wpis}"),
            Err(error) => error.to_string(),
        };
        assert!(message.contains("@snapshots"), "komunikat: {message}");
    }

    #[test]
    fn zly_uuid_to_blad() {
        let meta = migawka(Bootloader::Triboot);
        let wynik = triboot_entry(&meta, "", "/fern/x/vmlinuz", "/fern/x/initrd.img");
        assert!(wynik.is_err());
        let wynik = triboot_entry(
            &meta,
            "UUID ze spacją",
            "/fern/x/vmlinuz",
            "/fern/x/initrd.img",
        );
        assert!(wynik.is_err());
    }
}
