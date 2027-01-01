#!/usr/bin/env bash
# Instaluj wyłącznie w drzewie obrazu przygotowanym przez skrypt budujący.
set -euo pipefail
root=${1:?Brak katalogu obrazu}
[[ -d "$root" && ! "$root" -ef / ]] || exit 2
install -Dm644 branding/fern-ascii-fastfetch.txt "$root/usr/share/fern/fastfetch-ascii.txt"
install -Dm644 branding/fern-ascii-neofetch.txt "$root/usr/share/fern/neofetch-ascii.txt"
install -Dm644 branding/fern-ascii-pfetch.txt "$root/usr/share/fern/pfetch-ascii.txt"
install -Dm755 desktop/pfetch "$root/usr/local/bin/pfetch"
shift
for home in etc/skel root "$@"; do
    install -Dm644 desktop/fastfetch/config.jsonc "$root/$home/.config/fastfetch/config.jsonc"
    install -Dm644 desktop/neofetch/config.conf "$root/$home/.config/neofetch/config.conf"
done
