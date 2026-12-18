#!/usr/bin/env bash
# Boot obrazu btrfs z dysku przez UEFI (OVMF/edk2) albo po staremu -kernel.
#
# Użycie:
#   scripts/qemu/run-btrfs-disk.sh [opcje]
#
#   --disk              boot z dysku: OVMF + wirtualny dysk, BEZ -kernel/
#                       -initrd/-append (domyślnie; bootloader z ESP)
#   --kernel            dotychczasowy workflow: -kernel/-initrd/-append
#   --img PLIK          obraz dysku (domyślnie build/vm/root-btrfs-disk.img)
#   --kernel-dir DIR    katalog jądra/initramfs trybu --kernel
#                       (domyślnie build/vm/btrfs-boot)
#   --append "CMDLINE"  cmdline trybu --kernel (domyślnie z boot-info.txt)
#   --timeout SEK       limit czasu QEMU (domyślnie 300)
#   --serial PLIK       log konsoli szeregowej (domyślnie
#                       build/vm/serial-<disk|kernel>.log)
#   --stdio             konsola szeregowa na stdio zamiast do pliku
#   --name NAZWA        nazwa przebiegu (gniazdo monitora, log)
#   --kill-at WZORZEC   zabij QEMU (-9) gdy w logu serial pojawi się WZORZEC
#                       (ERE; symulacja power-off w punkcie commitu - 4e)
#
# Tryb --disk wymaga OVMF z /usr/share/edk2/x64/ (OVMF_CODE.4m.fd +
# OVMF_VARS.4m.fd). OVMF_VARS jest kopiowany per przebieg (zmiany NVRAM
# nie przeciekają między przebiegami).
set -euo pipefail
cd "$(dirname "$0")/../.."

MODE=disk
IMG=build/vm/root-btrfs-disk.img
KERNEL_DIR=build/vm/btrfs-boot
APPEND=""
TIMEOUT=300
SERIAL=""
STDIO=0
NAME="disk"
KILL_AT=""
OVMF_CODE=/usr/share/edk2/x64/OVMF_CODE.4m.fd
OVMF_VARS_SRC=/usr/share/edk2/x64/OVMF_VARS.4m.fd

while [ $# -gt 0 ]; do
    case "$1" in
        --disk) MODE=disk ;;
        --kernel) MODE=kernel ;;
        --img) IMG="$2"; shift ;;
        --kernel-dir) KERNEL_DIR="$2"; shift ;;
        --append) APPEND="$2"; shift ;;
        --timeout) TIMEOUT="$2"; shift ;;
        --serial) SERIAL="$2"; shift ;;
        --stdio) STDIO=1 ;;
        --name) NAME="$2"; shift ;;
        --kill-at) KILL_AT="$2"; shift ;;
        -h|--help) sed -n '2,25p' "$0"; exit 0 ;;
        *) echo "nieznana opcja: $1" >&2; exit 2 ;;
    esac
    shift
done

mkdir -p build/vm
SERIAL="${SERIAL:-build/vm/serial-$NAME.log}"
MON="build/vm/monitor-$NAME.sock"
rm -f "$MON"

QEMU=(qemu-system-x86_64 -enable-kvm -cpu host -m 2048 -smp 2
      -display none
      -nic user,model=e1000
      -no-reboot)

if [ "$STDIO" = "1" ]; then
    QEMU+=(-serial mon:stdio)
else
    QEMU+=(-serial "file:$SERIAL")
fi
QEMU+=(-monitor "unix:$MON,server,nowait")

if [ "$MODE" = "disk" ]; then
    [ -f "$IMG" ] || { echo "brak obrazu: $IMG" >&2; exit 1; }
    for f in "$OVMF_CODE" "$OVMF_VARS_SRC"; do
        [ -f "$f" ] || { echo "brak OVMF: $f" >&2; exit 1; }
    done
    VARS="build/vm/OVMF_VARS-$NAME.fd"
    cp "$OVMF_VARS_SRC" "$VARS"
    QEMU+=(
        -drive "if=pflash,format=raw,readonly=on,file=$OVMF_CODE"
        -drive "if=pflash,format=raw,file=$VARS"
        -drive "file=$IMG,if=virtio,format=raw"
    )
    echo "== Boot z dysku (OVMF): $IMG =="
else
    KERNEL="$KERNEL_DIR/vmlinuz-linux-zen"
    INITRD="$KERNEL_DIR/initramfs-linux-zen.img"
    for f in "$KERNEL" "$INITRD"; do
        [ -f "$f" ] || { echo "brak pliku: $f" >&2; exit 1; }
    done
    if [ -z "$APPEND" ] && [ -f "$KERNEL_DIR/boot-info.txt" ]; then
        APPEND=$(sed -n 's/^CMDLINE_NORMAL=//p' "$KERNEL_DIR/boot-info.txt" | head -1)
    fi
    [ -n "$APPEND" ] || { echo "tryb --kernel wymaga --append lub boot-info.txt" >&2; exit 1; }
    QEMU+=(-kernel "$KERNEL" -initrd "$INITRD" -append "$APPEND"
           -drive "file=$IMG,if=virtio,format=raw")
    echo "== Boot -kernel: $KERNEL =="
fi
echo "== QEMU: ${QEMU[*]} =="

"${QEMU[@]}" &
QPID=$!
rc=0
deadline=$((SECONDS + TIMEOUT))
while kill -0 "$QPID" 2>/dev/null; do
    if [ -n "$KILL_AT" ] && grep -aqE "$KILL_AT" "$SERIAL" 2>/dev/null; then
        echo "== kill -9 QEMU: wzorzec '$KILL_AT' w $SERIAL =="
        kill -9 "$QPID" 2>/dev/null || true
        rc=137
        break
    fi
    if [ "$SECONDS" -ge "$deadline" ]; then
        echo "== Timeout ${TIMEOUT}s - quit przez monitor =="
        python3 - "$MON" <<'PY' || true
import socket, sys
s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
s.connect(sys.argv[1])
s.sendall(b"quit\n")
s.close()
PY
        sleep 5
        kill -0 "$QPID" 2>/dev/null && kill -TERM "$QPID"
        rc=124
        break
    fi
    if [ -n "$KILL_AT" ]; then sleep 0.05; else sleep 1; fi
done
wait "$QPID" 2>/dev/null || true

echo "== QEMU zakończony (rc=$rc) =="
if [ "$STDIO" = "0" ]; then
    echo "== Kluczowe linie z $SERIAL =="
    grep -aE "BOOT VERIFY|cmdline:|efi:|fern\.test|rootflags=subvol|/ +btrfs|/home|/var/cache|/var/log|/tmp|/\.snapshots|/boot/efi|home:|TESTFILE|BdsDxe|GRUB|triboot|Triboot|Linux version" \
        "$SERIAL" | tail -60 || true
    if grep -aq "BOOT VERIFY END" "$SERIAL"; then
        echo "== BOOT VERIFY: marker obecny w serial.log =="
    else
        echo "== UWAGA: brak markera BOOT VERIFY END w serial.log =="
    fi
fi
exit "$rc"
