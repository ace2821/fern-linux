# PLAN.md — etapy Fern Linux od zera do działającego systemu w QEMU

## Aktualizacja z 2 stycznia 2027

W profilach graficznych kreator proponuje SDDM. Sesja Fern uruchamia
labwc, a jeśli brakuje magistrali sesji, korzysta z dbus-run-session.
Waybar otwiera centrum sterowania i panel multimediów. Instrukcje
użytkownika znajdują się w website/docs.html oraz website/en/docs.html.

## Aktualizacja z 1 stycznia 2027

Profile pełne i Minimal mają osobne listy pakietów x86_64 oraz AArch64.
Minimal uruchamia lokalną konsolę do ręcznej instalacji. Celem ARM64
jest QEMU virt z UEFI i GRUB-em. Warianty ARM używają SquashFS z gzip.
Opis budowy i uruchomienia znajduje się w README.

Profil labwc wzorowany na konfiguracji właściciela ma górny Waybar
i osobny dolny dock w tym samym procesie. Skróty opisuje README.
Instalator graficzny przekazuje wybrany pulpit przez `/var/lib/fern/desktop`.
Przy pierwszym starcie usługę `firstboot-setup` obsługuje Cage z istniejącym
`fern-setup`. Konfigurator tworzy konto, ustawia logowanie, instaluje
wybrane pakiety i opcjonalnie aktualizuje system. Starsze opisy układu
i zakładania konta przez FE poniżej dotyczą poprzednich etapów.


Kolejność jest **obowiązkowa** (ustalona przez właściciela). Nie przeskakujemy
etapów. Każdy etap kończy się czymś, co da się zobaczyć lub uruchomić.

Legenda: ✅ zrobione · 🔄 w trakcie · ⬜ do zrobienia · 🕓 później (poza 0.1)

Stan na dziś: **etapy 0–8 ✅, następny etap 9 (PipeWire w sesji)**.

---

## Etap 0 — Fundamenty: repo, dokumenty, narzędzia ✅

**Cel:** mamy miejsce na pracę i wiemy, czym budować.

**Co powstaje:**
- Struktura katalogów, `AGENTS.md`, `PLAN.md`, `TODO.md`, `.gitignore`
- Repozytorium git (lokalne)
- Instalacja narzędzi (za zgodą właściciela): `rustup` (toolchain + target
  musl), `qemu-full`, `archiso`, `edk2-ovmf`

**Test:** `cargo --version`, `qemu-system-x86_64 --version` działają.

**Gotowe, gdy:** repo istnieje, a wszystkie narzędzia odpowiadają na `--version`.

**Ryzyko:** instalacja pakietów zmienia system → **wymaga zgody**.

---

## Etap 1 — Parser `.service`, część 1: format pliku ✅

**Cel:** umiemy przeczytać plik `.service` tak, jak robi to systemd
(przynajmniej strukturalnie).

**Co powstaje w `trinit/`:**
- Moduł `unit/ini.rs`: parser formatu INI systemd
  - sekcje `[Unit]`, `[Service]`, `[Install]`
  - `klucz=wartość`, spacje wokół `=`
  - komentarze `#` i `;`
  - kontynuacja linii przez `\` na końcu
  - wielokrotne klucze (np. `After=a.service` + `After=b.service` się sumują)
  - puste przypisania (`ExecStart=`) — resetowanie listy (systemd tak robi)
- Testy jednostkowe z fixtures w `trinit/tests/fixtures/`

**Test:** `cargo test` — zielone. Fixture z prawdziwego pliku Archa
(np. `/usr/lib/systemd/system/dbus.service` skopiowany do repo).

**Gotowe, gdy:** parser czyta wszystkie pliki `.service` z Archa bez paniki
i zwraca sensowne błędy po polsku.

**Uwaga:** to tylko struktura. Żadnego uruchamiania usług.

---

## Etap 2 — Parser `.service`, część 2: semantyka pól ✅

**Cel:** z tekstu robimy model `Unit`, z którym da się pracować.

**Co powstaje:**
- Typy: `Unit`, `ServiceConfig`, `InstallConfig`, `ServiceType`,
  `RestartPolicy`
- Pola: `Description`, `ExecStart`, `ExecStop`, `ExecReload` (opcjonalnie),
  `User`, `Group`, `Restart`, `RestartSec`, `After`, `Before`, `Requires`,
  `Wants`, `Environment`, `EnvironmentFile`, `WorkingDirectory`, `Type`,
  `RemainAfterExit`, `WantedBy`
- `ExecStart` z prefiksami systemd: `-` (ignoruj błąd), `@` (argv[0]
  inny), `+`/`!` (pełne uprawnienia) — przynajmniej rozpoznane i zapisane
- Poprawne dzielenie argumentów z cudzysłowami i spacjami
- CLI `trinit-parse <plik>` — wypisuje sparsowaną usługę (do debugowania)

**Test:** `cargo run -p trinit-parse -- /usr/lib/systemd/system/NetworkManager.service`
wypisuje sensowny opis; `cargo test` zielone.

**Gotowe, gdy:** dla 10 losowych usług z Archa CLI daje poprawne
`ExecStart` i zależności.

**Ryzyko:** cytowanie w systemd jest pokrętne. Jeśli nie jesteś pewien
zachowania, wpisz przypadek do `docs/decyzje.md` jako "uproszczenie 0.1".

---

## Etap 3 — Własny format TOML + model usług Fern Linux ✅

**Cel:** usługi Fern Linux piszemy po ludzku w TOML, a program je rozumie.

**Co powstaje:**
- `docs/format-uslug-toml.md` — opis formatu z przykładami
- Loader TOML (`serde` + `toml`) mapujący na ten sam model co `.service`
- Walidacja: brak `ExecStart`, zły `Type`, nieznane pole → czytelny błąd
- Przykłady w `services/system/` i `services/user/`

**Przykład formatu (roboczy):**

```toml
[Unit]
Description = "System bus DBus"
After = []
Wants = []

[Service]
Type = "simple"
ExecStart = "/usr/bin/dbus-daemon --system --nofork"
User = "messagebus"
Restart = "on-failure"
RestartSec = 2

[Install]
WantedBy = ["multi-user.target"]
```

**Test:** `cargo test` + CLI wypisuje usługę z TOML.

**Gotowe, gdy:** TOML i `.service` dają **ten sam** typ w pamięci (jedno
źródło prawdy dla menedżera).

---

## Etap 4 — Graf zależności i plan startu ✅

**Cel:** wiemy, w jakiej kolejności i co można odpalać równolegle.

**Co powstaje:**
- Budowa grafu z `After`, `Before`, `Requires`, `Wants`
- Rozwiązywanie `WantedBy` → targety (`multi-user.target`, `network.target`)
- Sortowanie topologiczne + wykrywanie cykli (czytelny błąd)
- Reguły: `Requires` — błąd blokuje zależne; `Wants` — tylko ostrzeżenie
- Testy: łańcuch, diament, cykl, brakująca usługa

**Test:** `cargo test`; CLI wypisuje plan startu (kolejne "fale" równoległe).

**Gotowe, gdy:** plan dla usług dbus → NetworkManager jest poprawny
(dbús najpierw, potem NM).

---

## Etap 5 — Menedżer usług (jeszcze nie PID 1) ✅

**Cel:** program, który naprawdę uruchamia, restartuje i zatrzymuje procesy.

**Co powstaje:**
- `trinitd` uruchamiany **ręcznie na hoście** (bez bycia PID 1)
- Start równoległy według planu z etapu 4
- `User`/`Group` (przez `std::os::unix::process::CommandExt` — bezpieczne API
  std; grupy dodatkowe przez `nix` i `initgroups`, jeśli będzie potrzebne)
- `WorkingDirectory`, `Environment`, `EnvironmentFile`
- `Type=simple`, `oneshot` (+ `RemainAfterExit`), `forking` (z `PIDFile`),
  `notify` (gniazdo `NOTIFY_SOCKET` + odbiór `READY=1`)
- `Restart=no|on-failure|always`, `RestartSec`, limit restartów (żeby nie
  zapętlić się w nieskończoność)
- Logi do `/run/trinit/log/<usługa>.log` + konsola
- `trictl stop/status` przez gniazdo Unix

**Test:** uruchamiamy na hoście z usługami-atrapami (`/bin/sleep`, skrypt
wypisujący tekst). Sprawdzamy: równoległość, restart po `kill`, `oneshot`.

**Zrobiona część (2026-12-12, „etap 5a”):**
- `trinitd <katalog> [--log-dir <katalog>]` startuje według planu:
  fala po fali, w jednej fali równolegle,
- startuje tylko `Type=simple`; szablony (`foo@.service`) i typy z innej
  listy (`notify`, `oneshot`, `forking`, `dbus`, `exec`, `idle`) są
  pomijane z komunikatem `[ POMIN ]`,
- `WorkingDirectory` i `Environment` działają; `EnvironmentFile=`
  (z `=` i z `-` dla opcjonalnych) są czytane,
- logi: `[START ]`, `[  OK  ]`, `[ FAIL ]`, `[ KONIEC]`,
  `[ POMIN]`, `[ UWAGA]`, `[STOP  ]`; plik na usługę,
- `SIGTERM` zatrzymuje w dobrej wierności (po 5 s `SIGKILL`),
- testy w `trinitd/tests/manager_start.rs`.

**Zrobiona część 5b (2026-12-12):**
- typy `simple`/`exec`/`idle`/`oneshot`/`forking`/`notify`/
  `notify-reload`/`dbus`, `User=`/`Group=`, `Restart=` (+ limit),
  `WatchdogSec`, `SuccessExitStatus`, `Restart*ExitStatus`,
  `Condition*`/`Assert*`, `BindsTo=`/`OnFailure=`, `ExecStopPost=`,
- transakcja bootu: `trinitd --target multi-user.target`,
- sygnały: `SIGTERM` = stop (procesy zatrzymane przez nas to nie błąd),
  `SIGUSR1` = reload usług notify-reload.

**Zrobiona część 5c (2026-12-12):** gniazdo sterowania
`/run/trinit/control.sock` + działające `trictl`
(status/start/stop/restart/reload/poweroff/reboot), autoryzacja
SO_PEERCRED (tylko właściciel albo root).

**Pozostałe luki (poza zakresem etapu 5, mierzone w zgodności):**
`ExecStartPre=`/`ExecStartPost=`, aktywacja gniazdami (`.socket`)
— etap 12, `PartOf=`/`Upholds=` propagacja.

**Gotowe, gdy:** 5 atrap startuje równolegle, jedna się wywala i wstaje
ponownie, `stop` zatrzymuje wszystko w rozsądnym czasie.

**Uwaga:** to jeszcze **nie** dotyka PID 1. Ryzyko dla hosta: zero
(procesy uruchamiane jako zwykły użytkownik).

---

## Etap 6 — Trinit jako PID 1 w QEMU ✅

**Cel:** prawdziwy init uruchamia system w maszynie wirtualnej.

**Co powstaje:**
- `trinit` (PID 1): montowanie `/proc`, `/sys`, `/dev` (devtmpfs),
  `/dev/pts`, `/dev/shm`, `/run`, `/tmp`, `/sys/fs/cgroup`,
  link `/etc/mtab` → `/proc/mounts`
- `hostname` z `/etc/hostname`, interfejs `lo` w górę
- Pętla zbierania zombie (`waitpid(-1, WNOHANG)` + `SIGCHLD`)
- Handlery `SIGTERM`/`SIGINT` → zatrzymaj `trinitd` → `reboot`/`poweroff`
- Start `trinitd` jako dziecka; jeśli padnie — restart z licznikiem
- `panic = "abort"` + hook, który loguje i robi czyste wyłączenie
- `trinit` linkowany **statycznie** (target `x86_64-unknown-linux-musl`),
  bo PID 1 startuje przed zamontowaniem bibliotek
- Skrypt `scripts/qemu/run.sh` (obraz z `build/root`, boot przez `-kernel`)

**Test:** QEMU, `-append "... console=ttyS0 init=/usr/bin/trinit"`.
Na konsoli: komunikaty montowania, `trinitd` startuje, `trictl poweroff`
wyłącza maszynę czysto.

**Zrobione (2026-12-12):** `trinit` (PID 1) montuje systemy wirtualne,
generuje machine-id, zbiera zombie, restartuje `trinitd` po awarii
i wyłącza maszynę po sygnale. Boot QEMU z `init=/usr/bin/trinit`
potwierdzony end-to-end (usługi smoke, SIGTERM demo, poweroff, exit 0).
Skrypty: `scripts/qemu/build-rootfs.sh`, `scripts/qemu/run.sh`.
Pomiar czasów: PID 1 -> trinitd 8 ms, fale 4 ms (szczegóły:
`docs/wydajnosc.md`); pełne porównanie z systemd/dinit — zadanie 11.
Poprawki po odbiorze: initramfs na hookach udev (switch-root
2,7 s -> 0,71 s) oraz prawdziwe rozróżnienie poweroff/reboot
(menedżer <-> PID 1: SIGTERM/SIGUSR1, PID 1 -> menedżer: SIGUSR2).

**Budżet wydajności (patrz `docs/wydajnosc.md`):** PID 1 → pierwsza usługa
< 50 ms, wszystkie usługi systemowe gotowe < 2 s, `trinit` statyczny < 1 MB.
Mierzymy znacznikami czasu na `ttyS0`.

**Gotowe, gdy:** system wstaje do konsoli, `Ctrl+A X` nie jest potrzebne
do wyłączenia, po `poweroff` QEMU się zamyka.

**Ryzyko:** błąd w PID 1 = kernel panic w VM (nie na hoście). To bezpieczne,
ale wymaga cierpliwości i logów na `ttyS0`.

---

## Etap 7 — Prawdziwe usługi systemowe: dbus, NetworkManager, Bluetooth ✅

**Cel:** sieć i Bluetooth działają pod Trinitem.

**Co powstaje:**
- Nasze TOML-e: `dbus.toml` (bezpośrednio `dbus-daemon --system`),
  `network-manager.toml`, `bluetooth.toml`
- Integracja `.service` z pakietów: Trinit czyta je i uruchamia
  (np. `NetworkManager.service`, `bluetooth.service`)
- `targety`: `multi-user.target`, `network.target`
- Generowanie `/etc/machine-id` przy pierwszym boocie
- Katalogi `/run/dbus`, `/run/NetworkManager`, uprawnienia
- Weryfikacja: czy potrzebny jest `polkit` (dla aplikacji GUI) — na tym
  etapie tylko root, GUI później

**Test w QEMU:** `ip a` pokazuje `lo` i interfejs sieciowy; `nmcli device
status` działa; `bluetoothctl show` nie zgłasza błędu.

**Gotowe, gdy:** `nmcli` widzi interfejs, a `systemctl` **nie jest**
potrzebny do niczego.

**Zrobione (2026-12-12):** w QEMU działają dbus (dbus-daemon; broker
wymaga aktywacji gniazdem — etap 12), NetworkManager (DHCP, ens3
connected) i Bluetooth (READY). Kluczowe odkrycie: przed NM muszą
wystartować `udev` + coldplug (`udevadm trigger --action=add`),
inaczej NM oznacza kartę jako unmanaged. Konsola gościa: agetty
autologin tylko w obrazie smoke (nigdy docelowo) +
`scripts/qemu/console_probe.py` do automatycznych testów.

---

## Etap 8 — greetd + labwc (pulpit jak GNOME, wersja surowa) ✅

**Cel:** po boocie pojawia się graficzny ekran logowania i pulpit.

**Co powstaje:**
- `greetd` + greeter. **Decyzja:** najpierw prosty greeter tekstowy
  (`tuigreet`) — pewny w QEMU; ładniejszy (`regreet`, GTK4) dopiero gdy
  reszta działa. (Do potwierdzenia z właścicielem.)
- Zarządzanie "seatem" bez logind: `seatd` **albo** `elogind` — wybór
  po teście, który działa z greetd/labwc (patrz `AGENTS.md`, pułapka 8)
- `trinit --user`: ta sama binarka, tryb sesji użytkownika, czyta
  `~/.config/fern/services/*.toml`
- `labwc` jako sesja Wayland, start z greetd
- `waybar` — górna belka (zegar, pulpit, głośność, sieć)
- Dock na dole + menu aplikacji (`fuzzel` lub podobne lekkie narzędzie)
- Konfiguracje w `desktop/`

**Test w QEMU:** okno QEMU pokazuje ekran logowania → po zalogowaniu
belkę u góry, dock na dole, tapetę, da się otworzyć terminal i menu.

**Gotowe, gdy:** da się zalogować, otworzyć aplikację i wylogować bez
zabijania PID 1.

**Zrobione (2026-12-12):** boot QEMU -> tuigreet (logowanie fern/fern
przez sondę konsoli) -> `trinit --user` -> labwc + waybar (belka z siecią
10.0.2.15, zegarem, CPU/RAM — zrzut ekranu). Seatd wybrany (działa bez
logind przy `-g seat`). Konfiguracje: `desktop/greetd`, `desktop/labwc`,
`desktop/waybar`. Odkrycia: PAM greetd-greeter, cytowanie `--cmd`,
pole `Tty=` dla greetd, `/run/shm` w PID 1 (szczegóły w decyzjach).

**Ryzyko:** brak logind to najczęstszy problem. Jeśli `seatd` nie zadziała,
próbujemy `elogind` — nie walczymy z tym na siłę.

---

## Etap 9 — PipeWire / WirePlumber w sesji użytkownika ⬜

**Cel:** dźwięk działa w pulpicie.

**Co powstaje:**
- Usługi użytkownika: `pipewire.toml`, `pipewire-pulse.toml`,
  `wireplumber.toml`
- Kolejność: pipewire → pipewire-pulse, wireplumber
- Test w QEMU z `-device intel-hda -device hda-duplex` (albo virtio-sound,
  jeśli dostępne w wersji QEMU)

**Test:** `wpctl status` widzi urządzenia; odtwarzacz gra dźwięk.

**Gotowe, gdy:** dźwięk jest w VM i nie wymaga roota.

**Zrobione (2026-12-12):** usługi sesji pipewire/pipewire-pulse/wireplumber;
QEMU z `-device intel-hda -device hda-duplex`: `wpctl status` pokazuje
sink „Built-in Audio Analog Stereo" jako domyślny, waybar jest klientem
PipeWire, `pactl info` odpowiada. Brak rtkit/sesyjnego busa = tylko błąd
w logu o priorytetach realtime, działanie bez zmian.

---

## Etap 10 — Wygląd "jak GNOME" ✅

**Cel:** wygląda znajomo i lekko.

**Co powstaje:**
- Motyw GTK (Adwaita), ikony, czcionki, kursory
- Układ belki: lewa strona = aktywności, środek = zegar, prawa = status
- Dock: autoukrywanie, ikony, podświetlenie aktywnej aplikacji
- Skróty klawiszowe jak w GNOME (Super = menu, itd.)
- **Bez blura i animacji** — zgodnie z założeniem "lekko i szybko"

**Test:** zrzut ekranu z QEMU wygląda jak uproszczony GNOME.

**Zrobione (2026-12-12) — korekta właściciela:** pasek jest na **dole**
jak w XFCE/Windows (nie belka GNOME u góry): przycisk Menu (fuzzel =
odpowiednik Whisker Menu), `wlr/taskbar` z przyciskami okien, tray
po prawej (sieć/audio/CPU/RAM/zegar). Tapeta swaybg (wygenerowana
grafika w repo), Adwaita-dark, ikony Adwaita, font DejaVu, skróty
labwca. Zrzut QEMU: okno foot + przycisk na taskbarze + tray.

---

## Etap 11 — Budowa ISO Fern Linux ✅ 2026-12-13 (najtrudniejszy)

**Cel:** jedno `fern-linux.iso`, które bootuje w QEMU do pulpitu.

**Co powstaje:**
- Profil `archiso` w `iso/`
- Pakiet `trinit` (PKGBUILD) z `provides=('systemd')` i
  `replaces=('systemd')` — bez tego `pacman` nie pozwoli usunąć systemd
- `systemd-libs` **zostaje** (potrzebne przez dbus/NetworkManager)
- Lokalne repo z naszymi pakietami (`repo-add`)
- `packages.x86_64`: baza + labwc + waybar + greetd + seatd/elogind + pipewire
- Konfiguracja `mkinitcpio` (bez hooków systemd, jeśli to możliwe)
- **Calamares** jako instalator w live ISO (wymóg właściciela):
  pakiet + konfiguracja (partycje, użytkownik, bootloader), uruchamiany
  z sesji live (labwc)
- `scripts/qemu/run-iso.sh`

**Test:** `qemu-system-x86_64 -cdrom build/fern-linux.iso ...` → ekran logowania
→ pulpit.

**Gotowe, gdy:** ISO bootuje w QEMU od zera do pulpitu i da się je wyłączyć.
✅ **Zrobione 2026-12-13:** ISO 1,6 GB bootuje do pulpitu live (autologin,
labwc+waybar), Calamares otwiera się z brandingiem Fern (Welcome).
Trinit jako pakiet z repo `[fern]` na GitHub Pages
(`scripts/publish-pkgs.sh`, repo `ace2821/fern-linux-pkgs`).
Uwaga: pakiet `trinit` NIE ma jeszcze `provides/replaces systemd`
— to osobny, późniejszy etap (inaczej pacstrap wywaliłby się na
zależnościach); pełny klikalny test instalacji na dysk przez
Calamaresa jest w TODO.

**Ryzyko:** zależności pacmana. Może się okazać, że trzeba "oszukać"
kilka pakietów. To etap na osobną sesję (albo dwie) i dużo cierpliwości.

---

## Etap 12 — FE Installer + triboot 🚧 (w trakcie, 2026-12-13)

**Cel:** własny instalator GUI bez pulpitu (Cage kiosk + GTK4):
język → sieć → dysk (wymaż/edytor) → użytkownik → DE/WM →
instalacja (kopia squashfs + pacman DE) → GRUB/triboot → reboot.
Szczegóły: `docs/fe-installer-architektura.md` (oracle),
`docs/fe-installer-ui.md` (designer), decyzje w `docs/decyzje.md`.
Podetapy 12a (kiosk spike) → 12b (backend CLI) → 12c (kreator v1)
→ 12d (DE po jednym) → 12e (edytor partycji) → 12f (triboot+i18n).
Calamares zostaje w ISO do zielonego 12c.

## Etap 13+ — 🕓 Poza wersją 0.1 (dawny „12+”)

- Aktywacja gniazdami (`.socket`) — potrzebne m.in. dla `dbus.socket`
- Timery (`.timer`)
- Montowania (`.mount`, `.automount`)
- `tmpfiles`/`sysusers` w Trinicie
- Własny dziennik zdarzeń (zamiast journala)
- `trictl` z ładniejszym `status`
- Aktualizacje systemu, instalator

---

## Kolejność zależności między etapami

```
0 (fundamenty)
 └─ 1 (parser: struktura)
     └─ 2 (parser: semantyka)
         └─ 3 (TOML)
             └─ 4 (zależności)
                 └─ 5 (menedżer na hoście)
                     └─ 6 (PID 1 w QEMU)
                         ├─ 7 (usługi systemowe)
                         ├─ 8 (pulpit)
                         │   └─ 9 (dźwięk)
                         │       └─ 10 (wygląd)
                         └─ 11 (ISO)
```

Etapy 7 i 8 można robić w dowolnej kolejności po 6, ale ISO (11) wymaga
wszystkich poprzednich.
