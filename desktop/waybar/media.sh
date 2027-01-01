#!/bin/sh
# Media status for Waybar (read-only; MPRIS via playerctl)
# Usage: media.sh title|prev|play|next

mode="$1"
status=$(playerctl status 2>/dev/null)

json_text() {
  # $1 = text, $2 = class, $3 = tooltip
  text=$(printf '%s' "$1" | sed -e 's/\\/\\\\/g' -e 's/"/\\"/g')
  tip=$(printf '%s' "$3" | sed -e 's/\\/\\\\/g' -e 's/"/\\"/g')
  if [ -n "$3" ]; then
    printf '{"text": "%s", "class": "%s", "tooltip": "%s"}' "$text" "$2" "$tip"
  else
    printf '{"text": "%s", "class": "%s"}' "$text" "$2"
  fi
}

case "$mode" in
  prev)
    if [ -n "$status" ]; then json_text "󰒮" "ctrl" "Poprzedni utwór"; else json_text "" "idle" ""; fi
    ;;
  next)
    if [ -n "$status" ]; then json_text "󰒭" "ctrl" "Następny utwór"; else json_text "" "idle" ""; fi
    ;;
  play)
    if [ -z "$status" ]; then
      json_text "" "idle" ""
    elif [ "$status" = "Playing" ]; then
      json_text "󰏤" "ctrl" "Pauza"
    else
      json_text "󰐊" "ctrl" "Odtwarzaj"
    fi
    ;;
  title)
    if [ -z "$status" ]; then
      json_text "Brak odtwarzania" "idle" "Nic nie jest odtwarzane"
    else
      track=$(playerctl metadata --format '{{artist}} — {{title}}' 2>/dev/null)
      [ -z "$track" ] && track=$(playerctl metadata --format '{{title}}' 2>/dev/null)
      [ -z "$track" ] && track=$(playerctl metadata xesam:url 2>/dev/null)
      [ -z "$track" ] && track="Brak odtwarzania"
      json_text "$track" "playing" "Odtwarzane"
    fi
    ;;
esac
