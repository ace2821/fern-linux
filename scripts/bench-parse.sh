#!/usr/bin/env bash
# Mierzy narzut Trinita: parsowanie usług i start procesu.
#
# Użycie:
#   scripts/bench-parse.sh              # wszystkie .service z systemu
#   scripts/bench-parse.sh plik1 plik2  # konkretne pliki
#
# Metodologia: 2 rozgrzewki (zimny cache), potem 7 prób; raportujemy
# min/mediana/max. Budżety (docs/wydajnosc.md) oceniamy po MEDIANIE —
# pojedyncza skrajna wartość przy obciążonym systemie to szum, nie kod.
# Sensowne jest porównywanie tego samego pomiaru przed i po zmianie.

set -euo pipefail
cd "$(dirname "$0")/.."

# Build release, bo debug mierzy kompilator, nie nasz kod.
cargo build --release --locked -q --manifest-path trinit/Cargo.toml -p trinit-parse -p trinit

if [ "$#" -gt 0 ]; then
    files=("$@")
else
    shopt -s nullglob
    files=(/usr/lib/systemd/system/*.service)
fi

if [ "${#files[@]}" -eq 0 ]; then
    echo "brak plików do zmierzenia" >&2
    exit 1
fi

echo "Plików: ${#files[@]}"

# Mierzy N prób komendy; wypisuje "min=A µs mediana=B µs max=C µs".
measure() {
    local label="$1"; shift
    local samples=()
    # Rozgrzewka: pierwsza próba płaci za cache i leniwe ładowanie stron.
    "$@" >/dev/null
    "$@" >/dev/null
    for _ in 1 2 3 4 5 6 7; do
        local start end
        start=$(date +%s%N)
        "$@" >/dev/null
        end=$(date +%s%N)
        samples+=( $(( (end - start) / 1000 )) )
    done
    local sorted
    sorted=$(printf '%s
' "${samples[@]}" | sort -n)
    local min median max
    min=$(printf '%s
' "$sorted" | sed -n '1p')
    median=$(printf '%s
' "$sorted" | sed -n '4p')
    max=$(printf '%s
' "$sorted" | sed -n '7p')
    printf '  %-14s min=%s µs  mediana=%s µs  max=%s µs
' "$label" "$min" "$median" "$max"
}

measure "parse" trinit/target/release/trinit-parse "${files[@]}"
# Poza PID 1 mierzymy tylko start procesu do kontroli PID.
# Inny kod wyjścia oznacza błąd testu. Czas bootu mierzymy w QEMU.
check_pid_guard() {
    local rc=0
    trinit/target/release/trinit 2>/dev/null || rc=$?
    [[ "$rc" == 1 ]]
}
measure "kontrola PID" check_pid_guard

# Plan startu (graf + sortowanie) na tych samych plikach.
if [ "${#files[@]}" -gt 1 ]; then
    measure "plan" trinit/target/release/trinit-parse --plan "${files[@]}"
fi

echo "Rozmiary:"
stat -c '  %s B  %n' trinit/target/release/trinit trinit/target/release/trinit-parse
