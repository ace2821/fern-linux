#!/usr/bin/env bash
# Fern Linux ISO: dostosowanie airootfs podczas buildu mkarchiso.
# Uruchamiane jako root w chroocie airootfs (mkarchiso: _make_customize_airootfs).
set -euo pipefail

echo "== Fern Linux: customize_airootfs =="

# Rebranding: os-release, hostname, issue, motd.
sed -i -e 's/^NAME=.*/NAME="Fern Linux"/' -e 's/^PRETTY_NAME=.*/PRETTY_NAME="Fern Linux"/' \
    -e 's/^ID=.*/ID=fern/' -e 's|^HOME_URL=.*|HOME_URL="https://ace2821.github.io/fern-linux-site/"|' \
    /usr/lib/os-release || true
grep -qx 'ID_LIKE=arch' /usr/lib/os-release || sed -i '/^ID=fern/a ID_LIKE=arch' /usr/lib/os-release
echo fern-linux > /etc/hostname
printf 'Fern Linux \\r (\\l)\n' > /etc/issue
printf 'Fern Linux\n' > /etc/motd


# --- konta i hasła (tylko obraz ISO/live) ---
# Root: hasło jak w obrazie testowym (konsola szeregowa do diagnostyki).
echo 'root:root' | chpasswd || true

# Użytkownik live: autologin na tty1; sesja instalatora podnosi się przez
# sudo do roota (backend partycjonuje dysk). sudo bez hasła tylko w live ISO.
if ! id live >/dev/null 2>&1; then
    live_groups=seat,video,input,audio,wheel
    getent group render >/dev/null && live_groups+=",render"
    useradd -m -s /bin/bash -G "$live_groups" live
fi
echo 'live:live' | chpasswd || true
printf 'live ALL=(ALL) NOPASSWD: SETENV: ALL\n' > /etc/sudoers.d/live
chmod 0440 /etc/sudoers.d/live

# Greeter greetd: dostęp do seata i urządzeń wideo.
usermod -aG seat,video greeter || true
usermod -aG seat,video sddm

# --- Calamares usunięty z ISO (FE Installer jest jedynym instalatorem) ---
# Configi/branding Calamaresa zostają w repo (historyczna specyfikacja
# backendu), ale nie jadą w ISO bez pakietu.
rm -rf /etc/calamares /usr/share/calamares

# --- pliki Fern Linux przygotowane przez build-iso.sh w /root/fern-files ---
for path in services-system services-user skel; do
    [[ -d "/root/fern-files/$path" ]] || { echo "Brak fern-files/$path" >&2; exit 1; }
done
if [ -d /root/fern-files ]; then
    install -d /usr/lib/fern/services
    cp -a /root/fern-files/services-system/. /usr/lib/fern/services/

    # fe-installer.toml uruchamia /usr/local/bin/fe-kiosk: Cage jako user
    # sesji, sam instalator jako root przez sudo NOPASSWD (backend
    # partycjonuje dysk). PipeWire zostaje usługą użytkownika live.
    install -d /home/live/.config/fern/services \
               /home/live/.config/gtk-3.0 \
               /home/live/.config/gtk-4.0
    cp -a /root/fern-files/services-user/. /home/live/.config/fern/services/
    cp -a /root/fern-files/desktop/gtk3-settings.ini /home/live/.config/gtk-3.0/settings.ini
    cp -a /root/fern-files/desktop/gtk3-settings.ini /home/live/.config/gtk-4.0/settings.ini
    chown -R live:live /home/live
    # Szkielet konta docelowego: instalator zakłada użytkownika poleceniem
    # `useradd -m`, więc komplet .config (usługi sesji, labwc, waybar)
    # musi już leżeć w /etc/skel squashfs — bez ~/.config/fern/services
    # sesja greetd (`trinit --user`) pada przy wczytywaniu usług (ENOENT).
    if [ -d /root/fern-files/skel ]; then
        cp -a /root/fern-files/skel/. /etc/skel/
    fi
    # PAM sesji greeterze greetd (tuigreet): bez tego pliku PAM wpada
    # w /etc/pam.d/other (pam_deny) i logowanie promptem nie działa.
    if [ -f /root/fern-files/desktop/greetd/pam.d-greetd-greeter ]; then
        install -Dm644 /root/fern-files/desktop/greetd/pam.d-greetd-greeter \
            /etc/pam.d/greetd-greeter
    fi
    # Profil logowania live (tty1): kiosk FE Installera od razu po autologin.
    # Czekamy na coldplug udev (GPU + klawiatura/mysz) i socket seatd. Bez
    # tego Cage startuje bez /dev/dri, bez urządzeń wejściowych albo bez
    # seata i pętla restartów tylko miga czarnym ekranem.
    # Shell ratunkowy: tty2 (getty-tty2).
    printf '%s\n' \
        '# Fern Linux live: kiosk FE Installera (tty1). Ratunkowy shell: tty2.' \
        'for _ in $(seq 1 60); do' \
        '  compgen -G "/dev/dri/card[0-9]*" >/dev/null && [ -n "$(ls /dev/input/by-path 2>/dev/null)" ] && [ -S /run/seatd.sock ] && break' \
        '  sleep 0.25' \
        'done' \
        'exec /usr/bin/trinit --user' > /home/live/.bash_profile
    chown live:live /home/live/.bash_profile
fi

# --- Usługi konsol live (tty1 kiosk, tty2 ratunek) ---
# Warianty z guardem /run/archiso: w zainstalowanym systemie plik nie
# istnieje, więc usługa kończy się kodem 0 (bez restartu) i nie zostawia
# autologinu live na tty1 ani roota na tty2. Backend FE nie czyści tych
# plików z celu, więc pilnuje tego profil ISO.
install -d /usr/lib/fern/services
cat > /usr/lib/fern/services/getty-tty1.toml <<'TOML'
# Tylko ISO live: tty1 = autologin live -> kiosk FE Installera.
# Poza live (/run/archiso brak) usługa nie startuje (guard w ExecStart).
[Unit]
Description = "Getty autologin live na tty1 (ISO live)"

[Service]
Type = "simple"
ExecStart = "/bin/bash -c '[ -d /run/archiso ] || exit 0; /usr/bin/agetty --noclear --autologin live tty1 38400; exit 1'"
Restart = "on-failure"
RestartSec = 1

[Install]
WantedBy = ["multi-user.target"]
TOML
cat > /usr/lib/fern/services/getty-tty2.toml <<'TOML'
# Tylko ISO live: tty2 = shell ratunkowy root (diagnostyka instalatora).
# Poza live (/run/archiso brak) usługa nie startuje (guard w ExecStart).
[Unit]
Description = "Shell ratunkowy root na tty2 (ISO live)"

[Service]
Type = "simple"
ExecStart = "/bin/bash -c '[ -d /run/archiso ] || exit 0; /usr/bin/agetty --autologin root tty2 38400; exit 1'"
Restart = "on-failure"
RestartSec = 1

[Install]
WantedBy = ["multi-user.target"]
TOML

# Po instalacji wszystkich fontów odbuduj indeks dla GTK, Waybara i Fuzzela.
fc-cache -f

# Zachowaj indeksy Archa dla wyszukiwarki przy pierwszym uruchomieniu.
for db in core extra; do
    if [[ -s /var/lib/pacman/sync/$db.db ]]; then
        install -Dm644 "/var/lib/pacman/sync/$db.db" "/usr/share/fern/$db.db"
    fi
done

# --- Plymouth: motyw Fern jako domyślny ---
if [ -d /usr/share/plymouth/themes/fern ]; then
    plymouth-set-default-theme fern || true
fi

# --- initramfs z naszym mkinitcpio.conf (hooki udev+plymouth) ---
# Pakiet linux-zen przy instalacji zbudował initramfs z domyślnym confem
# (hooki systemd) — przebudowujemy na Fernowy.
mkinitcpio -p linux-zen

echo "== Fern Linux: customize_airootfs gotowe =="
