# Fern Linux

Lekka dystrybucja oparta na Arch Linux, która zamiast systemd używa własnego
inita **Trinit** napisanego w Rust. Usługi opisujemy w czytelnym TOML,
a pakiety Archa działają bez przepisywania. Pulpit to szybki kompozytor
labwc (Wayland) z górnym panelem Waybar, dolnym dockiem i menu Fuzzel.
BlinkWC z fern-panel jest oddzielną sesją testową.

- **Trinit** (`trinit`, `trinitd`, `trictl`) — PID 1, menedżer usług
  i narzędzie do sterowania nimi (`trictl status`, `start`, `stop`, ...).
- **Usługi w TOML** — pliki `.service` z pakietów Archa są tylko czytane,
  własne usługi Fern piszemy w TOML.
- **Pulpit labwc** — bez blura i ciężkich efektów, ma być szybko.

Strona projektu: <https://ace2821.github.io/fern-linux-site>

## Budowanie ISO

Są dwa warianty obrazu dla x86_64 i AArch64. Pełny uruchamia FE Installer
w Cage. Minimal uruchamia konsolę roota z NetworkManagerem i narzędziami
do ręcznej instalacji. Nie zawiera FE Installera ani archinstall.

Do budowy użyj osobnej maszyny z Arch Linux, `archiso`, `sudo` i Pythonem
z modułem Pillow. Wybierz architekturę maszyny budującej lub ustaw
`FERN_ARCH`. Skrypty używają programów z repozytoriów pacmana.
Samo `cargo build` nie aktualizuje pakietów na ISO. Po zmianie źródeł
przebuduj odpowiednie pakiety z `packaging/` i udostępnij je w repozytorium
wybranym przez profil.

```bash
./scripts/qemu/build-iso.sh full
./scripts/qemu/build-iso.sh minimal
```

Wynik znajdziesz w `build/vm/`. Pliki mają nazwy
`fern-linux-<data>-<arch>.iso` i `fern-linux-minimal-<data>-<arch>.iso`.

Na ARM64 celem testów jest maszyna QEMU `virt` z UEFI, VirtIO i jądrem
`linux-aarch64`. Profil korzysta z Arch Linux ARM i osobnego indeksu
Fern w `iso/pacman.aarch64.conf`. Do budowy potrzebne są klucze
Arch Linux ARM i możliwość uruchamiania binariów AArch64 w chroot.
Na x86_64 wymaga to dodatkowo QEMU user z binfmt_misc w maszynie
budującej. Samo ustawienie zmiennej środowiskowej nie zapewnia emulacji.
Obraz nie zawiera zestawu firmware dla konkretnych płytek ARM.
W instalatorze na ARM64 użyj GRUB-a. Triboot jest dostępny na x86_64.

## Uruchomienie

W QEMU z KVM skrypt tworzy `build/vm/install.img` o rozmiarze 20 GiB,
jeśli plik jeszcze nie istnieje. Ponowne uruchomienie używa tego samego
obrazu. Instalacja usuwa jego zawartość. Test bez okna ma limit 240 s
i zapisuje konsolę w `build/vm/serial-iso.log`. Kod 124 oznacza upływ limitu.

```bash
./scripts/qemu/run-iso.sh
./scripts/qemu/run-iso.sh 1800 stdio  # okno graficzne i konsola na terminalu
```

Skrypt domyślnie wybiera najnowszy pełny obraz x86_64. Możesz wskazać
inny plik przez `FERN_ISO`. Przykład dla ARM64 z zainstalowanymi
`qemu-system-aarch64` i firmware EDK II

```bash
FERN_ARCH=aarch64 FERN_ARM_EFI=/ścieżka/do/QEMU_EFI.fd ./scripts/qemu/run-iso.sh 1800 stdio
```

ARM64 używa osobnego dysku `build/vm/install-aarch64.img`.
Po instalacji odłącz ISO i uruchom maszynę z tego dysku w trybie UEFI.

## Instalacja

W sesji live **FE Installer** ustawia język, przygotowuje dysk, instaluje
system, wybrane środowisko i program rozruchowy. Profil labwc obejmuje
Foot, Firefox i Nemo. Przy instalacji bez sieci wybierz labwc lub terminal.

Po uruchomieniu z dysku otwiera się **fern-setup**. Utwórz konto,
wybierz sposób logowania, wyszukaj opcjonalne pakiety i zdecyduj
o aktualizacji. Bez sieci pozostaw listę pustą i aktualizację wyłączoną.
Zakończ konfigurację i przejdź do sesji. Przy następnym rozruchu
system odczyta `/var/lib/fern/setup.done` i pominie kreator.
Testowy tryb wiersza poleceń FE z kontem nadal działa oddzielnie.

Od pełnego obrazu z 2 stycznia domyślną opcją logowania w kreatorze
dla pulpitu jest **SDDM**. Wybierz sesję **Fern (labwc)**. Pozostałe
opcje to tekstowy greetd i logowanie automatyczne. Profil terminalowy
uruchamia konsolę. Nowe ustawienia nie zmieniają już istniejących kont.

## Sterowanie labwc

Kliknij zegar na górnej belce, aby otworzyć centrum sterowania.
Panel odtwarzacza otworzysz kliknięciem tytułu lub prawym przyciskiem
na jednym z przycisków sterowania. Odtwarzacz musi obsługiwać MPRIS.
[Opis paneli i diagnostyka](https://ace2821.github.io/fern-linux-site/docs.html#waybar).

| Czynność | Skrót |
| --- | --- |
| Wyszukiwarka Fuzzel | Super, Alt+Spacja, Alt+F2 lub Super+Spacja |
| Terminal Foot | Ctrl+Alt+T lub Super+Enter |
| Pliki w Nemo | Super+E |
| Firefox | Super+B |
| Blokada ekranu | Super+L |
| Przełączenie i zamknięcie okna | Alt+Tab i Alt+F4 |
| Przyciągnięcie do krawędzi | Super+strzałka |
| Zmiana pulpitu | Ctrl+F1 do Ctrl+F5 |
| Menu zasilania | Ctrl+Alt+Delete |

Prawy przycisk na tapecie otwiera menu pulpitu. W docku po lewej są
skróty do trzech aplikacji, obok ikony otwartych okien. Wybór wyłączenia
lub restartu prosi o hasło sudo w terminalu.

Osobno można dodać repozytorium pakietów Fern do istniejącego Archa x86_64
w `/etc/pacman.conf` (przed `[core]`):

```ini
[fern]
SigLevel = Optional TrustAll
Server = https://ace2821.github.io/fern-linux-pkgs
```

Dla AArch64 dopisz `/aarch64` do adresu serwera. Pakiety Fern są
testowe i niepodpisane. Tę konfigurację stosuj w środowisku testowym,
tylko w sekcji Fern. Trinit jest dostępny jako pakiet `trinit`.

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
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Wszystko testujemy najpierw w QEMU, nie na prawdziwym dysku.
