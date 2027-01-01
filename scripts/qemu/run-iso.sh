#!/usr/bin/env bash
# Uruchamia ISO Fern Linux w QEMU (etap 11).
#
# Użycie:  scripts/qemu/run-iso.sh [timeout-sekundy] [file|stdio]
#  - file (domyślnie): konsola szeregowa do build/vm/serial-iso.log,
#    grafika bez okna (EGL, a bez renderera VirtIO VGA).
#  - stdio: konsola szeregowa na terminalu hosta (Ctrl+A, C przełącza
#    monitor QEMU); okno graficzne z DISPLAY środowiska hosta.
# Dysk instalacyjny: build/vm/install.img (tworzony pusty 20G).

set -euo pipefail
cd "$(dirname "$0")/../.."

TIMEOUT="${1:-240}"
SERIAL_MODE="${2:-file}"
SERIAL="build/vm/serial-iso.log"
arch=${FERN_ARCH:-x86_64}
case "$arch" in
    x86_64) INSTALL_DISK="build/vm/install.img" ;;
    aarch64)
        INSTALL_DISK="build/vm/install-aarch64.img"
        SERIAL="build/vm/serial-aarch64.log"
        [[ -s "${FERN_ARM_EFI:-}" ]] || {
            echo "Ustaw FERN_ARM_EFI na ścieżkę do QEMU_EFI.fd dla AArch64." >&2
            exit 1
        }
        ;;
    *) echo "Nieobsługiwana architektura: $arch" >&2; exit 2 ;;
esac

ISO=${FERN_ISO:-$(ls -t build/vm/fern-linux-[0-9]*-"$arch".iso 2>/dev/null | head -1 || true)}
if [ -z "${ISO:-}" ]; then
    echo "brak ISO w build/vm — najpierw: scripts/qemu/build-iso.sh" >&2
    exit 1
fi

if [[ -L "$INSTALL_DISK" || ( -e "$INSTALL_DISK" && ! -f "$INSTALL_DISK" ) ]]; then
    echo "Nieprawidłowy plik obrazu: $INSTALL_DISK" >&2
    exit 1
fi
if [ ! -f "$INSTALL_DISK" ]; then
    echo "== Tworzę pusty dysk instalacyjny $INSTALL_DISK (20G) =="
    truncate -s 20G "$INSTALL_DISK"
fi

if [ "$SERIAL_MODE" = "stdio" ]; then
    SERIAL_ARGS=(-serial mon:stdio)
    DISPLAY_ARGS=(-vga virtio)
    echo "Bootuję ISO interaktywnie: $ISO (timeout ${TIMEOUT}s)..."
else
    SERIAL_ARGS=(-serial "file:$SERIAL" -monitor none)
    if [[ "$arch" == x86_64 && -r /dev/dri/renderD128 ]] && qemu-system-x86_64 -display help | grep -q '^egl-headless'; then
        DISPLAY_ARGS=(-display egl-headless -vga none -device virtio-vga-gl)
    else
        DISPLAY_ARGS=(-display none -vga virtio)
    fi
    echo "Bootuję ISO: $ISO (timeout ${TIMEOUT}s, log: $SERIAL)..."
fi

status=0
if [[ "$arch" == aarch64 ]]; then
    DISPLAY_ARGS=()
    if [[ "$SERIAL_MODE" != stdio ]]; then DISPLAY_ARGS=(-display none); fi
    timeout "$TIMEOUT" qemu-system-aarch64 \
        -machine virt -cpu max -accel tcg -smp 3 -m 2048 -bios "$FERN_ARM_EFI" \
        -device virtio-gpu-pci -device qemu-xhci -device usb-kbd -device usb-tablet \
        -drive "file=$ISO,media=cdrom,format=raw,if=none,id=cd,readonly=on" \
        -device virtio-scsi-pci -device scsi-cd,drive=cd,bootindex=1 \
        -drive "file=$INSTALL_DISK,if=virtio,format=raw" \
        "${SERIAL_ARGS[@]}" "${DISPLAY_ARGS[@]}" \
        -netdev user,id=lan -device virtio-net-pci,netdev=lan,romfile= -no-reboot || status=$?
else
    timeout "$TIMEOUT" qemu-system-x86_64 \
        -machine q35 -enable-kvm -cpu host -m 4096 \
        -cdrom "$ISO" -boot order=d \
        -drive "file=$INSTALL_DISK,if=virtio,format=raw" \
        "${SERIAL_ARGS[@]}" "${DISPLAY_ARGS[@]}" \
        -nic user,model=e1000 \
        -device intel-hda -device hda-duplex \
        -no-reboot || status=$?
fi
echo "QEMU zakończył się z kodem $status"
exit "$status"
