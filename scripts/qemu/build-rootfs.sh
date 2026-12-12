#!/usr/bin/env bash
# Buduje rootfs testowy i obraz ext4 do QEMU (etap 6, faza A z AGENTS.md).
#
# Użycie:  scripts/qemu/build-rootfs.sh
#
# Wymaga sudo (pacstrap + instalowanie plików do rootfs). Obraz powstaje
# przez `mkfs.ext4 -d` — bez montowania czegokolwiek na hoście.
# Wynik:    build/vm/plateos.img  (do bootowania przez scripts/qemu/run.sh)

set -euo pipefail
cd "$(dirname "$0")/../.."

ROOT="build/root"
IMG="build/vm/plateos.img"
mkdir -p build/vm

# --- binarki Trinita (release) ---
echo "== Buduję Trinita (release) =="
cargo build --release -q --manifest-path trinit/Cargo.toml -p trinit -p trinitd -p trictl
rustc -O scripts/qemu/poweroff-after.rs -o build/poweroff-after

# --- rootfs przez pacstrap (tylko raz; istnienie katalogu = gotowe) ---
mkdir -p "$ROOT"
if [ ! -d "$ROOT/usr/lib" ]; then
    echo "== pacstrap: base + linux -> $ROOT (wymaga sudo, może potrwać) =="
    sudo pacstrap -c -G -M "$ROOT" base linux
else
    echo "== rootfs już istnieje ($ROOT) — pomijam pacstrap =="
fi

# --- nasze binarki i usługi smoke do rootfs ---
echo "== Instaluję binarki Trinita do rootfs =="
sudo install -Dm755 trinit/target/release/trinit   "$ROOT/usr/bin/trinit"
sudo install -Dm755 trinit/target/release/trinitd  "$ROOT/usr/bin/trinitd"
sudo install -Dm755 trinit/target/release/trictl   "$ROOT/usr/bin/trictl"
sudo install -Dm755 build/poweroff-after           "$ROOT/usr/bin/poweroff-after"
sudo install -Dm755 scripts/qemu/services/*.toml   -t "$ROOT/usr/lib/plateos/services/"
# QEMU (jako zwykły użytkownik) musi móc wczytać jądro i initramfs.
sudo chmod 644 "$ROOT/boot/initramfs-linux.img" "$ROOT/boot/vmlinuz-linux"

# Smoke-test: SMOKE_SIGNAL=USR1 zamienia poweroff-demo na reboot-demo.
if [ "${SMOKE_SIGNAL:-TERM}" = "USR1" ]; then
    sudo sed -i 's|poweroff-after 20|poweroff-after 20 USR1|' \
        "$ROOT/usr/lib/plateos/services/poweroff-demo.toml"
fi

# Initramfs na hookach udev zamiast systemd: bez journald/daemonów systemd
# switch-root jest wyraźnie szybszy (pomiar etapu 6: ~2,7 s z hookami
# systemd). virtio_blk/virtio_pci/ext4 są wbudowane w jądro Archa
# (modules.builtin), więc MODULES zostają puste, a autodetect/kms też
# pomijamy — obraz testowy bootuje tylko po konsoli szeregowej.
if ! grep -q "^HOOKS=(base udev" "$ROOT/etc/mkinitcpio.conf"; then
    echo "== Przebudowuję initramfs na hookach udev =="
    sudo sed -i 's/^HOOKS=.*/HOOKS=(base udev microcode modconf keyboard keymap consolefont block filesystems fsck)/' \
        "$ROOT/etc/mkinitcpio.conf"
    # Ostrzeżenia o firmware dla obcych GPU są nieszkodliwe; weryfikujemy
    # wynik po obecności udevd w obrazie.
    sudo systemd-nspawn -D "$ROOT" mkinitcpio -p linux || true
    sudo chmod 644 "$ROOT/boot/initramfs-linux.img" "$ROOT/boot/vmlinuz-linux"
    if ! sudo lsinitcpio "$ROOT/boot/initramfs-linux.img" | grep -q "systemd-udevd"; then
        echo "BŁĄD: initramfs bez udevd — budowanie nieudane" >&2
        exit 1
    fi
fi

# --- obraz ext4 prosto z katalogu (bez montowania) ---
SIZE_MB=$(( $(sudo du -sm --apparent-size "$ROOT" | cut -f1) + 384 ))
echo "== Obraz $IMG (${SIZE_MB} MB) =="
truncate -s "${SIZE_MB}M" "$IMG"
sudo mkfs.ext4 -q -F -d "$ROOT" "$IMG"

echo "Gotowe: $IMG"
echo "Uruchomienie: scripts/qemu/run.sh"
