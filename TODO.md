# TODO.md — najbliższe zadania (każde na maks. 1 sesję)

Zasada: **jedno zadanie = jeden etap pracy**. Zaczynaj od góry. Zadanie
zrobione → odhacz `[x]`, dopisz datę i jedno zdanie, jak sprawdzić, że działa.
Nie zaczynaj następnego bez "ok" właściciela.

## [x] SDDM, panele Waybara i dokumentacja — 2027-01-02

Po instalacji x86_64 zaloguj się w SDDM do sesji Fern (labwc).
Kliknij zegar, tytuł na środku i prawym przyciskiem ikony odtwarzania.
Sprawdź widoczność odtwarzacza przez playerctl -l. Testy, ograniczenia
i ścieżki opisuje [AUDYT.md](AUDYT.md).

## [x] Strona PL/EN i profile ISO — 2027-01-01

Sprawdź przełącznik języków na każdej podstronie, zdjęcie lasu w nagłówku
i linki w sekcji pobierania. Warianty obrazów i wymagania dla ARM opisuje README.
W Minimal po starcie ma być konsola, w pełnej wersji okno FE bez tapety.
Dziennik startowy Trinita powinien być po angielsku. W terminalu sprawdź
biało-zielone FE w Fastfetch i małe F w pfetch. Opcjonalny Neofetch
korzysta z oddzielnego pliku z kolorami i takim samym FE jak Fastfetch.

## [x] Pulpit, Plymouth i kreator pierwszego startu — 2027-01-01

W QEMU zainstaluj profil labwc i odłącz ISO. Po pierwszym rozruchu powinna
pojawić się karta fern-setup. Wyszukaj htop, zaznacz aktualizację i zakończ
konfigurację. Po zalogowaniu sprawdź dock, Super, Super+E i menu pulpitu.
Po restarcie ma wystąpić tylko ekran logowania. Wyniki są w [AUDYT.md](AUDYT.md).

**[ ] Przed wydaniem stabilnym** sprawdzić licencję tapety, podpisać
pakiety, przetestować Wi-Fi i pozostałe profile pulpitów.

## [x] Audyt, poprawki startu i instalacji oraz nowy wygląd Fern — 2026-12-31

Wyniki i otwarte decyzje opisuje [AUDYT.md](AUDYT.md). Przeszło 313 testów
Rust. W QEMU sprawdzono start ISO w UEFI i BIOS, instalację offline w UEFI,
logowanie do labwc, Menu, okna i trwałość zapisów po restarcie.

**Jak sprawdzić** — uruchom testowe ISO w QEMU z OVMF i pustym dyskiem,
zainstaluj labwc z GRUB bez dodatków, odłącz ISO, zaloguj się i otwórz Foot
z Menu. Szczegóły są w części 4 audytu.

**[ ] Przed wydaniem** uzgodnić podpisy, publikację i aktualizacje pakietów
Fern oraz ograniczenie dostępu diagnostycznego w live. Test Calamaresa
z zadania 19 nie opisuje obecnej ścieżki FE. Poniżej historyczne wpisy
z kolejnych etapów prac.


---

## 1. [x] Struktura repo + dokumenty — 2026-12-12

Powstały: `AGENTS.md`, `PLAN.md`, `TODO.md`, katalogi, `.gitignore`,
repozytorium git.

**Jak sprawdzić:** `ls -R ~/FernLinux` pokazuje strukturę z `AGENTS.md`.

---

## 2. [x] Doinstalować narzędzia — 2026-12-12

Zainstalowane: `rustup` (Rust 1.100.1, stable), `qemu-desktop`, `archiso`,
`edk2-ovmf` (QEMU/archiso — patrz adnotacja w commicie etapu 1; jeśli
któryś pakiet się nie pobrał, powtórz:
`sudo pacman -S --needed qemu-desktop archiso edk2-ovmf`).

**Jak sprawdzić:** `cargo --version` → `cargo 1.100.1`;
`qemu-system-x86_64 --version`; `mkarchiso -v --help` (pierwsze linie bez błędu).

**Uwaga:** instalacja wyszła poza folder projektu (za zgodą właściciela).
Odinstalowanie: `sudo pacman -Rns rustup qemu-desktop archiso edk2-ovmf`.

---

## 3. [x] Szkielet Cargo workspace — 2026-12-12

Workspace: `trinit-core` (biblioteka), `trinit` (PID 1, szkielet),
`trinitd` (menedżer, szkielet), `trictl` (narzędzie, szkielet).
Profil release: `panic = "abort"`, `opt-level = "z"`, `lto`, `strip`.
`trinit-core` ma `#![forbid(unsafe_code)]`.

**Jak sprawdzić:** `cargo run -p trinit` wypisuje "Trinit 0.1 — PID 1 (szkielet)".

---

## 4. [x] Parser INI: sekcje, klucze, komentarze — 2026-12-12

Plik `trinit/trinit-core/src/unit/ini.rs`. Obsługa `[Sekcja]`, `klucz=wartość`,
komentarzy `#` i `;`, pustych linii, wielu wystąpień klucza, końców linii
CRLF. 14 testów jednostkowych + 2 integracyjne na prawdziwych plikach Archa.

**Jak sprawdzić:** `cd trinit && cargo test` — 16 testów zielonych.
Dodatkowo: `target/debug/trinitctl parse <plik.service>` na 313 plikach
z `/usr/lib/systemd/system/` — 0 błędów.

---

## 5. [x] Parser INI: kontynuacja linii i wartości — 2026-12-12

Kontynuacja `\` (także dwa backslashe na końcu), wartości z `=` w środku,
pusta wartość, CRLF. Opisane w `docs/decyzje.md` (wraz z punktem
"do weryfikacji z systemd").

**Jak sprawdzić:** `cargo test -p trinit-core` — test
`dwabackslashe_na_koncu_zostawiaja_jeden_znak`.

---

## 6. [x] Parser `ExecStart`: prefiksy i dzielenie argumentów — 2026-12-12

Prefiksy `-`, `@`, `+`, `!`, `:` rozpoznane osobnymi polami. Tokenizer
obsługuje spacje, `"..."`, `'...'` i ucieczkę `\` w cudzysłowie podwójnym.

**Jak sprawdzić:** `cargo test -p trinit-core service::tests`.

---

## 7. [x] Parser `.service`: model usługi — 2026-12-12

`trinit-core/src/unit/service.rs`. Typy `Unit`, `ServiceConfig`,
`InstallConfig`, `ServiceType`, `RestartPolicy`, `ExecCommand`,
`EnvironmentFile`. Nieznane klucze → `warnings`, znane-ignorowane
(piaskownica, `Condition*`) → cisza. Filtr kluczy przetestowany na
322 plikach z Archa.

**Jak sprawdzić:** `cargo test -p trinit-core` — 32 testy jednostkowe
+ 7 integracyjnych.

---

## 8. [x] CLI `trinit-parse` — 2026-12-12

Nowy crate `trinit/trinit-parse`. Wypisuje model usługi po ludzku:
typ, `ExecStart` z flagami, zależności, `WantedBy`, ostrzeżenia.
Działa na wielu plikach naraz.

**Jak sprawdzić:**
`cargo run -p trinit-parse -- /usr/lib/systemd/system/NetworkManager.service`

---

## 9. [x] Model TOML + loader + walidacja — 2026-12-12

`trinit/trinit-core/src/unit/toml_unit.rs` + `docs/format-uslug-toml.md`.
TOML jest tłumaczony na sekcje INI i puszczany przez ten sam parser
(`Unit::from_ini`) — jedno źródło prawdy. Walidacja po polsku: brak
`ExecStart`, nieznana sekcja/klucz, zły `Type`/`Restart`, zły `Environment`.
Surowe wersje `serde = "=1.0.230"`, `toml = "=1.2.3"`.
Przykłady: `services/system/dbus.toml`, `services/system/network-manager.toml`,
`services/user/labwc.toml`.

**Jak sprawdzić:** `cargo test` (53 testy) oraz
`cargo run -p trinit-parse -- ../services/system/dbus.toml`.

---

## 10. [x] Graf zależności + plan startu — 2026-12-12

`trinit/trinit-core/src/graph.rs`. Kolejność tylko z `After`/`Before`
(`Requires`/`Wants` nie wymuszają kolejności — tak jak w systemd).
Fale startu, deterministyczne sortowanie alfabetyczne, wykrywanie cykli,
brakujące nazwy (`basic.target`, `dbus.socket`) w osobnej liście.
CLI: `trinit-parse --plan <katalog>`.
Na 322 prawdziwych usługach: plan buduje się (cykle z Archa są
przerywane z ostrzeżeniami, jak systemd), brakujące nazwy typu
`.socket` są w `missing`.

**Jak sprawdzić:** `cargo run -p trinit-parse -- --plan ../services`
oraz `cargo run -p trinit-parse -- --plan /usr/lib/systemd/system`.

---

## 11. [ ] Pomiar bootu w QEMU (etap 6)

Po pierwszym działającym PID 1 zmierzyć i wpisać do `docs/wydajnosc.md`:
- czas od „Run /init as init process” do pierwszej usługi,
- czas do wszystkich usług systemowych,
- porównanie z Arch + systemd i (jeśli dostępny) Arch + dinit,
  ta sama maszyna i konfiguracja QEMU.

**Jak sprawdzić:** logi na `ttyS0` ze znacznikami czasu.

**Wstępny pomiar (etap 6, 2026-12-12):** PID 1 startuje przy
switch-root ok. 2,7 s od jądra (głównie initramfs z hookami systemd);
od startu PID 1: trinitd po **8 ms**, fale po **4 ms**. Pełne
porównanie Arch+systemd i Arch+dinit w tym samym QEMU — nadal do
zrobienia (to zadanie).

---

## 12. [ ] Menedżer usług `trinitd` (etap 5)

Największy kawałek przed PID 1. Rozbity na mniejsze kroki:

1. [x] start procesów z planu (fala po fali, w fali równolegle) —
   „etap 5a” (`trinitd/src/manager.rs`, testy `trinitd/tests/manager_start.rs`)
2. [x] gniazdo sterowania `/run/trinit/control.sock` + protokół tekstowy
   (`status`, `start`, `stop`, `restart`, `reload`, `poweroff`) i `trictl`
   po drugiej stronie — 5c (testy `control_socket.rs`),
3. [x] `User`/`Group` (jedyne `unsafe`: `pre_exec` z setgroups/
   setgid/setuid przez nix; bez roota usługa z obcym User= dostaje
   błąd zamiast ruszyć z cudzymi uprawnieniami) — 5b,
4. [x] `WorkingDirectory`, `Environment`, `EnvironmentFile` — działają,
5. [x] `Type=oneshot` (+ `RemainAfterExit`), `forking` (`PIDFile`) — 5b,
6. [x] `Type=notify` (`NOTIFY_SOCKET` + `READY=1`), `notify-reload`
   (SIGUSR1), `Type=dbus` (czekanie przez busctl) — 5b,
7. [x] `Restart` + `RestartSec` + limit restartów (bez pętli) — 5b,
8. [x] `stop` całego drzewa + kolejność odwrotna do startu — 5b,
9. [x] logi `[  OK  ]` / `[ FAIL ]` + plik na usługę — działają (5a),
10. [x] nadpisania administratora z `/etc/fern/services` mają priorytet nad
   `/usr/lib/fern/services` (2026-12-18, `--override-dir` w trinitd),
11. [x] kanoniczna usługa `mount-fstab` w `services/system/` — bez niej
   `/home` i pozostałe subwoluminy nie były montowane w zainstalowanym
   systemie (2026-12-18).

**Jak sprawdzić:** 5 atrap startuje równolegle, jedna pada i wstaje
ponownie, `trictl stop` zatrzymuje wszystko w < 2 s.

**Zgodność (miara, `trinit-parse --compat`):** transakcja bootu
multi-user.target = **83,3%** (322 definicje: 56,5%). Sweet spot
80–90% dotyczy transakcji bootu — większości usług realnie
startujących. Szczegóły: `docs/wydajnosc.md`.

---

## 13. [x] Trinit jako PID 1 w QEMU (etap 6) — 2026-12-12

`trinit/trinit/src/main.rs`: mounty wirtualne (z tolerancją „już
zamontowany”), machine-id, reap zombie przez SIGCHLD+waitpid(-1),
supervision trinitd z backoffem, poweroff po sygnale. Menedżer
z flagą `--stay-alive`. Obraz: `scripts/qemu/build-rootfs.sh`
(pacstrap + mkfs.ext4 -d), boot: `scripts/qemu/run.sh`.
Wstępny pomiar: PID 1 -> trinitd 8 ms, fale 4 ms w QEMU.

**Jak sprawdzić:** `./scripts/qemu/build-rootfs.sh && ./scripts/qemu/run.sh`
— maszyna sama się wyłącza po ok. 20 s (usługa poweroff-demo),
QEMU kończy z kodem 0, w `build/vm/serial.log` widać `[START ]`,
`[ KONIEC]`, `[STOP  ]` i `Reboot: Power down`.

---

## 14. [x] Prawdziwe usługi: dbus, NM, Bluetooth (etap 7) — 2026-12-12

Pakiety `dbus networkmanager bluez` w rootfs-ie; usługi TOML:
`dbus.toml` (dbus-daemon — broker wymaga aktywacji gniazdem),
`network-manager.toml`, `bluetooth.toml`, oraz odkryte w boocie
`udev.toml` + `udev-trigger.toml` (coldplug przed NM — bez tego karta
jest unmanaged). Konsola gościa: agetty autologin (tylko smoke) +
`console_probe.py`. W QEMU: ens3 connected (DHCP), dbus/NM/bluetooth
running w `trictl status`.

**Jak sprawdzić:** `SMOKE_POWER_OFF=0 ./scripts/qemu/build-rootfs.sh`
i `python3 scripts/qemu/console_probe.py "sleep 8; nmcli device status; ip -brief addr"`.

---

## 15. [x] greetd + labwc (etap 8) — 2026-12-12

Pakiety greetd/greetd-tuigreet/labwc/waybar/seatd/fuzzel/foot/xorg-xwayland;
usługi `seatd.toml`, `greetd.toml` (z polem `Tty=/dev/tty1`);
`trinit --user` jako nadzorca sesji; użytkownik testowy `fern`;
konfiguracje w `desktop/`. W QEMU: logowanie tuigreet -> labwc + waybar
(zrzut ekranu 1280x800), sonda `--login-test` automatyzuje logowanie.

**Jak sprawdzić:** `SMOKE_POWER_OFF=0 ./scripts/qemu/build-rootfs.sh`
i `python3 scripts/qemu/console_probe.py --login-test --screenshot build/vm/desktop.ppm "sleep 6; pgrep -a labwc; pgrep -a waybar"`.

---

## 16. [x] PipeWire/WirePlumber w sesji (etap 9) — 2026-12-12

Usługi użytkownika pipewire/pipewire-pulse/wireplumber; QEMU
z intel-hda: sink Built-in Audio domyślny w `wpctl status`, waybar
jako klient PipeWire, `pactl info` działa. Poprawki przy okazji:
screendump greeterze przez fbgrab w gościu (monitor QEMU nie łapie
tekstowego VT1), konsola serialna smoke z hasłem root/root zamiast
autologin. Probe: `--login-test`, `--greeter-screenshot <png>`.

**Jak sprawdzić:** `SMOKE_POWER_OFF=0 ./scripts/qemu/build-rootfs.sh`
i `python3 scripts/qemu/console_probe.py --login-test "sleep 8; runuser -u fern -- env XDG_RUNTIME_DIR=/home/fern/.runtime wpctl status"`.

---

## 17. [x] Wygląd pulpitu: dolny pasek XFCE-style (etap 10) — 2026-12-12

Waybar na dole: Menu (fuzzel, odpowiednik Whisker Menu) + `wlr/taskbar`
+ tray (sieć/audio/CPU/RAM/zegar); tapeta swaybg; Adwaita-dark + ikony
Adwaita + DejaVu; skróty labwca. QEMU: zrzut z oknem foot i jego
przyciskiem na pasku.

**Jak sprawdzić:** `SMOKE_POWER_OFF=0 ./scripts/qemu/build-rootfs.sh`
i `python3 scripts/qemu/console_probe.py --login-test --screenshot build/vm/desktop.ppm "sleep 6; pgrep -a labwc"` — na zrzucie dolny pasek z Menu i otwartym footem.

---

## Pomysły na później (nie zaczynać bez "ok")

- Podpisywanie pakietów repo `[fern]` kluczem GPG (dziś `TrustAll`)
- Pakiet `trinit` z `provides=('systemd')` + `replaces=('systemd')`
  (etap docelowy z PLAN.md — dopiero gdy Trinit realnie zastąpi systemd)

- `trinit --user` (sesja użytkownika) — potrzebne w etapie 8
- Gniazdo Unix `/run/trinit/control.sock` + `trictl status`
- Logi w stylu `[  OK  ]` / `[ FAIL ]`
- Test dymny: boot QEMU w CI (GitHub Actions ma KVM? — do weryfikacji)

---

## 18. [x] Etap 11: live ISO z Calamares + repo pakietów `[fern]` — 2026-12-13

ISO 1,6 GB (limit 2,7 GB): autologin `live` → labwc + dolny pasek,
Calamares z brandingiem Fern. Trinit instalowany jako pakiet pacman
z repo `[fern]` (GitHub Pages, `ace2821/fern-linux-pkgs`);
publikacja: `scripts/publish-pkgs.sh`. Poprawki coldplug/drm
(pułapki 23–28 w AGENTS.md), VT-ack w `trinit --user`.

**Jak sprawdzić:** `./scripts/qemu/build-iso.sh` i
`python3 scripts/qemu/console_probe.py --iso --screenshot build/vm/iso-desktop.ppm "sleep 25; pacman -Q trinit; pgrep -a calamares"` — Calamares OK, trinit 0.1.0-1.

---

## 19. [x] Klikalny test Calamares — nieaktualne (2026-12-18)

Calamares usunięty z ISO: instalatorem jest FE Installer (Cage kiosk),
a jego backend przeszedł test instalacji i bootu z dysku w QEMU.

## 19a. [ ] Klikalny test FE Installera w live ISO (następca zad. 19)

Przejść kreator na pusty `build/vm/install.img`: partycje (erase),
użytkownik, instalacja, reboot do zainstalowanego systemu.
Do zrobienia ręcznie w oknie QEMU (`scripts/qemu/run-iso.sh`)
albo przez sendkey w probe — najpierw ręcznie.

---

## 20. [ ] Etap 12: FE Installer + triboot 🚧 (w trakcie) — 2026-12-13

Właściciel wybrał: fullscreen bez pulpitu (Cage), własny kreator
w Rust (GTK4), sieć jako pierwszy ekran po języku, pełny edytor
partycji, wybór DE/WM (8 opcji), bootloader GRUB/triboot,
auto-reboot, shell tty2 przy awarii. Podetapy 12a–12f wg
`docs/fe-installer-architektura.md`. Zrobione na razie: szkielet
`trinit/fe-installer` (język+sieć, kompiluje się), specyfikacje
UI/architektury, strona WWW (zad. 21). Triboot ZROBIONY (fork `ace2821/triboot`, pakiet `triboot` w [fern],
boot na VM jeszcze bez testu — 12f). **12a spike zaliczony
2026-12-13:** pakiet `fe-installer` w [fern], ISO bootuje
Cage+FE fullscreen (ekran języka 6 języków), zabicie FE =
nadzorca restartuje (sonda, `build/vm/iso-fe.png`).
**12b/12c backend ZROBIONY 2026-12-18:** moduły `installer_backend.rs`,
`partitioning.rs`, `btrfs_subvolumes.rs`, `fstab_generator.rs`,
`system_copy.rs`, `user_setup.rs`, `bootloader.rs`, `reboot.rs`; ekran 7
podpięty do prawdziwych kroków. Test w QEMU na pustym dysku 10 GiB:
instalacja 7/7 OK (GRUB i Triboot), zainstalowany system bootuje z dysku
przez UEFI → Trinit → greetd.
**UI domknięte 2026-12-18:** poprawki z `docs/fe-installer-ui-review.md`
(responsywność <900 px, zawijanie etykiet, blokady „Dalej", dialog wymazania,
fokus/fonty) + tryb `--self-test`: 0 przekroczeń na 24 pomiarach
(1280×800 / 1024×600 / 800×600). Pakiet `fe-installer 0.1.0-12` w [fern]
(ESP 1 GiB dla Triboota + jawne zależności narzędzi).
**Integracja ISO ZROBIONA 2026-12-18 (bez budowania):** live startuje
Cage + FE, Calamares usunięty, zależności backendu w `packages.x86_64`,
walidacja statyczna 160/160 pakietów i 60/60 binarnek ma dostawcę.
ISO z FE zbudowane i zweryfikowane 2026-12-18
(`build/vm/fern-linux-2026.12.18-x86_64.iso`, 1,63 GB): live Cage+FE działa,
instalacja CLI na pusty dysk (GRUB i Triboot) + boot przez OVMF do greetd,
ESP 1 GiB przy Triboot. Klikany przebieg GUI wykonany 2026-12-18: pełna instalacja przeszła,
wykrył dwa błędy (brak montowania `/home` z fstab, restart z GUI) — oba
naprawione.
**2026-12-19:** ISO `fern-linux-2026.12.19` zbudowane (fe-installer
0.1.0-15). W live wykryte i naprawione dwa kolejne błędy (zweryfikowane
wstrzykniętym pakietem 0.1.0-16): DNS w chrootcie (brak `/etc/resolv.conf`,
stub 127.0.0.53 → DNS z nmcli) i końcowe odmontowanie celu (leniwy umount
zamiast błędu). Instalacja CLI: `INSTALL_RC=0`, autologin labwc działa,
`git`/`htop` zainstalowane. **Zostało:** odblokować keyring, opublikować
fe-installer 0.1.0-16 i przebudować ISO (git push czeka na token GitHub).

**Jak sprawdzić (12a):** po publikacji pakietu `fe-installer`
i przełączeniu autostartu ISO na Cage — zrzut ekranu instalatora
z sondy `--iso` (jak w etapie 11).

---

## 21. [x] Strona WWW projektu — 2026-12-13

Prosta strona statyczna (HTML/CSS, bez JS): index/Downloads/Docs/
Github. Publikacja: https://ace2821.github.io/fern-linux-site/
(repo `ace2821/fern-linux-site`, GitHub Pages z gałęzi main;
źródła w `website/`). Agent designer.

---

## 22. [ ] Triboot: migawki btrfs przed aktualizacją + rollback 🚧 (w trakcie)

Automatyczna migawka `@` (system; `/home` osobno, nietknięty) przed dużą
aktualizacją (kernel/glibc/trinit/pełny `-Syu`) i ręczna na żądanie;
retencja 10 migawek / 14 dni / 20% dysku; boot migawki readonly
i świadoma promocja przez `fpkg rollback`; `@failed-*` bootowalny jako
migawka „cofnij cofnięcie”.

- [x] model + `fern.toml` + parser rozmiaru migawki (`trinit-core/src/snapshot/`)
- [x] obraz testowy btrfs + boot migawki ro w QEMU (faza 1)
- [x] silnik `fern-snap` + `fpkg` (przykrywka pacmana) + hook alpm PreTransaction
- [x] recenzja bezpieczeństwa (oracle) i poprawki K-1..K-3, W-1..W-8, S/N;
  dokument: `docs/triboot-rekon-oracle-recenzja.md`
- [x] pakiet `fern-snap` 0.1.0-1 w `[fern]` (2026-12-15)
- [x] e2e z mirrorami (2026-12-15): goły `pacman -S glibc` → hook → migawka
  pre-update → rollback → reboot: `/etc` cofnięty, `/home` nietknięty
- [x] poprawka martwego `/var/lib/pacman/db.lck` po rollbacku (2026-12-15)
- [x] pełny `-Syu` e2e (2026-12-16): 8 pakietów, migawka pre-update, rollback
  + reboot przywróciły stan, `/home` nietknięty, brak `db.lck`
- [x] boot z dysku przez OVMF (faza 4a–4g, 2026-12-18): GRUB i Triboot bootują
  z dysku, migawka readonly, promocja, boot `@failed` i powrót, fault injection
  na prawdziwym FAT32, pełny ESP (preflight + fail-closed hooka), trigger
  ≥20 pakietów (oba bloki hooka honorowane). Plan: `docs/triboot-faza4-plan.md`.
  Wykryte i naprawione: wznowienie promocji z etapu `created`, ścieżki wpisów
  Triboota (`ESP/loader/entries`)
- [ ] `fpkg prune`/`fpkg list` nie istnieją (fpkg przekazuje je do pacmana z błędem)
  — decyzja właściciela, czy dodać aliasy do `fern-snap`
- [ ] FE Installer: backend instalacji z btrfs (quota włączona na partycji
  systemowej) i integracja migawek z instalatorem

**Jak sprawdzić:** `cargo test -p fern-snap` (22 testy) oraz
`bash trinit/fern-snap/tests/integration-btrfs.sh` (exit 0);
w QEMU: `fpkg snapshot "opis"` → `fpkg snapshots` → `fpkg rollback <id>`
→ reboot (test e2e na obrazie btrfs w `/tmp/opencode/e2e/`).

---

## 23. [ ] Nowe DE Fern + instalator v2 + setup pierwszego bootu 🚧

Duży etap po wywiadzie z właścicielem 2026-12-19. Plany:
`docs/de-plan.md` (DE) i `docs/instalator-v2-plan.md` (instalator + setup).

- [x] rekonesans archinstall → `docs/recon-archinstall.md` (2026-12-19)
- [x] specyfikacja UI DE → `docs/de-ui-spec.md` (2026-12-19)
- [x] analiza ryzyk całego etapu → `docs/ryzyka-nowy-etap.md` (2026-12-19)
- [x] `fern-panel` v1: dolny panel GTK4, menu Whisker-like, tray, zegar,
  `--self-test` (2026-12-19, commit `1aadc12`)
- [x] motyw SDDM Fern (QML, zielone tło) + usługa `sddm.toml`
  (2026-12-19, commit `b4cfc82`)
- [ ] instalator v2: ekrany konfiguracji systemu (locale, klawiatura, strefa,
  mirrorlist, swap, kernel/bootloader, hostname), bez usera/DE/aplikacji → reboot
- [x] `fern-setup` CLI (2026-12-19): konto użytkownika, logowanie
  (SDDM/greetd/autologin), pakiety repo + AUR przez paru jako user,
  aktualizacja `fpkg -Syu` z migawką, atomowy marker, `--dry-run` (9 testów)
- [x] setup pierwszego bootu (GUI): ekrany nad `fern-setup`, podpięcie pod
  usługę oneshot przed greeterem, wejście do pulpitu bez reboota
- [x] spike SDDM + seat w QEMU (2026-12-19): greeter działa bez logind,
  2 stycznia 2027 sprawdzono logowanie hasłem do labwc przez SDDM
  w QEMU. Szczegóły w `docs/sddm-seat-spike.md`.
- [x] `fern-settings` 0.1.0-2 (2026-12-20): centrum ustawień BlinkWC w stylu
  macOS, 6 stron, czarny akcent domyślny, komunikaty zwrotne i czytelne etykiety; pakiet w `[fern]`
- [ ] fork labwc (`fern-wm`) i integracja DE w ISO

**Blokada:** publikacja nowych pakietów (`fe-installer 0.1.0-16`,
`fern-panel`, motyw SDDM) czeka na odblokowanie keyringu GitHub.

**Jak sprawdzić:** po każdym kamieniu milowym test w QEMU (instalacja →
reboot → setup → pulpit) oraz `cargo test --workspace`.
