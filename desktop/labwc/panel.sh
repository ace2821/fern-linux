#!/bin/sh
# Jeden panel naraz, także przy dwóch szybkich kliknięciach.
set -eu
case ${1:-} in
    control-center) other=media-panel ;;
    media-panel) other=control-center ;;
    *) exit 2 ;;
esac
: "${XDG_RUNTIME_DIR:?}"
dir="$HOME/.config/labwc"
exec 9>"$XDG_RUNTIME_DIR/fern-panel.lock"
flock 9
close_panel() {
    file="$XDG_RUNTIME_DIR/fern-$1.pid"
    [ -s "$file" ] || return 1
    pid=$(cat "$file") || return 1
    case "$pid" in ''|*[!0-9]*) return 1 ;; esac
    grep -Fzxq -- "$dir/$1.py" "/proc/$pid/cmdline" 2>/dev/null || return 1
    kill "$pid" 2>/dev/null
}
if close_panel "$1"; then exit 0; fi
close_panel "$other" || :
printf '%s\n' "$$" > "$XDG_RUNTIME_DIR/fern-$1.pid"
export LD_PRELOAD="${LD_PRELOAD:+$LD_PRELOAD:}libgtk4-layer-shell.so.0"
exec /usr/bin/python3 "$dir/$1.py" 9>&-
