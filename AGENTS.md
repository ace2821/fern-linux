# AGENTS.md — zasady dla modeli AI pracujących nad Fern Linux

Ten plik jest **pierwszym** plikiem, który czytasz. Potem czytasz `PLAN.md`,
a na końcu `TODO.md` (TODO mówi, co robimy **teraz**).

Projekt prowadzi osoba, która **nie programuje w Rust** i pracuje metodą
"vibecoding". Zmieniasz się co kilka sesji (limit modelu), więc **wszystko,
co ważne, musi być w repo, a nie w czacie**. Jeśli czegoś nie ma w plikach,
to znaczy, że tego nie ustaliliśmy.

---

## 1. Co to jest Fern Linux

Fern Linux to lekkie distro oparte na Arch Linux, ale nie "Arch dla
początkujących". Ma trzy filary:

1. **Trinit** — własny init (PID 1) w Rust. Ma czytać pliki `.service`
   z pakietów Archa, żeby te pakiety działały bez przepisywania.
2. **Usługi Fern Linux w TOML** — własne usługi piszemy w ładnym, czytelnym
   formacie TOML. Pliki `.service` są **tylko do odczytu** i tylko z pakietów.
3. **Pulpit labwc** (Wayland) wyglądający jak GNOME: górna belka, dock na
   dole, menu aplikacji. Bez blura i ciężkich efektów — ma być szybki.

Wszystko testujemy **najpierw w QEMU**. Nie dotykamy prawdziwego dysku ani
systemu na komputerze właściciela.

---

## 2. Architektura Trinita (stan docelowy, nie wszystko od razu)

Trinit to **trzy małe programy w jednym repo** (`trinit/Cargo.toml`,
workspace Cargo):

| Program     | Rola                                                                   |
|-------------|------------------------------------------------------------------------|
| `trinit`    | PID 1. Tylko: montuje systemy plików, zbiera zombie, łapie sygnały wyłączenia, pilnuje `trinitd`. Nic więcej. |
| `trinitd`   | Menedżer usług. Odpala usługi równolegle według zależności, restartuje, loguje, zatrzymuje przy wyłączeniu. |
| `trictl` | Małe narzędzie dla użytkownika: `status`, `start`, `stop`, `restart`, `poweroff`, `reboot`. Rozmawia z `trinitd` przez gniazdo Unix w `/run/trinit/`. |

Dlaczego dwa procesy (PID 1 osobno, menedżer osobno)?
Bo PID 1 **nie może zginąć** — jeśli padnie, jądro Linuksa wpada w panic.
Mały PID 1 jest łatwy do przejrzenia i trudny do zepsucia. Jeśli menedżer
się wywali, PID 1 go po prostu uruchomi ponownie.

Format usług:

- `/usr/lib/systemd/system/*.service` — pliki z pakietów Archa, **czytamy,
  nigdy nie modyfikujemy** (to własność pacmana).
- `/usr/lib/fern/services/*.toml` — usługi systemowe Fern Linux.
- `/etc/fern/services/*.toml` — nadpisania administratora (mają priorytet).
- `~/.config/fern/services/*.toml` — usługi sesji użytkownika
  (uruchamiane przez `trinit --user`, np. PipeWire, labwc).

---

## 3. Zasady twarde (nie łam ich, nawet jeśli "tak byłoby szybciej")

0. **NIE ZADAWAJ PYTAŃ.** Właściciel nie chce blokujących pytań typu
   "czy mogę?", "który wariant wolisz?", "czy zainstalować?". Podejmuj
   rozsądną decyzję sam, zrób robotę i na końcu odpowiedzi dodaj sekcję
   **Adnotacje** (patrz punkt 15). Jedyny wyjątek: coś jest
   nieodwracalne i grozi utratą danych (formatowanie dysku, `rm -rf`,
   nadpisanie pracy użytkownika) — wtedy pytasz.
0a. **Projekt komend konsultujesz z właścicielem.** Gdy dodajesz albo
   zmieniasz komendę (nazwa, flagi, output), zadaj **jedno** pytanie
   z 2–3 wariantami i rekomendacją. To jedyny wyjątek od zasady 0.
   Ustalone komendy są w `docs/komendy.md` — nie zmieniaj ich bez pytania.
1. **Jeden etap = jedna mała, działająca rzecz.** Najpierw plan etapu
   w maks. 10 punktach, potem **czekasz na "ok"** właściciela. To jedyny
   moment, w którym czekasz. Chcesz zacząć kolejny etap — znowu plan + "ok".
2. **Nie pisz całego systemu naraz.** Żadnych "przy okazji dorzucę timery".
3. **Nie usuwaj plików**, nie rób `rm -rf`, `mkfs`, `dd` na dyskach, nie
   ruszaj partycji, bootloaderów ani niczego poza `/home/oliwier/FernLinux`.
4. **Nie zmieniaj systemu właściciela poza folderem projektu i QEMU.**
   Instalacja pakietów (`pacman`) wymaga **jego zgody** — zawsze pokaż
   polecenie i zapytaj. Wyjątek: on sam je uruchomi.
5. **Nie formatuj i nie montuj prawdziwych dysków.** QEMU dostaje wyłącznie
   pliki obrazów z `FernLinux/build/vm/`.
6. Kod w **Rust**, prosty i czytelny, **komentarze po polsku**.
7. **Unikaj `unsafe`.** Jeśli musisz (np. `reboot(2)`, `setuid`), napisz
   w komentarzu: dlaczego, co może pójść źle i jak to sprawdzić.
8. **Nie wymyślaj API bibliotek.** Jeśli nie wiesz, jaka jest sygnatura lub
   wersja — napisz to wprost i sprawdź (docs.rs, `cargo doc`), nie zgaduj.
   Wersje zależności **pinujemy** (`=x.y.z`).
9. **Nie zgaduj faktów o Archu/systemd.** Jeśli nie jesteś pewien zachowania
   pakietu, napisz "do weryfikacji" i wpisz to do `TODO.md`.
10. Po każdym etapie: **(a)** instrukcja testu w QEMU, **(b)** co dokładnie
    ma być widać na ekranie, **(c)** propozycja wiadomości commita.
11. Każdy etap kończy się aktualizacją `TODO.md` (odhacz zadania, dopisz
    nowe) i, jeśli zmieniła się decyzja, `PLAN.md`.
12. **Nie dodawaj zależności bez powodu.** Każda nowa biblioteka = wpis
    w `docs/decyzje.md` (dlaczego, co robi, ryzyko).
13. Nie commituj sekretów, haseł, kluczy, obrazów VM (`build/` jest
    w `.gitignore`).
14. Jeśli coś może zepsuć system właściciela — **napisz to wprost przed kodem**.
15. **Każdą odpowiedź kończ sekcją `## Adnotacje`.** W niej, zwięźle:
    - **Zdecydowałem:** co wybrałem sam i dlaczego (jedno zdanie każde),
    - **Ryzyko:** co może pójść nie tak i jak to cofnąć,
    - **Do weryfikacji:** czego nie jestem pewien (wersja biblioteki,
      zachowanie pakietu) i gdzie to sprawdzić,
    - **Twoja decyzja, jeśli chcesz inaczej:** co zmienić, jeśli się nie zgadzasz.
    Adnotacje są dla człowieka — pisz po polsku, bez żargonu.

---

## 4. Struktura repo

```
FernLinux/
├── AGENTS.md            # ten plik — zasady
├── PLAN.md              # etapy od zera do ISO
├── TODO.md              # najbliższe 10 zadań (max 1 sesja każde)
├── docs/                # decyzje, formaty, notatki techniczne
├── trinit/              # kod Rusta
│   ├── Cargo.toml       # workspace: trinit, trinitd, trictl, trinit-parse
│   ├── src/
│   └── tests/           # testy integracyjne + fixtures .service
├── services/
│   ├── system/          # nasze usługi systemowe .toml
│   └── user/            # usługi sesji użytkownika .toml
├── desktop/
│   ├── labwc/           # konfiguracja kompozytora
│   ├── waybar/          # górna belka
│   ├── dock/            # dock na dole
│   └── greetd/          # ekran logowania
├── iso/                 # profil archiso + skrypty budowania
├── scripts/qemu/        # uruchamianie VM (tylko obrazy z build/)
└── build/               # artefakty, obrazy VM, ISO (w .gitignore)
```

---

## 5. Konwencje kodu

- Rust edition 2021, `rustfmt`, `clippy` bez ostrzeżeń.
- Nazwy po angielsku (kod), komentarze i komunikaty błędów po polsku.
- Każdy błąd zwracany jako `Result`, żadnego `unwrap()` w kodzie
  produkcyjnym (w testach wolno).
- Logi Trinita: `[  OK  ] nazwa-usługi` / `[ FAIL ] nazwa-usługi: powód`,
  w stylu systemd, bo to znany format.
- Dodatkowe markery (żeby testy i skrypty miały co sprawdzić):
  `[START ] nazwa (pid N)` — proces raz uruchomiony,
  `[ READY ] nazwa` — usługa notify/dbus zgłosiła gotowość,
  `[RESTART] nazwa (próba k/N) po T: powód` — zaplanowany restart,
  `[RELOAD] nazwa` — wysłano SIGUSR1 do usługi notify-reload,
  `[ POST ] nazwa` — ExecStop/ExecStopPost zakończony,
  `[ KONIEC] nazwa: kod N` — proces zakończył się sukcesem,
  `[ POMIN] nazwa: powód` — usługa pominięta,
  `[ UWAGA] ...` — informacja bez blokowania startu,
  `[ ZATRZYMANY] nazwa: przerwany sygnałem` — proces zatrzymany
  przez menedżer (nie błąd),
  `[STOP  ] ...` — zatrzymywanie.
- Usługi nazywamy `kebab-case.toml` (np. `network-manager.toml`).
- Nie logujemy sekretów z `Environment=`.

---

## 6. Testowanie w QEMU

Właściciel ma **Arch Linux + KVM** (`/dev/kvm` działa). Nie ma jeszcze
Rusta, QEMU ani archiso — doinstalowanie wymaga jego zgody (patrz `TODO.md`).

Dwie fazy środowiska testowego:

**Faza A (etapy 0–5): bez instalacji systemu.**
Budujemy katalog rootfs przez `pacstrap` do `build/root/`, pakujemy go do
obrazu `ext4` i bootujemy QEMU **bez bootloadera**, podając jądro i initramfs
bezpośrednio:

```
qemu-system-x86_64 -enable-kvm -m 2048 \
  -drive file=build/vm/fern-linux.qcow2,if=virtio \
  -kernel build/root/boot/vmlinuz-linux-zen \
  -initrd build/root/boot/initramfs-linux-zen.img \
  -append "root=/dev/vda rw console=ttyS0 init=/usr/bin/trinit" \
  -nographic
```

To pozwala podmienić init **jednym parametrem jądra** (`init=`), bez
usuwania systemd z Archa. Kluczowe: nie psujemy hosta.

**Faza B (etapy 6+): pulpit.**
To samo, ale bez `-nographic`, z `-display gtk` lub `-display sdl`, plus
`-device virtio-vga-gl` tylko jeśli będzie potrzebne przyspieszenie.

Zasady testów:

- Zawsze `-snapshot` albo osobny obraz `qcow2` w `build/vm/` — nigdy plik
  dysku hosta.
- Do debugowania PID 1: `-append "... console=ttyS0 loglevel=7"`.
- Wyjście z QEMU: `Ctrl+A`, potem `X` (tryb `-nographic`).
- "Działa" znaczy: **widać to na ekranie QEMU**. Nie "powinno działać".

---

## 7. Znane pułapki (przeczytaj przed etapem 6+)

Te rzeczy realnie bolą przy zastępowaniu systemd. Nie odkrywaj ich od nowa:

1. **PID 1 nie może zginąć.** Jeśli główna funkcja się zakończy albo panika
   poleci dalej — jądro robi panic. Ustaw `panic = "abort"` i własny Hook,
   który loguje i robi czyste `reboot`, a nie pozwala procesowi wrócić.
2. **PID 1 domyślnie ignoruje sygnały** (jądro traktuje je inaczej niż dla
   zwykłych procesów). Trzeba jawnie zainstalować handlery `SIGTERM`,
   `SIGINT`, `SIGCHLD`. Samo `signal_hook` bez tego nie wystarczy — trzeba
   wiedzieć, że domyślne zachowanie jest inne.
3. **`dbus.service` w Archu to `dbus-broker`, nie `dbus-daemon`.**
   Plik z pakietu ma `Requires=dbus.socket`, `Sockets=dbus.socket` i
   `Type=notify-reload` — zakłada aktywację gniazdem. Sprawdzone w QEMU
   (etap 7): `dbus-broker-launch` bez przekazanego gniazda kończy błędem
   „No listener socket inherited”. Dlatego nasza usługa to klasyczny
   `dbus-daemon --system --nofork` (gotowość po nazwie w busie).
   Aktywację gniazd robimy w etapie 12.
4. **Wiele pakietów linkuje do `libsystemd.so`** (dbus, NetworkManager,
   polkit). Dlatego **nie usuwamy pakietu `systemd-libs`**. Podmieniamy
   tylko pakiet `systemd` (program init) własnym pakietem `trinit`, który
   deklaruje `provides=('systemd')` i `replaces=('systemd')`. To najtrudniejszy
   etap i robimy go **na końcu**, po działającym Trinicie.
5. **`/etc/machine-id` musi istnieć przed startem dbus** (inaczej dbus
   odmawia albo tworzy zły identyfikator). Generujemy przy pierwszym boocie.
6. **`/run/dbus` musi istnieć** i mieć właściwego właściciela, zanim
   wystartuje `dbus-daemon`.
7. **PipeWire, WirePlumber i labwc to usługi użytkownika, nie roota.**
   Uruchamiamy je przez `trinit --user` w sesji, nie w systemowym drzewie.
8. **Bez systemd nie ma `systemd-logind`.** Aplikacje graficzne potrzebują
   dostępu do "seatu" (klawiatura, mysz, GPU). Rozwiązania: `seatd` albo
   `elogind`. **Do weryfikacji w etapie 7** — nie zakładaj z góry, które
   zadziała z greetd/labwc w tej wersji.
9. **Bez systemd nie ma `systemd-tmpfiles` ani `systemd-sysusers`** w czasie
   bootu. Część pakietów oczekuje katalogów w `/run` i `/var`. Na etapie 0.1
   tworzymy potrzebne katalogi ręcznie w Trinicie; pełne `tmpfiles` — później.
10. **`pacstrap`/`mkarchiso` uruchamiamy w `build/`**, nigdy nie montujemy
    katalogu hosta jako `/` w chrootcie bez sprawdzenia, co jest zamontowane.
11. **Kolejność startu**: `After=` to tylko kolejność, `Requires=` to twarda
    zależność (błąd zatrzymuje), `Wants=` to miękka (błąd nie zatrzymuje).
    Mylenie tych trzech to najczęstszy błąd w initach.
12. **`Type=dbus`** (ma go NetworkManager i bluetooth) znaczy "usługa jest
    gotowa, gdy pojawi się nazwa w systemowym busie" (`BusName=`).
    W 0.1 nie implementujemy tego wiernie — traktujemy jak `simple`
    i (opcjonalnie) czekamy na nazwę w busie. Bez tego usługa wygląda
    na "wisi w uruchamianiu". Wpisz to jako uproszczenie, nie udawaj,
    że działa pełna semantyka.
13. **Pakiety systemd mają dużo kluczy, których nie znamy** (`BindsTo`,
    `Conflicts`, `ConditionPathIsDirectory`, dyrektywy piaskownicy typu
    `ProtectSystem`). Parser **musi je ignorować**, nie wywalać się.
    `Condition*` w 0.1 pomijamy (usługa startuje mimo warunku) — świadome
    uproszczenie, do zrobienia później.
14. **Wiele usług ma `WantedBy=` na targety, których nie mamy**
    (`bluetooth.target`, `network-online.target`). Brak targetu nie może
    wywalić startu — traktujemy go jak pusty cel.
15. **Nie modyfikuj fixture'ów z pakietów.** Kopie w
    `trinit/trinit-core/tests/fixtures/` są tylko do odczytu; zmiana
    pliku zmienia testy i maskuje błędy.
16. **Initramfs rootfs-a testowego: hooki udev, nie systemd**
    (`scripts/qemu/build-rootfs.sh` przebudowuje obraz przez
    `systemd-nspawn`): hooki systemd dokładały ~2 s przed
    switch-root. Profil ISO (etap 11) ustala własny zestaw hooków.
17. **Moduły bootujące w initramfs wykrywamy z `modules.builtin`**
    przy każdym buildzie obrazu (`scripts/qemu/build-rootfs.sh`):
    virtio/ext4 bywają wbudowane (=y), `e1000`/`virtio_net` są modułami.
    Bez `e1000` w initramfs karta sieciowa nie istnieje po switch-root.
18. **greetd wymaga stdio na prawdziwym VT** (plik logu = EIO przy
    `VT_GETSTATE`): usługa greetd ma `Tty = "/dev/tty1"` w TOML-u.
    Dodatkowo: komenda sesji w tuigreet musi być jednym argumentem
    (`--cmd "/usr/bin/trinit --user"`, inaczej `--user` jest błędem
    parsowania tuigreet), a bez `/etc/pam.d/greetd-greeter` sesja
    greeterze pada na PAM `other` (deny).
19. **seatd bez `-g seat` tworzy socket root:root 0755** — klienci
    spoza roota dostają EACCES przy connect (socket wymaga prawa
    zapisu). Zawsze `seatd -g seat` i użytkownicy sesji w grupie `seat`.
20. **NetworkManager bez udevd+coldplug oznacza kartę jako unmanaged.**
    W systemie bez systemd trzeba wystartować `udev` (systemd-udevd)
    i coldplug (`udevadm trigger --action=add`) PRZED NetworkManagerem
    — inaczej interfejs zostaje DOWN/unmanaged (sprawdzone w QEMU).
21. **Screendump monitora QEMU (std VGA) nie łapie tekstowego VT1**
    (pusty 720x400 mimo rysowania tuigreet). Na pulpit po zalogowaniu
    działa (1280x800). Zrzuty greeterze robimy w gościu przez `fbgrab`
    (`scripts/qemu/console_probe.py --greeter-screenshot`).
22. **PipeWire bez sesyjnego busa/rtkit działa z błędami w logu**
    (`pw_rtkit_bus_get`) — priorytety realtime pominięte, sinki działają.
    Własny systemowy bus jest, sesyjnego (`dbus-user`) nie ma.
23. **Coldplug udev: jeden `trigger` może zgubić zdarzenia.**
    W ISO live gniazdo `/run/udev/control` z initramfs bywa „martwe”,
    gdy startuje właściwy udevd, a `udevadm trigger` i tak kończy się
    sukcesem. `udev-trigger.service` ponawia trigger, aż powstanie
    `/dev/input/by-path`. Skutek bez tego: węzły zostają `root:root
    0600`, libinput w labwc widzi „no input devices” i po 5 restartach
    `[ FAIL ] labwc.service`. Samo istnienie `/dev/input/event*`
    (devtmpfs) NIE wystarcza — czekać na `by-path`/grupę `input`.
24. **Brak `/dev/dri` mimo poprawnego coldplug (systemd 262).**
    Moduł bochs nie załadował się automatycznie w QEMU (ISO live).
    Dlatego jest `drm-modules.service` (`modprobe bochs virtio_gpu
    qxl ...`, błędy ignorowane), `After=udev-trigger`, `Before=seatd`.
25. **Calamares: plik to `settings.conf`, nie `calamares.conf`.**
    Zła nazwa = cichy fallback do domyślnego z pakietu (sekwencja
    z modułem `initramfs`, którego build AUR nie zawiera → dialog
    „could not load initramfs”). Nasz `settings.conf` bazuje na
    domyślnym (wymagane klucze `prompt-install`, `dont-chroot` itd.),
    sekwencja exec własna; initramfs przebudowuje `shellprocess`
    przez `mkinitcpio`. `branding.desc`: `componentName` musi
    zgadzać się z nazwą katalogu brandingu, a klucz `slideshow`
    jest wymagany (brak = FATAL). Hasła użytkownika: Fern pozwala
    DOWOLNE hasło — brak bloku libpwquality w users.conf oraz
    `allowWeakPasswords(+Default): true`; sam pwquality (score<40)
    blokował krótkie hasła mimo `minLength: -1`.
26. **mkarchiso: `file_permissions` są sprawdzane PRZED pacstrapem**
    — mogą wskazywać tylko pliki z overlaya `iso/airootfs/`.
    Binarek trinita (od etapu 11 z pakietu `[fern]`) tam NIE ma,
    więc ich wpisów nie wolno dodawać (błąd „Outside of valid path”).
27. **Trinit instalujemy z repo `[fern]`, nigdy ręczną kopią.**
    Pakiet buduje i publikuje `scripts/publish-pkgs.sh` →
    `ace2821/fern-linux-pkgs` (GitHub Pages: `fern.db.tar.gz`).
    `iso/pacman.conf` ma sekcję `[fern]`; ISO/image pobierają
    `trinit` pacstrappem/pacmanem. `SigLevel = Optional TrustAll`
    to świadomy kompromis v0.1 (podpis GPG repo — później).
    Uwaga: stary rootfs z ręcznie kopiowanymi binarkami wymaga
    ich usunięcia przed instalacją pakietu (obsługuje build-rootfs.sh).
28. **Sesja live ISO: agetty autologin + `.bash_profile` czeka na
    coldplug** (by-path + `/dev/dri/card0`) przed `exec trinit --user`
    — inaczej labwc startuje za wcześnie i wyczerpuje restart-limit.


---

## 8. Rytuał jednego etapu (powtarzaj zawsze)

1. Przeczytaj `TODO.md`, wybierz **jedno** zadanie.
2. Pokazujesz plan w maks. 10 punktach i **czekasz na "ok"**.
3. Piszesz kod + testy.
4. Uruchamiasz `cargo fmt`, `cargo clippy -- -D warnings`, `cargo test`.
5. Test w QEMU według `PLAN.md`.
6. Raport: co działa, co nie, co ma być na ekranie.
7. Propozycja commita (po polsku, tryb rozkazujący, np.
   `trinit: dodaj parser sekcji plików .service`).
8. Aktualizacja `TODO.md`.
9. Sekcja **`## Adnotacje`** na końcu odpowiedzi (zasada 15).

---

## 9. Czego NIE robimy w wersji 0.1 (nie zaczynaj tego wcześniej)

- Aktywacja gniazdami (socket activation)
- Timery `.timer`
- Montowania `.mount`, `.automount`
- `systemd-tmpfiles`, `systemd-sysusers`, journal (podstawiamy własne logi)
- Kontenery, `systemd-nspawn`, konto `systemd-*`
- Secure Boot, podpisywanie, aktualizacje A/B
- Prawdziwa instalacja na dysk właściciela

---

## 10. Przekazanie pałeczki następnemu modelowi

Zanim zakończysz sesję, upewnij się, że w repo jest odpowiedź na pytania:

- Co jest zrobione i **jak to sprawdzić** (polecenie + oczekiwany wynik)?
- Co jest w trakcie i **w którym pliku**?
- Jakie decyzje podjęliśmy i **dlaczego** (`docs/decyzje.md`)?
- Co jest "do weryfikacji" i gdzie to sprawdzić?

Jeśli tego nie ma — dopisz. Następny model nie widzi tego czatu.

---

## 11. Wydajność — twardy wymóg właściciela

Trinit ma być **szybki jak runit albo dinit**. Szczegóły, pomiary i budżety
są w `docs/wydajnosc.md`. Najważniejsze zasady:

- **Zakaz** dodawania asynchronicznego runtime (`tokio`, `async-std`, `smol`)
  i uruchamiania powłoki (`sh -c`) dla usług.
- Start niezależnych usług **równolegle**; krytyczna ścieżka to najdłuższa
  zależność, nie suma.
- Parsujemy wszystko **raz** na starcie; w pętli zdarzeń żadnego czytania
  plików ani odpytwania w kółko — tylko `waitpid`/`poll`/`signalfd`.
- Po każdej zmianie w parserze lub pętli startu uruchom
  `scripts/bench-parse.sh` i porównaj z tabelą w `docs/wydajnosc.md`.
- Nie twierdź, że jesteśmy szybsi od dinit/runit, **dopóki nie ma pomiaru
  w QEMU** (etap 6).
