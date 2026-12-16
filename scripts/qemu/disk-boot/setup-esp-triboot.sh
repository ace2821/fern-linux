#!/usr/bin/env bash
# Instaluje Triboota na ESP obrazu btrfs (bramka 4b) i pisze konfigurację:
#   EFI/fern/tribootx64.efi + fallback EFI/BOOT/BOOTX64.EFI
#   EFI/fern/loader/loader.conf (default/timeout)
#   EFI/fern/entries/fern.conf (ESP-absolutne ścieżki linux/initrd)
# GRUB z EFI/BOOT zostaje zapisany jako BOOTX64.EFI.grub (można wrócić).
#
# Użycie: scripts/qemu/disk-boot/setup-esp-triboot.sh <obraz.img> [marker]
set -euo pipefail
cd "$(dirname "$0")/../../.."
IMG="${1:?podaj obraz dysku}"
MARKER="${2:-boot-disk-triboot}"
MNT=build/vm/esp-triboot
TOP=build/vm/esp-triboot-top
LOOP=""
cleanup() {
    # Podpowłoka: set +e nie może wyłączyć errexit w skrypcie głównym.
    ( set +e
    sudo umount -R "$MNT" 2>/dev/null
    sudo umount "$TOP" 2>/dev/null
    [ -n "$LOOP" ] && sudo losetup -d "$LOOP" 2>/dev/null
    true
    )
}
trap cleanup EXIT
cleanup
mkdir -p "$MNT" "$TOP"

LOOP=$(sudo losetup --find --show --partscan "$IMG")
echo "== Loop: $LOOP =="
sudo mount -o subvolid=5 "${LOOP}p2" "$TOP"
sudo mount "${LOOP}p1" "$MNT"
BTRFS_UUID=$(sudo blkid -s UUID -o value "${LOOP}p2")
ESP_UUID=$(sudo blkid -s UUID -o value "${LOOP}p1")
echo "== Triboot na ESP: ESP=$ESP_UUID btrfs=$BTRFS_UUID =="

# Źródło tribootx64.efi: system z obrazu ([fern]), w ostateczności pakiet.
TRIBOOT=""
if [ -f "$TOP/@/usr/share/triboot/tribootx64.efi" ]; then
    TRIBOOT="$TOP/@/usr/share/triboot/tribootx64.efi"
else
    PKG=$(ls build/pkgs/fern-linux-pkgs/triboot-*.pkg.tar.zst 2>/dev/null | head -1 || true)
    [ -n "$PKG" ] || { echo "BŁĄD: brak tribootx64.efi (ni system, ni pakiet)" >&2; exit 1; }
    rm -rf build/vm/triboot-extract
    mkdir -p build/vm/triboot-extract
    bsdtar -xf "$PKG" -C build/vm/triboot-extract usr/share/triboot/tribootx64.efi
    TRIBOOT="build/vm/triboot-extract/usr/share/triboot/tribootx64.efi"
fi

sudo mkdir -p "$MNT/EFI/fern/loader" "$MNT/EFI/fern/entries" \
    "$MNT/EFI/fern/boot" "$MNT/EFI/BOOT"
sudo install -m644 "$TRIBOOT" "$MNT/EFI/fern/tribootx64.efi"
if [ -f "$MNT/EFI/BOOT/BOOTX64.EFI" ] && ! sudo cmp -s "$TRIBOOT" "$MNT/EFI/BOOT/BOOTX64.EFI"; then
    sudo mv "$MNT/EFI/BOOT/BOOTX64.EFI" "$MNT/EFI/BOOT/BOOTX64.EFI.grub"
fi
sudo install -m644 "$TRIBOOT" "$MNT/EFI/BOOT/BOOTX64.EFI"

# Jądro/initramfs na ESP (entries używają ścieżek absolutnych).
sudo cp "$TOP/@/boot/vmlinuz-linux-zen" "$MNT/EFI/fern/boot/vmlinuz-linux-zen"
sudo cp "$TOP/@/boot/initramfs-linux-zen.img" "$MNT/EFI/fern/boot/initramfs-linux-zen.img"

# Uwaga: triboot (systemd-boot fork) faktycznie czyta konfigurację
# z korzenia ESP: \loader\loader.conf i \loader\entries\*.conf
# (src/boot/boot.c:1664 i 1758). Wpisujemy więc OBIE lokalizacje:
#   * ESP/loader/...        - rzeczywiście czytana przez binarkę,
#   * EFI/fern/loader/...   - układ zgodny z planem/fern-snap (na przyszłość).
for d in loader EFI/fern/loader; do
    sudo mkdir -p "$MNT/$d"
    sudo tee "$MNT/$d/loader.conf" >/dev/null <<'EOF'
default fern
timeout 3
EOF
done
ENTRY_BODY="title Fern Linux (Triboot, boot z dysku)
linux /EFI/fern/boot/vmlinuz-linux-zen
initrd /EFI/fern/boot/initramfs-linux-zen.img
options root=UUID=$BTRFS_UUID rootflags=subvol=@ rw console=tty0 console=ttyS0 init=/usr/bin/trinit fern.test=$MARKER"
for d in loader/entries EFI/fern/entries; do
    sudo mkdir -p "$MNT/$d"
    printf '%s\n' "$ENTRY_BODY" | sudo tee "$MNT/$d/fern.conf" >/dev/null
done
echo "== entries/fern.conf (ESP/loader/entries i EFI/fern/entries) =="
sudo cat "$MNT/loader/entries/fern.conf"
sudo sync
cleanup
trap - EXIT
echo "== gotowe =="
