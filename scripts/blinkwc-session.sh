#!/usr/bin/env bash
# Uruchamia testową sesję BlinkWC: nested labwc w bieżącej sesji Wayland.
#
# Użycie: scripts/blinkwc-session.sh
# Wymaga: labwc, nemo, fern-panel (target/debug), GTK Adwaita-dark.
set -euo pipefail
cd "$(dirname "$0")/.."

# Sesja deweloperska korzysta z lokalnej kompilacji, a poza nią z PATH.
if [ -x "$PWD/trinit/target/debug/fern-panel" ]; then
    export PATH="$PWD/trinit/target/debug:$PATH"
fi
export GTK_THEME=Adwaita-dark
export XDG_CURRENT_DESKTOP=BlinkWC
# Nested: labwc jako okno w bieżącej sesji (Wayland), render software.
export WLR_BACKENDS=wayland
export WLR_RENDERER=pixman

exec labwc -C desktop/blinkwc/labwc
