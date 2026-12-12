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

# Initramfs z pacstrapa wystarcza: virtio_blk i virtio_pci są wbudowane
# w jądro Archa (sprawdzone w modules.builtin rootfs), więc osobne
# budowanie mkinitcpio nie jest potrzebne.

# --- obraz ext4 prosto z katalogu (bez montowania) ---
SIZE_MB=$(( $(sudo du -sm --apparent-size "$ROOT" | cut -f1) + 384 ))
echo "== Obraz $IMG (${SIZE_MB} MB) =="
truncate -s "${SIZE_MB}M" "$IMG"
sudo mkfs.ext4 -q -F -d "$ROOT" "$IMG"

echo "Gotowe: $IMG"
echo "Uruchomienie: scripts/qemu/run.sh"
