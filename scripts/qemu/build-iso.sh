#!/usr/bin/env bash
# Buduje ISO Fern Linux (etap 11) z profilu iso/ przez mkarchiso.
#
# Użycie:  scripts/qemu/build-iso.sh [full|minimal]
# Wynik:   build/vm/fern-linux-*-{x86_64,aarch64}.iso
# Profil przygotowujemy bez roota. Pakiety, w tym FE i Trinit, instaluje
# mkarchiso przez pacstrap z repozytoriów wskazanych w iso/pacman.conf.
set -euo pipefail
cd "$(dirname "$0")/../.."

variant=${1:-full}
arch=${FERN_ARCH:-$(uname -m)}
case "$variant:$arch" in
    full:x86_64|minimal:x86_64|full:aarch64|minimal:aarch64) ;;
    *) echo "Nieobsługiwany wariant: $variant ($arch)" >&2; exit 2 ;;
esac
for tool in mkarchiso sudo; do
    command -v "$tool" >/dev/null || { echo "Brak narzędzia: $tool" >&2; exit 1; }
done


OUT="build/vm"
mkdir -p "$OUT"
BUILD=$(mktemp -d build/iso.XXXXXXXX)
WORK="$BUILD/profile"
mkdir "$BUILD/out"
echo "== Przygotowuję kopię profilu ISO w $WORK =="
prepare_full() {
python3 -c 'from PIL import Image' || { echo "Brak python-pillow" >&2; exit 1; }
cp -a iso "$WORK"

AIROOTFS="$WORK/airootfs"
# Getty szeregowy do diagnostyki. Konsole tty1 i tty2 generuje
# customize_airootfs.sh z zabezpieczeniem przed autologinem poza live.
install -Dm644 scripts/qemu/services/getty.toml "$AIROOTFS/usr/lib/fern/services/getty.toml"

# Pliki dla customize_airootfs.sh (użytkownik live, konfiguracje pulpitu).
FF="$AIROOTFS/root/fern-files"
install -d "$FF/services-system" "$FF/services-user" "$FF/desktop/greetd"
cp -a services/system/. "$FF/services-system/"
# Sesja live (12a): Cage+FE Installer zamiast labwc — pomijamy labwc.toml.
# (waybar/swaybg jechały z autostartu labwc, więc też znikają z live.)
for f in services/user/*.toml; do
    [ "$(basename "$f")" = "labwc.toml" ] && continue
    install -Dm644 "$f" "$FF/services-user/$(basename "$f")"
done
install -Dm644 desktop/gtk3-settings.ini "$FF/desktop/gtk3-settings.ini"
install -Dm644 branding/fern-symbol.png "$AIROOTFS/usr/share/icons/hicolor/512x512/apps/fern-linux.png"
# Motyw SDDM Fern: dostępny w systemie (używany dopiero, gdy SDDM jest greeterem).
install -d "$AIROOTFS/usr/share/sddm/themes"
cp -a desktop/sddm/fern "$AIROOTFS/usr/share/sddm/themes/fern"

# Szkielet domu użytkownika docelowego: customize_airootfs.sh kopiuje to
# drzewo do /etc/skel squashfs, a FE Installer zakłada konto poleceniem
# `useradd -m` — bez ~/.config/fern/services sesja greetd (`trinit --user`)
# pada przy wczytywaniu usług użytkownika (ENOENT, zweryfikowane w QEMU).
# Kiosk live (fe-installer.toml) NIE jedzie na cel — jest tylko w live home.
install -d "$FF/skel/.config/fern/services" \
    "$FF/skel/.config/labwc" "$FF/skel/.config/waybar" \
    "$FF/skel/.config/fuzzel" "$FF/skel/.config/gtk-3.0" \
    "$FF/skel/.config/gtk-4.0" "$FF/skel/.config/fastfetch"
for f in services/user/*.toml; do
    [ "$(basename "$f")" = "fe-installer.toml" ] && continue
    install -Dm644 "$f" "$FF/skel/.config/fern/services/$(basename "$f")"
done
install -Dm644 branding/tapety/wallhaven-oglrv9.jpg "$AIROOTFS/usr/share/backgrounds/wallhaven-oglrv9.jpg"
install -Dm644 desktop/labwc/menu.xml "$FF/skel/.config/labwc/menu.xml"
install -Dm644 desktop/labwc/environment "$FF/skel/.config/labwc/environment"
install -Dm755 desktop/waybar/media.sh "$FF/skel/.config/waybar/media.sh"
install -Dm755 desktop/labwc/panel.sh "$FF/skel/.config/labwc/panel.sh"
install -m644 desktop/labwc/{control-center,media-panel}.py "$FF/skel/.config/labwc/"
install -Dm755 desktop/labwc/power.sh "$FF/skel/.config/labwc/power.sh"
install -Dm644 desktop/mimeapps.list "$FF/skel/.config/mimeapps.list"
install -Dm644 desktop/xdg-terminals.list "$FF/skel/.config/xdg-terminals.list"
install -Dm644 desktop/labwc/rc.xml "$FF/skel/.config/labwc/rc.xml"
install -Dm644 desktop/labwc/themerc-override "$FF/skel/.config/labwc/themerc-override"
install -Dm644 desktop/labwc/autostart "$FF/skel/.config/labwc/autostart"
install -Dm644 desktop/waybar/config.jsonc "$FF/skel/.config/waybar/config.jsonc"
install -Dm644 desktop/waybar/style.css "$FF/skel/.config/waybar/style.css"
install -Dm644 desktop/fuzzel/fuzzel.ini "$FF/skel/.config/fuzzel/fuzzel.ini"
install -Dm644 desktop/gtk3-settings.ini "$FF/skel/.config/gtk-3.0/settings.ini"
install -Dm644 desktop/gtk3-settings.ini "$FF/skel/.config/gtk-4.0/settings.ini"
install -Dm644 branding/tapety/fern-lake.png "$AIROOTFS/usr/share/backgrounds/fern-lake.png"
install -Dm644 branding/tapety/wallhaven-j3515p.jpg "$AIROOTFS/usr/share/backgrounds/wallhaven-j3515p.jpg"
# PAM sesji greeterze greetd: bez /etc/pam.d/greetd-greeter PAM wpada
# w /etc/pam.d/other (pam_deny) — patrz pułapka 18 w AGENTS.md. Obrazy
# testowe (build-rootfs*.sh) ten plik instalują; cel ISO go nie miał.
install -Dm644 desktop/greetd/pam.d-greetd-greeter "$FF/desktop/greetd/pam.d-greetd-greeter"

install -Dm644 branding/fern-wordmark.png "$AIROOTFS/usr/share/plymouth/themes/fern/fern-wordmark.png"
# Logo Plymouth (zmniejszone z branding/fern-symbol.png).
python3 - "$AIROOTFS/usr/share/plymouth/themes/fern/fern-logo.png" <<'PYEOF'
import sys
from PIL import Image
logo = Image.open("branding/fern-symbol.png").convert("RGBA")
logo.thumbnail((128, 128))
logo.save(sys.argv[1])
print("== fern-logo.png (Plymouth):", logo.size)
PYEOF
}

if [[ "$variant" == minimal ]]; then
    iso-minimal/prepare.sh "$WORK" "$arch"
else
    prepare_full
fi

scripts/qemu/install-fetch.sh "$WORK/airootfs"

echo "== mkarchiso (sudo) =="
if [[ "$arch" == aarch64 ]]; then
    scripts/qemu/prepare-aarch64.sh "$WORK"
    sudo mkarchiso -v -r -w "$BUILD/work" -o "$BUILD/out" "$WORK"
else
    sudo setarch "$arch" mkarchiso -v -r -w "$BUILD/work" -o "$BUILD/out" "$WORK"
fi

# Wcześniejszy plik w build/vm nie jest dowodem sukcesu bieżącej budowy.
shopt -s nullglob
images=("$BUILD"/out/fern-linux-*-"$arch".iso)
if (( ${#images[@]} != 1 )) || [[ ! -s "${images[0]}" ]]; then
    echo "BŁĄD: oczekiwano jednego niepustego ISO w $BUILD/out" >&2
    exit 1
fi
size=$(stat -c %s "${images[0]}")
if (( size > 2700000000 )); then
    echo "BŁĄD: ISO ma $size B, limit to 2700000000 B" >&2
    exit 1
fi
mv -- "${images[0]}" "$OUT/"
echo "Gotowe: $OUT/${images[0]##*/} ($size B)"
