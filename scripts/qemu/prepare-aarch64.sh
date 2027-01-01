#!/usr/bin/env bash
# Zmieniamy wyłącznie kopię profilu w katalogu roboczym mkarchiso.
set -euo pipefail
profile=${1:?Brak kopii profilu}
root="$profile/airootfs"
cp iso/pacman.aarch64.conf "$profile/pacman.conf"
if [[ -f "$root/etc/passwd" ]]; then
    sed -i "s|/usr/bin/zsh$|/usr/bin/bash|" "$root/etc/passwd"
fi
sed -i -e 's/^arch=.*/arch="aarch64"/' \
    -e '/^bootmodes=(/,+1c bootmodes=("uefi.systemd-boot")' "$profile/profiledef.sh"
# Jądro linux-aarch64 nie obsługuje SquashFS z kompresją Zstandard.
echo "airootfs_image_tool_options=('-comp' 'gzip' '-Xcompression-level' '4' '-b' '1M')" >> "$profile/profiledef.sh"
# Na ARM nie dostarczamy Memtest86+. W profilu roboczym zostaw tylko wpisy systemu.
for entry in "$profile"/efiboot/loader/entries/03-*.conf; do
    [[ ! -e "$entry" ]] || mv "$entry" "$profile/"
done
sed -i 's/linux-zen/linux/g' "$profile"/efiboot/loader/entries/0[12]*.conf
if [[ -f "$root/usr/lib/fern/services/getty.toml" ]]; then
    sed -i 's/ttyS0/ttyAMA0/g' "$root/usr/lib/fern/services/getty.toml"
fi
cat > "$root/etc/mkinitcpio.conf.d/archiso.conf" <<'CONF'
HOOKS=(base udev modconf archiso archiso_loop_mnt block filesystems keyboard)
COMPRESSION="zstd"
CONF
# Arch Linux ARM umieszcza jądro w /boot/Image, a preset tworzy initramfs-linux.img.
sed -i '/^mkinitcpio -p linux-zen$/d' "$root/root/customize_airootfs.sh"
cat >> "$root/root/customize_airootfs.sh" <<'CHROOT'

install -m644 /boot/Image /boot/vmlinuz-linux
[[ -s /boot/initramfs-linux.img ]] || mkinitcpio -p linux-aarch64
printf '%s\n' 'Server = https://mirrors.dotsrc.org/archlinuxarm/$arch/$repo' > /etc/pacman.d/mirrorlist
CHROOT
