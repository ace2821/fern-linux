#!/usr/bin/env bash
# Instaluje GRUB na ESP obrazu btrfs i konfiguruje boot z dysku (bramka 4a).
#
# Użycie: scripts/qemu/disk-boot/setup-esp-grub.sh <obraz.img> [marker]
#
# Uwaga: grub-install/grub-mkconfig potrzebują prawdziwych węzłów /dev
# (loopXpN) — dlatego chroot z bind /dev,/proc,/sys zamiast systemd-nspawn
# (nspawn ma własny minimalny /dev bez loopów i grub-probe pada).
set -euo pipefail
cd "$(dirname "$0")/../../.."
IMG="${1:?podaj obraz dysku}"
MARKER="${2:-boot-disk-grub}"
MNT=build/vm/esp-grub-mnt
LOOP=""
cleanup() {
    # Podpowłoka: set +e nie może wyłączyć errexit w skrypcie głównym.
    ( set +e
    sudo umount -R "$MNT" 2>/dev/null
    [ -n "$LOOP" ] && sudo losetup -d "$LOOP" 2>/dev/null
    true
    )
}
trap cleanup EXIT
cleanup
mkdir -p "$MNT"

LOOP=$(sudo losetup --find --show --partscan "$IMG")
echo "== Loop: $LOOP =="
sudo mount -o subvol=@ "${LOOP}p2" "$MNT"
# ESP montujemy tam, gdzie widzi ją chroot: /boot/efi.
sudo mount "${LOOP}p1" "$MNT/boot/efi"
BTRFS_UUID=$(sudo blkid -s UUID -o value "${LOOP}p2")
ESP_UUID=$(sudo blkid -s UUID -o value "${LOOP}p1")
echo "== GRUB na ESP: ESP=$ESP_UUID btrfs=$BTRFS_UUID marker=$MARKER =="

sudo tee "$MNT/etc/default/grub" >/dev/null <<EOF
GRUB_DEFAULT=0
GRUB_TIMEOUT=5
GRUB_DISTRIBUTOR="Fern Linux"
GRUB_CMDLINE_LINUX_DEFAULT="root=UUID=$BTRFS_UUID rootflags=subvol=@ rw console=tty0 console=ttyS0 init=/usr/bin/trinit fern.test=$MARKER"
GRUB_CMDLINE_LINUX=""
GRUB_PRELOAD_MODULES="btrfs part_gpt"
GRUB_TERMINAL="console serial"
GRUB_SERIAL_COMMAND="serial --speed=115200 --unit=0 --word=8 --parity=no --stop=1"
EOF

# 40_custom źródłuje fragment fern-snap (ścieżka na btrfs); musi istnieć.
sudo mkdir -p "$MNT/boot/grub.d"
if [ ! -e "$MNT/boot/grub.d/40_fern-snapshots" ]; then
    printf '# Fragment GRUBa migawek Triboot (generuje fern-snap).\n' \
        | sudo tee "$MNT/boot/grub.d/40_fern-snapshots" >/dev/null
fi
if ! sudo grep -q '^source /@/boot/grub.d/40_fern-snapshots' "$MNT/etc/grub.d/40_custom"; then
    printf 'search --no-floppy --fs-uuid --set=root %s\nsource /@/boot/grub.d/40_fern-snapshots\n' \
        "$BTRFS_UUID" | sudo tee -a "$MNT/etc/grub.d/40_custom" >/dev/null
fi

# Bind /dev,/proc,/sys - grub-probe kanonizuje /dev/loopXpN.
sudo mount --bind /dev "$MNT/dev"
sudo mount --bind /proc "$MNT/proc"
sudo mount --bind /sys "$MNT/sys"
chroot_run() {
    sudo chroot "$MNT" "$@"
}
chroot_run grub-install --target=x86_64-efi --efi-directory=/boot/efi \
    --bootloader-id=fern --no-nvram
# Fallback bez wpisu NVRAM (OVMF z czystym OVMF_VARS startuje stąd).
chroot_run grub-install --target=x86_64-efi --efi-directory=/boot/efi --removable
chroot_run grub-mkconfig -o /boot/grub/grub.cfg
sudo umount "$MNT/sys" "$MNT/proc" "$MNT/dev"

# GRUB z --removable ma prefix /EFI/BOOT, więc kopia grub.cfg musi tam być.
sudo cp "$MNT/boot/grub/grub.cfg" "$MNT/boot/efi/EFI/BOOT/grub.cfg"
echo "== grub.cfg (kluczowe linie) =="
sudo grep -nE "^menuentry|fern\.test|rootflags|^source|linux |initrd " \
    "$MNT/boot/grub/grub.cfg" | head -20 || true

# Usługa weryfikacyjna bramki (dowód bootu z dysku w gościu).
sudo install -Dm755 scripts/qemu/disk-boot/boot-verify.sh "$MNT/usr/bin/boot-verify.sh"
sudo install -Dm644 scripts/qemu/disk-boot/boot-verify.toml \
    "$MNT/usr/lib/fern/services/boot-verify.toml"

sudo sync
cleanup
trap - EXIT
echo "== GRUB gotowy =="
