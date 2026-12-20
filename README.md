# Fern Linux

Lekka dystrybucja oparta na Arch Linux, która zamiast systemd używa własnego
inita **Trinit** napisanego w Rust. Usługi opisujemy w czytelnym TOML,
a pakiety Archa działają bez przepisywania. Pulpit to szybki kompozytor
labwc (Wayland) w stylu GNOME: górna belka, dock, menu aplikacji.

- **Trinit** (`trinit`, `trinitd`, `trictl`) — PID 1, menedżer usług
  i narzędzie do sterowania nimi (`trictl status`, `start`, `stop`, ...).
- **Usługi w TOML** — pliki `.service` z pakietów Archa są tylko czytane,
  własne usługi Fern piszemy w TOML.
- **Pulpit labwc** — bez blura i ciężkich efektów, ma być szybko.

Strona projektu: <https://ace2821.github.io/fern-linux-site>

## Pobieranie ISO

Obrazy ISO budujemy ze źródeł na komputerze z Arch Linuksem. Potrzebujesz
pakietu `archiso` (skrypt używa `mkarchiso` przez `sudo`) oraz QEMU do
uruchomienia obrazu:

```bash
./scripts/qemu/build-iso.sh
```

Gotowe ISO trafi do `build/vm/fern-linux-<data>-x86_64.iso`.

## Uruchomienie

Najprościej w QEMU (skrypt sam tworzy pusty dysk instalacyjny 20 GB,
`build/vm/install.img`, jeśli go nie ma):

```bash
./scripts/qemu/run-iso.sh
```

Na prawdziwym komputerze wypal ISO na pendrive i uruchom z niego.
Domyślnie startuje sesja live z instalatorem graficznym.

## Instalacja

W systemie live otwiera się **FE Installer** — graficzny instalator, który
przygotuje dysk, zainstaluje pakiety i skonfiguruje system. Wystarczy
przejść przez jego kroki.

Osobno można dodać repozytorium pakietów Fern do istniejącego Archa
w `/etc/pacman.conf` (przed `[core]`):

```ini
[fern]
SigLevel = Optional TrustAll
Server = https://ace2821.github.io/fern-linux-pkgs
```

i zainstalować Trinita: `sudo pacman -Sy trinit`.

## Dokumentacja

- `docs/` w tym repozytorium — decyzje, formaty, architektura
  (m.in. `komendy.md`, `format-uslug-toml.md`, `decyzje.md`,
  `fe-installer-architektura.md`, `wydajnosc.md`).
- <https://ace2821.github.io/fern-linux-site/docs.html> — dokumentacja
  na stronie projektu.

## Rozwój

Kod Trinita to workspace Cargo w `trinit/`:

```bash
cd trinit
cargo fmt
cargo clippy -- -D warnings
cargo test
```

Wszystko testujemy najpierw w QEMU, nie na prawdziwym dysku.
