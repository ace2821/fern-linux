#!/usr/bin/env bash
# Uruchamia ISO Fern Linux w QEMU (etap 11).
#
# Użycie:  scripts/qemu/run-iso.sh [timeout-sekundy] [file|stdio]
#  - file (domyślnie): konsola szeregowa do build/vm/serial-iso.log,
#    grafika przez egl-headless + virtio-vga-gl.
#  - stdio: konsola szeregowa na terminalu hosta (Ctrl+A, C przełącza
#    monitor QEMU); okno graficzne z DISPLAY środowiska hosta.
# Dysk instalacyjny: build/vm/install.img (tworzony pusty 20G).

set -euo pipefail
cd "$(dirname "$0")/../.."

TIMEOUT="${1:-240}"
SERIAL_MODE="${2:-file}"
SERIAL="build/vm/serial-iso.log"

ISO=$(ls -t build/vm/fern-linux-*-x86_64.iso 2>/dev/null | head -1 || true)
if [ -z "${ISO:-}" ]; then
    echo "brak ISO w build/vm — najpierw: scripts/qemu/build-iso.sh" >&2
    exit 1
fi

INSTALL_DISK="build/vm/install.img"
if [ ! -f "$INSTALL_DISK" ]; then
    echo "== Tworzę pusty dysk instalacyjny $INSTALL_DISK (20G) =="
    truncate -s 20G "$INSTALL_DISK"
fi

if [ "$SERIAL_MODE" = "stdio" ]; then
    SERIAL_ARGS=(-serial mon:stdio)
    DISPLAY_ARGS=()
    echo "Bootuję ISO interaktywnie: $ISO (timeout ${TIMEOUT}s)..."
else
    SERIAL_ARGS=(-serial "file:$SERIAL" -monitor none)
    DISPLAY_ARGS=(-display egl-headless -device virtio-vga-gl)
    echo "Bootuję ISO: $ISO (timeout ${TIMEOUT}s, log: $SERIAL)..."
fi

timeout "$TIMEOUT" qemu-system-x86_64 \
    -enable-kvm -cpu host -m 4096 \
    -cdrom "$ISO" -boot order=d \
    -drive "file=$INSTALL_DISK,if=virtio,format=raw" \
    "${SERIAL_ARGS[@]}" "${DISPLAY_ARGS[@]}" \
    -nic user,model=e1000 \
    -device intel-hda -device hda-duplex \
    -no-reboot
status=$?
echo "QEMU zakończył się z kodem $status"
exit "$status"
