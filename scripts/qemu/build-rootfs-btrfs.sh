#!/usr/bin/env bash
# Buduje ręczny obraz testowy Fern Linux na btrfs i tworzy testową migawkę
# (faza 1 architektury migawki Triboot, docs/triboot-rekon-oracle.md §3.1/§5;
# buddy w docs/fe-installer-architektura.md §3.1).
#
# Użycie:  scripts/qemu/build-rootfs-btrfs.sh
#
# Parametry przez zmienne środowiska (domyślnie dotychczasowe zachowanie):
#   TAG=root-btrfs        katalogi robocze build/$TAG-{mnt,top}
#   IMG=build/root-btrfs.img   plik obrazu (NIE nadpisuj oryginału bez potrzeby)
#   IMAGE_SIZE_MB=6144    rozmiar obrazu
#   ESP_SIZE_MB=512       rozmiar ESP (faza 4 bootloadera używa 1024)
#   BOOT_OUT=build/vm/btrfs-boot   katalog kopii jądra/initramfs dla bootu -kernel
#   GRUB_DISK_BOOT=1      instaluje GRUB w ESP i konfiguruje boot z dysku (4a)
#   GRUB_FERN_TEST=...    wartość fern.test= w cmdline GRUB (marker testu)
#
# Wzór: scripts/qemu/build-rootfs.sh (te same pakiety, te same pliki w rootfs,
# ten sam sposób instalacji Trinita z repo [fern], mkinitcpio w kontenerze).
# Różnice względem wzoru to wyłącznie warstwa btrfs:
#
#   * wynikiem nie jest katalog + obraz ext4, tylko plik obrazu z partycjami:
#       build/root-btrfs.img = ESP 512 MiB FAT32 + reszta btrfs (GPT),
#     budowany od zera przy każdym uruchomieniu (stary obraz jest kasowany;
#     skrypt jest powtarzalny: `rm build/root-btrfs.img` + ponowne
#     uruchomienie daje świeży obraz; sudo jest potrzebne tylko w build/).
#   * drzewo subwoluminów (top-level btrfs):
#       @ -> /, @home -> /home, @var_cache -> /var/cache,
#       @var_log -> /var/log, @tmp -> /tmp, @snapshots -> /.snapshots
#     (@snapshots jest top-level, NIE zagnieżdżone w @ — migawkowanie @
#     nie może samo siebie objąć).
#   * subwoluminy są montowane PRZED pacstrapem (na puste katalogi
#     mountpointów w @), więc pacstrap instaluje do @, a katalogi
#     /home itd. są tylko mountpointami — pakiety ich nie nadpisują.
#   * /etc/fstab z wpisami `subvol=` po UUID partycji btrfs (+ ESP).
#   * usługa Fern `mount-fstab` (generowana poniżej): Trinit (PID 1) nie
#     czyta fstab (montuje tylko systemy wirtualne), więc bez niej po
#     switch-roocie nikt nie zamontowałby @home itd. Usługa montuje
#     wpisy z fstab spoza `/` (sam `/` montuje initramfs przed switch-rootem).
#   * po zbudowaniu systemu tworzona jest READONLY migawka testowa
#     @snapshots/test1 z @; znacznik /etc/SNAPSHOT-TEST jest dopisywany
#     tylko do migawki (chwilowe ro=false -> zapis -> ro=true), nigdy do @.
#   * /home/fern/plik-testowy jest tworzony w @home przed migawką — plik
#     ma być dostępny w oby‑dwu bootach (zwykłym i z migawki), bo @home
#     nie podlega migawkowaniu.
#   * jądro i initramfs są kopiowane na hosta do build/vm/btrfs-boot/
#     (boot QEMU `-kernel/-initrd` jak w fazie A: bez bootloadera; partycja
#     ESP jest na razie pusta — bootloader to faza 4 wg rekon-oracle).
#     Tam też ląduje boot-info.txt z UUID-iami i gotowymi liniami poleceń.
#   * domyślnie BEZ usługi poweroff-demo (SMOKE_POWER_OFF=0): obraz służy
#     sondzie interaktywnej (boot zwykły + boot migawki), a demo wyłączałoby
#     maszynę po 20 s. SMOKE_POWER_OFF=1 włącza zachowanie jak w build-rootfs.sh.
#
# Bootowanie (bez bootloadera, jak run.sh/console_probe.py):
#   zwykły:  root=UUID=<uuid-btrfs> rw rootflags=subvol=@                 ...
#   migawka: root=UUID=<uuid-btrfs> ro rootflags=subvol=@snapshots/test1 ...
#   zawsze:  console=ttyS0 init=/usr/bin/trinit
# Dokładne UUID-y wypisuje ten skrypt na końcu i zapisuje w boot-info.txt.

set -euo pipefail
cd "$(dirname "$0")/../.."

TAG="${TAG:-root-btrfs}"
TARGET="$PWD/build/$TAG-mnt"   # zamontowane @ (= / celu)
TOPMNT="$PWD/build/$TAG-top"   # chwilowy mount top-level btrfs
IMG="${IMG:-build/root-btrfs.img}"
IMAGE_SIZE_MB="${IMAGE_SIZE_MB:-6144}"
ESP_SIZE_MB="${ESP_SIZE_MB:-512}"
BOOT_OUT="${BOOT_OUT:-build/vm/btrfs-boot}"
GRUB_DISK_BOOT="${GRUB_DISK_BOOT:-0}"
GRUB_FERN_TEST="${GRUB_FERN_TEST:-boot-disk-grub}"
LOOP=""
PART_ESP=""
PART_BTRFS=""

# --- sprzątanie: odmontuj wszystko, co zamontował ten skrypt, odczep loop ---
cleanup() {
    # Podpowłoka: set +e nie może wyłączyć errexit w skrypcie głównym.
    ( set +e
    if sudo findmnt -n -M "$TARGET" >/dev/null 2>&1; then
        sudo umount -R "$TARGET"
    fi
    if sudo findmnt -n -M "$TOPMNT" >/dev/null 2>&1; then
        sudo umount -R "$TOPMNT"
    fi
    if [ -n "$LOOP" ]; then
        sudo losetup -d "$LOOP"
    fi
    )
}
trap cleanup EXIT

# Porzucone mounty/loop po zabitym poprzednim uruchomieniu (trap nie zdążył).
for stale in $(sudo losetup --list --output NAME,BACK-FILE --raw --noheadings 2>/dev/null \
    | awk -v f="$PWD/$IMG" '$2 == f {print $1}'); do
    echo "== Odczepiam porzucony loop $stale ($IMG) =="
    sudo umount -R "${stale}p1" 2>/dev/null || true
    sudo umount -R "${stale}p2" 2>/dev/null || true
    sudo losetup -d "$stale" || true
done
cleanup

mkdir -p build/vm "$BOOT_OUT" "$TARGET" "$TOPMNT"

# --- poweroff-after (smoke), jak w build-rootfs.sh ---
rustc -O scripts/qemu/poweroff-after.rs -o build/poweroff-after

# --- obraz: GPT z ESP (domyślnie 512M) FAT32 + resztą btrfs ---
ESP_SECTORS=$(( ESP_SIZE_MB * 2048 ))
P2_START=$(( 2048 + ESP_SECTORS ))
echo "== Obraz $IMG (${IMAGE_SIZE_MB} MB, sparse): ESP ${ESP_SIZE_MB}M + btrfs =="
rm -f "$IMG"
truncate -s "${IMAGE_SIZE_MB}M" "$IMG"
# Rozmiar p2 jawnie (sfdisk odrzuca partycję bez size): suma sektorów
# (1 MiB = 2048 sektorów po 512 B) minus start p2 i margines GPT na końcu.
P2_SIZE=$(( IMAGE_SIZE_MB * 2048 - P2_START - 2048 ))
sudo sfdisk "$IMG" <<EOF
label: gpt
unit: sectors
first-lba: 2048
sector-size: 512

start=2048, size=$ESP_SECTORS, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, name="ESP"
start=$P2_START, size=$P2_SIZE, type=0FC63DAF-8483-4772-8E79-3D69D8477DE4, name="root-btrfs"
EOF

LOOP=$(sudo losetup --find --show --partscan "$IMG")
echo "== Loop: $LOOP =="
for _ in $(seq 1 50); do
    [ -b "${LOOP}p2" ] && break
    sleep 0.2
done
PART_ESP="${LOOP}p1"
PART_BTRFS="${LOOP}p2"
[ -b "$PART_BTRFS" ] || { echo "BŁĄD: brak partycji ${PART_BTRFS}" >&2; exit 1; }

sudo mkfs.vfat -F 32 -n FERN-EFI "$PART_ESP"
sudo mkfs.btrfs -q -f -L fern-root "$PART_BTRFS"
ESP_UUID=$(sudo blkid -s UUID -o value "$PART_ESP")
BTRFS_UUID=$(sudo blkid -s UUID -o value "$PART_BTRFS")
echo "== UUID ESP=$ESP_UUID btrfs=$BTRFS_UUID =="

# --- drzewo subwoluminów: top-level -> subwoluminy -> mounty celu ---
sudo mount -t btrfs "$PART_BTRFS" "$TOPMNT"
for sub in @ @home @var_cache @var_log @tmp @snapshots; do
    sudo btrfs subvolume create "$TOPMNT/$sub" >/dev/null
done

sudo mount -o subvol=@ "$PART_BTRFS" "$TARGET"
# Katalogi mountpointów w @ muszą istnieć PRZED zamontowaniem subwoluminów
# i przed pacstrapem (pacstrap nie nadpisze zamontowanych subwoluminów).
sudo mkdir -p "$TARGET/home" "$TARGET/var/cache" "$TARGET/var/log" \
    "$TARGET/tmp" "$TARGET/.snapshots" "$TARGET/boot/efi"
sudo mount -o subvol=@home "$PART_BTRFS" "$TARGET/home"
sudo mount -o subvol=@var_cache "$PART_BTRFS" "$TARGET/var/cache"
sudo mount -o subvol=@var_log "$PART_BTRFS" "$TARGET/var/log"
sudo mount -o subvol=@tmp "$PART_BTRFS" "$TARGET/tmp"
sudo mount -o subvol=@snapshots "$PART_BTRFS" "$TARGET/.snapshots"
sudo mount -t vfat "$PART_ESP" "$TARGET/boot/efi"

# --- pacstrap: te same pakiety co build-rootfs.sh (jądro linux-zen) ---
EXTRA_PKGS=(dbus networkmanager bluez greetd greetd-tuigreet labwc waybar seatd fuzzel foot xorg-xwayland fbgrab pipewire pipewire-pulse wireplumber adwaita-icon-theme ttf-dejavu swaybg fastfetch plymouth pfetch-rs strace sudo which)
# Jedyny dodatek ponad listę wzoru: btrfs-progs w gościu. Bez niego system
# na btrfs nie ma narzędzia do migawki (faza 2+) ani fsck.btrfs w initramfs
# (hook fsck mkinitcpio bierze binarki z celu). Hostowy btrfs-progs skrypt
# i tak zakłada (mkfs.btrfs powyżej).
BTRFS_PKGS=(btrfs-progs)
if [ "$GRUB_DISK_BOOT" = "1" ]; then
    # Faza 4 bootloadera (4a): GRUB + efibootmgr w systemie docelowym.
    BTRFS_PKGS+=(grub efibootmgr)
fi
echo "== pacstrap: base + linux-zen + pakiety usług -> @ (sudo, może potrwać) =="
sudo pacstrap -c -G -M "$TARGET" base linux-zen "${EXTRA_PKGS[@]}" "${BTRFS_PKGS[@]}"

# Mountpointy po pacstrapie (boot/efi mógł zniknąć przy rozpakowaniu /boot).
sudo mkdir -p "$TARGET/home" "$TARGET/var/cache" "$TARGET/var/log" \
    "$TARGET/tmp" "$TARGET/.snapshots" "$TARGET/boot/efi"

# --- Trinit z repozytorium [fern] (nie ręczna kopia binarek) ---
echo "== Instaluję Trinita z repo [fern] =="
if ! sudo pacman -Qq --root "$TARGET" trinit >/dev/null 2>&1; then
    sudo rm -f "$TARGET/usr/bin/trinit" "$TARGET/usr/bin/trinitd" "$TARGET/usr/bin/trictl"
fi
sudo pacman --config iso/pacman.conf --root "$TARGET" -Sy --noconfirm --needed trinit
sudo install -Dm644 iso/pacman.conf "$TARGET/etc/pacman.conf"

# --- Triboot (bootloader UEFI) z [fern] na potrzeby bramki 4b ---
if [ "$GRUB_DISK_BOOT" = "1" ]; then
    echo "== Instaluję triboot z repo [fern] =="
    sudo pacman --config iso/pacman.conf --root "$TARGET" -S --noconfirm --needed triboot \
        || echo "UWAGA: triboot niedostępny w [fern] — 4b użyje lokalnego pakietu" >&2
fi

# --- nasze usługi smoke do rootfs ---
sudo install -Dm755 build/poweroff-after           "$TARGET/usr/bin/poweroff-after"
sudo install -Dm644 services/system/*.toml -t "$TARGET/usr/lib/fern/services/"
sudo install -Dm644 desktop/greetd/config.toml "$TARGET/etc/greetd/config.toml"
sudo install -Dm644 desktop/greetd/pam.d-greetd-greeter "$TARGET/etc/pam.d/greetd-greeter"
if ! grep -q "^fern:" "$TARGET/etc/passwd"; then
    echo "== Zakładam użytkownika testowego fern (hasło fern) =="
    sudo systemd-nspawn -D "$TARGET" useradd -m -s /bin/bash -G seat,video,input,audio fern
    sudo systemd-nspawn -D "$TARGET" sh -c 'echo fern:fern | chpasswd'
fi
sudo systemd-nspawn -D "$TARGET" usermod -aG seat,video greeter || true
if [ -f "$TARGET/etc/sudoers" ]; then
    sudo sed -i 's/^# %wheel ALL=(ALL:ALL) ALL/%wheel ALL=(ALL:ALL) ALL/' "$TARGET/etc/sudoers"
fi
sudo systemd-nspawn -D "$TARGET" sh -c 'echo root:root | chpasswd'
sudo install -Dm644 -t "$TARGET/home/fern/.config/fern/services/" services/user/*.toml
sudo install -Dm644 branding/tapety/wallhaven-j3515p.jpg "$TARGET/home/fern/.config/fern/wallpaper.jpg"
sudo install -Dm644 branding/FernLinux-logo-512x512.png "$TARGET/usr/share/icons/hicolor/512x512/apps/fern-linux.png"
sudo install -Dm644 branding/FernLinux-logo-512x512.png "$TARGET/usr/share/fern/logo.png"
sudo install -Dm644 branding/fern-ascii-fastfetch.txt "$TARGET/usr/share/fern/fastfetch-ascii.txt"
sudo install -Dm644 branding/fern-ascii-pfetch.txt "$TARGET/usr/share/fern/pfetch-ascii.txt"
sudo install -Dm644 desktop/fastfetch/config.jsonc "$TARGET/home/fern/.config/fastfetch/config.jsonc"
sudo install -Dm644 branding/fern-ascii-pfetch.txt "$TARGET/home/fern/.config/pfetch/ascii.txt"
sudo install -Dm644 desktop/fuzzel/fuzzel.ini   "$TARGET/home/fern/.config/fuzzel/fuzzel.ini"
sudo install -Dm644 desktop/gtk3-settings.ini   "$TARGET/home/fern/.config/gtk-3.0/settings.ini"
sudo install -Dm644 desktop/gtk3-settings.ini   "$TARGET/home/fern/.config/gtk-4.0/settings.ini"
sudo install -Dm644 desktop/labwc/rc.xml      "$TARGET/home/fern/.config/labwc/rc.xml"
sudo install -Dm644 desktop/labwc/autostart   "$TARGET/home/fern/.config/labwc/autostart"
sudo install -Dm644 desktop/waybar/config.jsonc "$TARGET/home/fern/.config/waybar/config.jsonc"
sudo install -Dm644 desktop/waybar/style.css    "$TARGET/home/fern/.config/waybar/style.css"
# Plik testowy w @home — ma przetrwać rollback (migawka obejmuje tylko @)
# i być widoczny w zwykłym boocie, i w boocie z migawki. Tworzymy go
# PRZED migawką (poniżej, na końcu buildu), właściciel: fern (chown niżej).
printf 'plik-testowy w @home (przed migawka test1)\n' | sudo tee "$TARGET/home/fern/plik-testowy" >/dev/null
sudo systemd-nspawn -D "$TARGET" chown -R fern:fern /home/fern

for f in scripts/qemu/services/*.toml; do
    if [ "${SMOKE_POWER_OFF:-0}" = "0" ] && [ "$(basename "$f")" = "poweroff-demo.toml" ]; then
        sudo rm -f "$TARGET/usr/lib/fern/services/poweroff-demo.toml"
        continue
    fi
    sudo install -Dm644 "$f" "$TARGET/usr/lib/fern/services/$(basename "$f")"
done

# --- fstab po UUID + usługa montująca (Trinit sam fstab nie czyta) ---
echo "== /etc/fstab (UUID=$BTRFS_UUID) + usługa mount-fstab =="
sudo tee "$TARGET/etc/fstab" >/dev/null <<EOF
# Fern Linux — obraz testowy btrfs (faza 1 migawki Triboot).
# UUID partycji btrfs; / montuje initramfs (rootflags=subvol= z cmdline),
# resztę montuje usługa mount-fstab z tego obrazu.
UUID=$BTRFS_UUID / btrfs rw,noatime,subvol=@ 0 0
UUID=$BTRFS_UUID /home btrfs rw,noatime,subvol=@home 0 0
UUID=$BTRFS_UUID /var/cache btrfs rw,noatime,subvol=@var_cache 0 0
UUID=$BTRFS_UUID /var/log btrfs rw,noatime,subvol=@var_log 0 0
UUID=$BTRFS_UUID /tmp btrfs rw,noatime,subvol=@tmp 0 0
UUID=$BTRFS_UUID /.snapshots btrfs rw,noatime,subvol=@snapshots 0 0
UUID=$ESP_UUID /boot/efi vfat rw,umask=0077 0 0
EOF
sudo tee "$TARGET/usr/lib/fern/services/mount-fstab.toml" >/dev/null <<'EOF'
# Usługa systemowa (TYLKO obraz testowy btrfs z build-rootfs-btrfs.sh):
# montowanie podwoluminów btrfs wg /etc/fstab.
#
# Po co: PID 1 (Trinit) montuje tylko systemy wirtualne i NIE czyta fstab
# (docs/triboot-rekon-oracle.md §1.1). Sam `/` montuje initramfs przed
# switch-rootem (root= + rootflags=subvol= z cmdline); pozostałe wpisy
# fstab (poza `/`) montujemy tutaj, raz, przed greetd. Wpisy już
# zamontowane pomijamy przez findmnt; błąd montowania kończy usługę
# błędem (widoczne w statusie), ale nie blokuje reszty bootu publicznego
# (trinitd nie ma twardych zależności poza opisanymi w TOML-ach).

[Unit]
Description = "Montowanie podwoluminów btrfs z fstab"
After = ["udev-trigger.service"]
Before = ["greetd.service"]

[Service]
Type = "oneshot"
ExecStart = "/bin/bash -c 'for mp in /home /var/cache /var/log /tmp /.snapshots /boot/efi; do findmnt -M $mp >/dev/null 2>&1 || mount $mp || exit 1; done'"
RemainAfterExit = true

[Install]
WantedBy = ["multi-user.target"]
EOF

# --- rebranding + hostname + machine-id (przed migawką!) ---
if [ -f "$TARGET/usr/lib/os-release" ]; then
    sudo sed -i -e 's/^NAME=.*/NAME="Fern Linux"/' -e 's/^PRETTY_NAME=.*/PRETTY_NAME="Fern Linux"/' \
        -e 's/^ID=.*/ID=fern/' -e 's|^HOME_URL=.*|HOME_URL="https://fern-linux.local/"|' \
        "$TARGET/usr/lib/os-release"
    grep -qx 'ID_LIKE=arch' "$TARGET/usr/lib/os-release" || \
        sudo sed -i '/^ID=fern/a ID_LIKE=arch' "$TARGET/usr/lib/os-release"
fi
printf 'fern-linux\n' | sudo tee "$TARGET/etc/hostname" >/dev/null
printf 'Fern Linux \\r (\\l)\n' | sudo tee "$TARGET/etc/issue" >/dev/null
# Prawidłowy machine-id JUŻ w buildzie: boot z READONLY migawki nie może go
# wygenerować (ro), a dbus wymaga go przed startem (pułapka 5, AGENTS.md).
if ! sudo grep -Eq '^[0-9a-f]{32}$' "$TARGET/etc/machine-id" 2>/dev/null; then
    printf '%s\n' "$(tr -d '-' < /proc/sys/kernel/random/uuid)" | sudo tee "$TARGET/etc/machine-id" >/dev/null
fi
# Znacznik migawki NIE może istnieć w @ (ma być tylko w @snapshots/test1).
sudo rm -f "$TARGET/etc/SNAPSHOT-TEST"

if [ "${SMOKE_SIGNAL:-TERM}" = "USR1" ] && [ -f "$TARGET/usr/lib/fern/services/poweroff-demo.toml" ]; then
    sudo sed -i 's|poweroff-after 20|poweroff-after 20 USR1|' \
        "$TARGET/usr/lib/fern/services/poweroff-demo.toml"
fi

# QEMU (jako zwykły użytkownik) musi móc wczytać jądro i initramfs.
sudo chmod 644 "$TARGET/boot/initramfs-linux-zen.img" "$TARGET/boot/vmlinuz-linux-zen"

# --- initramfs: hooki udev + plymouth (jak w iso/airootfs/etc/mkinitcpio.conf;
#     build-rootfs.sh używa tej samej linii bez plymouth — tu plymouth jest
#     świadomie włączony wg zadania fazy 1) ---
# Moduły bootujące dopisujemy do MODULES tylko, gdy jądro NIE ma ich
# wbudowanych — decyzja z modules.builtin przy każdym buildzie
# (mechanizm skopiowany z build-rootfs.sh, + kandydat btrfs; uwaga:
# ścieżka vfat jest tu poprawiona na kernel/fs/fat/vfat.ko — w
# build-rootfs.sh kandydat wskazuje nieistniejące kernel/fs/vfat/,
# co dla obrazu ext4 bez ESP było bez znaczenia, tu ESP ma się
# montować w gościu od razu, bez autoloadingu modułu).
HOOKS_LINE='HOOKS=(base udev plymouth microcode modconf keyboard keymap consolefont block filesystems fsck)'
BUILTIN_FILE=$(echo "$TARGET"/usr/lib/modules/*/modules.builtin | awk '{print $1}')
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
    [vfat]="kernel/fs/fat/vfat.ko"
    [btrfs]="kernel/fs/btrfs/btrfs.ko"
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
echo "== Przebudowuję initramfs (hooki udev+plymouth, MODULES:$NEED_MODULES) =="
sudo sed -i "s|^HOOKS=.*|$HOOKS_LINE|" "$TARGET/etc/mkinitcpio.conf"
sudo sed -i "s|^MODULES=.*|$DESIRED_MODULES|" "$TARGET/etc/mkinitcpio.conf"
sudo systemd-nspawn -D "$TARGET" mkinitcpio -p linux-zen
sudo chmod 644 "$TARGET/boot/initramfs-linux-zen.img" "$TARGET/boot/vmlinuz-linux-zen"
if ! sudo lsinitcpio "$TARGET/boot/initramfs-linux-zen.img" | grep -q "systemd-udevd"; then
    echo "BŁĄD: initramfs bez udevd — budowanie nieudane" >&2
    exit 1
fi
if ! sudo lsinitcpio "$TARGET/boot/initramfs-linux-zen.img" | grep -q "plymouthd"; then
    echo "BŁĄD: initramfs bez plymouthd — budowanie nieudane" >&2
    exit 1
fi
for module in $NEED_MODULES; do
    if ! sudo lsinitcpio "$TARGET/boot/initramfs-linux-zen.img" | grep -q "${module}\.ko"; then
        echo "BŁĄD: initramfs bez modułu $module (a jądro go nie wbudowuje)" >&2
        exit 1
    fi
done

# --- kopie jądra/initramfs na hosta (do QEMU -kernel/-initrd) ---
mkdir -p "$BOOT_OUT"
sudo install -Dm644 "$TARGET/boot/vmlinuz-linux-zen" "$BOOT_OUT/vmlinuz-linux-zen"
sudo install -Dm644 "$TARGET/boot/initramfs-linux-zen.img" "$BOOT_OUT/initramfs-linux-zen.img"
sudo chown "$USER" "$BOOT_OUT/vmlinuz-linux-zen" "$BOOT_OUT/initramfs-linux-zen.img"
{
    echo "BTRFS_UUID=$BTRFS_UUID"
    echo "ESP_UUID=$ESP_UUID"
    echo "IMG=$IMG"
    echo "CMDLINE_NORMAL=root=UUID=$BTRFS_UUID rw rootflags=subvol=@ console=ttyS0 loglevel=7 init=/usr/bin/trinit"
    echo "CMDLINE_SNAPSHOT=root=UUID=$BTRFS_UUID ro rootflags=subvol=@snapshots/test1 console=ttyS0 loglevel=7 init=/usr/bin/trinit"
} | tee "$BOOT_OUT/boot-info.txt"

# --- migawka testowa READONLY @snapshots/test1 (+ znacznik tylko w niej) ---
echo "== Migawka @snapshots/test1 z @ (readonly) =="
sudo sync
sudo btrfs subvolume snapshot -r "$TOPMNT/@" "$TOPMNT/@snapshots/test1"
# Dopisanie znacznika do readonly migawki: chwilowo zdejmujemy ro,
# montujemy migawkę, zapisujemy plik, odmontowujemy i przywracamy ro.
sudo btrfs property set -ts "$TOPMNT/@snapshots/test1" ro false
sudo mkdir -p "$TOPMNT/.snap-rw"
sudo mount -o subvol=@snapshots/test1 "$PART_BTRFS" "$TOPMNT/.snap-rw"
printf 'SNAPSHOT-TEST migawka test1 (@snapshots/test1)\n' | sudo tee "$TOPMNT/.snap-rw/etc/SNAPSHOT-TEST" >/dev/null
sudo umount "$TOPMNT/.snap-rw"
sudo rmdir "$TOPMNT/.snap-rw"
sudo btrfs property set -ts "$TOPMNT/@snapshots/test1" ro true
sudo sync
# btrfs-progs 7.x pokazuje flagę w linii "Flags: readonly" (starsze wersje
# miały osobną linię "Read-only: true") — akceptujemy oba formaty.
if ! sudo btrfs subvolume show "$TOPMNT/@snapshots/test1" | grep -Eq "Read-only:.*true|Flags:.*readonly"; then
    echo "BŁĄD: migawka test1 nie jest readonly" >&2
    exit 1
fi
echo "== Podwoluminy =="
sudo btrfs subvolume list "$TOPMNT"

# --- faza 4 bootloadera (bramka 4a): GRUB w ESP + boot z dysku (UEFI) ---
if [ "$GRUB_DISK_BOOT" = "1" ]; then
    echo "== GRUB: instalacja do ESP i konfiguracja bootu z dysku =="
    sudo mkdir -p "$TARGET/boot/grub.d"
    # 40_custom źródłuje fragment fern-snap z btrfs; musi istnieć przed
    # grub-mkconfig (fern-snap dopiero go wygeneruje przy migawkach).
    if [ ! -e "$TARGET/boot/grub.d/40_fern-snapshots" ]; then
        printf '# Fragment GRUBa migawek Triboot (generuje fern-snap).\n' \
            | sudo tee "$TARGET/boot/grub.d/40_fern-snapshots" >/dev/null
    fi
    sudo tee "$TARGET/etc/default/grub" >/dev/null <<EOF
GRUB_DEFAULT=0
GRUB_TIMEOUT=5
GRUB_DISTRIBUTOR="Fern Linux"
GRUB_CMDLINE_LINUX_DEFAULT="root=UUID=$BTRFS_UUID rootflags=subvol=@ rw console=tty0 console=ttyS0 init=/usr/bin/trinit fern.test=$GRUB_FERN_TEST"
GRUB_CMDLINE_LINUX=""
GRUB_PRELOAD_MODULES="btrfs part_gpt"
GRUB_TERMINAL="console serial"
GRUB_SERIAL_COMMAND="serial --speed=115200 --unit=0 --word=8 --parity=no --stop=1"
EOF
    if ! sudo grep -q '^source /boot/grub.d/40_fern-snapshots' "$TARGET/etc/grub.d/40_custom"; then
        printf 'search --no-floppy --fs-uuid --set=root %s\nsource /boot/grub.d/40_fern-snapshots\n' \
            "$BTRFS_UUID" | sudo tee -a "$TARGET/etc/grub.d/40_custom" >/dev/null
    fi
    # Usługa weryfikacyjna bramki (dowód bootu z dysku).
    sudo install -Dm755 scripts/qemu/disk-boot/boot-verify.sh "$TARGET/usr/bin/boot-verify.sh"
    sudo install -Dm644 scripts/qemu/disk-boot/boot-verify.toml \
        "$TARGET/usr/lib/fern/services/boot-verify.toml"
fi

# --- sprzątanie i raport końcowy ---
cleanup
trap - EXIT

# GRUB instalujemy po odmontowaniu obrazu (helper sam go montuje i używa
# chroot z bind /dev, bo w systemd-nspawn nie ma węzłów loop).
if [ "$GRUB_DISK_BOOT" = "1" ]; then
    scripts/qemu/disk-boot/setup-esp-grub.sh "$IMG" "$GRUB_FERN_TEST"
fi

echo
echo "Gotowe: $IMG ($(stat -c%s "$IMG") B, sparse)"
sudo fdisk -l "$IMG" | grep -E "^$IMG|Device|p1|p2" || true
echo "Jądro/initramfs do QEMU: $BOOT_OUT/{vmlinuz-linux-zen,initramfs-linux-zen.img}"
echo "UUID btrfs: $BTRFS_UUID  ESP: $ESP_UUID"
echo "Boot zwykły:  root=UUID=$BTRFS_UUID rw rootflags=subvol=@ console=ttyS0 init=/usr/bin/trinit"
echo "Boot migawki: root=UUID=$BTRFS_UUID ro rootflags=subvol=@snapshots/test1 console=ttyS0 init=/usr/bin/trinit"
cat "$BOOT_OUT/boot-info.txt"
