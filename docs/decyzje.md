# Decyzje techniczne (dziennik)

Tu zapisujemy **dlaczego** coś jest zrobione tak, a nie inaczej. Każdy model
AI, który tu trafi, powinien przeczytać ten plik przed zmianą architektury.
Format: data, decyzja, powód, ewentualne ryzyko.

---

## 2026-12-12 — Trinit to trzy binarki w jednym workspace

**Decyzja:** `trinit` (PID 1), `trinitd` (menedżer), `trictl` (narzędzie),
wspólna biblioteka `trinit-core`.

**Powód:** PID 1 nie może zginąć — jeśli padnie, jądro robi panic. Mały PID 1
jest łatwy do przejrzenia. Menedżer żyje jako proces potomny, więc jego błąd
nie zabija systemu, a PID 1 może go zrestartować.

**Ryzyko:** dwa procesy muszą się dogadać (sygnały + gniazdo). To dodatkowa
złożoność, ale mniejsza niż "wszystko w PID 1".

---

## 2026-12-12 — `trinit-core` bez `unsafe` i bez uruchamiania procesów

**Decyzja:** `#![forbid(unsafe_code)]` w bibliotece; parsery są czystymi
funkcjami tekst → struktura.

**Powód:** parser da się przetestować na zwykłym komputerze, bez QEMU i bez
ryzyka. `unsafe` zostaje w `trinit` (etap 6), gdzie jest naprawdę potrzebne.

---

## 2026-12-12 — Kontynuacja linii `\` jest sklejana jednym odstępem

**Decyzja:** `ExecStart=/bin/echo jeden \` + `dwa` daje
`/bin/echo jeden  dwa` (dwie spacje, bo jedna pochodzi z końca linii,
druga z naszej reguły).

**Powód:** systemd robi to podobnie; dla dzielenia na argumenty liczba
spacji nie ma znaczenia. Prostsze niż dokładne odtwarzanie oryginalnych
odstępów.

**Ryzyko:** jeśli kiedyś będziemy porównywać wartości znak po znaku
z systemd, mogą wyjść różnice w spacjach. Dla naszych celów bez znaczenia.

---

## 2026-12-12 — Podział wpisu na **pierwszym** `=`

**Decyzja:** `Environment=A=B` → klucz `Environment`, wartość `A=B`.

**Powód:** tak robi systemd. Podział na ostatnim `=` psułby wartości.

---

## 2026-12-12 — Klucz przed pierwszą sekcją to błąd

**Decyzja:** `Description=x` bez `[Unit]` → błąd z numerem linii.

**Powód:** w plikach z pakietów Archa to się nie zdarza (sprawdzone na 313
plikach), a cichy wpis "donikąd" maskowałby literówki.

**Ryzyko:** gdyby jakiś egzotyczny pakiet tak miał, trzeba będzie poluzować.

---

## 2026-12-12 — Parser toleruje nieznane klucze

**Decyzja:** parser struktury nie zna żadnych nazw kluczy, więc wszystko
przechodzi. Warstwa wyżej (etap 2) zapisze nieznane pola jako "nierozpoznane"
zamiast wywalać usługę.

**Powód:** pliki systemd mają dziesiątki dyrektyw (`ProtectSystem`,
`BindsTo`, `LimitNOFILE`...). Init, który się na nich wywala, jest bezużyteczny.

---

## 2026-12-12 — Uruchamianie `dbus-broker`, nie `dbus-daemon`

**Decyzja:** w etapie 7 startujemy `dbus-broker-launch --scope system --audit`
z własnego TOML-a.

**Powód:** Arch w 2026 używa `dbus-broker` (sprawdzone w
`/usr/lib/systemd/system/dbus.service`). Plik z pakietu zakłada aktywację
gniazdem (`Requires=dbus.socket`, `Type=notify-reload`), której w 0.1 nie ma.

**Ryzyko:** broker może wymagać katalogów/uprawnień, które normalnie tworzy
systemd. Jeśli będzie problem — fallback na klasyczny `dbus-daemon --system`.

---

## 2026-12-12 — `Type=dbus` w 0.1 traktujemy jak `simple`

**Decyzja:** NetworkManager i bluetooth mają `Type=dbus` + `BusName=`.
W 0.1 nie czekamy wiernie na zajęcie nazwy w busie.

**Powód:** pełna semantyka wymaga rozmowy z D-Bus, co jest osobnym projektem.
Uproszczenie zapisane w AGENTS.md (pułapka 12).

**Ryzyko:** usługa może być uznana za "gotową" za wcześnie. W praktyce
`NetworkManager --no-daemon` i tak startuje szybko.

---

## 2026-12-12 — `ExecStart` z prefiksami `-`, `@`, `+`/`!`, `:`

**Decyzja:** prefiksy są rozpoznawane i zapisane jako osobne pola
(`ignore_failure`, `argv0_from_first_arg`, `full_privileges`,
`no_env_expand`), a `program`/`args` zostają „czyste”.

**Powód:** menedżer (etap 5) musi wiedzieć, czy błąd uruchomienia ma
zatrzymać usługę, czy nie — bez tego `ExecStart=-/bin/foo` zachowywałby się
jak zwykły `ExecStart`.

**Ryzyko:** `@` (argv[0] z pierwszego argumentu) jest zapisane, ale
menedżer jeszcze tego nie używa — do zrobienia w etapie 5.

---

## 2026-12-12 — Dzielenie argumentów bez rozwijania `$ZMIENNYCH` i `%specyfikatorów`

**Decyzja:** `split_words` obsługuje spacje, cudzysłowy `"` i `'` oraz
ucieczkę `\` w cudzysłowie podwójnym. **Nie** rozwija `$VAR` ani `%i`.

**Powód:** rozwój zmiennych to osobny temat (i źródło błędów bezpieczeństwa).
Flaga `:` z `ExecStart` jest już zapisana, więc miejsce na to jest.

**Ryzyko:** usługi, które polegają na `$MAINPID` albo `%i` w `ExecStart`,
nie zadziałają poprawnie. W wersji 0.1 dotyczy to głównie template'ów
(`@.service`), których i tak jeszcze nie obsługujemy.

---

## 2026-12-12 — `Type=notify-reload` → `Notify`, `Type=dbus` → `Dbus` z ostrzeżeniem

**Decyzja:** `notify-reload` traktujemy jak `notify` (bez przeładowania),
`dbus` zostaje jako `Dbus`, ale z ostrzeżeniem o uproszczeniu. Nieznany typ
→ `Other(nazwa)` + ostrzeżenie; menedżer i tak spróbuje `simple`.

**Powód:** lepiej pokazać prawdę („nie robimy tego wiernie”) niż udawać,
że obsługujemy. Wszystkie trzy przypadki są w testach.

---

## 2026-12-12 — `RestartSec` tylko z jedną jednostką czasu

**Decyzja:** `500ms`, `2s`, `1min`, `1h`, `1d` — tak. `1min 30s` — nie
(ostrzeżenie, zostaje domyślne 100ms).

**Powód:** prosta implementacja bez zależności. W plikach Archa spotyka się
pojedyncze jednostki.

---

## 2026-12-12 — Dwa backslashe na końcu linii

**Decyzja:** `\\` na końcu linii traktujemy jak „jeden dosłowny backslash
+ kontynuacja”. Test: `dwabackslashe_na_koncu_zostawiaja_jeden_znak`.

**Status:** **do weryfikacji z prawdziwym systemd.** Nie mamy jeszcze
sposobu, żeby to porównać w QEMU (etap 6). Jeśli systemd robi inaczej,
poprawić parser i test.

---

## 2026-12-12 — Usługi z samym `ExecStop=` (odkryte w Archu)

**Decyzja:** jeśli `[Service]` nie ma ani `ExecStart=`, ani `ExecStop=`,
dodajemy ostrzeżenie „nie ma czego uruchomić”. Jeśli jest sam `ExecStop=`
(np. `systemd-homed-activate.service`), to jest poprawna usługa —
`RemainAfterExit=yes` i czekanie na wyłączenie.

**Powód:** test na 322 plikach z Archa wywalił się właśnie na takich
trzech usługach. To nie był błąd parsera, tylko zbyt naiwne założenie
w teście.

---

## 2026-12-12 — TOML jest tłumaczony na INI, a nie parsowany drugi raz

**Decyzja:** `toml_unit.rs` zamienia TOML na `IniFile` (sekcje + wpisy)
i wywołuje `Unit::from_ini`. Osobny, „prawdziwy” parser TOML-a nie powstaje.

**Powód:** dwa parsery = dwa miejsca na błędy i rozjazd zachowania.
Jedno źródło prawdy oznacza, że `Type`, `ExecStart`, `Environment` działają
identycznie w obu formatach. Test `toml_i_service_daja_ten_sam_model`
pilnuje równoważności.

**Ryzyko:** tłumaczenie musi poprawnie cytować wartości ze spacjami.
Stąd `quote()` i test z `B=ma spacje i "cudzysłów"`. Przy dodawaniu nowego
pola trzeba pamiętać o obu stronach mostka.

---

## 2026-12-12 — TOML jest surowy, `.service` wyrozumiały

**Decyzja:** w TOML nieznany klucz/sekcja/`Type` to **błąd**. W `.service`
z pakietów to tylko ostrzeżenie.

**Powód:** pliki z pakietów są poza naszą kontrolą i muszą działać.
Nasze pliki są nasze — literówka `ExecStrat` powinna boleć od razu,
a nie cicho nie uruchamiać usługi.

---

## 2026-12-12 — Wersje `serde` i `toml` (sprawdzone na crates.io)

**Decyzja:** `serde = "=1.0.230"`, `toml = "=1.2.3"`.

**Powód:** pinowanie dokładne (zasada z AGENTS.md) dla powtarzalnych buildów.
Sprawdzone przez API crates.io, nie zgadywane.

**Uwaga:** `toml` 1.x ma inne API niż 0.8 (feature flags `parse`/`display`).
Przy aktualizacji przeczytać changelog, nie kopiować starych przykładów.

---

## 2026-12-12 — Ścieżki w `WorkingDirectory`/`EnvironmentFile` mogą być w cudzysłowach

**Decyzja:** `service.rs` czyta te pola przez `split_words` i bierze pierwsze
słowo, zamiast brać całą wartość.

**Powód:** TOML→INI mostek cytuje wartości ze spacjami; bez tego
`WorkingDirectory = "/tmp"` dawał ścieżkę z literalnymi cudzysłowami.
Wyszło w teście, poprawione.

---

## 2026-12-12 — Punkt odniesienia wydajności

**Decyzja:** parser 322 plików = 7–10 ms (release), start `trinit` = ~1,4 ms.
Budżety i metoda w `docs/wydajnosc.md`, pomiar: `scripts/bench-parse.sh`.

**Powód:** bez liczby „szybki” nic nie znaczy. Od teraz każda zmiana
w parserze ma być porównana z tą tabelą.

---

## 2026-12-12 — Narzędzie nazywa się `trictl` (decyzja właściciela)

**Decyzja:** binarka `trictl`, komendy `status`, `start`, `stop`, `restart`,
`poweroff`, `reboot`. Styl podobny do `systemctl`, ale bez udawania systemd.

**Powód:** właściciel wybrał tę nazwę. Zapisane w `docs/komendy.md`.
Zmiana wymaga jego zgody (zasada 0a w AGENTS.md).

**Uwaga:** katalog `trinit/trictl/` i crate `trictl`; stara nazwa
`trinitctl` nie występuje już w repo.

---

## 2026-12-12 — Nazwa usługi TOML = nazwa pliku + `.service`

**Decyzja:** `dbus.toml` → `dbus.service`.

**Powód:** w grafie zależności i w plikach z pakietów usługi nazywają się
`*.service`. Bez tego `After = ["dbus.service"]` w TOML-u nie trafiał
w `dbus.toml` (wyszło na pierwszym uruchomieniu `--plan`).

---

## 2026-12-12 — Kolejność tylko z `After`/`Before`

**Decyzja:** `Requires=` i `Wants=` **nie** tworzą krawędzi kolejności.
`Requires` to informacja o twardej zależności (użyje jej menedżer w etapie 5),
`Wants` o miękkiej.

**Powód:** tak działa systemd. „Uproszczenie”, w którym `Requires` wymusza
kolejność, byłoby kuszące, ale fałszywe — usługa może startować równolegle
i dopiero po jej awarii zależne są zatrzymywane. Zgodność z systemd oznacza,
że pliki z pakietów zachowują się tak, jak przewidział ich autor.

**Test:** `requires_i_wants_nie_wymuszaja_kolejnosci`.

---

## 2026-12-12 — Cykl = błąd, brakująca nazwa = informacja (przesunięte)

**Dawna decyzja:** cykl w `After`/`Before` przerywał planowanie z listą
usług w cyklu. Brakujące `.socket`/`.target`/`.mount` trafiały do `missing`
i nie blokowały startu.

**Zmiana (2026-12-12):** komplet zainstalowanych jednostek z Archa
tworzy realny cykl, którego systemd nie widzi (nie uruchamia tych
jednostek naraz). Plan nie może się na nim zawiesić — teraz cykl
jest przerywany jak systemd (pierwsza krawędź, deterministycznie) i
zapisywany jako ostrzeżenie. Pełny opis: „Cykl w zależnościach =
ostrzeżenie + pominięcie jednej krawędzi”.

---

## 2026-12-12 — Plan jest deterministyczny

**Decyzja:** w obrębie fali nazwy sortowane alfabetycznie; graf oparty
o `BTreeMap`/`BTreeSet`.

**Powód:** dwa booty z tymi samymi plikami mają wyglądać tak samo.
`HashMap` dawałby losową kolejność i utrudniał porównywanie logów.

---

## 2026-12-12 — Cykl w zależnościach = ostrzeżenie + pominięcie jednej krawędzi

**Decyzja:** cykl (`a After=b`, `b After=a`) **nie** wywala planu.
Rozwiązujemy go „jak systemd”: wybieramy deterministycznie najmniejszą
usługę w cyklu i pomijamy jedną z jej zależności (`After=`/`Before=`),
zapisując ostrzeżenie z przyczyną.

**Powód:** kompletnie zainstalowane jednostki z Archa tworzą cykl
(m.in. `breakpoint-pre-*` z initrd), którego systemd nigdy nie widzi,
bo nie uruchamia tych jednostek naraz. Przy starcie systemu nie może się
na takim cyklu zawiesić — boot musi pójść dalej.

**Skutek:** `--plan /usr/lib/systemd/system` daje teraz 322 usługi w
22 falach (wcześniej test blokuł się na cyklu).

---

## 2026-12-12 — Cele `.target` w grafie

**Decyzja:** nazwy kończące się na `.target`, które odwołują się z `After`/
`Before`/`Requires`/`Wants`, stają się **węzłami wirtualnymi** (pole
`Plan.anchors`). Porządkują kolejność, ale nie są uruchamiane i nie
wliczają się do `unit_count()` ani do fal.

**Powód:** bez nich `After=basic.target` nie działa, bo nie mamy plików
`.target` z pakietów. Bez dodatkowych węzłów usługa zależna od targeta
wyglądałaby jak niezależna.

**Skutek:** brakujące nazwy typu `.target` to już nie `missing`.

---

## 2026-12-12 — Cykle, restarty w trinitd, zależności runtime

**Decyzja:** w etapie 5a (menedżer):

- startujemy tylko `Type=simple` (reszta typów są pominiowane z komunikatem),
- nie wdrażamy `User=`/`Group=` (procesy startujemy jako użytkownik, który
  uruchomił menedżer),
- nie wdrażamy `Restart=`/`RestartSec=` ani limitu restartów,
- nie wdrażamy `Type=oneshot`/`forking`/`notify`/`dbus`.

**Powód:** jeden etap = jedna mała, działająca rzecz (zasada 1 z AGENTS.md).
Reszta do etap 5b.

---

## 2026-12-12 — Zależności runtime menedżera: `nix` i `signal-hook`

**Decyzja:** `trinitd` zależy od

- `nix = "=0.32.0"` z funkcją `signal` (bezpieczne `kill(2)` dla
  `SIGTERM`/`SIGKILL`),
- `signal-hook = "=0.4.6"` (obsługa sygnałów przez `Signals::forever`).

**Powód:** `std` nie ma API do wysyłania sygnałów do innych procesów i
nie pozwala sprawdzić, czy sygnał dotarł (żeby zatrzymać w 5 s
i dać procesom czas na `SIGTERM`).

**Ryzyko:** `nix`/`signal-hook` dodane do `trinitd` tylko (nie do
`trinit-core`). Trinit (PID 1) nadal nie używa żadnej z nich.

---

## 2026-12-12 — Precedence zmiennych środowiska

**Decyzja:** pliki `EnvironmentFile=` są czytane **przed** jawne
`Environment=`, więc jawne `Environment=` wygrywa przy tej samej
nazwie. Wartości z plików trafiają dalej w kolejności ich pliku.

**Powód:** zgodnie z dokumentacją systemd rzadko jest dwie wartości dla
tej samej nazwy. Decyzja uproszczona: jasno określa, co jest „ostateczne”.

**Do weryfikacji:** co dokładnie jest ważniejsze w systemd (man systemd.exec).

---

## 2026-12-12 — Etap 5b: typy usług, User/Group, restart, watchdog

**Decyzja:** `trinitd` obsługuje typy `simple`, `exec`, `idle`,
`oneshot`, `forking`, `notify`, `notify-reload` i `dbus`, oraz
`Restart=` (limit 5), `WatchdogSec`, `SuccessExitStatus`,
`Restart*ExitStatus`, `Condition*`/`Assert*`, `BindsTo=`,
`OnFailure=`, `ExecStopPost=`, transakcję `--target`.

**User/Group:** jedyne `unsafe` w `trinitd` — `pre_exec` z
`setgroups`/`setgid`/`setuid` przez `nix` (kolejność: grupy przed
uid). `CommandExt::groups()` jest niestabilne (E0658, zweryfikowane
`rustc`), więc stabilnego API na supplementary groups nie ma.
W closure są tylko wywołania systemowe na danych policzonych
w rodzicu. Bez roota usługa z obcym `User=` dostaje `[ FAIL ]`
z komunikatem „wymaga roota” — nigdy nie rusza po cichu z innym
uid. Prefiks `+`/`!` ignoruje User/Group (jak systemd).

**Type=dbus:** czekamy na nazwę w busie przez `busctl call
... NameHasOwner` (bez powłoki), z degradacją do READY, gdy busctl
nie istnieje. Dlatego wynik zgodności dla dbus zostaje „częściowy”
— zależny od zewnętrznego narzędzia (do zastąpienia wbudowanym
klientem D-Bus, gdy będzie potrzebny).

---

## 2026-12-12 — Wyjście przed gotowością to porażka; stop przez nas to nie błąd

**Decyzja:** proces, który zakończy się przed `READY=1` (notify)
albo przed nazwą w busie (dbus), liczy się jako FAIL nawet z kodem 0.
Proces zatrzymany naszym SIGTERM/SIGKILL liczy się jako
`[ ZATRZYMANY]` i nie jest błędem — rozróżniamy to flagą
`stopped_by_us` per proces (wcześniej sygnałowy exit mógł wejść
jako błąd ogólny).

**Powód:** semantyka systemd: start usługi notify kończy się dopiero
przy READY; jawny stop menedżera nie jest awarią usługi.

---

## 2026-12-12 — Miernik zgodności: transakcja bootu + korekta mianownika

**Decyzja:** obok wyniku dla wszystkich plików (322 definicje)
raportujemy osobno **transakcję bootu `multi-user.target`**
(45 usług: `WantedBy` + domknięcie `Requires`/`Wants`, bez szablonów
`foo@.service`, których systemd nigdy nie uruchamia wprost).
Sweet spot 80–90% mierzymy na transakcji bootu.

**Korekta:** wcześniejszy pomiar liczył 385 plików, bo rekurencja
wchodziła też do katalogów `*.target.wants/` (symlinki włączeń) —
ta sama usługa liczyła się wielokrotnie. Pomiar `--compat` bierze
teraz tylko pliki najwyższego poziomu katalogu (322 jak reszta
projektu). Poprawione wyniki (2026-12-12, po 5b):

- wszystkie definicje: **56,5%** (133 pełna, 98 częściowa, 91 niezgodna),
- transakcja bootu: **83,3%** (32 pełna, 11 częściowa, 2 niezgodna:
  obie to `Sockets=` systemd-networkd/systemd-udevd — aktywacja
  gniazdami to etap 12).

Warunki (`Condition*`) z obsługiwanych dyrektyw nie są luką;
`ExecStartPre=`/`ExecStartPost=`, zależności `.socket`/`.mount`
i szablony nadal obniżają wynik surowy — świadomie, dopóki nie
zostaną zaimplementowane.

---

---

## 2026-12-12 — Prawdziwy setuid przetestowany na hoście (jako root)

**Decyzja:** ścieżka `User=`/`Group=` jest testowana na dwa sposoby:
jako zwykły użytkownik (ten sam uid działa, obcy uid dostaje błąd
„wymaga roota”) oraz jako root (test `prawdziwy_setuid_jako_root`
w `manager_5b.rs`, aktywny tylko przy euid=0).

**Dowód (2026-12-12):** menedżer uruchomiony przez `sudo` z usługą
`User=nobody, Group=video, ExecStart=/usr/bin/id` dał w logu:
`uid=65534(nobody) gid=983(video) grupy=983(video)`. Test
integracyjny uruchomiony pod `sudo` na tym samym scenariuszu
przechodzi; zwykły `cargo test` go pomija (brak uprawnień).

**Uwaga:** w QEMU (etap 6) nadal zweryfikujemy to samo w docelowym
systemie, ale ryzyko „pre_exec nigdy nie zadziałał na prawdziwym
innego uid” jest zamknięte już na hoście.

---

## 2026-12-12 — Benchmark ocenia medianę, nie pojedynczą próbę

**Decyzja:** `scripts/bench-parse.sh` robi 2 rozgrzewki i 7 prób,
raportując min/mediana/max. Budżety z `docs/wydajnosc.md` oceniamy
po **medianie**; pojedyncza skrajna wartość przy obciążonym systemie
to szum pomiaru, nie regresja kodu.

**Powód:** pojedyncze próby planu potrafiły skoczyć do 19,4 ms przy
budżecie 20 ms wyłącznie od obciążenia maszyny. Po zmianie metodologii
i optymalizacji grafu (przenoszenie zbioru następców zamiast klonowania
nazw) stabilny wynik to: parse mediana ~10,0 ms, plan mediana ~10,5 ms
(dla 322 usług).

---

## 2026-12-12 — Gniazdo sterowania: protokół i autoryzacja (5c)

**Decyzja:** `trinitd` wystawia gniazdo Unix (domyślnie
`/run/trinit/control.sock`, flaga `--control-sock` w menedżerze,
zmienna `TRINIT_CONTROL_SOCK` w `trictl`). Protokół tekstowy,
jedna komenda na połączenie: `ping`, `status [usługa]`,
`start|stop|restart <usługa>`, `reload`, `poweroff|reboot`.
Odpowiedź kończy się linią `OK` albo jedną linią `ERR ...`.

Autoryzacja: `SO_PEERCRED` — klient musi mieć uid menedżera albo
uid 0; inni dostają `ERR brak uprawnień...` (zweryfikowane ręcznie:
`sudo -u nobody trictl status` -> odmowa, właściciel -> status).

Żądania trafiają do głównej pętli zdarzeń jako `Event::Control`
(z kanałem zwrotnym) — wątek gniazda nie dotyka stanu usług.

**Uwaga 5c:** `poweroff` i `reboot` zatrzymują usługi tak samo;
rozróżnienie (wywołanie `reboot(2)` z PID 1) to etap 6.

---

## 2026-12-12 — Etap 6: PID 1 w QEMU działa (z systemd tylko w initramfs)

**Decyzja:** `trinit` jako PID 1 montuje systemy wirtualne, zbiera
zombie przez `SIGCHLD` + `waitpid(-1, WNOHANG)`, uruchamia `trinitd`
z `--stay-alive` i restartuje go po awarii; po sygnale wyłączenia
przekazuje SIGTERM menedżerowi i robi `reboot(RB_POWER_OFF)`.

**Dowód (2026-12-12):** boot QEMU (`init=/usr/bin/trinit`, KVM):
PID 1 -> start trinitd po **8 ms**, plan fal wykonany w **4 ms**,
usługi smoke działają, po 20 s `poweroff-demo` wysyła SIGTERM do
PID 1 -> menedżer zatrzymuje usługi -> QEMU kończy z kodem 0.
`/etc/machine-id` powstaje przy pierwszym boocie (zweryfikowane
`debugfs` bez montowania obrazu).

**Uwagi z bootu:**
- `/sys`, `/dev`, `/run` initramfs już montuje — PID 1 sprawdza
  `/proc/self/mounts` i traktuje „już zamontowany” jako sukces.
- Initramfs z pacstrapa używa hooków systemd (journald itp.):
  switch-root następuje ok. 2,7 s po starcie jądra. Do pomiarów
  bootu (zadanie 11) rozważymy hooki udev zamiast systemd.
- `virtio_blk`/`virtio_pci` są wbudowane w jądro Archa
  (`modules.builtin`) — osobne moduły w initramfs niepotrzebne.
- Obraz VM powstaje przez `mkfs.ext4 -d` (bez montowania na hoście).

---

## 2026-12-12 — Menedżer w trybie stay-alive pod PID 1

**Decyzja:** `trinitd --stay-alive` po zrealizowaniu planu nie kończy
pracy, tylko czeka na zdarzenia (komendy/sygnały). Bez tej flagi
zachowanie host-testowe pozostaje: koniec po zakończeniu usług.

**Powód:** PID 1 restartowałby menedżera w pętli, gdyby ten kończył
pracę po każdej skończonej usłudze.

---

## 2026-12-12 — Initramfs testowy na hookach udev (bez systemd)

**Decyzja:** rootfs testowy QEMU buduje initramfs hookami
`udev` (bez `systemd`, `autodetect`, `kms`): `HOOKS=(base udev
microcode modconf keyboard keymap consolefont block filesystems
fsck)`, `MODULES=()` — `virtio_blk`/`virtio_pci`/`ext4` są
wbudowane w jądro Archa.

**Pomiar (2026-12-12):** switch-root spadł z ~2,7 s (hooki systemd
+ journald) do **~0,71 s** od startu jądra; PID 1 (trinit) startuje
natychmiast po switch-root, menedżer po kolejnych ~2–8 ms.
Skrypt `scripts/qemu/build-rootfs.sh` przebudowuje initramfs przez
`systemd-nspawn` i weryfikuje obecność `systemd-udevd` w obrazie.

**Uwaga:** to dotyczy rootfs-a testowego. Profil ISO (etap 11) może
potrzebować bogatszego initramfs (GPU itp.) — do decyzji tam.

---

## 2026-12-12 — Protokół poweroff/reboot: PID 1 <-> menedżer

**Decyzja:** rozróżnienie poweroff/reboot działa w obie strony:

- `trictl poweroff|reboot` -> menedżer pamięta rodzaj wyłączenia
  (pierwszy wygrywa) i po zatrzymaniu usług powiadamia PID 1
  (tylko gdy jego rodzicem naprawdę jest PID 1): `SIGTERM` =
  poweroff, `SIGUSR1` = reboot,
- PID 1: `SIGTERM`/`SIGINT` = poweroff, `SIGUSR1` = reboot;
  reboot przekazuje menedżerowi jako `SIGUSR2` (bo `SIGUSR1`
  u menedżera znaczy reload usług notify-reload),
- finał w PID 1: `reboot(RB_POWER_OFF)` albo `reboot(RB_AUTOBOOT)`.

**Dowód:** booty QEMU obu trybów (`poweroff-after 20` / `... USR1`):
logi pokazują `[STOP ] powiadomiłem PID 1: poweroff|reboot` oraz
`RB_POWER_OFF`/`RB_AUTOBOOT` i `reboot: Power down` /
`reboot: Restarting system`; QEMU kończy z kodem 0.

---

## 2026-12-12 — Instalator ISO: Calamares (wymóg właściciela)

**Decyzja:** live ISO Fern Linux (etap 11) ma zawierać **Calamares**
jako instalator systemu (obok sesji labwc). Wymóg właściciela,
zapisany też w PLAN.md (etap 11). Szczegóły konfiguracji Calamaresa
(module, partycjonowanie) ustalamy w etapie 11.

---

## 2026-12-12 — Zmiana nazwy: PlateOS -> Fern Linux

**Decyzja:** nazwa własna projektu to Fern Linux (katalog repo
`FernLinux`). Katalog usług systemowych to teraz
`/usr/lib/fern/services`, a obraz VM `build/vm/fern-linux.img`.
Nazwa inita Trinit bez zmian (także `/run/trinit`, `TRINIT_CONTROL_SOCK`).

---

## 2026-12-12 — Initramfs: moduły bootujące wg modules.builtin

**Decyzja:** skrypt obrazu wylicza przy każdym buildzie, czy jądro ma
wbudowane moduły bootujące/sieciowe (`virtio_blk`, `virtio_pci`,
`ext4`, `e1000`, `virtio_net`). Brakujące dopisuje do `MODULES`
i przebudowuje initramfs, weryfikując ich obecność w obrazie.

**Powód:** poprzednia wersja zakładała wbudowane virtio/ext4 na stałe.
Na tym jądrze `e1000` okazał się modułem — bez niego po switch-root
nie było karty sieciowej (brak udevd w systemie docelowym, który
ładowałby moduły z modalias).

---

## 2026-12-12 — Konsola gościa QEMU: agetty autologin (tylko smoke)

**Decyzja:** obraz smoke QEMU zawiera usługę `getty` z autologin rootem
na `ttyS0` (Restart=always). Daje to interaktywny shell w gościu
(`scripts/qemu/run.sh <timeout> stdio` albo automatycznie przez
`scripts/qemu/console_probe.py`). To świadome uproszczenie testowe —
**nigdy** w systemie docelowym/ISO (tam logowanie przez greetd, etap 8).

---

## 2026-12-12 — Etap 7: udev+coldplug przed NM; dbus-daemon zamiast brokera

**Decyzja:** usługi systemowe `udev` (oneshot+RemainAfterExit,
`systemd-udevd --daemon`, stop przez `udevadm control --exit`)
i `udev-trigger` (coldplug `udevadm trigger --action=add` z pętlą
ponowień) startują przed NetworkManagerem (`After=`).

**Dowód z QEMU:** bez udevd NM oznacza `ens3` jako `unmanaged`
i interfejs zostaje DOWN; z coldplugiem przed NM: `connected`,
DHCP 10.0.2.15/24. Broker `dbus-broker-launch` bez aktywacji gniazdem
kończy błędem `No listener socket inherited`, więc bus to klasyczny
`dbus-daemon --system --nofork` (gotowość po nazwie
`org.freedesktop.DBus` przez busctl). Bluetooth (org.bluez) osiąga
READY i działa bez adaptera (czeka na sprzęt).

**Ograniczenie:** logi NM wpadają do journala/sysloga, którego
w systemie nie ma — do pliku menedżera trafiają tylko ostrzeżenia
GLib. Do czasu własnego zbierania logów diagnostyka NM jest uboga.

---

## 2026-12-12 — Etap 8: greetd/labwc/seatd bez logind (zweryfikowane w QEMU)

**Decyzja:** seatd jako usługa systemowa (`seatd -g seat`), greetd
z tuigreet na VT1, sesja przez `trinit --user` (nadzorca sesji
w binarce trinit: runtime fallback `~/.runtime`, restart managera
użytkownika z backoffem). Labwc + waybar z autostartu labwca.

**Odkrycia z bootów (wszystkie naprawione):**
- socket seatd bez `-g seat` (root:root 0755) odrzuca klientów
  spoza roota — `seatd -g seat` daje root:seat 0770,
- brak `/etc/pam.d/greetd-greeter` = PAM `other` (deny) i greeter pada
  przed startem tuigreet — plik instalujemy z `desktop/greetd/`,
- sesja `--cmd /usr/bin/trinit --user` bez cudzysłowu: tuigreet widzi
  `--user` jako własną (nieznaną) opcję i wypisuje usage — komenda musi
  być jednym argumentem: `--cmd "/usr/bin/trinit --user"`,
- greetd potrzebuje stdio na prawdziwym VT (plik logu daje EIO przy
  `VT_GETSTATE`) — dlatego nowe pole `Tty=` w modelu usługi,
- wlroots potrzebuje `/run/shm` (1777) i symlinka `/dev/shm` —
  tworzy je PID 1 przy starcie,
- QEMU std VGA nie ma GL: session dostaje
  `WLR_RENDERER_ALLOW_SOFTWARE=1` przez tuigreet `--env` (tylko obraz
  testowy; na sprzęcie z GPU env będzie zbędny).

**Dowód:** logowanie przez tuigreet (klawisze monitora QEMU w sondzie)
-> `trinit --user` -> labwc + waybar; zrzut ekranu 1280x800 pokazuje
belkę (zegar, „Sieć 10.0.2.15", CPU/RAM). Screendump std VGA nie łapie
tekstowego ekranu tuigreet (720x400 pusty) — tylko stan po zalogowaniu.

---

## 2026-12-12 — Zrzut ekranu greeterze: fbgrab w gościu (nie screendump monitora)

**Decyzja:** `console_probe.py --greeter-screenshot` robi zrzut w gościu
(`fbgrab /dev/fb0` -> PNG, transfer base64 przez serial), a nie przez
monitor QEMU. Screendump monitora na std VGA nie łapie tekstowego VT1
(720x400 pusty), choć po zalogowaniu (DRM 1280x800) działa.

**Uwaga:** wymaga pakietu `fbgrab` w rootfs-ie testowym (tylko obraz
smoke). Zwykły `--screenshot` (monitor) nadal działa dla pulpitu.

---

## 2026-12-12 — Konsola serialna smoke: hasło zamiast autologin

**Decyzja:** `getty` w obrazie smoke nie ma już `--autologin`: logowanie
root/root (hasło ustawiane tylko dla obrazu testowego w
`build-rootfs.sh`). Sonda konsoli loguje się tymi danymi po serialu.
Docelowo konsoli tekstowej nie ma w ogóle (jest greetd na VT1);
w ISO konsola serialna nie będzie miała autologina w żadnej formie.

---

## 2026-12-12 — Etap 9: PipeWire/WirePlumber w sesji działa

**Decyzja:** usługi użytkownika `pipewire`, `pipewire-pulse`,
`wireplumber` (TOML-e, kolejność przez `After=`). Bez systemd userowej
i bez sesyjnego D-Bus PipeWire wstaje i trzyma gniazda
`pipewire-0`/`pulse/native` w runtime dir sesji.

**Dowód QEMU:** `wpctl status` widzi WirePlumber i waybara jako klientów,
Dummy Output jako sink; `pactl info` odpowiada (protokół 35).

**Ograniczenie:** brak rtkit/sesyjnego busa — PipeWire loguje błąd
pobrania priorytetów realtime (`pw_rtkit_bus_get`) i działa bez nich.
Ewentualna sesja D-Bus (`dbus-user`) to osobny temat na później.

---

## 2026-12-12 — Etap 10: dolny pasek jak XFCE (Menu + taskbar)

**Decyzja:** pasek waybara jest na dole, jak w XFCE/Windows:
przycisk **Menu** po lewej (uruchamia fuzzel — nasz odpowiednik
Whisker Menu: lista aplikacji z wyszukiwaniem), moduł
`wlr/taskbar` z przyciskami otwartych okien obok, tray po prawej
(sieć, audio, CPU/RAM, zegar). Tapeta swaybg, motyw Adwaita-dark,
ikony Adwaita, font DejaVu, skróty labwca (Super+Enter=foot,
Super+Space=fuzzel, Alt+F4, Super+M).

**Powód:** właściciel chce basicowego paska jak w XFCE z menu
Whisker — fuzzel pełni tę rolę na Waylandzie (oryginalny whisker
to plugin panelu X11 i na labwc nie zadziała).

**Dowód QEMU:** zrzut 1280x800 po zalogowaniu: dolny pasek z Menu,
przycisk okna foot na taskbarze, tray z siecią 10.0.2.15, audio,
zegarem; okno foot otwarte z shell promptem.

---

## 2026-12-13 — Etap 11: repo pakietów `[fern]` na GitHub Pages

**Decyzja:** własny init `trinit` publikujemy jako pakiet pacman
w repozytorium `github.com/ace2821/fern-linux-pkgs`, gałąź
`gh-pages` (GitHub Pages). W `pacman.conf` sekcja `[fern]` z
`SigLevel = Optional TrustAll`. Publikacja jednym skryptem:
`scripts/publish-pkgs.sh` (makepkg + repo-add + push).

**Powód:** ISO i obraz dyskowy mają pobierać trinita pacstrappem
tak jak resztę pakietów — koniec ręcznego kopiowania binarek,
jedno źródło prawdy o wersji. GitHub Pages = darmowy, stabilny
HTTPS hosting bazy repo `fern.db.tar.gz` bez własnego serwera.

**Ryzyko:** `TrustAll` = brak weryfikacji podpisu (v0.1);
podpisywanie kluczem GPG repo jest osobnym zadaniem w TODO.
Pakiet celowo BEZ `provides/replaces systemd` (późniejszy etap).

**Dowód QEMU/pacman:** `pacman -Si trinit` z `[fern]` pokazuje
0.1.0-1; w ISO `pacman -Q trinit` = 0.1.0-1; rootfs obrazu
dyskowego instaluje pakiet z repo (build-rootfs.sh).

---

## 2026-12-13 — Etap 12 start: FE Installer (GTK4+Cage), triboot, strona WWW

**Decyzje (właściciel, po 3 rundach pytań):** własny instalator
GUI `fe-installer` (Rust + goły GTK4, pin `gtk4 =0.11.5` z feature
`v4_18`, bez libadwaita) fullscreen pod Cage (kiosk Wayland, seatd),
BEZ pulpitu — jak instalator openSUSE. Kolejność ekranów: język
(PL/EN/DE/ES/RU/TR, własna mapa stringów, przełączanie w runtime)
→ **sieć (nmcli)** → dysk (wymaż GPT albo pełny edytor partycji;
backend CLI: `sgdisk`/`parted`/`mkfs.*`, świadomie NIE crate
libparted — martwy od 2021) → użytkownik (dowolne hasło) →
wybór DE/WM (labwc/GNOME/KDE/XFCE/Cinnamon/Hyprland/Niri/terminal;
baza = kopia squashfs, DE dociągane pacmanem w chroocie) →
podsumowanie → instalacja → auto-reboot. Bootloader: GRUB albo
**triboot** (fork systemd-boot agenta, pakiet w [fern]). Awaria:
auto-restart kreatora + shell na tty2. Architektura: monolit root
z twardą granicą GUI/backend i journalem faz (docs/fe-installer-
architektura.md, spec UI: docs/fe-installer-ui.md).

**Strona WWW:** statyczna, bez JS/frameworków; repo
`ace2821/fern-linux-site` (GitHub Pages, gałąź main):
https://ace2821.github.io/fern-linux-site/ — podstrony Downloads,
Docs, Github. Źródła w `website/` tego repo.

**Powód:** instalator bez pulpitu jest docelową formą ISO
(boot → instalator), a własny kreator daje pełną kontrolę
(Hasła bez limitów, triboot, wybór DE) bez ograniczeń Calamaresa.

**Ryzyko:** GNOME/KDE bez logind mogą nie działać — żaden DE
nie trafia do UI bez zielonego bootu w QEMU (12d, jeden na raz).
Pełny edytor partycji = najdelikatniejsza część (12e).

---

## 2026-12-14 — Migawka Triboot: decyzje fazy 2 (przed implementacją)

**Decyzje właściciela (3 rundy pytań po rekonesansie oracle/explorer/librarian):**

- **System plików:** btrfs domyślnie dla wszystkich nowych instalacji (FE Installer zakłada
  układ subwoluminów); ext4 tylko jako świadomy wybór bez migawek, z ostrzeżeniem.
  Układ: `@`→`/`, `@home`→`/home`, `@var_cache`, `@var_log`, `@tmp` osobno,
  `@snapshots` top-level (nie zagnieżdżony w `@`), ESP osobno.
- **Zakres migawki:** tylko system (`@`); `/home` nigdy nie jest cofane.
- **Kiedy:** automatycznie TYLKO przed dużą aktualizacją przez hook PreTransaction
  (pakiety kernel/glibc/trinit albo pełne `-Syu`) + ręcznie komendą.
- **Retencja:** kombinacja max 10 sztuk / 14 dni / 20% dysku; nigdy nie usuwa migawki
  aktualnie bootowanej ani jedynej pre-update.
- **Powrót:** boot readonly z migawki (wpis bootloadera), trwałe cofnięcie dopiero
  przez świadomą promocję (`fpkg rollback`); stary `@` zostaje jako migawka failed.
- **`/var` rozdzielone:** `/var/cache` i `/var/log` poza migawką (przetrwają rollback),
  `/var/lib/pacman` cofa się z `@` (spójność bazy pacmana z plikami).
- **Błąd migawki:** fail-closed — aktualizacja zatrzymana z czytelnym komunikatem
  (AbortOnFail), wyłączalne w fern.toml.
- **`fern.toml`:** pełny projekt pliku od razu (sekcje snapshots + przyszły fpkg/kernele),
  parser w `trinit-core`; migawka trzyma kopię fern.toml (naturalnie w `@`) + metadane
  poza migawką (`@snapshots/.meta/<id>.toml`).
- **Kernel/DKMS:** wpis migawki zawsze z kernelem z migawki; po promocji automatyczny
  rebuild modułów DKMS.
- **Nazwa/interfejs:** komendy przez przyszły `fpkg` (`fpkg snapshot`,
  `fpkg snapshots`, `fpkg rollback`) — fpkg dziś NIE istnieje, powstaje minimalny
  w ramach tego etapu. Nazwa migawki w menu: data + powód.
- **Bootloader migawki:** GRUB i Triboot od razu (Triboot = kopie kernela+initramfs
  na ESP per migawka; format entries zweryfikować z forka ace2821/triboot).
- **Kolejność:** fundament najpierw (fern.toml + model + ręczny obraz btrfs +
  silnik migawek + hook + wpisy bootloadera), backend FE Installera z btrfs na końcu
  (decyzja o układzie dysku przed kodowaniem backendu 12b).

**Rozjazdy wykryte w rekonesansie (stan faktyczny ≠ założenia briefu):** brak `fpkg`,
brak `fern.toml`, brak wyboru kernela/CachyOS i skanera AUR, FE Installer to tylko UI
(backend 12b nie istnieje), `Triboot` w repo = bootloader (fork systemd-boot),
a nie mechanizm migawek. Raporty: `docs/triboot-rekon-{repo,librarian,oracle}.md`.

## 2026-12-16: domknięcie przed budową ISO (decyzje agenta na podstawie planu oracle)

- **Ścieżki Triboota (ustalone z kodu):** `loader.conf` = `EFI/fern/loader/loader.conf`
  (`boot.c:1664` czyta `\loader\loader.conf` od korzenia ESP); `linux`/`initrd` w wpisach
  są bezwzględne względem korzenia ESP (`/EFI/fern/kernels/<id>/…`), nie katalogu wpisu.
  Dokumentacja `triboot-rekon-*.md` poprawiona.
- **ESP:** nowe instalacje z Tribootem → **1 GiB** (kopie kernela per migawka + domyślny
  wpis); GRUB → minimum 512 MiB. Obrazy testowe do fazy 4: 1 GiB.
- **`@snapshots`:** montowany pod `/.snapshots` (spójnie z obrazem testowym
  i `build-rootfs-btrfs.sh`).
- **Quota btrfs:** instalator (i skrypt obrazu) robią `btrfs quota enable` +
  `quota rescan -w` i weryfikują `qgroup show`; bez tego limit 20% jest martwy,
  a pierwszy `create` w hooku musi robić kosztowny rescan w transakcji.
- **`grub.cfg`:** po każdym create/promote/delete `fern-snap` regeneruje `grub.cfg`,
  gdy wykryje GRUB (inaczej menu pokazuje martwe wpisy). Wpięcie fragmentu:
  `source /boot/grub.d/40_fern-snapshots` w `40_custom` (README pakietu).
- **`@failed`:** zostaje na dysku obok zarejestrowanej migawki `-failed` (CoW, koszt
  metadanych); daje „cofnij cofnięcie” przez ponowną promocję.
- **Kolejność przed ISO:** S-2/S-10 (zrobione) → boot z dysku GRUB/Triboot (faza 4a–4g)
  → trigger 20 pakietów → FE Installer 12b/12c na dysku-ofierze. S-9 i tuning progu
  20 pakietów: po ISO (opisane w dokumentacji użytkownika).
- **Brama „przed ISO”:** faza 4 zielona dla GRUB i Triboota (w tym boot `@failed`
  i power-off na FAT32), pełny `-Syu` e2e zielony, FE 12c instaluje i bootuje z dysku.

## 2026-12-19: nowe DE, instalator v2 i setup 1. bootu (po wywiadzie)

Pełna analiza ryzyk: `docs/ryzyka-nowy-etap.md`; plany: `docs/de-plan.md`,
`docs/instalator-v2-plan.md`, UI: `docs/de-ui-spec.md`.

- **SDDM jako greeter** to decyzja właściciela, ale **wymaga spike'a seatu**:
  SDDM z Archa jest budowany pod logind; sprawdzamy seatd vs elogind (4 warianty)
  w QEMU, zanim zostanie domyślnym. Do wyniku greetd zostaje fallbackiem.
  **Wynik spike'a (2026-12-19, `docs/sddm-seat-spike.md`):** SDDM i greeter
  Xorg startują bez logind, ale autologin/handoff sesji SDDM nie zadziałał;
  sesja użytkownika (labwc+waybar) startuje ręcznie przez seatd. Elogind nie
  istnieje w repo Archa ani AUR. Dlatego **greetd pozostaje domyślny dla
  labwc**, a SDDM jest opcjonalny do dalszej pracy (motyw Fern gotowy).
- **Fork labwc** (`fern-wm`) jest docelowy, ale **DE v1 robimy najpierw bez forka**
  (konfiguracja, panel, motyw); fork tylko po uzasadnionej zmianie w kodzie.
- **Handoff setup → sesja**: setup jako `Type=oneshot` + marker atomowy,
  SDDM `After=firstboot-setup.service`, wrapper `fern-session` ustawia
  `XDG_RUNTIME_DIR`. Sesję startujemy po aktualizacji, nie w trakcie.
- **`paru`/AUR**: nigdy jako root; build jako użytkownik, instalacja
  `pacman -U`, podgląd PKGBUILD bez `--noconfirm`. `paru` trzeba dostarczyć
  w `[fern]` albo odłożyć AUR.
- **Kolejność:** spike seatu → handoff minimum → setup z pakietami/update
  → instalator v2 (btrfs+quota+bootloader+verify) → AUR → DE.
- **Instalator**: user, DE, login manager i pakiety aplikacji NIE są w instalatorze;
  po instalacji reboot, potem setup 1. bootu (konto, logowanie, pakiety, update
  z migawką Triboot, wejście do pulpitu bez reboota).
