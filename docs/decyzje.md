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

## 2026-12-12 — Cykl = błąd, brakująca nazwa = informacja

**Decyzja:** cykl w `After`/`Before` przerywa planowanie z listą usług
w cyklu. Brakujące `.socket`/`.target`/`.mount` trafiają do `missing`
i nie blokują startu.

**Powód:** cykl to błąd w plikach, którego nie da się sensownie rozwiązać
automatycznie — lepiej pokazać go wprost. Braki są normalne w 0.1, bo
czytamy tylko `.service`.

**Skutek:** `--plan /usr/lib/systemd/system` daje 322 usługi, 11 fal,
kilkadziesiąt brakujących nazw (głównie `.socket`).

---

## 2026-12-12 — Plan jest deterministyczny

**Decyzja:** w obrębie fali nazwy sortowane alfabetycznie; graf oparty
o `BTreeMap`/`BTreeSet`.

**Powód:** dwa booty z tymi samymi plikami mają wyglądać tak samo.
`HashMap` dawałby losową kolejność i utrudniał porównywanie logów.
