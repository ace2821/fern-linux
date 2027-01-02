#!/usr/bin/env bash
# shellcheck disable=SC2034

iso_name="fern-linux"
iso_label="FERN_LINUX_$(date --date="@${SOURCE_DATE_EPOCH:-$(date +%s)}" +%Y%m)"
iso_publisher="Fern Linux"
iso_application="Fern Linux Live"
iso_version="$(date --date="@${SOURCE_DATE_EPOCH:-$(date +%s)}" +%Y.%m.%d)"
install_dir="fern"
arch="x86_64"
bootmodes=('bios.syslinux'
           'uefi.systemd-boot')
pacman_conf="pacman.conf"
airootfs_image_type="squashfs"
# Jedna kompresja SquashFS bez wielokrotnej próby filtrów x86 i ARM.
airootfs_image_tool_options=('-comp' 'zstd' '-Xcompression-level' '8' '-b' '1M')
bootstrap_tarball_compression=('zstd' '-c' '-T0' '--auto-threads=logical' '--long' '-19')
kernel_params_aarch64="clk_ignore_unused pd_ignore_unused arm64.nopauth"
file_permissions=(
  ["/usr/local/bin/pfetch"]="0:0:755"
  ["/root/fern-files/skel/.config/labwc/autostart"]="0:0:755"
  ["/root/fern-files/skel/.config/labwc/panel.sh"]="0:0:755"
  ["/root/fern-files/skel/.config/labwc/power.sh"]="0:0:755"
  ["/root/fern-files/skel/.config/waybar/media.sh"]="0:0:755"
  ["/etc/shadow"]="0:0:400"
  ["/root"]="0:0:750"
  ["/root/.automated_script.sh"]="0:0:755"
  ["/root/.gnupg"]="0:0:700"
  ["/usr/local/bin/choose-mirror"]="0:0:755"
  ["/usr/local/bin/Installation_guide"]="0:0:755"
  ["/usr/local/bin/livecd-sound"]="0:0:755"
  ["/usr/local/bin/fe-kiosk"]="0:0:755"
  ["/usr/local/bin/fern-firstboot"]="0:0:755"
  ["/root/customize_airootfs.sh"]="0:0:755"
)
