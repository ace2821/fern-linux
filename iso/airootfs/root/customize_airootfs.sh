#!/usr/bin/env bash
# Fern Linux ISO: dostosowanie airootfs podczas buildu mkarchiso.
# Uruchamiane jako root w chroocie airootfs (mkarchiso: _make_customize_airootfs).
set -euo pipefail

echo "== Fern Linux: customize_airootfs =="

# Rebranding: os-release, hostname, issue, motd.
sed -i -e 's/^NAME=.*/NAME="Fern Linux"/' -e 's/^PRETTY_NAME=.*/PRETTY_NAME="Fern Linux"/' \
    -e 's/^ID=.*/ID=fern/' -e 's|^HOME_URL=.*|HOME_URL="https://fern-linux.local/"|' \
    /usr/lib/os-release || true
grep -qx 'ID_LIKE=arch' /usr/lib/os-release || sed -i '/^ID=fern/a ID_LIKE=arch' /usr/lib/os-release
echo fern-linux > /etc/hostname
printf 'Fern Linux \\r (\\l)\n' > /etc/issue
printf 'Fern Linux\n' > /etc/motd


# --- konta i hasła (tylko obraz ISO/live) ---
# Root: hasło jak w obrazie testowym (konsola szeregowa do diagnostyki).
echo 'root:root' | chpasswd || true

# Użytkownik live: autologin greetd do sesji graficznej, sudo bez hasła
# (tylko w live ISO — slam do instalatora Calamares).
if ! id live >/dev/null 2>&1; then
    useradd -m -s /bin/bash -G seat,video,input,audio,wheel live
fi
echo 'live:live' | chpasswd || true
printf 'live ALL=(ALL) NOPASSWD: SETENV: ALL\n' > /etc/sudoers.d/live
chmod 0440 /etc/sudoers.d/live

# Greeter greetd: dostęp do seata i urządzeń wideo.
usermod -aG seat,video greeter || true

# --- pakiet Calamares z lokalnego pliku (build z AUR, patrz build-iso.sh) ---
if compgen -G "/root/packages/calamares-*.pkg.tar.zst" >/dev/null; then
    # Bez transakcji pacmana: w chroocie mkarchiso pacman nie widzi
    # wolnego miejsca na dysku. Zależności (kpmcore, qt6...) są już
    # w packages.x86_64, więc wystarczy rozpakować drzewo paczki.
    tar -xf /root/packages/calamares-*.pkg.tar.zst -C /
else
    echo "UWAGA: brak pakietu Calamares w /root/packages — ISO bez instalatora" >&2
fi

# --- pliki Fern Linux przygotowane przez build-iso.sh w /root/fern-files ---
if [ -d /root/fern-files ]; then
    install -d /usr/lib/fern/services
    cp -a /root/fern-files/services-system/. /usr/lib/fern/services/

    install -d /home/live/.config/fern/services \
               /home/live/.config/labwc \
               /home/live/.config/waybar \
               /home/live/.config/fuzzel \
               /home/live/.config/gtk-3.0 \
               /home/live/.config/gtk-4.0
    cp -a /root/fern-files/services-user/. /home/live/.config/fern/services/
    cp -a /root/fern-files/desktop/labwc/rc.xml /home/live/.config/labwc/rc.xml
    cp -a /root/fern-files/desktop/labwc/autostart-live /home/live/.config/labwc/autostart
    cp -a /root/fern-files/desktop/waybar/config.jsonc /home/live/.config/waybar/config.jsonc
    cp -a /root/fern-files/desktop/waybar/style.css /home/live/.config/waybar/style.css
    cp -a /root/fern-files/desktop/fuzzel/fuzzel.ini /home/live/.config/fuzzel/fuzzel.ini
    cp -a /root/fern-files/desktop/gtk3-settings.ini /home/live/.config/gtk-3.0/settings.ini
    cp -a /root/fern-files/desktop/gtk3-settings.ini /home/live/.config/gtk-4.0/settings.ini
    cp -a /root/fern-files/branding/wallpaper.jpg /home/live/.config/fern/wallpaper.jpg
    chown -R live:live /home/live
    # Profil logowania live (tty1): sesja graficzna od razu po autologin.
    # Czekamy na coldplug udev (GPU + klawiatura/mysz). Bez tego labwc
    # startuje bez /dev/dri i bez urządzeń wejściowych i po 5 próbach
    # restartu poddaje się (sprawdzone w QEMU, etap 11).
    printf '%s\n' \
        '# Fern Linux live: sesja graficzna zamiast shella.' \
        'for _ in $(seq 1 60); do' \
        '  [ -e /dev/dri/card0 ] && [ -n "$(ls /dev/input/by-path 2>/dev/null)" ] && break' \
        '  sleep 0.25' \
        'done' \
        'exec /usr/bin/trinit --user' > /home/live/.bash_profile
    chown live:live /home/live/.bash_profile
fi

# Autostart live: Calamares po zalogowaniu do sesji live.
# (labwc autostart w home/live dopisuje build-iso.sh z wariantem -live.)

# --- Plymouth: motyw Fern jako domyślny ---
if [ -d /usr/share/plymouth/themes/fern ]; then
    plymouth-set-default-theme fern || true
fi

# --- initramfs z naszym mkinitcpio.conf (hooki udev+plymouth) ---
# Pakiet linux-zen przy instalacji zbudował initramfs z domyślnym confem
# (hooki systemd) — przebudowujemy na Fernowy.
mkinitcpio -p linux-zen

echo "== Fern Linux: customize_airootfs gotowe =="
