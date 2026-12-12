#!/usr/bin/env bash
# Mierzy narzut Trinita: parsowanie usług i start procesu.
#
# Użycie:
#   scripts/bench-parse.sh              # wszystkie .service z systemu
#   scripts/bench-parse.sh plik1 plik2  # konkretne pliki
#
# Wyniki są tylko orientacyjne (maszyna, temperatura, cache). Sensowne jest
# porównywanie **tego samego** pomiaru przed i po zmianie.

set -euo pipefail
cd "$(dirname "$0")/.."

# Build release, bo debug mierzy kompilator, nie nasz kod.
cargo build --release -q --manifest-path trinit/Cargo.toml -p trinit-parse -p trinit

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

for i in 1 2 3 4 5; do
    start=$(date +%s%N)
    trinit/target/release/trinit-parse "${files[@]}" >/dev/null
    end=$(date +%s%N)
    echo "  parse:        $(( (end - start) / 1000 )) µs"
done

for i in 1 2 3; do
    start=$(date +%s%N)
    trinit/target/release/trinit >/dev/null
    end=$(date +%s%N)
    echo "  start trinit: $(( (end - start) / 1000 )) µs"
done

# Plan startu (graf + sortowanie) na tych samych plikach.
if [ "${#files[@]}" -gt 1 ]; then
    for i in 1 2 3; do
        start=$(date +%s%N)
        trinit/target/release/trinit-parse --plan "${files[@]}" >/dev/null
        end=$(date +%s%N)
        echo "  plan:         $(( (end - start) / 1000 )) µs"
    done
fi

echo "Rozmiary:"
stat -c '  %s B  %n' trinit/target/release/trinit trinit/target/release/trinit-parse
