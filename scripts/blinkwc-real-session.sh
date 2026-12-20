#!/usr/bin/env bash
# Prawdziwa sesja BlinkWC wybierana z SDDM (Wayland, labwc + nasz panel/dock).
#
# Użycie: wybierz „BlinkWC" w SDDM. Do testu w istniejącej sesji:
#   WLR_BACKENDS=wayland WLR_RENDERER=pixman scripts/blinkwc-real-session.sh
set -euo pipefail
cd /home/oliwier/FernLinux

export GTK_THEME=Adwaita-dark
export XDG_CURRENT_DESKTOP=BlinkWC
export XDG_SESSION_DESKTOP=BlinkWC

exec labwc -C "$PWD/desktop/blinkwc/labwc"
