#!/usr/bin/env bash
# Uruchamia Fern Linux w QEMU (etap 6, faza A: bez bootloadera, init= z cmdline).
#
# Użycie:  scripts/qemu/run.sh [timeout-sekundy] [file|stdio]
#  - file (domyślnie): log z konsoli gościa trafia do build/vm/serial.log,
#    a usługa poweroff-demo wyłącza maszynę po 20 s od startu usług.
#  - stdio: konsola szeregowa na terminalu hosta (Ctrl+A, C przełącza
#    monitor QEMU) — gość loguje się automatycznie (agetty autologin),
#    można wpisywać komendy, np. `trictl status`.

set -euo pipefail
cd "$(dirname "$0")/../.."

TIMEOUT="${1:-180}"
SERIAL_MODE="${2:-file}"
IMG="build/vm/fern-linux.img"
KERNEL="build/root/boot/vmlinuz-linux-zen"
INITRD="build/root/boot/initramfs-linux-zen.img"
SERIAL="build/vm/serial.log"

for f in "$IMG" "$KERNEL" "$INITRD"; do
    if [ ! -f "$f" ]; then
        echo "brak pliku: $f — najpierw zbuduj obraz: scripts/qemu/build-rootfs.sh" >&2
        exit 1
    fi
done

if [ "$SERIAL_MODE" = "stdio" ]; then
    SERIAL_ARGS=(-serial mon:stdio)
    echo "Bootuję QEMU interaktywnie (timeout ${TIMEOUT}s, konsola na stdio)..."
else
    SERIAL_ARGS=(-serial "file:$SERIAL" -monitor none)
    echo "Bootuję QEMU (timeout ${TIMEOUT}s, log: $SERIAL)..."
fi
timeout "$TIMEOUT" qemu-system-x86_64 \
    -enable-kvm -cpu host -m 2048 \
    -drive "file=$IMG,if=virtio,format=raw" \
    -kernel "$KERNEL" \
    -initrd "$INITRD" \
    -append "root=/dev/vda rw console=ttyS0 loglevel=7 init=/usr/bin/trinit" \
    -display none "${SERIAL_ARGS[@]}" \
    -nic user,model=e1000 \
    -device intel-hda -device hda-duplex \
    -no-reboot
status=$?
echo "QEMU zakończył się z kodem $status"
exit "$status"
