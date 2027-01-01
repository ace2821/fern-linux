#!/usr/bin/env bash
# Buduje rootfs testowy i obraz ext4 do QEMU (etap 6, faza A z AGENTS.md).
#
# Użycie:  scripts/qemu/build-rootfs.sh
#
# Wymaga sudo (pacstrap + instalowanie plików do rootfs). Obraz powstaje
# przez `mkfs.ext4 -d` — bez montowania czegokolwiek na hoście.
# Wynik:    build/vm/fern-linux.img  (do bootowania przez scripts/qemu/run.sh)

set -euo pipefail
cd "$(dirname "$0")/../.."

ROOT="build/root"
IMG="build/vm/fern-linux.img"
mkdir -p build/vm

# --- poweroff-after (smoke) ---
rustc -O scripts/qemu/poweroff-after.rs -o build/poweroff-after

# --- rootfs przez pacstrap (tylko raz; istnienie katalogu = gotowe) ---
EXTRA_PKGS=(dbus networkmanager bluez greetd greetd-tuigreet labwc waybar firefox nemo swaylock playerctl brightnessctl inter-font ttf-jetbrains-mono-nerd papirus-icon-theme grim slurp wl-clipboard seatd fuzzel foot xorg-xwayland fbgrab pipewire pipewire-pulse wireplumber adwaita-icon-theme ttf-dejavu swaybg fastfetch plymouth pfetch-rs strace sudo which)
mkdir -p "$ROOT"
if [ ! -d "$ROOT/usr/lib" ]; then
    echo "== pacstrap: base + linux-zen + pakiety usług -> $ROOT (sudo, może potrwać) =="
    sudo pacstrap -c -G -M "$ROOT" base linux-zen "${EXTRA_PKGS[@]}"
elif [ ! -x "$ROOT/usr/bin/NetworkManager" ] || [ ! -x "$ROOT/usr/bin/greetd" ] || [ ! -x "$ROOT/usr/bin/labwc" ] || [ ! -x "$ROOT/usr/bin/Xwayland" ] || [ ! -x "$ROOT/usr/bin/fbgrab" ] || [ ! -x "$ROOT/usr/bin/sudo" ] || [ ! -x "$ROOT/usr/bin/which" ] || [ ! -x "$ROOT/usr/bin/pipewire" ] || [ ! -x "$ROOT/usr/bin/wireplumber" ] || [ ! -x "$ROOT/usr/bin/swaybg" ] || [ ! -d "$ROOT/usr/share/icons/Adwaita" ] || [ ! -x "$ROOT/usr/bin/fastfetch" ]; then
    echo "== Dosztukowuję brakujące pakiety usług (${EXTRA_PKGS[*]}) =="
    sudo pacman -S --root "$ROOT" --noconfirm --needed "${EXTRA_PKGS[@]}"
    # pacman w trybie --root pomija sysusers (brak /proc) — konta systemowe
    # (użytkownik dbus itd.) zakładamy jawnie w kontenerze narzędzia.
    sudo systemd-nspawn -D "$ROOT" systemd-sysusers || true
else
    echo "== rootfs już istnieje ($ROOT) — pomijam pacstrap =="
fi

# --- Trinit z repozytorium [fern] (nie ręczna kopia binarek) ---
# Nowe wersje publikujemy: ./scripts/publish-pkgs.sh
echo "== Instaluję Trinita z repo [fern] =="
# Legacy: ręcznie kopiowane binarki (przed repo [fern]) kolidują z pakietem.
if ! sudo pacman -Qq --root "$ROOT" trinit >/dev/null 2>&1; then
    sudo rm -f "$ROOT/usr/bin/trinit" "$ROOT/usr/bin/trinitd" "$ROOT/usr/bin/trictl"
fi
sudo pacman --config iso/pacman.conf --root "$ROOT" -Sy --noconfirm --needed trinit
sudo install -Dm644 iso/pacman.conf "$ROOT/etc/pacman.conf"

# --- nasze usługi smoke do rootfs ---
sudo install -Dm755 build/poweroff-after           "$ROOT/usr/bin/poweroff-after"
# Usługi systemowe Fern Linux (dbus, NetworkManager, Bluetooth...)
sudo install -Dm644 services/system/*.toml -t "$ROOT/usr/lib/fern/services/"
# Konfiguracja pulpitu (etap 8): greetd + użytkownik fern + labwc/waybar.
sudo install -Dm644 desktop/greetd/config.toml "$ROOT/etc/greetd/config.toml"
sudo install -Dm644 desktop/greetd/pam.d-greetd-greeter "$ROOT/etc/pam.d/greetd-greeter"
if ! grep -q "^fern:" "$ROOT/etc/passwd"; then
    echo "== Zakładam użytkownika testowego fern (hasło fern) =="
    sudo systemd-nspawn -D "$ROOT" useradd -m -s /bin/bash -G seat,video,input,audio fern
    sudo systemd-nspawn -D "$ROOT" sh -c 'echo fern:fern | chpasswd'
fi
sudo systemd-nspawn -D "$ROOT" usermod -aG seat,video greeter || true
# sudo dla grupy wheel (użytkownik fern): hasło = hasło użytkownika.
if [ -f "$ROOT/etc/sudoers" ]; then
    sudo sed -i 's/^# %wheel ALL=(ALL:ALL) ALL/%wheel ALL=(ALL:ALL) ALL/' "$ROOT/etc/sudoers"
fi
# Hasło roota WYŁĄCZNIE dla obrazu smoke QEMU (agetty już bez autologin).
sudo systemd-nspawn -D "$ROOT" sh -c 'echo root:root | chpasswd' 
sudo install -Dm644 -t "$ROOT/home/fern/.config/fern/services/" services/user/*.toml
sudo install -Dm644 branding/tapety/fern-lake.png "$ROOT/usr/share/backgrounds/fern-lake.png"
sudo install -Dm644 branding/tapety/wallhaven-j3515p.jpg "$ROOT/usr/share/backgrounds/wallhaven-j3515p.jpg"
sudo install -Dm644 branding/FernLinux-logo-512x512.png "$ROOT/usr/share/icons/hicolor/512x512/apps/fern-linux.png"
sudo install -Dm644 branding/FernLinux-logo-512x512.png "$ROOT/usr/share/fern/logo.png"
sudo scripts/qemu/install-fetch.sh "$ROOT" home/fern
sudo install -Dm644 desktop/fuzzel/fuzzel.ini   "$ROOT/home/fern/.config/fuzzel/fuzzel.ini"
sudo install -Dm644 desktop/gtk3-settings.ini   "$ROOT/home/fern/.config/gtk-3.0/settings.ini"
sudo install -Dm644 desktop/gtk3-settings.ini   "$ROOT/home/fern/.config/gtk-4.0/settings.ini"
sudo install -Dm644 branding/tapety/wallhaven-oglrv9.jpg "$ROOT/usr/share/backgrounds/wallhaven-oglrv9.jpg"
sudo install -Dm644 desktop/labwc/menu.xml "$ROOT/home/fern/.config/labwc/menu.xml"
sudo install -Dm644 desktop/labwc/environment "$ROOT/home/fern/.config/labwc/environment"
sudo install -Dm755 desktop/waybar/media.sh "$ROOT/home/fern/.config/waybar/media.sh"
sudo install -Dm755 desktop/labwc/power.sh "$ROOT/home/fern/.config/labwc/power.sh"
sudo install -Dm644 desktop/mimeapps.list "$ROOT/home/fern/.config/mimeapps.list"
sudo install -Dm644 desktop/xdg-terminals.list "$ROOT/home/fern/.config/xdg-terminals.list"
sudo install -Dm644 desktop/labwc/rc.xml      "$ROOT/home/fern/.config/labwc/rc.xml"
sudo install -Dm644 desktop/labwc/themerc-override      "$ROOT/home/fern/.config/labwc/themerc-override"
sudo install -Dm644 desktop/labwc/autostart   "$ROOT/home/fern/.config/labwc/autostart"
sudo install -Dm644 desktop/waybar/config.jsonc "$ROOT/home/fern/.config/waybar/config.jsonc"
sudo install -Dm644 desktop/waybar/style.css    "$ROOT/home/fern/.config/waybar/style.css"
sudo systemd-nspawn -D "$ROOT" chown -R fern:fern /home/fern

# Usługi smoke QEMU; SMOKE_POWER_OFF=0 pomija auto-wyłączanie (probe interaktywny).
for f in scripts/qemu/services/*.toml; do
    if [ "${SMOKE_POWER_OFF:-1}" = "0" ] && [ "$(basename "$f")" = "poweroff-demo.toml" ]; then
        # Usuń też kopię z poprzednich buildów rootfs-a (plik generowany).
        sudo rm -f "$ROOT/usr/lib/fern/services/poweroff-demo.toml"
        continue
    fi
    sudo install -Dm644 "$f" "$ROOT/usr/lib/fern/services/$(basename "$f")"
done
# QEMU (jako zwykły użytkownik) musi móc wczytać jądro i initramfs.
sudo chmod 644 "$ROOT/boot/initramfs-linux-zen.img" "$ROOT/boot/vmlinuz-linux-zen"

# Rebranding systemu: Arch Linux -> Fern Linux (os-release, hostname, issue).
if [ -f "$ROOT/usr/lib/os-release" ]; then
    sudo sed -i -e 's/^NAME=.*/NAME="Fern Linux"/' -e 's/^PRETTY_NAME=.*/PRETTY_NAME="Fern Linux"/' \
        -e 's/^ID=.*/ID=fern/' -e 's|^HOME_URL=.*|HOME_URL="https://fern-linux.local/"|' \
        "$ROOT/usr/lib/os-release"
    grep -qx 'ID_LIKE=arch' "$ROOT/usr/lib/os-release" || \
        sudo sed -i '/^ID=fern/a ID_LIKE=arch' "$ROOT/usr/lib/os-release"
fi
printf 'fern-linux\n' | sudo tee "$ROOT/etc/hostname" >/dev/null
printf 'Fern Linux \\r (\\l)\n' | sudo tee "$ROOT/etc/issue" >/dev/null

# Smoke-test: SMOKE_SIGNAL=USR1 zamienia poweroff-demo na reboot-demo.
if [ "${SMOKE_SIGNAL:-TERM}" = "USR1" ]; then
    sudo sed -i 's|poweroff-after 20|poweroff-after 20 USR1|' \
        "$ROOT/usr/lib/fern/services/poweroff-demo.toml"
fi

# Initramfs na hookach udev zamiast systemd: bez journald/daemonów systemd
# switch-root jest wyraźnie szybszy (pomiar etapu 6). Autodetect/kms
# pomijamy — obraz testowy bootuje po konsoli szeregowej.
#
# Odporność na zmiany jądra: moduły bootujące dopisujemy do MODULES tylko
# gdy bieżące jądro NIE ma ich wbudowanych — decyzja z modules.builtin
# przy każdym buildzie (aktualizacja jądra sama się dostosuje).
HOOKS_LINE='HOOKS=(base udev microcode modconf keyboard keymap consolefont block filesystems fsck)'
BUILTIN_FILE=$(echo "$ROOT"/usr/lib/modules/*/modules.builtin | awk '{print $1}')
# Kandydaci: moduły urządzeń, które QEMU może nam dać (dyski, sieć, konsola).
# Każdy trafia do initramfs TYLKO gdy jądro nie ma go wbudowanego i plik
# modułu istnieje w drzewie jądra — więc przyszła karta sieciowa z tej
# rodziny działa bez edycji skryptu, a nieobecne w jądrze pomijamy jawnie.
declare -A CANDIDATE_PATHS=(
    [virtio_blk]="kernel/drivers/block/virtio_blk.ko"
    [virtio_pci]="kernel/drivers/virtio/virtio_pci.ko"
    [virtio_net]="kernel/drivers/net/virtio_net.ko"
    [virtio_scsi]="kernel/drivers/scsi/virtio_scsi.ko"
    [virtio_console]="kernel/drivers/char/virtio_console.ko"
    [ahci]="kernel/drivers/ata/ahci.ko"
    [sd_mod]="kernel/drivers/scsi/sd_mod.ko"
    [nvme]="kernel/drivers/nvme/host/nvme.ko"
    [e1000]="kernel/drivers/net/ethernet/intel/e1000/e1000.ko"
    [e1000e]="kernel/drivers/net/ethernet/intel/e1000e/e1000e.ko"
    [r8169]="kernel/drivers/net/ethernet/realtek/r8169.ko"
    [rtl8139cp]="kernel/drivers/net/ethernet/realtek/rtl8139cp.ko"
    [ext4]="kernel/fs/ext4/ext4.ko"
    [vfat]="kernel/fs/vfat/vfat.ko"
)
MODDIR=$(dirname "$BUILTIN_FILE")
NEED_MODULES=""
for module in $(printf '%s\n' "${!CANDIDATE_PATHS[@]}" | sort); do
    builtin_path="${CANDIDATE_PATHS[$module]}"
    if grep -qx "$builtin_path" "$BUILTIN_FILE"; then
        continue
    fi
    if [ -f "$MODDIR/${builtin_path}.zst" ] || [ -f "$MODDIR/$builtin_path" ]; then
        NEED_MODULES="$NEED_MODULES $module"
    else
        echo "== moduł $module: brak w tym jądrze (pomijam) =="
    fi
done
DESIRED_MODULES="MODULES=($NEED_MODULES)"
NEED_REBUILD=0
sudo lsinitcpio "$ROOT/boot/initramfs-linux-zen.img" 2>/dev/null | grep -q "systemd-udevd" || NEED_REBUILD=1
grep -qxF "$HOOKS_LINE" "$ROOT/etc/mkinitcpio.conf" || NEED_REBUILD=1
grep -qxF "$DESIRED_MODULES" "$ROOT/etc/mkinitcpio.conf" || NEED_REBUILD=1
if [ "$NEED_REBUILD" = "1" ]; then
    echo "== Przebudowuję initramfs (hooki udev, MODULES:$NEED_MODULES) =="
    sudo sed -i "s|^HOOKS=.*|$HOOKS_LINE|" "$ROOT/etc/mkinitcpio.conf"
    sudo sed -i "s|^MODULES=.*|$DESIRED_MODULES|" "$ROOT/etc/mkinitcpio.conf"
    sudo systemd-nspawn -D "$ROOT" mkinitcpio -p linux-zen || true
    sudo chmod 644 "$ROOT/boot/initramfs-linux-zen.img" "$ROOT/boot/vmlinuz-linux-zen"
    if ! sudo lsinitcpio "$ROOT/boot/initramfs-linux-zen.img" | grep -q "systemd-udevd"; then
        echo "BŁĄD: initramfs bez udevd — budowanie nieudane" >&2
        exit 1
    fi
    for module in $NEED_MODULES; do
        if ! sudo lsinitcpio "$ROOT/boot/initramfs-linux-zen.img" | grep -q "${module}\.ko"; then
            echo "BLAD: initramfs bez modułu $module (a jądro go nie wbudowuje)" >&2
            exit 1
        fi
    done
fi

# --- obraz ext4 prosto z katalogu (bez montowania) ---
SIZE_MB=$(( $(sudo du -sm --apparent-size "$ROOT" | cut -f1) + 384 ))
echo "== Obraz $IMG (${SIZE_MB} MB) =="
truncate -s "${SIZE_MB}M" "$IMG"
sudo mkfs.ext4 -q -F -d "$ROOT" "$IMG"

echo "Gotowe: $IMG"
echo "Uruchomienie: scripts/qemu/run.sh"
