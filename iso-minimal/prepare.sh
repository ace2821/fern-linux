#!/usr/bin/env bash
# Przygotuj oddzielną kopię profilu bez plików kiosku i pulpitu.
set -euo pipefail
dest=$1
arch=$2
case "$arch" in
    x86_64) serial=ttyS0 ;;
    aarch64) serial=ttyAMA0 ;;
    *) exit 2 ;;
esac
mkdir "$dest"
cp -a iso/{efiboot,pacman.conf,profiledef.sh} "$dest/"
if [[ "$arch" == x86_64 ]]; then
    cp -a iso/syslinux "$dest/"
fi
cp "iso-minimal/packages.$arch" "$dest/"
sed -i -e 's/^iso_name=.*/iso_name="fern-linux-minimal"/' \
    -e 's/^iso_application=.*/iso_application="Fern Linux Minimal"/' \
    -e '/^file_permissions=(/,$d' "$dest/profiledef.sh"
cat >> "$dest/profiledef.sh" <<'PROFILE'
file_permissions=(
    ["/usr/local/bin/pfetch"]="0:0:755"
    ["/root"]="0:0:750"
    ["/root/customize_airootfs.sh"]="0:0:755"
)
PROFILE
root="$dest/airootfs"
mkdir -p "$root/etc" "$root/root" "$root/usr/lib/fern/services"
cp -a iso/airootfs/etc/{hostname,locale.conf,localtime,mkinitcpio.conf.d,pacman.d,resolv.conf} "$root/etc/"
cp -a services/system/{udev,udev-trigger,dbus,network-manager}.toml "$root/usr/lib/fern/services/"
install -m755 iso-minimal/customize_airootfs.sh "$root/root/"
printf '%s\n' "$serial" > "$root/root/serial-port"
sed -i 's/Fern Linux live/Fern Linux Minimal/g' "$dest"/efiboot/loader/entries/01*.conf
if [[ "$arch" == x86_64 ]]; then
    sed -i 's/Fern Linux live/Fern Linux Minimal/g' "$dest"/syslinux/archiso_sys-linux.cfg
fi
