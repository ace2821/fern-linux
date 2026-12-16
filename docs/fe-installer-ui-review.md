# FE Installer — przegląd UI/UX i lista poprawek

Źródła recenzji: `trinit/fe-installer/src/main.rs` (całość, szkielet ekranów 1–8),
`docs/fe-installer-ui.md` (specyfikacja UI), `docs/fe-installer-architektura.md`,
`docs/decyzje.md` (sekcja 2026-12-13 — wygląd instalatora). Bezmian w kodzie —
tylko dokument.

---

## 1. Przegląd ekranów

Układ globalny (kod): `ApplicationWindow` 1280×800, bez dekoracji (CSD wyłączone),
bez fullscreen() (Cage i tak maksymalizuje). Kontener główny `GtkBox` poziomy:
pasek boczny lewy (stałe `width_request(260)`, tło **białe** `#ffffff`) + kolumna
główna prawa (`hexpand`, marginesy 32/24 px, tło `#ffffff`).

Kolumna główna: wiersz nagłówka (mała paproć Fern 28 px + tytuł strony 28 px bold)
→ `GtkScrolledWindow` (`propagate_natural_width=false`, `hscrollbar Never`,
`vscrollbar Automatic`, `min_content_width 680`) otaczający `GtkStack`
(przejścia SlideLeftRight, 350 ms) → pasek postępu kroka `(page+1)/8` → pasek
nawigacji (Pomoc / Przerwaj | spacer | Wstecz / Dalej-suggested-action).

### Ekran 0 — Powitalny (welcome)

Hierarchia pionowa, wyśrodkowana (`halign Center`, `valign Fill`), równe spacery
`vexpand` góra/dół centrują blok w dostępnej wysokości:

1. `welcome_logo_drawing(480, 120)` — `GtkDrawingArea` z `content_width/height`,
   rysuje `WELCOME_LOGO_PNG` (1200×300, 4:1) przeskalowany do 480×120.
   Obraz zawiera zieloną paproć + napis „Fern Linux”; brak osobnej etykiety.
2. `welcome_label` — „WITAJ” (per język), klasa `welcome-title`, 44 px bold,
   `letter-spacing 2px`, kolor `#1b5e20`, **bez zawijania** (bez `wrap`, bez
   `max_width_chars`).
3. `lang_row` — rząd 6 przycisków języka (`GtkButton`, klasa `lang-button`,
   `min-width 96`, `min-height 44`), wybrany ma `suggested-action` (zielony tło).
   Klik = zmiana języka + retranslacja na żywo (bez wychodzenia z ekranu).
4. `probing_box` — styl YaST „System Probing”: tytuł panelu (`panel-title`, 16 px
   bold), 6 pozycji checklisty (etykieta, `wrap`, `max_width_chars 80`),
   startowe „… nazwa”, potem „✓/✗ nazwa — detal” co ~450 ms (timeout `glib`).
5. Panel logu sondowania — `make_log_panel(64)`: `GtkScrolledWindow` +
   `GtkLabel` monospace 13 px, `max_width_chars 85`, selectable, autoscroll na dół.

**Responsywność 1280×800:** całość mieści się w pionie (ok. 480 px treści + spacery),
przewijanie w pionie działa przez `stack_scroll`. Na 1024×600: przestrzeń głównej
kolumny ≈ 700 px (1024 − 260 sidebar − 64 marginesy), blok powitalny się mieści,
ale przy < 900 px spec (1.1) każe zwijać sidebar w górny pasek — **nie zaimplementowane**,
sidebar pozostaje na stałe 260 px.

### Ekran 1 — Sieć (network)

Pionowy `GtkBox`:

1. `net_label` — tytuł gałęzi („Sieci Wi-Fi” / „Połączono przez Ethernet: …”),
   `wrap`, selectable.
2. `wifi_scroll` — `GtkScrolledWindow` (`min_content_height 150`, hscrollbar Never),
   widoczny tylko bez Ethernetu; dziecko `wifi_list_box` (pionowy Box, spacing 6),
   wiersze budowane od nowa przy każdym `refresh_network`.
3. Wiersz sieci Wi-Fi (`make_wifi_row`): Box poziomy spacing 12 — nazwa SSID
   (`Label`, `hexpand true`, **bez wrap, bez limitu szerokości**), siła sygnału,
   zabezpieczenie tekstem, przycisk „Połącz” lub etykieta „Połączono”.
4. `net_status` — status łączenia / komunikaty, `wrap`, `max_width_chars 85`,
   domyślnie ukryty.
5. Przycisk „Odśwież”.
6. Panel logu sieci — `make_log_panel(110)` (LOG_NETWORK).

**Uwaga:** przy Ethernetie lista Wi-Fi i status są ukrywane (`set_visible(false)`),
ale kontenery pozostają w hierarchii — nie powoduje to dziury w układzie.

### Ekran 2 — Dysk (disk)

Pionowy `GtkBox`, spacing 8:

1. `disk_select_label` (`panel-title`).
2. Radio dysków (`GtkCheckButton` grupowane, pierwszy lider): etykieta
   `disk_label_text` = „/dev/sda — 20G — QEMU HARDDISK [dysk startowy ISO: niedostępny]”.
   **Bez zawijania, bez limitu szerokości.** Niedostępne wyłączone (`sensitive false`).
3. `disk_mode_title` (`panel-title`).
4. Radio trybu: „Wymaż dysk (GPT)” (aktywne, domyślne) / „Ręczne partycje (…)”
   (**niewrażliwe** — edytor w kolejnym etapie).
5. `disk_warning` — klasa `note` (tło `#fff4cf`, ramka `#d9a400`), `wrap`,
   `max_width_chars 85`, tekst ostrzeżenia o wymazywaniu.

**Uwaga:** ekran jest szkieletem — brak walidacji „Dalej” (przycisk zawsze aktywny),
brak dialogu potwierdzenia wymazania (spec 5 / 8 wymaga).

### Ekran 3 — Środowisko graficzne (de)

`de_box` Box poziomy, spacing 24:

1. Lewa kolumna: 8 radio (`GtkCheckButton` grupowane), domyślnie labwc; etykiety
   `de_opt_*` (np. „GNOME — wymaga sieci do pobrania”), **bez zawijania**.
2. Prawa kolumna: `preview_box` (`width_request 320`) → `de-preview-frame`
   (ramka, zielona border) → `GtkDrawingArea` 300×188 (`content_width/height`,
   podgląd DE 640×400 przeskalowany) → `de_desc_label` (`wrap`,
   `max_width_chars 42`).

**Uwaga:** przy 1280×800 lewa kolumna + 320 px podglądu mieści się w ~956 px
dostępnych. Przy mniejszych fontach lub dłuższych opisach DE (`max_width_chars 42`
chroni opis), układ się trzyma.

### Ekran 4 — Użytkownik (user)

`user_box` pionowy → `GtkGrid` (column_spacing 12, row_spacing 10):

1. Imię i nazwisko (`GtkEntry`, `hexpand`).
2. Nazwa użytkownika (`GtkEntry`, `hexpand`).
3. Hasło (`GtkEntry`, `visibility false`, `input_purpose Password`) + przycisk
   „Pokaż/Ukryj hasło” w tym samym komórce gridu.
4. Powtórz hasło (`GtkEntry`, password).
5. Checkbox „Osobne hasło administratora (root)” → odkrywa pole hasła roota
   (etykieta + pole, `sensitive false` inicialmente).
6. `user_validation_label` — `wrap`, `max_width_chars 85`, kolor błędu/ostrzeżenia
   (`error-text` `#b3261e`, `warn-text` `#9a6700`).

Walidacja na żywo (`connect_changed`): imię niepuste, login regex,
hasła zgodne, root jeśli zaznaczone. „Dalej” w kodzie **nie jest blokowany**
przez błędy (przycisk zawsze aktywny) — odstępstwo od spec (mapa przejść, p. 4).

### Ekran 5 — Dodatkowe Programy (extras)

Pionowy Box, 4 `GtkCheckButton` (Firefox, LibreOffice, VLC, GIMP), dwa domyślnie
zaznaczone. Szkielet bez backendu (instalacja pakietów w kolejnych podetapach).

### Ekran 6 — Podsumowanie (summary)

Pionowy Box:

1. `summary_label` — 7 wierszy tekstu (język, sieć, dysk, tryb, użytkownik, DE,
   bootloader), `wrap`, `max_width_chars 85`, selectable.
2. `bootloader_title` + radio GRUB / Triboot (domyślnie GRUB).
3. `confirm_erase_check` — checkbox **tylko informacyjny** („Rozumiem — wybrany dysk
   zostanie wymazany”), nie wymagany do dalszej nawigacji (spec wymaga dialogu
   potwierdzenia przed „Instaluj”, patrz 5 / 8 — odstępstwo).

### Ekran 7 — Instalacja (install)

Pionowy Box, spacing 8:

1. 7 etykiet kroków (`install_step_labels`, „… tekst” / „✓ tekst”).
2. `install_progress` — `GtkProgressBar` (`show_text true`, klasa
   `install-progress`, animacja pulsacji CSS 1.8 s).
3. Tytuł logu instalacji (`panel-title`).
4. Panel logu — `make_log_panel(130)` (LOG_INSTALL).

Animacja podglądu: co 600 ms kolejny krok „✓”, última linia `preview_backend_note`
(backend 12b nie podpięty). Pasek nawigacji nadal obecny (Wstecz aktywny, Dalej
wyłączony na ostatniej stronie) — spec 1.7 każe go wyczyścić na ekranie 7 —
odstępstwo.

---

## 2. Przyczyny przepełnienia i ryzykowne miejsca

### Znany błąd: logo 1920 px (Cage 1280×800)

W oryginale welcome-logo przez `GtkImage` + `set_pixel_size` dawało wysokość 480 px
przy proporcji 4:1 → szerokość 1920 px, wycinane poza ekran (alloc stacka ≈2000).
W obecnym kodzie:

- welcome-logo i podglądy DE idą przez `drawing_with_pixbuf_cell` (`GtkDrawingArea`,
  `content_width/height`) — **naturalny rozmiar sztywny, nie zależy od wersji GTK**,
  więc ten konkretny przypadek jest wyeliminowany w kodzie.
- Fix w `stack_scroll`: `propagate_natural_width(false)`, `hscrollbar Never`
 — widok przycina alokację stacka do szerokości kolumny głównej niezależnie od
   zgłaszanej przez strony naturalnej szerokości (w gościu Cage alokacje rosły do
   ~2300 px mimo nat stacka ~758 px). To jest „cap w ScrolledWindow” z kontekstu;
   **niepotwierdzony wizualnie w QEMU** — brak zrzutu 1280×800 po fixie.

**Ryzyko pozostaje:** cap przycina, nie zawija. Treść bez `wrap`/limitu zostanie
wizualnie ucięta na prawej krawędzi, a nie przeniesiona do następnej linii.

### Ryzykowne miejsca (szczegółowo)

| # | Miejsce | Widget / kod | Ryzyko |
|---|---------|--------------|--------|
| 1 | `embedded_image` (main.rs:63-69) | `GtkImage` + `set_pixel_size(height)` + `set_size_request(width, height)` | Sztywne wymiary. Dla kwadratowych grafik (paproć 40/28 px) semantyka `pixel_size` jest jednoznaczna, ale jeśli ktoś poda szeroki obraz, powróci problem 1920 px. `size_request` nie responsywny na zmianę DPI/ekranu. |
| 2 | `welcome_label` (main.rs:1312-1315) | `GtkLabel`, **bez `wrap`, bez `max_width_chars`** | „ДОБРО ПОЖАЛОВАТЬ” ~480 px przy 44 px mieści się w 1280×800, ale na mniejszym ekranie lub większym fontcie wyjdzie poza kolumnę (komentarz w kodzie przyznaje, że `wrap` + `max_width_chars` zwijało je do „WITA-J” — czyli problem był obserwowany). |
| 3 | Wiersz Wi-Fi, nazwa SSID (main.rs:1838-1846) | `Label name`, `hexpand true`, bez wrap/limitu | Długi SSID (do 32 znaków) wydłuża wiersz; przycisk „Połącz” może zostać wypchnięty poza widok lub wiersz przycięty przez `stack_scroll` (hscrollbar Never). |
| 4 | Etykiety dysków (main.rs:3317-3322) | `CheckButton` z `disk_label_text` | Tekst typu „/dev/nvme0n1 — 512G — QEMU HARDDISK NVMe [dysk startowy ISO: niedostępny]” bez zawijania — na 1024×600 może wyjść poza kolumnę główną. |
| 5 | Etykiety DE (main.rs:3436-3440) | `CheckButton` z `de_opt_*` | np. „Cinnamon — klasyczny pulpit — wymaga sieci do pobrania” bez wrap; przy większym fontcie hosta może nie mieścić się w lewej kolumnie. |
| 6 | `min_content_width(680)` na `stack_scroll` (main.rs:3771) | `GtkScrolledWindow` | Na ekranach < 900 px (np. 800×600) główna kolumna ma ~476 px po marginesach, a `min_content_width 680` wymusza minimalną szerokość treści — konflikt z układem, treść może być przycięta lub root rozszerzony poza ekran. |
| 7 | Brak reakcji na zmianę rozmiaru | `default_width/height 1280×800`, brak listenera allocate | Na hoście deweloperskim z mniejszym monitorem okno może nie mieścić się w ekranie (pod Cage jest fullscreen, więc nie dotyczy ISO). |
| 8 | `set_size_request` w `embedded_image` | sztywne wymiary obrazków kwadratowych | Przy wysokim DPI lub skalowaniu systemowym logo paproci może być względnie za duże/za małe; brak adaptacji. |

### Inne uwagi UX (nie-przepełnienie)

- Pasek nawigacji jest wspólny dla ekranów 1–6; na ekranie 7 (instalacja) spec każe
  wyczyścić przyciski, kod je zostawia (Wstecz aktywny, Dalej wyłączony).
- „Dalej” nigdy nie jest blokowany walidacją (dysk, użytkownik) — spec mapa przejść
  wymaga nieaktywnego przy błędach; obecnie to szkielet bez walidacji blokującej.
- Potwierdzenie wymazania na podsumowaniu to checkbox informacyjny, nie modalny dialog
  (spec 5 / 8 wymaga dialogu przed „Instaluj”).
- Fokus klawiatury: CSS `outline-width: 2px`, offset 1 px; spec 1.4 wymaga 3 px + odsunięcie 2 px.
- Przyciski disabled i kroki przyszłe sidebara używają `#5a6b5d` (przytłumiona
  zieleń-szara) — kontekst zadania deklaruje „bez szarych widgetów”; jest to borderline.

---

## 3. Lista poprawek w kolejności ważności

Każda poprawka: ekran, widget, co zmienić (konkret API GTK4), oczekiwany efekt.

### 1. Krytyczne — responsywność poniżej 900 px (układ globalny)

- **Ekran:** wszystkie (układ główne okno).
- **Widget:** `sidebar` (`GtkBox`, `width_request 260`) + `stack_scroll`
  (`GtkScrolledWindow`, `min_content_width 680`).
- **Co zmienić:** dodać obserwator alokacji okna / kontenera (lub handler `size-allocate`
  na `root`); przy szerokości < 900 px układać pasek boczny w pionowy pasek postępu
  na górze kolumny głównej (spec 1.1) — np. podmienić `sidebar` na wąski `GtkBox`
  z krokiem jako pasek postępu lub schować `sidebar` i pokazać pasek postępu strony;
  zmniejszyć `min_content_width` z 680 na wartość dopasowaną do wąskiej kolumny
  (np. 420–560) lub usunąć sztywne minimum i polegać na `propagate_natural_width(false)`.
- **Oczekiwany efekt:** treść nigdy nie wymaga przewijania w poziomie na 1024×600 i mniej;
  sidebar nie przycina kolumny głównej na wąskich ekranach.

### 2. Wysokie — zabezpieczenie przed poziomym przepełnieniem treści naturalnej

- **Ekran:** powitalny (welcome), sieć (network), dysk (disk), środowisko (de).
- **Widgety:** `welcome_label`; `name` w wierszu Wi-Fi (`make_wifi_row`);
  `CheckButton` dysków (`disk_label_text`); `CheckButton` DE (`de_opt_*`).
- **Co zmienić:**
  - `welcome_label`: `.set_wrap(true)`, `.set_max_width_chars(...)` dobrane do szerokości
    kolumny (lub `set_ellipsize(PangoEllipsizeMode::End)` jako fallback), żeby długie
    tłumaczenia nie wychodziły poza ekran.
  - `name` SSID: `.set_wrap(true)` lub `.set_max_width_chars(24)` + ellipsize, żeby
    przycisk „Połącz” zawsze był widoczny.
  - Etykiety dysków i DE: `.set_wrap(true)` + `.set_max_width_chars(~50–60)` dobrane do
    szerokości kolumny przy 1024×600.
- **Oczekiwany efekt:** brak ucięcia tekstu po prawej krawędzi przy 1280×800 i 1024×600;
  `stack_scroll` działa jako siatka bezpieczeństwa, nie jako jedyna obrona przed przepełnieniem.

### 3. Wysokie — spójność paska bocznego ze specyfikacją (kolory)

- **Ekran:** wszystkie (pasek boczny).
- **Widget:** `sidebar` (`GtkBox`, klasa `.sidebar` w CSS).
- **Co zmienić:** w `apply_styles()` zmienić `.sidebar { background-color: #ffffff; }`
  na `background-color: #292F34;` i tekst kroków na jasny (biały/szary, kontrast ≥ 7:1
  per spec 1.4); ewentualnie dostosować klasy `.sidebar-step-*` do ciemnego tła.
  Alternatywnie: jeśli biały sidebar to świadoma decyzja właściciela (kontekst zadania
  mówi „biały sidebar”), uzupełnić `docs/fe-installer-ui.md` i `docs/decyzje.md` o tę
  decyzję, żeby spec nie kłóciła się z kodem.
- **Oczekiwany efekt:** pasek boczny zgodny ze specą Calamaresopodobnej (ciemny pasek,
  jasna kolumna główna) albo ujednolicona dokumentacja z aktualnym wyglądem.

### 4. Średnie — blokada przycisku „Dalej” przy błędach walidacji

- **Ekran:** dysk (3), użytkownik (4), podsumowanie (6).
- **Widget:** `next_button` (`GtkButton`, klasa `suggested-action`).
- **Co zmienić:** dodać funkcję walidacji stanu ekranu wywoływaną przy każdej zmianie
  danych i przy `retranslate`; `next.set_sensitive(false)` gdy brak dysku / błędy formularza
  użytkownika / brak potwierdzenia wymazania; komunikat pod przyciskiem z powodem
  (spec 1.6 / mapa przejść p. 2: „Dalej nie jest nigdy aktywny po cichu przy niepoprawnych
  danych”).
- **Oczekiwany efekt:** użytkownik nie może przejść dalej z niepoprawnymi danymi;
  przycisk nieaktywny z widocznym powodem — zgodnie ze specyfikacją.

### 5. Średnie — dialog potwierdzenia wymazania dysku

- **Ekran:** podsumowanie (6), opcjonalnie dysk (3).
- **Widget:** `confirm_erase_check` (checkbox informacyjny) + przycisk „Instaluj”.
- **Co zmienić:** zastąpić checkbox modalnym `GtkAlertDialog` (lub `GtkMessageDialog`)
  przed wykonaniem: tytuł „Wymazać dysk «/dev/…»?”, treść z modelem i rozmiarem,
  przyciski „Anuluj” (domyślny/fokus) i „Wymaż wszystko” w kolorze błędu `#B3261E`
  (spec 5 / 8). Dopiero po akzeptacji tryb uznany za zatwierdzony.
- **Oczekiwany efekt:** zgodne ze specą (jedynie potwierdzenie modalne kreatora);
  nessun ryzyka przypadkowego wymazania danych.

### 6. Średnie — zgodność fokusu klawiatury i rozmiarów czcionek ze specą

- **Ekran:** wszystkie.
- **Widget:** `button:focus-visible`, `entry:focus-visible` w CSS; etykiety i tytuły.
- **Co zmienić:**
  - Fokus: `outline-width: 3px`, `outline-offset: 2px` (spec 1.4) zamiast 2 px / 1 px.
  - Egzekwować rozmiary fontów w CSS: tytuł ekranu 28 px bold (już `page-title`),
    podtytuł 15 px, tekst podstawowy 15 px, etykiety pól 14 px, drobne podpowiedzi 13 px
    (minimum 13 px) — obecnie rozmiary polegają na domyślnym motywie hosta (Adwaita).
- **Oczekiwany efekt:** widoczny fokus na każdym elemencie per spec; spójna typografia
  niezależnie od motywu hosta.

### 7. Średnie — pasek nawigacji na ekranie instalacji (7)

- **Ekran:** instalacja (7).
- **Widget:** pasek `nav` (Przyciski Wstecz / Dalej).
- **Co zmienić:** na stronie „install” ukryć przyciski nawigacji (lub ustawić
  `set_visible(false)` / `set_sensitive(false)` dla obu), zgodnie ze spec 1.7 i 9
  (pasek nawigacji pusty podczas instalacji).
- **Oczekiwany efekt:** użytkownik nie może przerwać nawigacją w trakcie kroków dyskowych;
  zgodne ze specą.

### 8. Niższe — Eliminacja sztywnego `set_size_request` w obrazach

- **Ekran:** powitalny, sidebar, nagłówki stron.
- **Widget:** `embedded_image` (`GtkImage`, `set_pixel_size` + `set_size_request`).
- **Co zmienić:** dla obrazków kwadratowych (paproć) zachować `set_pixel_size`, ale
  usunąć sztywne `set_size_request` lub zastąpić elastycznym limitem
  (`set_halign/valign`, `margin`), aby skalowało się z DPI; dla ewentualnie szerokich
  obrazów wymusić ścieżkę `drawing_with_pixbuf_cell` (DrawingArea) — nigdy
  `set_pixel_size` na obrazie nie-kwadratowym.
- **Oczekiwany effet:** brak powrotu błędu 1920 px przy zmianie grafiki lub wersji GTK.

### 9. Niższe — weryfikacja wizualna capu ScrolledWindow w QEMU 1280×800

- **Ekran:** wszystkie (okno główne).
- **Widget:** `stack_scroll`.
- **Co zmienić:** (brak zmiany kodu) wykonać test w QEMU 1280×800 i 1024×600, zrobić
  zrzuty ekranu każdego ekranu i potwierdzić, że żadna treść nie jest ucinana po prawej
  krawędzi (szczególnie welcome-label, wiersze Wi-Fi, etykiety dysków).
- **Oczekiwany efekt:** potwierdzenie, że fix z 0.1.0-10 działa w rzeczywistym compositorze
  Cage (obecnie „niepotwierdzony” per kontekst zadania).

---

## 4. Ocena spójności z marką Fern i odstępstwa od specyfikacji

### Kolory

| Element | Spec (fe-installer-ui.md) | Kod (main.rs, apply_styles) | Ocena |
|---|---|---|---|
| Akcent Fern | `#2E7D32` | `#2E7D32` (przyciski, radio, ramki, fokus) | ✓ zgodne |
| Pasek boczny | `#292F34` (ciemny) | `#ffffff` (biały) | ✗ rozbieżność |
| Tło główne | `#FFFFFF` / karty `#F5F5F5` | `#FFFFFF` | ✓ |
| Tekst podstawowy | `#212121` | `#1d2b1f` / `#243028` | ≈ zbliżone, ciemniejsze od specy |
| Tekst drugorzędny | `#616161` | `#5a6b5d` (kroki sidebara, disabled) | ≈ zielenisto-szare; kontekst każe „bez szarych” |
| Błąd | `#B3261E` | `#b3261e` (error-text) | ✓ |
| Ostrzeżenie | `#7A4A00` na `#FFF3D6` | `#9a6700` na `#fff4cf` (note) | ≈ zbliżone, nie identyczne |
| Fokus | obramowanie 3 px `#2E7D32`, odsunięcie 2 px | outline 2 px, offset 1 px | ✗ nieco słabszy |

**Wniosek:** dominant zieleni Fern (`#2E7D32`) i bieli jest zachowany — marka rozpoznawalna.
Największe odstępstwo: pasek boczny biały zamiast ciemnego `#292F34` (kontekst zadania
opisuje „biały sidebar z krokami”, więc kod jest zgodny z aktualną wizją właściciela,
ale **niezgodny z docs/fe-installer-ui.md** — trzeba uzupełnić jedną z tych dokumentacji).

### Typografia

- Spec: font systemowy GTK4 (Adwaita Sans / Cantarell), bez doklejania fontów; tytuł 28 px bold,
  podtytuł 15 px, tekst 15 px, etykiety pól 14 px, podpowiedzi min. 13 px.
- Kod: `page-title` 28 px bold ✓; `welcome-title` 44 px (decyzja implementacji, spec nie określa);
  `panel-title` 16 px bold; log 13 px monospace ✓; pozostałe rozmiary **nie egzekwowane**
  (poleganie na domyślnym motywie hosta).
- Brak niestandardowych fontów ✓ (zgodnie ze specą).
- Języki PL/EN/DE/ES/RU/TR — wszystkie LTR ✓ (spec 1.5), ale RU/TR wymagają fontów z
  odpowiednimi krojami (architektura §1.2 pkt 1 — do weryfikacji na zrzucie QEMU).

### Logo

- Sidebar: paproć Fern 512×512, pokazana 40 px (`fern_square_image`) ✓.
- Nagłówki stron: paproć 28 px (tylko Podsumowanie i Instalacja, widoczna na żądanie) ✓.
- Powitanie: logo Calamaresa 1200×300 (zielona paproć + ciemny napis „Fern Linux” w obrazie),
  pokazane 480×120 przez DrawingArea, wyśrodkowane, bez osobnej etykiety ✓ (zgodnie z kontekstem).
- Podglądy DE: 640×400, pokazane 300×188 ✓.
- Wszystkie grafiki `include_bytes!`, działają poza ISO ✓.

### Odstępstwa od specyfikacji (podsumowanie)

1. Pasek boczny biały (`#ffffff`) zamiast ciemnego (`#292F34`) — spec 1.3 vs kod.
2. Brak logiki zwijania sidebara poniżej 900 px — spec 1.1 vs kod (brak implementacji).
3. Brak blokady „Dalej” przy błędach walidacji (dysk, użytkownik) — mapa przejść p. 2 vs kod (szkielet).
4. Brak modalnego dialogu potwierdzenia wymazania przed „Instaluj” — spec 5 / 8 vs kod (checkbox informacyjny).
5. Pasek nawigacji nie wyczyszczony na ekranie 7 (instalacja) — spec 1.7 / 9 vs kod.
6. Fokus 2 px zamiast 3 px; rozmiary fontów nieegzekwowane; kolory ostrzeżenia zbliżone, nie identyczne — spec 1.4 vs kod.

### Rekomendacja końcowa

Ustalić z właścicielem, czy biały sidebar to ostateczna decyzja (jeśli tak — zaktualizować
`docs/fe-installer-ui.md` sekcję 1.3 i 1.4, żeby nie kłóciły się z kodem), a następnie
wprowadzić poprawki z sekcji 3 w kolejności: responsywność < 900 px → zabezpieczenie
przed przepełnieniem → walidacja „Dalej” → dialog wymazania → fokus i fonty → pasek
nawigacji na ekranie 7. Wszystkie poprawki bez zmian w logice backendu (12b nadal niepodpięty).

---

## Adnotacje

- **Zdecydowałem:** Recenzja opiera się wyłącznie na lekturze kodu i dokumentów; nie
  uruchamiałem instalatora w QEMU, więc oceny responsywności przy 1280×800/1024×600 są
  wnioskowane z kodu, a nie zmierzone. Poprawki opisane tylko jako dokument — bez zmian
  w kodzie, zgodnie z zadaniem.
- **Ryzyko:** Niektóre przycinki tekstu (welcome-label, SSID, etykiety dysków) mogą
  ujawniać się tylko przy konkretnych fontach hosta lub tłumaczeniach; cap stack_scroll
  chroni przed przepełnieniem ale nie przed ucięciem. Naprawy wymagają dopasowania
  `max_width_chars` do rzeczywistych szerokości po wdrożeniu.
- **Do weryfikacji:** Zrzut ekranu QEMU 1280×800 po fixie stack_scroll (potwierdzenie
  braku przepełnienia logo); dostępność fontów dla RU/TR; czy właściciel chce białego
  sidebaru (aktualny kod) czy ciemnego (spec) — jedna z dokumentacji wymaga ujednolicenia.
- **Twoja decyzja, jeśli chcesz inaczej:** Jeśli wolisz ciemny sidebar per spec, zmieniam
  tylko `docs/fe-installer-ui-review.md` nie dotykając kodu — decyzja o zmianie koloru
  sidebaru należy do właściciela. Jeśli wolisz pominąć którąś poprawkę (np. dialog
  wymazania, bo to szkielet), 올려ć priorytety w dokumencie.
