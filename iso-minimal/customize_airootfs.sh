#!/usr/bin/env bash
# Tylko w chroot obrazu live, po rozpakowaniu pakietów.
set -euo pipefail
sed -i -e 's/^NAME=.*/NAME="Fern Linux"/' -e 's/^PRETTY_NAME=.*/PRETTY_NAME="Fern Linux Minimal"/' \
    -e 's/^ID=.*/ID=fern/' -e 's|^HOME_URL=.*|HOME_URL="https://ace2821.github.io/fern-linux-site/"|' /usr/lib/os-release
echo 'Fern Linux Minimal' > /etc/issue
cat > /etc/motd <<'TEXT'
Fern Linux Minimal
  nmcli device status    Check network interfaces
  lsblk -f               List disks and filesystems
  pacstrap -h            Show manual installation options
  trictl poweroff        Shut down
TEXT
# Dostęp tylko przez lokalne konsole obrazu. Hasło roota pozostaje zablokowane.
passwd -l root
for tty in tty1 tty2 "$(< /root/serial-port)"; do
    cat > "/usr/lib/fern/services/getty-$tty.toml" <<TOML
[Unit]
After = ["udev-trigger.service", "network-manager.service"]
ConditionPathExists = "/run/archiso"
[Service]
Type = "simple"
ExecStart = "/usr/bin/agetty --noclear --autologin root $tty 115200"
Restart = "always"
RestartSec = 1
[Install]
WantedBy = ["multi-user.target"]
TOML
done
