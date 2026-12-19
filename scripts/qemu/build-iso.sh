#!/usr/bin/env bash
# Buduje ISO Fern Linux (etap 11) z profilu iso/ przez mkarchiso.
#
# Użycie:  scripts/qemu/build-iso.sh
# Wynik:   build/vm/fern-linux-*-x86_64.iso
# Uwaga:   mkarchiso działa przez sudo (pacstrap airootfs-a). Profil jest
# kopiowany do build/iso-profile i tam uzupełniany o artefakty buildu
# (binarki Trinita, pakiet Calamares z AUR — build/calamares-root,
# usługi i konfiguracje z repo), więc repo iso/ zostaje czyste.

set -euo pipefail
cd "$(dirname "$0")/../.."

WORK="build/iso-profile"
OUT="build/vm"
mkdir -p "$OUT"

echo "== Przygotowuję kopię profilu ISO =="
sudo rm -rf "$WORK" build/iso-work
cp -a iso "$WORK"

AIROOTFS="$WORK/airootfs"
# Trinit NIE jest już kopiowany ręcznie: mkarchiso pobiera go jako
# pakiet `trinit` z repozytorium [fern] (iso/pacman.conf +
# iso/packages.x86_64). Nowe wersje: ./scripts/publish-pkgs.sh
echo "== Artefakty do airootfs =="

# Usługi systemowe + getty smoke (konsola szeregowa w ISO do diagnostyki).
sudo install -d "$AIROOTFS/usr/lib/fern/services"
for f in services/system/*.toml; do
    # greetd w ISO nie startuje: sesję live prowadzi agetty+autologin
    # (initial_session greetd blokuje labwc na seacie — patrz decyzje).
    [ "$(basename "$f")" = "greetd.toml" ] && continue
    sudo install -Dm644 "$f" "$AIROOTFS/usr/lib/fern/services/$(basename "$f")"
done
sudo install -Dm644 scripts/qemu/services/getty.toml "$AIROOTFS/usr/lib/fern/services/getty.toml"
sudo install -Dm644 scripts/qemu/services/getty-tty1.toml "$AIROOTFS/usr/lib/fern/services/getty-tty1.toml"
sudo install -Dm644 scripts/qemu/services/getty-tty2.toml "$AIROOTFS/usr/lib/fern/services/getty-tty2.toml"

# Pliki dla customize_airootfs.sh (użytkownik live, konfiguracje pulpitu).
FF="$AIROOTFS/root/fern-files"
sudo install -d "$FF/services-system" "$FF/services-user" \
    "$FF/desktop/labwc" "$FF/desktop/waybar" "$FF/desktop/fuzzel" \
    "$FF/desktop/greetd" "$FF/branding"
sudo cp -a services/system/. "$FF/services-system/"
# Sesja live (12a): Cage+FE Installer zamiast labwc — pomijamy labwc.toml.
# (waybar/swaybg jechały z autostartu labwc, więc też znikają z live.)
for f in services/user/*.toml; do
    [ "$(basename "$f")" = "labwc.toml" ] && continue
    sudo install -Dm644 "$f" "$FF/services-user/$(basename "$f")"
done
sudo install -Dm644 desktop/labwc/rc.xml "$FF/desktop/labwc/rc.xml"
sudo install -Dm644 desktop/labwc/autostart-live "$FF/desktop/labwc/autostart-live"
sudo install -Dm644 desktop/waybar/config.jsonc "$FF/desktop/waybar/config.jsonc"
sudo install -Dm644 desktop/waybar/style.css "$FF/desktop/waybar/style.css"
sudo install -Dm644 desktop/fuzzel/fuzzel.ini "$FF/desktop/fuzzel/fuzzel.ini"
sudo install -Dm644 desktop/gtk3-settings.ini "$FF/desktop/gtk3-settings.ini"
sudo install -Dm644 branding/tapety/wallhaven-j3515p.jpg "$FF/branding/wallpaper.jpg"
# Motyw SDDM Fern: dostępny w systemie (używany dopiero, gdy SDDM jest greeterem).
sudo install -d "$AIROOTFS/usr/share/sddm/themes"
sudo cp -a desktop/sddm/fern "$AIROOTFS/usr/share/sddm/themes/fern"

# Szkielet domu użytkownika docelowego: customize_airootfs.sh kopiuje to
# drzewo do /etc/skel squashfs, a FE Installer zakłada konto poleceniem
# `useradd -m` — bez ~/.config/fern/services sesja greetd (`trinit --user`)
# pada przy wczytywaniu usług użytkownika (ENOENT, zweryfikowane w QEMU).
# Kiosk live (fe-installer.toml) NIE jedzie na cel — jest tylko w live home.
sudo install -d "$FF/skel/.config/fern/services" \
    "$FF/skel/.config/labwc" "$FF/skel/.config/waybar" \
    "$FF/skel/.config/fuzzel" "$FF/skel/.config/gtk-3.0" \
    "$FF/skel/.config/gtk-4.0" "$FF/skel/.config/fastfetch"
for f in services/user/*.toml; do
    [ "$(basename "$f")" = "fe-installer.toml" ] && continue
    sudo install -Dm644 "$f" "$FF/skel/.config/fern/services/$(basename "$f")"
done
sudo install -Dm644 desktop/labwc/rc.xml "$FF/skel/.config/labwc/rc.xml"
sudo install -Dm644 desktop/labwc/autostart "$FF/skel/.config/labwc/autostart"
sudo install -Dm644 desktop/waybar/config.jsonc "$FF/skel/.config/waybar/config.jsonc"
sudo install -Dm644 desktop/waybar/style.css "$FF/skel/.config/waybar/style.css"
sudo install -Dm644 desktop/fuzzel/fuzzel.ini "$FF/skel/.config/fuzzel/fuzzel.ini"
sudo install -Dm644 desktop/gtk3-settings.ini "$FF/skel/.config/gtk-3.0/settings.ini"
sudo install -Dm644 desktop/gtk3-settings.ini "$FF/skel/.config/gtk-4.0/settings.ini"
sudo install -Dm644 desktop/fastfetch/config.jsonc "$FF/skel/.config/fastfetch/config.jsonc"
sudo install -Dm644 branding/tapety/wallhaven-j3515p.jpg "$FF/skel/.config/fern/wallpaper.jpg"
# PAM sesji greeterze greetd: bez /etc/pam.d/greetd-greeter PAM wpada
# w /etc/pam.d/other (pam_deny) — patrz pułapka 18 w AGENTS.md. Obrazy
# testowe (build-rootfs*.sh) ten plik instalują; cel ISO go nie miał.
sudo install -Dm644 desktop/greetd/pam.d-greetd-greeter "$FF/desktop/greetd/pam.d-greetd-greeter"

# Pakiet Calamares (build z AUR w build/calamares-root — patrz decyzje).
sudo install -d "$AIROOTFS/root/packages"
if ls build/calamares-root/build/calamares-[0-9]*.pkg.tar.zst >/dev/null 2>&1; then
    sudo cp build/calamares-root/build/calamares-[0-9]*.pkg.tar.zst "$AIROOTFS/root/packages/"
else
    echo "UWAGA: brak zbudowanego Calamaresa (build/calamares-root/build/) — ISO bez instalatora" >&2
fi

# Logo Plymouth (zmniejszone z branding/FernLinux-Plymouth.png).
python3 - <<'PYEOF'
from PIL import Image
logo = Image.open("branding/FernLinux-Plymouth.png").convert("RGBA")
logo.thumbnail((480, 120))
logo.save("build/iso-profile/airootfs/usr/share/plymouth/themes/fern/fern-logo.png")
print("== fern-logo.png (Plymouth):", logo.size)
PYEOF
sudo chown -R "$(id -u):$(id -g)" "$AIROOTFS/usr/share/plymouth/themes/fern"

# MODULES initramfsa wg modules.builtin jądra z rootfs-a testowego
# (ta sama logika kandydatów co w build-rootfs.sh).
BUILTIN_FILE=$(echo build/root/usr/lib/modules/*/modules.builtin | awk '{print $1}')
if [ -f "$BUILTIN_FILE" ]; then
    NEED=""
    for spec in \
        "virtio_blk:kernel/drivers/block/virtio_blk.ko" \
        "virtio_pci:kernel/drivers/virtio/virtio_pci.ko" \
        "virtio_net:kernel/drivers/net/virtio_net.ko" \
        "virtio_scsi:kernel/drivers/scsi/virtio_scsi.ko" \
        "ahci:kernel/drivers/ata/ahci.ko" \
        "nvme:kernel/drivers/nvme/host/nvme.ko" \
        "e1000:kernel/drivers/net/ethernet/intel/e1000/e1000.ko" \
        "e1000e:kernel/drivers/net/ethernet/intel/e1000e/e1000e.ko" \
        "r8169:kernel/drivers/net/ethernet/realtek/r8169.ko" \
        "ext4:kernel/fs/ext4/ext4.ko"
    do
        module="${spec%%:*}"; path="${spec#*:}"
        grep -qx "$path" "$BUILTIN_FILE" || NEED="$NEED $module"
    done
    sed -i "s|^MODULES=.*|MODULES=($NEED)|" "$AIROOTFS/etc/mkinitcpio.conf"
    echo "== MODULES initramfsa ISO:$NEED =="
fi

echo "== mkarchiso (sudo) =="
grep -q '^arch=' "$WORK/profiledef.sh" || sed -i 's/^install_dir=.*/&\narch="x86_64"/' "$WORK/profiledef.sh"
sudo setarch x86_64 mkarchiso -v -w build/iso-work -o "$OUT" "$WORK"

# Limit rozmiaru ISO: max 2,7 GB (wymóg właściciela).
ISO_FILE=$(ls -t "$OUT"/fern-linux-*-x86_64.iso 2>/dev/null | head -1 || true)
if [ -n "${ISO_FILE:-}" ]; then
    ISO_SIZE=$(stat -c %s "$ISO_FILE")
    echo "Rozmiar ISO: $ISO_SIZE B (limit 2700000000 B)"
    if [ "$ISO_SIZE" -gt 2700000000 ]; then
        echo "BŁĄD: ISO przekracza limit 2,7 GB" >&2
        exit 1
    fi
fi

echo "Gotowe: $OUT"
ls -lh "$OUT"/fern-linux-*-x86_64.iso 2>/dev/null || true
