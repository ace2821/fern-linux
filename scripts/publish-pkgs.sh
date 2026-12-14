#!/usr/bin/env bash
# Buduje pakiet `trinit`, aktualizuje repo pacman Fern Linux na GitHub
# Pages (gałąź gh-pages w ace2821/fern-linux-pkgs) i kopiuje źródła
# (PKGBUILD + tarball) na gałąź main tego repo.
#
# Użycie: ./scripts/publish-pkgs.sh
# Wymaga: gh (zalogowany), makepkg, repo-add. Działa tylko w build/.

set -euo pipefail
cd "$(dirname "$0")/.."
REPO="ace2821/fern-linux-pkgs"
WORK="build/pkgs"
CLONE="$WORK/fern-linux-pkgs"

VER="$(grep -m1 '^version' trinit/Cargo.toml | sed 's/.*"\(.*\)".*/\1/')"
echo "== Trinit $VER =="

mkdir -p "$WORK/src"
# Tarball źródeł workspace (bez katalogu target/).
tar --exclude='trinit/target' -czf "$WORK/src/trinit-$VER.tar.gz" \
    --transform "s,^trinit/,trinit-$VER/," trinit

# --- zbuduj pakiet pacman ---
rm -rf "$WORK/pkgbuild"
mkdir -p "$WORK/pkgbuild"
cp packaging/trinit/PKGBUILD "$WORK/src/trinit-$VER.tar.gz" "$WORK/pkgbuild/"
PKG="$(cd "$WORK/pkgbuild" && makepkg -f --noconfirm 2>&1 | tail -3)"
echo "$PKG"
PKGFILE="$(ls "$WORK"/pkgbuild/trinit-"$VER"-*.pkg.tar.zst)"
echo "Pakiet: $PKGFILE"

# --- klon repo pakietów ---
if [ ! -d "$CLONE/.git" ]; then
    mkdir -p "$WORK"
    gh repo clone "$REPO" "$CLONE" -- --quiet
fi
cd "$CLONE"
git config user.name "ace2821"
git config user.email "$(gh api user -q .id)+ace2821@users.noreply.github.com"

# --- gałąź main: źródła PKGBUILD + tarball + README ---
git checkout main --quiet 2>/dev/null || git checkout -b main --quiet
mkdir -p trinit
cp ../pkgbuild/PKGBUILD trinit/PKGBUILD
cp ../src/trinit-"$VER".tar.gz trinit/
cp ../../../packaging/README-pkgs.md README.md
git add -A
if ! git diff --cached --quiet; then
    git commit -m "trinit: źródła pakietu $VER" --quiet
    git push --quiet origin main
    echo "== main zaktualizowana =="
fi

# --- gałąź gh-pages: dokładasz pakiet do ISTNIEJĄCEJ zawartości ---
# (NIGDY orphan od zera: repo-add ma widzieć WSZYSTKIE pakiety,
# inaczej baza zgubi trinit/triboot/fe-installer spoza bieżącego buildu.)
git fetch --quiet origin gh-pages
git checkout -B gh-pages origin/gh-pages --quiet
git pull --quiet origin gh-pages
cp "../pkgbuild/$(basename "$PKGFILE")" .
repo-add --quiet -n fern.db.tar.gz ./*.pkg.tar.zst >/dev/null
ln -sf fern.db.tar.gz fern.db
ln -sf fern.files.tar.gz fern.files
printf '<!doctype html><title>Fern Linux packages</title><h1>Fern Linux packages</h1><p>Repo pacman: [fern] Server = https://ace2821.github.io/fern-linux-pkgs</p>\n' > index.html
git add -A
git commit -m "repo: trinit $VER" --quiet
git push --quiet origin gh-pages
echo "== gh-pages zaktualizowana =="

# --- włącz GitHub Pages (pierwszy raz; potem błąd 409 ignorujemy) ---
gh api -X POST "repos/$REPO/pages" \
    -f "source[branch]=gh-pages" -f "source[path]=/" >/dev/null 2>&1 || true
echo "== Gotowe: https://ace2821.github.io/fern-linux-pkgs/ =="
