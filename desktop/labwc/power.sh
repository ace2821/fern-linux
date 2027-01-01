#!/bin/sh
choice=$(printf '%s\n' "Zablokuj ekran" "Wyloguj" "Uruchom ponownie" "Wyłącz komputer" |
    fuzzel --dmenu --prompt='⏻  ' --width=26 --lines=4) || exit 0
case "$choice" in
    "Zablokuj ekran") swaylock -f ;;
    "Wyloguj") labwc --exit ;;
    "Uruchom ponownie") foot -T "Uruchom ponownie" sudo /usr/bin/trictl reboot ;;
    "Wyłącz komputer") foot -T "Wyłącz komputer" sudo /usr/bin/trictl poweroff ;;
esac
