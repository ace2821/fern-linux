#!/usr/bin/env bash
# Test integracyjny fern-snap na PRAWDZIWYM obrazie btrfs (plik + loop mount).
#
# Scenariusz:
#   1. obraz 300M, mkfs.btrfs, top-level z @/@home/@snapshots/@var_cache/
#      @var_log/@tmp; @ wypełniony (boot/vmlinuz-*, etc/fern.toml, plik-test v1);
#      ESP to OSOBNY mały FAT32 (vfat) na loopie, nie katalog na ext4/tmpfs
#      hosta (S-2: rename+syncfs na FAT zachowuje się inaczej)
#   2. fern-snap create (manual) x2  -> ID1, ID2; list pokazuje obie
#   3. modyfikacja @ (plik-test v2) oraz @home (plik-home „po migawkach")
#   4. prune z wymuszonym limitem (max_count=1) -> ID1 usunięta, ID2 zostaje
#   5. uszkodzone metadane -> list raportuje [USZKODZONA], nie wywala się
#   6. promote ID2 -> @ wraca do v1, @home nietknięty, @failed-* istnieje
#      i jest zarejestrowany jako migawka, domyślny wpis Triboota dla @
#   7. delete + odrzucenie flag testowych w fpkg (S-6)
#   8. blokada współbieżności (K-2): zajęta blokada -> czytelny błąd;
#      dwa równoległe create -> spójny stan (liczba sukcesów = liczba migawek)
#   9. dziennik promocji (K-1): wstawiony dziennik + brak @ -> operacja
#      mutująca raportuje stan i komendę naprawczą
#
# Wymaga: sudo bez hasła (albo uruchomienie jako root), mkfs.btrfs, mkfs.vfat
# (dosfstools), losetup, flock. Sprząta loopy i montowania zawsze; katalog
# pracy usuwa po sukcesie (KEEP_WORK=1 zostawia go do inspekcji).
# Uruchamianie ręcznie:
#   bash trinit/fern-snap/tests/integration-btrfs.sh
# Zmienne: FERN_SNAP_TEST_DIR (domyślnie /tmp/opencode/fern-snap-it),
#          SKIP_BUILD=1 (nie buduj crate'a przed testem).

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
TRINIT_DIR="$(cd "$SCRIPT_DIR/../.." && pwd)"
BIN_DIR="$TRINIT_DIR/target/debug"
FSNAP="$BIN_DIR/fern-snap"
FPKG="$BIN_DIR/fpkg"

WORK="${FERN_SNAP_TEST_DIR:-/tmp/opencode/fern-snap-it}"
MNT="$WORK/mnt"
ESP="$WORK/esp"
ESP_IMG="$WORK/esp.img"
ROOTFS="$WORK/rootfs"
IMG="$WORK/img"
ROOT_UUID="11111111-2222-3333-4444-555555555555"
SUCCESS=0
LOOP=""
ESP_LOOP=""

case "$WORK" in
    /tmp/opencode/fern-snap-it*) ;;
    *) echo "FAIL: WORK musi być pod /tmp/opencode/fern-snap-it, jest: $WORK" >&2; exit 1 ;;
esac

if [ "$(id -u)" -eq 0 ]; then
    SUDO=()
else
    SUDO=(sudo)
fi

cleanup() {
    "${SUDO[@]}" umount "$ESP" 2>/dev/null || true
    "${SUDO[@]}" umount "$MNT" 2>/dev/null || true
    if [ -n "$LOOP" ]; then
        "${SUDO[@]}" losetup -d "$LOOP" 2>/dev/null || true
    fi
    if [ -n "$ESP_LOOP" ]; then
        "${SUDO[@]}" losetup -d "$ESP_LOOP" 2>/dev/null || true
    fi
    if [ "$SUCCESS" = "1" ] && [ "${KEEP_WORK:-0}" != "1" ]; then
        # Pliki na ESP/rootfs tworzyły binarki pod sudo (root) — zwykły rm
        # bywa za słaby, więc kasujemy przez sudo.
        "${SUDO[@]}" rm -rf "$WORK"
    fi
}
trap cleanup EXIT

die() { echo "FAIL: $*" >&2; exit 1; }

assert_eq_file() {
    local path="$1" expected="$2" actual
    actual="$("${SUDO[@]}" cat "$path")" || die "nie mogę przeczytać $path"
    [ "$actual" = "$expected" ] || die "$path: oczekiwano '$expected', jest '$actual'"
    echo "OK: $path == '$expected'"
}

assert_exists() { "${SUDO[@]}" test -e "$1" || die "powinno istnieć: $1"; echo "OK: istnieje $1"; }
assert_not_exists() { ! "${SUDO[@]}" test -e "$1" || die "nie powinno istnieć: $1"; echo "OK: nie istnieje $1"; }

write_root_file() {
    # $1 = ścieżka, $2 = treść (jedna linia)
    printf '%s\n' "$2" | "${SUDO[@]}" tee "$1" >/dev/null
}

extract_id() {
    # Pierwsze id migawki z wyjścia polecenia (podanego przez stdin).
    grep -oE '[0-9]{8}T[0-9]{6}-[a-z]+(-[a-z]+)?(-[0-9]+)?' | head -n 1
}

run_fsnap() {
    "${SUDO[@]}" "$FSNAP" --top "$MNT" --esp "$ESP" \
        --config "$MNT/@/etc/fern.toml" --target-root "$ROOTFS" \
        --root-uuid "$ROOT_UUID" "$@"
}

echo "=== fern-snap: test integracyjny btrfs ==="
echo "WORK=$WORK"

if [ "${SKIP_BUILD:-0}" != "1" ]; then
    (cd "$TRINIT_DIR" && cargo build -p fern-snap)
fi
[ -x "$FSNAP" ] || die "brak binarki $FSNAP (zbuduj: cargo build -p fern-snap)"
[ -x "$FPKG" ] || die "brak binarki $FPKG"

# --- 1. obrazy: btrfs (system) + FAT32 (ESP) i układ subwoluminów ----------
cleanup
mkdir -p "$MNT" "$ESP" "$ROOTFS"

# ESP jako prawdziwy FAT32 (S-2): atomic_write/rename/syncfs na vfat,
# a nie na ext4/tmpfs hosta. 64M wystarcza na testowe „kernele".
truncate -s 64M "$ESP_IMG"
mkfs.vfat -F 32 "$ESP_IMG" >/dev/null
ESP_LOOP="$("${SUDO[@]}" losetup -f --show "$ESP_IMG")"
echo "esp loop: $ESP_LOOP"
"${SUDO[@]}" mount -t vfat "$ESP_LOOP" "$ESP"
grep -q " $ESP vfat " /proc/mounts || die "ESP nie jest zamontowany jako vfat"

truncate -s 300M "$IMG"
mkfs.btrfs -q -f "$IMG"
LOOP="$("${SUDO[@]}" losetup -f --show "$IMG")"
echo "loop: $LOOP"
"${SUDO[@]}" mount -t btrfs "$LOOP" "$MNT"
for sub in @ @home @snapshots @var_cache @var_log @tmp; do
    "${SUDO[@]}" btrfs subvolume create "$MNT/$sub" >/dev/null || die "nie mogę utworzyć subwoluminu $sub"
done

"${SUDO[@]}" mkdir -p "$MNT/@/boot" "$MNT/@/etc"
write_root_file "$MNT/@/boot/vmlinuz-linux-zen" "FAKE-KERNEL-v1"
write_root_file "$MNT/@/boot/initramfs-linux-zen.img" "FAKE-INITRD-v1"
write_root_file "$MNT/@/plik-test.txt" "wersja v1"
write_root_file "$MNT/@home/plik-home.txt" "home-oryginal"
printf '%s\n' \
    '[snapshots]' \
    'enabled = true' \
    'max_count = 10' \
    'max_age_days = 14' \
    'max_disk_percent = 20' \
    'on_error = "fail-closed"' \
    | "${SUDO[@]}" tee "$MNT/@/etc/fern.toml" >/dev/null
echo "OK: przygotowano @ (kernel, fern.toml, plik-test v1) i @home"

# --- 2. create x2 + list ----------------------------------------------------
OUT="$(run_fsnap create --reason manual --description "pierwsza migawka testowa")"
echo "$OUT"
ID1="$(printf '%s' "$OUT" | extract_id)"
[ -n "$ID1" ] || die "nie udało się sparsować id pierwszej migawki"
echo "ID1=$ID1"
assert_exists "$MNT/@snapshots/$ID1"
assert_exists "$MNT/@snapshots/.meta/$ID1.toml"
assert_exists "$ESP/loader/entries/$ID1.conf"
assert_exists "$ESP/EFI/fern/kernels/$ID1/vmlinuz-linux-zen"
assert_exists "$ESP/EFI/fern/kernels/$ID1/initramfs-linux-zen.img"
assert_exists "$ROOTFS/boot/grub.d/40_fern-snapshots"
grep -q "rootflags=subvol=@snapshots/$ID1" "$ESP/loader/entries/$ID1.conf" \
    || die "wpis Triboota $ID1 bez rootflags do migawki"
grep -q "rootflags=subvol=@snapshots/$ID1" "$ROOTFS/boot/grub.d/40_fern-snapshots" \
    || die "fragment GRUB bez wpisu migawki $ID1"
echo "OK: wpis Triboota i GRUB dla $ID1 zawierają rootflags"

# Blokada pacmana w @ przed drugą migawką (jakby migawka powstała w trakcie
# transakcji): promote musi ją usunąć z NOWEGO @, a treści @failed nie ruszać.
"${SUDO[@]}" mkdir -p "$MNT/@/var/lib/pacman"
"${SUDO[@]}" touch "$MNT/@/var/lib/pacman/db.lck"

OUT="$(run_fsnap create --reason manual)"
echo "$OUT"
ID2="$(printf '%s' "$OUT" | extract_id)"
[ -n "$ID2" ] || die "nie udało się sparsować id drugiej migawki"
[ "$ID2" != "$ID1" ] || die "kolizja id: ID1 == ID2 == $ID1"
echo "ID2=$ID2"

OUT="$(run_fsnap list)"
echo "$OUT"
printf '%s' "$OUT" | grep -q "$ID1" || die "list nie pokazuje $ID1"
printf '%s' "$OUT" | grep -q "$ID2" || die "list nie pokazuje $ID2"
echo "OK: list pokazuje obie migawki"

# --- 3. modyfikacja @ i @home ----------------------------------------------
write_root_file "$MNT/@/plik-test.txt" "wersja v2"
write_root_file "$MNT/@home/plik-home.txt" "home po migawkach"
assert_eq_file "$MNT/@/plik-test.txt" "wersja v2"

# --- 4. prune z wymuszonym limitem ------------------------------------------
printf '%s\n' \
    '[snapshots]' \
    'enabled = true' \
    'max_count = 1' \
    'max_age_days = 365' \
    'max_disk_percent = 100' \
    'on_error = "fail-closed"' \
    > "$WORK/prune.toml"
OUT="$("${SUDO[@]}" "$FSNAP" --top "$MNT" --esp "$ESP" --config "$WORK/prune.toml" \
    --target-root "$ROOTFS" --root-uuid "$ROOT_UUID" prune)"
echo "$OUT"
printf '%s' "$OUT" | grep -q "Usuwam migawkę $ID1" || die "prune nie zgłosił usunięcia $ID1"
assert_not_exists "$MNT/@snapshots/$ID1"
assert_not_exists "$MNT/@snapshots/.meta/$ID1.toml"
assert_not_exists "$ESP/loader/entries/$ID1.conf"
assert_exists "$MNT/@snapshots/$ID2"
echo "OK: prune (max_count=1) usunął $ID1, zachował $ID2"

# --- 5. uszkodzone metadane nie wywracają list -------------------------------
write_root_file "$MNT/@snapshots/.meta/uszkodzona.toml" "to nie jest poprawny toml [["
OUT="$(run_fsnap list)"
echo "$OUT"
printf '%s' "$OUT" | grep -q '\[USZKODZONA\] uszkodzona' || die "list nie raportuje uszkodzonej migawki"
echo "OK: list raportuje uszkodzoną migawkę i działa dalej"
"${SUDO[@]}" rm -f "$MNT/@snapshots/.meta/uszkodzona.toml"

# --- 6. promote ID2 ----------------------------------------------------------
OUT="$(run_fsnap promote "$ID2")"
echo "$OUT"
printf '%s' "$OUT" | grep -q "\[  OK  \] promocja migawki $ID2" || die "promote nie zgłosił sukcesu"
printf '%s' "$OUT" | grep -q "usunięto nieaktualną blokadę pacmana z migawki" \
    || die "promote nie zgłosił usunięcia nieaktualnej blokady pacmana"
assert_not_exists "$MNT/@/var/lib/pacman/db.lck"
assert_eq_file "$MNT/@/plik-test.txt" "wersja v1"
assert_eq_file "$MNT/@home/plik-home.txt" "home po migawkach"
assert_not_exists "$MNT/@snapshots/$ID2"
assert_not_exists "$ESP/loader/entries/$ID2.conf"
FAILED_DIR="$("${SUDO[@]}" ls -d "$MNT"/@failed-* 2>/dev/null | head -n 1)"
[ -n "$FAILED_DIR" ] || die "brak katalogu @failed-* po promocji"
FAILED_TS="$(basename "$FAILED_DIR" | sed 's/^@failed-//')"
assert_exists "$MNT/@snapshots/$FAILED_TS-failed"
assert_exists "$MNT/@snapshots/.meta/$FAILED_TS-failed.toml"
assert_exists "$ESP/loader/entries/$FAILED_TS-failed.conf"
# Treści @failed nie ruszamy (wymaganie: blokadę usuwamy tylko z nowego @) -
# zarejestrowana migawka @failed wciąż ma przechwycony var/lib/pacman/db.lck.
assert_exists "$MNT/@snapshots/$FAILED_TS-failed/var/lib/pacman/db.lck"
assert_not_exists "$MNT/.fern-snap-promote.toml"
echo "OK: promote $FAILED_DIR zarejestrowany jako migawka $FAILED_TS-failed (cofnij cofnięcie)"
grep -q "rootflags=subvol=@ " "$ROOTFS/boot/grub.d/40_fern-snapshots" \
    || die "fragment GRUB po promocji nie ma domyślnego wpisu @ (rootflags=subvol=@ )"
if grep -q "$ID2" "$ROOTFS/boot/grub.d/40_fern-snapshots"; then
    die "fragment GRUB po promocji wciąż zawiera promowaną migawkę $ID2"
fi
echo "OK: fragment GRUB po promocji wskazuje @ i nie zawiera $ID2"

# K-3: domyślny wpis Triboota dla @ + kopie kernela bieżącego @ na ESP.
assert_exists "$ESP/loader/entries/fern.conf"
grep -q "rootflags=subvol=@ " "$ESP/loader/entries/fern.conf" \
    || die "domyślny wpis Triboota nie wskazuje subvol=@"
assert_exists "$ESP/EFI/fern/boot/vmlinuz-linux-zen"
echo "OK: domyślny wpis Triboota dla @ i kopie kernela @ na ESP"

# --- 7. delete + odrzucenie flag testowych w fpkg (S-6) ---------------------
OUT="$(run_fsnap create --reason manual)"
echo "$OUT"
ID3="$(printf '%s' "$OUT" | extract_id)"
[ -n "$ID3" ] || die "trzecia migawka nie powstała"
assert_exists "$MNT/@snapshots/$ID3"
OUT="$(run_fsnap delete "$ID3")"
echo "$OUT"
printf '%s' "$OUT" | grep -q "usunięto migawkę $ID3" || die "delete nie zgłosił usunięcia $ID3"
assert_not_exists "$MNT/@snapshots/$ID3"
assert_eq_file "$MNT/@/plik-test.txt" "wersja v1"
echo "OK: create + delete działają, @ bez zmian (v1)"

if "${SUDO[@]}" "$FPKG" --top "$MNT" snapshot 2>"$WORK/fpkg.err"; then
    die "fpkg powinien odrzucić flagę testową --top"
fi
grep -q "niedozwolone" "$WORK/fpkg.err" || die "fpkg nie wyjaśnił odrzucenia flagi (stderr: $(cat "$WORK/fpkg.err"))"
echo "OK: fpkg odrzuca flagi testowe (--top) czytelnym błędem"

# --- 8. blokada współbieżności (K-2) ---------------------------------------
LOCK="$MNT/.fern-snap.lock"
flock "$LOCK" sleep 5 &
HOLDER=$!
sleep 0.5
if OUT="$(run_fsnap create --reason manual 2>&1)"; then
    kill "$HOLDER" 2>/dev/null || true
    die "create powinien się nie udać przy zajętej blokadzie"
fi
echo "$OUT"
printf '%s' "$OUT" | grep -q "inna operacja migawki już trwa" \
    || die "brak czytelnego komunikatu o blokadzie"
wait "$HOLDER" 2>/dev/null || true
echo "OK: create przy zajętej blokadzie kończy się czytelnym błędem"

BEFORE_COUNT="$("${SUDO[@]}" find "$MNT/@snapshots" -maxdepth 1 -mindepth 1 -type d ! -name .meta | wc -l)"
# set +e w podshellu: przegrany create ma kod != 0, a i tak chcemy go zapisać.
(set +e; run_fsnap create --reason manual >"$WORK/par1.out" 2>&1; echo $? >"$WORK/par1.rc") &
P1=$!
(set +e; run_fsnap create --reason manual >"$WORK/par2.out" 2>&1; echo $? >"$WORK/par2.rc") &
P2=$!
wait "$P1" "$P2" || true
RC1="$(cat "$WORK/par1.rc")"
RC2="$(cat "$WORK/par2.rc")"
OK_COUNT=0
[ "$RC1" = "0" ] && OK_COUNT=$((OK_COUNT + 1))
[ "$RC2" = "0" ] && OK_COUNT=$((OK_COUNT + 1))
echo "OK: dwa równoległe create: kody $RC1 i $RC2"
[ "$OK_COUNT" -ge 1 ] || die "żaden z równoległych create nie wygrał"
for rc_file in "$WORK/par1.rc" "$WORK/par2.rc"; do
    if [ "$(cat "$rc_file")" != "0" ]; then
        grep -q "inna operacja migawki już trwa" "${rc_file%.rc}.out" \
            || die "przegrany create bez czytelnego komunikatu o blokadzie: $(cat "${rc_file%.rc}.out")"
    fi
done
AFTER_COUNT="$("${SUDO[@]}" find "$MNT/@snapshots" -maxdepth 1 -mindepth 1 -type d ! -name .meta | wc -l)"
[ "$((AFTER_COUNT - BEFORE_COUNT))" = "$OK_COUNT" ] \
    || die "liczba nowych migawek ($((AFTER_COUNT - BEFORE_COUNT))) != liczba sukcesów ($OK_COUNT)"
echo "OK: liczba migawek zgadza się z liczbą udanych create (żadnych wpisów-widm)"

# --- 9. dziennik promocji (K-1) --------------------------------------------
write_root_file "$MNT/.fern-snap-promote.toml" \
    'id = "20260101T000000-manual"'
printf '%s\n' 'failed_name = "@failed-20260101T000000-sim"' 'stage = "renamed"' \
    | "${SUDO[@]}" tee -a "$MNT/.fern-snap-promote.toml" >/dev/null
"${SUDO[@]}" mv "$MNT/@" "$MNT/@failed-20260101T000000-sim"
if OUT="$("${SUDO[@]}" "$FSNAP" --top "$MNT" --esp "$ESP" --config "$WORK/prune.toml" \
    --target-root "$ROOTFS" --root-uuid "$ROOT_UUID" prune 2>&1)"; then
    die "operacja mutująca powinna odmówić przy niedokończonej promocji"
fi
echo "$OUT"
printf '%s' "$OUT" | grep -q "niedokończona promocja" || die "brak raportu o niedokończonej promocji"
printf '%s' "$OUT" | grep -q "mv $MNT/@failed-20260101T000000-sim $MNT/@" \
    || die "brak dokładnej komendy naprawczej (mv @failed → @)"
echo "OK: operacja mutująca raportuje stan i komendę naprawczą"
"${SUDO[@]}" mv "$MNT/@failed-20260101T000000-sim" "$MNT/@"
"${SUDO[@]}" rm -f "$MNT/.fern-snap-promote.toml"
echo "OK: stan przywrócony, dziennik usunięty"

# --- 9b. dziennik na etapie `created`: wznowienie kończy promocję ----------
# Stan po power-off w promocji: nowy @ istnieje, @failed istnieje, migawka
# źródłowa istnieje. Wznowienie `promote <id>` musi dokończyć porządki
# (a nie zgłaszać "niejednoznaczny stan").
echo "== 9b: wznowienie promocji z etapu created =="
OUT="$(run_fsnap create --reason manual --description "wznowienie created")"
echo "$OUT"
ID3="$(printf '%s' "$OUT" | extract_id)"
[ -n "$ID3" ] || die "nie udało się sparsować id migawki do wznowienia"
"${SUDO[@]}" mv "$MNT/@" "$MNT/@failed-20260101T000001-sim"
"${SUDO[@]}" btrfs subvolume snapshot "$MNT/@snapshots/$ID3" "$MNT/@" >/dev/null
write_root_file "$MNT/.fern-snap-promote.toml" "id = \"$ID3\""
printf '%s\n' 'failed_name = "@failed-20260101T000001-sim"' 'stage = "created"' \
    | "${SUDO[@]}" tee -a "$MNT/.fern-snap-promote.toml" >/dev/null
if ! OUT="$(run_fsnap promote "$ID3" 2>&1)"; then
    echo "$OUT"
    die "wznowienie promocji z etapu created nie powiodło się"
fi
echo "$OUT"
printf '%s' "$OUT" | grep -q "wznawiam niedokończoną promocję" || die "brak komunikatu o wznowieniu"
if printf '%s' "$OUT" | grep -q "niejednoznaczny stan"; then
    die "wznowienie zgłosiło niejednoznaczny stan"
fi
[ ! -e "$MNT/.fern-snap-promote.toml" ] || die "dziennik nie został usunięty po wznowieniu"
echo "OK: wznowienie z etapu created kończy promocję"

# --- 10. trwałość wpisów na FAT32 po remount (S-2) -------------------------
# Odmontowanie i ponowne zamontowanie ESP pokazuje, że wpisy i kopie kernela
# naprawdę są na FAT, a nie tylko w cache. Pełny test utraty zasilania
# (power-off w trakcie commitu) jest niepraktyczny w tym skrypcie:
# TODO: fault-injection power-off na FAT w QEMU.
"${SUDO[@]}" umount "$ESP"
"${SUDO[@]}" mount -t vfat "$ESP_LOOP" "$ESP"
assert_exists "$ESP/loader/entries/fern.conf"
assert_exists "$ESP/EFI/fern/boot/vmlinuz-linux-zen"
echo "OK: wpisy i kopie kernela przetrwały remount FAT32 (syncfs zadziałał)"

SUCCESS=1
echo "=== TEST INTEGRACYJNY OK ==="
