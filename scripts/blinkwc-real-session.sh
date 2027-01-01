#!/usr/bin/env bash
# Prawdziwa sesja BlinkWC wybierana z SDDM (Wayland, labwc + nasz panel/dock).
#
# Użycie: wybierz „BlinkWC" w SDDM. Do testu w istniejącej sesji:
#   WLR_BACKENDS=wayland WLR_RENDERER=pixman scripts/blinkwc-real-session.sh
set -euo pipefail
cd "$(dirname "$0")/.."

# Sesja deweloperska korzysta z lokalnej kompilacji, a poza nią z PATH.
if [ -x "$PWD/trinit/target/debug/fern-panel" ]; then
    export PATH="$PWD/trinit/target/debug:$PATH"
fi
export GTK_THEME=Adwaita-dark
export XDG_CURRENT_DESKTOP=BlinkWC
export XDG_SESSION_DESKTOP=BlinkWC

exec labwc -C "$PWD/desktop/blinkwc/labwc"
