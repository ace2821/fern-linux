#!/usr/bin/env bash
# Uruchamia Fern Linux w QEMU (etap 6, faza A: bez bootloadera, init= z cmdline).
#
# Użycie:  scripts/qemu/run.sh [timeout-sekundy]
# Log z konsoli gościa trafia do build/vm/serial.log.
# Usługa poweroff-demo wysyła SIGTERM do PID 1 po 20 s od startu usług,
# więc maszyna powinna się wyłączyć sama (QEMU kończy działanie).

set -euo pipefail
cd "$(dirname "$0")/../.."

TIMEOUT="${1:-180}"
IMG="build/vm/fern-linux.img"
KERNEL="build/root/boot/vmlinuz-linux"
INITRD="build/root/boot/initramfs-linux.img"
SERIAL="build/vm/serial.log"

for f in "$IMG" "$KERNEL" "$INITRD"; do
    if [ ! -f "$f" ]; then
        echo "brak pliku: $f — najpierw zbuduj obraz: scripts/qemu/build-rootfs.sh" >&2
        exit 1
    fi
done

echo "Bootuję QEMU (timeout ${TIMEOUT}s, log: $SERIAL)..."
timeout "$TIMEOUT" qemu-system-x86_64 \
    -enable-kvm -cpu host -m 2048 \
    -drive "file=$IMG,if=virtio,format=raw" \
    -kernel "$KERNEL" \
    -initrd "$INITRD" \
    -append "root=/dev/vda rw console=ttyS0 loglevel=7 init=/usr/bin/trinit" \
    -display none -serial "file:$SERIAL" -monitor none \
    -no-reboot
status=$?
echo "QEMU zakończył się z kodem $status"
exit "$status"
