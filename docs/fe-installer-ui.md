# FE Installer — specyfikacja interfejsu (UI)

> Instalator GUI Fern Linux. Pełny ekran, bez pulpitu, kompozytor Cage, toolkit GTK4.
> Status: specyfikacja do akceptacji właściciela. Ten plik opisuje tylko wygląd i zachowanie
> ekranów — nie implementację instalatora (LLM), partycjonowania ani sieci.

## 1. Zasady ogólne (wiążące dla wszystkich ekranów)

### 1.1. Kontekst uruchomienia

- Instalator startuje **automatycznie zaraz po boocie ISO**, na cały ekran
  (`GtkApplicationWindow` + Cage, bez dekoracji okna, bez zamykania).
- Nie ma pulpitu, paska zadań, menu systemowego ani przycisku „Zamknij (X)”.
  Jedyny sposób wyjścia: dokończenie instalacji, restart komputera albo
  terminal ratunkowy na tty2 (sekcja 11).
- Jedno okno przez cały czas. Ekrany kreatora to strony jednego `GtkStack` —
  żadne nowe okna poza dialogami potwierdzeń i dialogiem sieci Wi-Fi.
- Rozdzielczość docelowa: **1280×800 (QEMU)**. Minimalna obsługiwana:
  1024×600. Przy szerokości < 900 px pasek boczny (1.3) zwija się
  w górny pasek postępu — treść nigdy nie wymaga przewijania w poziomie.

### 1.2. Kolejność ekranów

| # | Ekran | Id w `GtkStack` | Krótki opis |
|---|---|---|---|
| 1 | Język | `language` | PL / EN / DE / ES / RU / TR, pierwszy ekran |
| 2 | Sieć | `network` | Wi-Fi + Ethernet, można pominąć (offline) |
| 3 | Dysk | `disk` | [Wymaż dysk] albo [Edytor partycji] |
| 3b | Edytor partycji | `partition-editor` | pełny edytor (pod ekran dysku) |
| 4 | Użytkownik | `user` | imię, login, hasło, opcjonalnie osobny root |
| 5 | Środowisko graficzne | `desktop` | labwc … tylko terminal |
| 6 | Podsumowanie | `summary` | wszystko przed instalacją + bootloader |
| 7 | Instalacja | `install` | pasek postępu + lista kroków |
| 8 | Gotowe | `done` | [Uruchom ponownie] domyślny, [Kontynuuj do live] opcjonalnie |

### 1.3. Układ globalny — pasek boczny jak w Calamaresie

Decyzja: **tak, pasek boczny wzorem Calamaresa**, bo użytkownik zawsze widzi,
na którym jest etapie i ile zostało. Układ okna:

```
┌────────────────┬────────────────────────────────────────────┐
│ 🖼 logo Fern   │  Tytuł ekranu (28 px, pogrubiony)          │
│ FE Installer   │  Podtytuł / opis jednym zdaniem (15 px)    │
│                ├────────────────────────────────────────────┤
│ ① Język        │  ┌──────────────────────────────────────┐  │
│ ② Sieć         │  │                                      │  │
│ ③ Dysk         │  │   TREŚĆ EKRANU (GtkStack → strona)   │  │
│ ④ Użytkownik   │  │                                      │  │
│ ⑤ Środowisko   │  │                                      │  │
│ ⑥ Podsumowanie │  └──────────────────────────────────────┘  │
│ ⑦ Instalacja   │  ─ pasek komunikatów (tylko gdy potrzebny)│
│                │  [← Wstecz (Back)]      [Dalej (Next) →]   │
└────────────────┴────────────────────────────────────────────┘
        pasek boczny                główna kolumna
        #292F34 (ciemny)            jasne tło (#FAFAFA / białe)
```

- **Pasek boczny** (`GtkBox`, szerokość 260 px, tło `#292F34`):
  logo paproci z `branding/` (`GtkPicture`, plik `branding/FernLinux-logo.png`),
  napis „FE Installer”, pod nim `GtkListBox` kroków. Krok ukończony ma
  oznaczenie ✓ i jest **klikalny** (powrót do ekranu, dane zachowane);
  krok bieżący podświetlony zielenią Fern; kroki przyszłe wyszarzone
  i nieklikalne. Kroki 7–8 pojawiają się na liście dopiero po instalacji.
- **Główna kolumna**: tytuł ekranu, podtytuł, treść w `GtkScrolledWindow`
  (tylko przewijanie pionowe, gdy ekran nie mieści się w 600 px wysokości),
  na dole wspólny pasek nawigacji dla wszystkich ekranów:
  `GtkButton` „← Wstecz (Back)” po lewej, `GtkButton` „Dalej (Next) →”
  po prawej (w kolorze Fern, jako przycisk domyślny).
- Brak `GtkHeaderBar` z przyciskami — nagłówek to zwykły `GtkBox` z etykietami.
  Dzięki temu nie ma pokusy zamykania okna i nie trzeba przerabiać CSD.
- Komunikaty (ostrzeżenia/błędy globalne ekranu) pokazuje pasek tuż nad
  przyciski nawigacji: `GtkRevealer` + `GtkBox` z klasą CSS `.warning` /
  `.error` / `.info`, zawsze z ikoną **i tekstem** (nie sam kolor).

### 1.4. Kolory, typografia, odstępy (kontrast WCAG AA)

| Element | Wartość | Uwagi |
|---|---|---|
| Akcent Fern | `#2E7D32` | przyciski główne, zaznaczenia, fokus. Biały tekst na tym tle: kontrast ≥ 4,5:1 |
| Pasek boczny | `#292F34` | biały/szary tekst, kontrast ≥ 7:1 |
| Tło główne | `#FFFFFF`, karty `#F5F5F5` | jasny motyw systemowy GTK4 |
| Tekst podstawowy | `#212121` na białym | kontrast > 14:1 |
| Tekst drugorzędny | `#616161` na białym | kontrast ≥ 4,5:1 (tylko etykiety pomocnicze) |
| Błąd | `#B3261E` tekst na `#FDECEA` | zawsze razem z ikoną ✕ i słowem „Błąd:” |
| Ostrzeżenie | `#7A4A00` tekst na `#FFF3D6` | zawsze razem z ikoną ⚠ i słowem „Uwaga:” |
| Fokus klawiatury | obramowanie 3 px `#2E7D32`, odsunięcie 2 px | widoczny na każdym przycisku/polu |

- Font: systemowy GTK4 (Adwaita Sans / Cantarell, zależnie od motywu hosta) —
  bez doklejania fontów spoza systemu. Rozmiary: tytuł ekranu 28 px bold,
  podtytuł 15 px, tekst podstawowy 15 px, etykiety pól 14 px, drobne podpowiedzi
  13 px (nigdy poniżej 13 px).
- Odstępy: margines treści 32 px, odstęp między kartami 16 px, pola formularza 12 px.
- **Cel klikalny min. 44×44 px** (przyciski nawigacji i główne akcje: min. wysokość 48 px,
  wypełnienie poziome min. 20 px). Wiersze list wyborów mają min. 48 px wysokości.

### 1.5. Nawigacja klawiaturą (pełna obsługa bez myszy)

Obowiązuje na każdym ekranie:

| Klawisz | Zachowanie |
|---|---|
| `Tab` / `Shift+Tab` | następny / poprzedni element (widoczny fokus) |
| `Enter` / `Spacja` | aktywuje skupiony element; w polu tekstowym = przycisk domyślny ekranu, jeśli walidacja przechodzi |
| `Alt+←` | „Wstecz (Back)” (skrót przycisku; sam `Backspace` **nie** działa, bo usuwa tekst w polach) |
| `Alt+→` | „Dalej (Next)” — tylko gdy przycisk jest aktywny |
| `Esc` | zamyka dialog/podpowiedź; w edytorze partycji cofa bieżącą edycję wiersza |
| `Ctrl+Alt+F2` | terminal ratunkowy (tty2) — patrz sekcja 11 |

Każdy ekran po wejściu ustawia fokus na pierwszym sensownym elemencie
(pierwsze pole lub podświetlony wybór domyślny). Przycisk domyślny ekranu
otrzymuje atrybut *default* okna GTK — `Enter` po utracie fokusu z pola
też go wciska.

Dostępność: każda etykieta pola jest powiązana z polem (`label-for`),
przyciski ikonowe mają opis tekstowy dla czytnika, statusy nie są kodowane
samym kolorem. Języki PL/EN/DE/ES/RU/TR są wszystkie LTR — brak obsługi RTL.

### 1.6. Języki (ekran 1) i „reset tekstów”

- Ekran 1 to **jedyny** ekran wyboru języka. Po przejściu dalej język jest
  zamrożony dla kreatora (pasek boczny pokazuje wybrany język jako
  nieedytowalną informację); powrót na ekran 1 przyciskiem Wstecz wciąż jest
  możliwy i wtedy zmiana języka **przebudowuje wszystkie teksty kreatora**
  (`GtkStack` odświeża etykiety przez gettext, model danych stanu — wybory
  użytkownika — zostaje zachowany, nie zachowujemy wpisanych haseł w polach
  po takiej zmianie: pola hasła są czyszczone dla bezpieczeństwa).
- Kody lokalizacji: `pl_PL`, `en_US`, `de_DE`, `es_ES`, `ru_RU`, `tr_TR`.
- W specyfikacji teksty UI podano po polsku; kluczowe przyciski mają angielski
  odpowiednik w nawiasie: Dalej (Next), Wstecz (Back), Instaluj (Install),
  Uruchom ponownie (Reboot).

### 1.7. Wspólne elementy i stany globalne

- **Ładowanie**: `GtkSpinner` (32 px) + etykieta „Proszę czekać: …” w miejscu
  treści; przyciski nawigacji nieaktywne, poza opuszczeniem ekranu tam, gdzie
  to bezpieczne (sieć). Nigdy nie pokazujemy pustej listy jako wyniku —
  najpierw spinner, potem lista albo komunikat „nic nie znaleziono”.
- **Brak elementu** (brak dysku, brak sieci Wi-Fi): wersja komunikatu z ikoną
  i trzema drogami wyjścia, np. „Nie znaleziono dysków. Podłącz dysk i naciśnij
  Odśwież, albo zamknij instalator (Ctrl+Alt+F2).” + przycisk „Odśwież”.
- **Błąd pola**: czerwona etykieta pod polem (wspomniana wyżej) + obramowanie
  pola na `#B3261E`. Błąd globalny: pasek nad nawigacją. Błąd krytyczny
  (nie da się iść dalej): dialog `GtkAlertDialog` (do weryfikacji: dostępność
  w wersji GTK4 z ISO) z przyciskiem domyślnym „Rozumiem (OK)”.
- Pasek nawigacji jest **wspólny dla ekranów 1–6**; ekran 7 (instalacja) ma
  własny (przyciski ukryte/puste), ekran 8 pokazuje przyciski końcowe.

## 2. Mapa przejść (kiedy przycisk Dalej jest aktywny / nieaktywny)

| Z ekranu | Przycisk | Aktywny, gdy… | Nieaktywny / komunikat, gdy… |
|---|---|---|---|
| 1 Język | Dalej (Next) | zawsze po załadowaniu listy (domyślnie zaznaczone PL) | — |
| 2 Sieć | Dalej (Next) | **zawsze**, także offline / brak sieci | — (Dalej działa też offline; patrz 3.2) |
| 2 Sieć | Wstecz (Back) | zawsze | — |
| 3 Dysk | Dalej (Next) | wybrano dysk **i** (tryb „Wymaż dysk” z potwierdzeniem **albo** tryb ręczny z poprawnym układem partycji — walidacje ekranu 3b w sekcji 5.1) | brak dysku lub brak wyboru → komunikat pod listą |
| 3b Edytor | Zastosuj (Apply) | układ po edycji przechodzi walidacje krytyczne (ekran 3b, sekcja 5.1) | komunikaty błędów przy wierszach/panelu |
| 4 Użytkownik | Dalej (Next) | imię niepuste, login zgodny z regułą, hasła zgodne (jeśli osobny root: wpisane) | etykiety błędów pod polami; Dalej wyszarzony |
| 5 Środowisko | Dalej (Next) | wybrano dokładnie jedno środowisko (domyślnie labwc) | offline + środowisko spoza ISO: Dalej **aktywny**, ale ekran pokazuje ostrzeżenie i powtarza je Podsumowanie (ekran 6, sekcja 8) |
| 6 Podsumowanie | Instaluj (Install) | wszystkie kroki 1–5 kompletne i poprawne; po naciśnięciu — **jednorazowe** potwierdzenie wymazania (jeśli dotyczy) | braki wypisane w Podsumowaniu z odnośnikami „Zmień” do ekranu |
| 6 Podsumowanie | Wstecz (Back) | zawsze (poza trwającą instalacją) | — |
| 7 Instalacja | (brak Dalej/Wstecz) | — | przyciski ukryte; po błędzie kroku pojawiają się akcje awaryjne (sekcja 9.1) |
| 8 Gotowe | Uruchom ponownie (Reboot) | od razu, przycisk **domyślny** (Enter) | — |
| 8 Gotowe | Kontynuuj do live | tylko jeśli właściciel włączy opcję w buildzie ISO | ukryty, gdy opcja wyłączona |

Zasada nadrzędna: **przycisk Dalej nie jest nigdy aktywny „po cichu” przy
niepoprawnych danych** — albo jest wyszarzony z powodem pod przyciskiem,
albo (wyjątki jawnie wymienione wyżej: offline na ekranie 2 i 5) prowadzi
dalej z ostrzeżeniem. Powrót Wstecz zawsze zachowuje wpisane dane
(wyjątek: hasła po zmianie języka, 1.6).

## 3. Ekran 1 — Wybór języka

**Cel:** wybrać język całego kreatora przed jakąkolwiek konfiguracją.

**Widgety GTK4:**

| Widget | Zastosowanie |
|---|---|
| `GtkListBox` + `GtkListBoxRow` | lista 6 języków, każdy wiersz min. 56 px: nazwa w języku natywnym (np. „Deutsch”, „Русский”) + kod pod nią szarą czcionką |
| `GtkCheckButton` (grupa radio) | wskaźnik wyboru w wierszu (jeden zaznaczony) |
| `GtkPicture` | logo Fern (z `branding/FernLinux-logo.png`) u góry, 96 px |
| `GtkLabel` | tytuł „Wybierz język (Choose your language)”, podtytuł: „Język kreatora możesz zmienić tylko tutaj, na początku instalacji.” |
| `GtkButton` (wspólny pasek) | Dalej (Next) — domyślny; Wstecz na tym ekranie **ukryty** (nie ma dokąd wrócić) |

**Układ:** kolumna wyśrodkowana, lista o szerokości 480 px (karty z ramką),
logo nad listą. Domyślnie zaznaczony **Polski**. Dwuklik / Enter na wierszu =
Wybierz i przejdź dalej.

**Walidacja:** brak pól tekstowych. Wybór od razu odświeża etykiety kreatora
(tytuł ekranu i pasek boczny) bez wychodzenia z ekranu — użytkownik widzi
efekt przed przejściem dalej.

**Stany:** ładowanie — nie dotyczy (lista statyczna). Błąd — brak.

**Przejście:** Dalej zawsze aktywny → ekran 2.

## 4. Ekran 2 — Konfiguracja sieci

**Cel:** połączyć się z Wi-Fi lub Ethernet. **Sieć nie jest wymagana do instalacji** —
potrzebna tylko, gdy na ekranie 5 zostanie wybrane środowisko spoza ISO.

**Widgety GTK4:**

| Widget | Zastosowanie |
|---|---|
| `GtkBox` (dwie karty) | karta „Karta przewodowa (Ethernet)” i karta „Sieć bezprzewodowa (Wi-Fi)” |
| `GtkLabel` + ikona statusu (`GtkImage`) | „Połączono z …” / „Niepołączono” / „Szukam sieci…” dla każdej karty |
| `GtkListBox` | lista sieci Wi-Fi: SSID, ikona siły sygnału (3 poziomy), kłódka dla sieci zabezpieczonych |
| `GtkButton` „Odśwież (Refresh)” | ponowne skanowanie, min. 44 px; w trakcie skanowania `GtkSpinner` w karcie Wi-Fi |
| `GtkEntry` (pole hasła sieci) | pojawia się w karcie po wybraniu zabezpieczonej sieci: etykieta „Hasło sieci Wi-Fi”, przycisk „Pokaż hasło” (`GtkCheckButton` przełączający widoczność — jak w ekranie użytkownika) |
| `GtkButton` „Połącz (Connect)” | osobny, w karcie Wi-Fi; nieaktywny do wyboru sieci (i wpisania hasła, jeśli wymagane) |
| `GtkButton` (wspólny pasek) | Dalej (Next) zawsze aktywny; jego etykieta pomocnicza pod przyciskiem: „Sieć jest opcjonalna — możesz zainstalować bez połączenia.” |

**Układ:** dwie karty jedna pod drugą (Ethernet na górze — zwykle gotowy od razu),
podpowiedź o opcjonalności sieci na dole treści, przycisk Dalej zwykle aktywny.

**Walidacje i błędy:**

- Złe hasło Wi-Fi → pasek błędu w karcie Wi-Fi: „Błąd: nieprawidłowe hasło sieci
  «Nazwa». Sprawdź hasło i spróbuj ponownie.” Pole hasła pozostaje wypełnione,
  fokus wraca do niego.
- Brak kart sieciowych w ogóle → karta z komunikatem: „Nie znaleziono kart
  sieciowych. Instalacja jest możliwa bez sieci.” (Dalej aktywny.)
- Brak sieci w okolicy → pusta lista zastąpiona tekstem „Nie znaleziono sieci
  Wi-Fi. Naciśnij Odśwież albo przejdź dalej bez sieci.”
- Ethernet bez kabla / bez DHCP → status „Niepołączono”, bez blokady Dalej.

**Stany:** skanowanie (spinner, lista wyszarzona), łączenie (spinner + tekst
„Łączenie z «SSID»…”, przycisk Połącz zamieniony w „Przerwij”), błąd hasła (jak wyżej).

**Przejście:** Dalej **zawsze** aktywny, także offline → ekran 3.
Wstecz → ekran 1 (język da się wtedy zmienić, patrz 1.6).

## 5. Ekran 3 — Dysk

**Cel:** wybrać dysk i sposób instalacji: automatyczne wymazanie albo ręczny edytor.

**Widgety GTK4:**

| Widget | Zastosowanie |
|---|---|
| `GtkListBox` (wiersze-karty) | lista dysków fizycznych: nazwa (`/dev/sda`, `/dev/nvme0n1`), model, rozmiar, typ (SSD/HDD/NVMe), liczba partycji, oznaczenie „System” dla dysku z obecnym systemem |
| `GtkCheckButton` (radio, grupa) | wybór dysku (jeden) oraz wybór trybu: „Wymaż dysk i zainstaluj (Erase disk)” / „Edytuj partycje ręcznie (Manual partitioning)” |
| `GtkLabel` `.warning` | przy trybie wymazywania, na czerwono-żółtym pasku: „Uwaga: wszystkie dane na tym dysku zostaną usunięte.” |
| `GtkButton` „Edytuj partycje (Edit partitions)…” | aktywny tylko przy trybie ręcznym → prowadzi do 3b |
| `GtkComboBoxText` / `GtkDropDown` | wybór bootloadera: „GRUB” / „triboot” (patrz niżej) |
| `GtkLabel` pomocniczy | jednozdaniowy opis wybranego bootloadera pod dropdownem |
| `GtkSpinner` | wczytywanie listy dysków |

**Bootloader — decyzja projektowa:** wybór **GRUB albo triboot (fork systemd-boot)**
jest na ekranie dysku (kontekst UEFI/BIOS jest tu widoczny), a na Podsumowaniu
(ekran 6) pokazany tylko do odczytu z przyciskiem „Zmień”, który wraca na ekran 3.
Dwa miejsca edycji tego samego wyboru = ryzyko rozjazdu; jedno źródło prawdy lepsze.
Domyślnie: GRUB. Gdy wykryto UEFI i partycję ESP — triboot dostępny bez zmian;
gdy BIOS/MBR — triboot w dropdownie wyszarzony z podpowiedzią „triboot wymaga
trybu UEFI” (do weryfikacji na etapie implementacji).

**Układ:** lista dysków na górze, poniżej dwie karty trybu (radio), poniżej karta
bootloadera. Przy trybie ręcznym pod kartami przycisk „Edytuj partycje…”.

**Walidacje i błędy:**

- Nie wybrano dysku → Dalej nieaktywny + tekst pod listą: „Wybierz dysk, na którym
  zostanie zainstalowany Fern Linux.”
- Brak dysków (VM bez dysku itp.) → komunikat z sekcji 1.7 + „Odśwież”.
- Tryb wymazywania wybrany, a dysku nie zaznaczono jako potwierdzonego →
  przed Dalej dialog potwierdzenia (patrz niżej); bez tego dialogu Dalej nie działa.

**Potwierdzenie wymazania (dialog, jedyne potwierdzenie modalne kreatora):**
tytuł „Wymazać dysk «/dev/…»?”; treść: „Wszystkie partycje i dane na dysku
«Model, rozmiar» zostaną trwale usunięte. Tej operacji nie można cofnąć.”;
przyciski: „Anuluj (Cancel)” (domyślny, fokus) i „Wymaż wszystko (Erase all)”
w kolorze błędu `#B3261E`. Dopiero po tym dialogu tryb jest „zatwierdzony”
i pasek boczny oznacza krok 3 jako ukończony. Powtórne wejście na ekran 3
nie pyta ponownie, dopóki nie zmieni się dysk albo tryb (wtedy pyta ponownie).

**Stany:** ładowanie listy (spinner), brak dysków (jak wyżej), błąd odczytu
dysku („Błąd: nie udało się odczytać dysku «…». Odłącz i podłącz urządzenie
i naciśnij Odśwież.”).

**Przejście:** Dalej aktywny, gdy wybrano dysk i spełniono warunek trybu
(wymazanie: po dialogu; ręczny: po poprawnym układzie z 3b) → ekran 4.

### 5.1. Ekran 3b — Edytor partycji (pełny)

**Cel:** ręczny układ partycji na wybranym dysku.

**Widgety GTK4:**

| Widget | Zastosowanie |
|---|---|
| `GtkScrolledWindow` + `GtkListBox` | lista partycji: urządzenie, rozmiar, system plików, punkt montowania, flagi (boot/esp) — jedna karta-wiersz na partycję, min. 56 px |
| `GtkBox` (panel szczegółów) | po zaznaczeniu wiersza: formularz edycji tej partycji |
| `GtkEntry` | punkt montowania (np. `/`, `/home`, `/boot/efi`) z etykietą; podpowiedź dopuszczalnych wartości |
| `GtkComboBoxText` / `GtkDropDown` | system plików: `ext4`, `xfs`, `btrfs`, `vfat` (vfat tylko dla `/boot/efi`) |
| `GtkSpinButton` + `GtkComboBoxText` | rozmiar partycji: liczba + jednostka (MiB/GiB) |
| `GtkCheckButton` | flagi: „boot”, „esp” (dostępność zależna od trybu bootowania) |
| `GtkCheckButton` „Formatuj” | formatowanie przy instalacji (domyślnie zaznaczone dla nowych partycji) |
| `GtkButton` ×3 | „Nowa partycja (New)”, „Usuń partycję (Delete)”, „Odśwież (Refresh)” |
| pasek ostrzeżeń `.warning` | np. „Brak partycji `/` — instalacja nie jest możliwa.” |

**Układ:** lista po lewej (60% szerokości), panel edycji po prawej; na wąskim
ekranie panel pod listą. Lista pokazuje też „wolne miejsce” jako osobny wiersz
(jeśli > 0).

**Walidacje (krytyczne — blokują Zastosuj, komunikat przy polu/wierszu):**

- Dokładnie jedna partycja z punktem `/` (root) — brak/duplikat = błąd.
- Suma rozmiarów nie przekracza wolnego miejsca na dysku.
- Punkty montowania unikalne; format `/…` (chyba że „niewykorzystana”).
- `vfat` dozwolony tylko jako `/boot/efi`; przy UEFI partycja ESP (vfat, flaga esp)
  jest wymagana — brak = błąd blokujący (szczególnie przy bootloaderze triboot).
- Rozmiar > 0; partycja systemowa/resize tylko dla partycji nie-/… — bez zmian.

**Walidacje ostrzegawcze (nie blokują, pasek `.warning`):** brak `/home`;
root mniejszy niż 10 GiB; partycja bez formatowania poza `/` (dane zachowane).

**Usuwanie/formatowanie partycji** — zawsze dialog potwierdzenia jak w 5,
z nazwą partycji i rozmiarem; „Usuń partycję (Delete)” w kolorze błędu,
domyślny fokus na „Anuluj”.

**Przejście:** „Zastosuj (Apply)” (aktywny tylko przy braku błędów krytycznych)
wraca na ekran 3 z trybem ręcznym i gotowym układem → Dalej aktywny.
„Anuluj (Cancel)” w edytorze porzuca zmiany i wraca na ekran 3.

## 6. Ekran 4 — Użytkownik

**Cel:** konto użytkownika docelowego: imię, login, hasło; opcjonalnie osobne hasło roota.

**Widgety GTK4:**

| Widget | Zastosowanie |
|---|---|
| `GtkEntry` | „Imię i nazwisko (Full name)” |
| `GtkEntry` | „Nazwa użytkownika (Login)” — podpowiedź formatu pod polem |
| `GtkPasswordEntry` | „Hasło (Password)” z wbudowaną ikoną oka (GTK pokazuje/ukrywa hasło) — wymagane przez właściciela pole „pokaż hasło”; dodatkowo jawny `GtkCheckButton` „Pokaż hasło” pod polem dla osób nieznajdujących ikony oka |
| `GtkCheckButton` „Ustaw osobne hasło dla konta root” | po zaznaczeniu ujawnia `GtkPasswordEntry` „Hasło roota (Root password)” (też z „Pokaż hasło”) |
| `GtkLabel` `.info` | gdy hasło puste: „Uwaga: instalujesz bez hasła. Każdy, kto ma dostęp do komputera, będzie mógł się zalogować.” (nie blokuje) |
| etykiety błędów | pod każdym polem, jak w 1.7 |

**Układ:** jedna kolumna formularza szerokości 520 px, pola jedno pod drugim,
karta roota na dole (odkrywa się po zaznaczeniu checkboxa, animacja `GtkRevealer`).

**Walidacje (login i imię blokują Dalej; hasło — celowo nie):**

- Imię: niepuste (przycinamy spacje). Błąd: „Podaj swoje imię i nazwisko.”
- Login: regex `^[a-z_][a-z0-9_-]*$`, maks. 32 znaki, bez polskich znaków.
  Pomoc: po wpisaniu imienia login sam się podpowiada (małe litery, bez ogonków,
  np. „Jan Kowalski” → `jan-kowalski`) — edytowalny. Błąd: „Login może zawierać
  tylko małe litery a–z, cyfry, «_» i «-» oraz musi zaczynać się od litery.”;
  login zajęty/`root`/`admin` zarezerwowane: „Nazwa «root» jest zarezerwowana,
  wybierz inną.”
- Hasło użytkownika: **dowolne, bez minimum długości** (decyzja właściciela,
  spójna z Fern: brak blokady pwquality) — także puste jest dozwolone
  (z ostrzeżeniem `.info` wyżej, bez dodatkowych checkboxów-potwierdzeń).
- Osobny root: jeśli checkbox zaznaczony — hasło roota wymagane (niepuste;
  **dowolnej długości**, jak wyżej) i pola root muszą się zgadzać, gdy pojawi
  się pole „Powtórz hasło roota”. Błąd: „Hasła roota nie są takie same.”
  Gdy checkbox **nie** jest zaznaczony, root nie ma osobnego hasła — tę informację
  pokaże Podsumowanie (decyzja UI; faktyczne uprawnienia sudo/wheel ustala
  backend, do weryfikacji poza zakresem tego pliku).

**Stany:** brak. Walidacja „na żywo” przy utracie fokusu i przy próbie Dalej;
Dalej nieaktywny przy błędach, z powodem wypisanym przy polach (nie tylko wyszarzony przycisk).

**Przejście:** Dalej aktywny przy poprawnym imieniu i loginie → ekran 5.

## 7. Ekran 5 — Środowisko graficzne

**Cel:** jedno środowisko: labwc / GNOME / KDE Plasma / XFCE / Cinnamon / Hyprland / Niri / tylko terminal.

**Widgety GTK4:**

| Widget | Zastosowanie |
|---|---|
| `GtkScrolledWindow` + `GtkListBox` kart | `GtkListBoxRow` = karta środowiska: nazwa, 1-zdaniowy opis, oznaczenia (patrz niżej). Wiersz min. 64 px, wybór radio |
| `GtkCheckButton` (grupa) | wskaźnik wyboru na karcie |
| `GtkLabel` `.warning` (pasek) | gdy offline i wybrane środowisko spoza ISO: „Uwaga: «GNOME» nie znajduje się na płycie instalacyjnej i wymaga połączenia z internetem. Połącz się z siecią albo wybierz środowisko z ISO.” |
| badge tekstowy w karcie | „Na płycie ISO” (środowisko wbudowane) albo „Wymaga sieci” — tekst, nie sama ikona |

**Układ:** lista kart 2 kolumny × 4 wiersze na szerokim ekranie (siatka), jedna
kolumna na wąskim; pod listą pasek ostrzeżenia (pojawia się tylko gdy dotyczy).
Domyślnie zaznaczony **labwc** (pulpit Fern).

**Walidacje:** brak blokujących. Wyjątek świadomy: offline + środowisko spoza ISO
**nie blokuje** Dalej (spójnie z ekranem 2), ale ostrzeżenie powtarza Podsumowanie,
a krok instalacji „Pakiety środowiska” skończy się błędem z drogą naprawy (sekcja 9.1).
Które środowiska są w ISO, ustala build ISO — lista badge’y jest częścią
konfiguracji instalatora, nie hardcoded w UI (do weryfikacji przy budowie ISO).

**Przejście:** Dalej aktywny zawsze po wybraniu (domyślnie labwc) → ekran 6.

## 8. Ekran 6 — Podsumowanie

**Cel:** jedno spojrzenie na wszystko przed nieodwracalną instalacją.

**Widgety GTK4:**

| Widget | Zastosowanie |
|---|---|
| `GtkListBox` sekcji | wiersze: Język, Dysk (model, rozmiar, tryb), Partycje (rozbudowana lista: urządzenie, rozmiar, FS, punkt montowania, flagi), Użytkownik (imię, login, „osobne hasło roota: tak/nie”), Środowisko, Bootloader |
| `GtkButton` „Zmień (Change)” przy każdej sekcji | skok do właściwego ekranu kreatora (dane zachowane) |
| pasek `.warning` | m.in. offline + DE spoza ISO; tryb wymazywania: „Wszystkie dane na dysku … zostaną usunięte.” |
| `GtkButton` (wspólny pasek) | „Instaluj (Install)” jako przycisk główny/domyślny zamiast Dalej |

**Układ:** lista sekcji z kartami; przyciski Zmień po prawej w wierszu sekcji
(min. 44 px). Partycje jako pod-lista w sekcji dysku.

**Walidacja:** ekran czysto prezentacyjny — jeśli którykolwiek krok jest niekompletny
(np. użytkownik cofnął się i wyczyścił pole), sekcja pokazuje „Brak” w kolorze
błędu, a Instaluj jest nieaktywny do czasu naprawy. Po naciśnięciu Instaluj przy
trybie wymazywania **jeszcze raz** dialog potwierdzenia z ekranu 3 (z nazwą dysku) —
Podsumowanie jest ostatnią szansą przeczytania, więc potwierdzenie tu jest celowe,
nie dublujące się przypadkiem.

**Przejście:** Instaluj → ekran 7. Wstecz → ekran 5.

## 9. Ekran 7 — Instalacja

**Cel:** pokazać postęp i bieżący krok; użytkownik nie musi nic robić.

**Widgety GTK4:**

| Widget | Zastosowanie |
|---|---|
| `GtkProgressBar` | pasek ogólny (ułamek ukończonych kroków), min. 20 px wysokości, zawsze z etykietą procentową obok (`GtkLabel`) |
| `GtkListBox` kroków | kroki LLM po kolei, bieżący ze spinnerem `GtkSpinner` 20 px, ukończone z ✓, oczekujące wyszarzone: **Kopiowanie systemu**, **Zapisywanie fstab**, **Tworzenie użytkownika**, **Pakiety środowiska graficznego**, **mkinitcpio (initramfs)**, **Bootloader** |
| `GtkLabel` statusu | „Teraz: Kopiowanie plików (3 z 6)…” nad listą |
| `GtkExpander` „Szczegóły (log)” | zwijany log tekstowy w `GtkScrolledWindow` + `GtkLabel`/`GtkTextView` (tylko odczyt), na życzenie — domyślnie zwinięty |
| pasek błędów `.error` | pojawia się przy błędzie kroku (sekcja 9.1) |

**Układ:** pasek postępu na górze treści, lista kroków pod nim, log zwinięty na dole.
Pasek boczny bez zmian (krok 7 aktywny). Pasek nawigacji **pusty** — brak Wstecz/Dalej
w trakcie instalacji (nie wolno przerwać w połowie kroków dyskowych).

**Stany:** bieżący krok (spinner + pogrubienie), ukończone (✓ + wyszarzenie),
oczekujące (szare), błąd (✕ przy kroku, pasek `.error`, akcje jak w 9.1),
sukces kroku ostatniego → automatyczne przejście na ekran 8 po krótkiej pauzie
(min. 600 ms, by użytkownik zdążył zobaczyć ✓ przy bootloaderze).

### 9.1. Błąd w trakcie instalacji

Pasek `.error`: „Błąd: nie udało się wykonać kroku «Pakiety środowiska graficznego»:
brak połączenia z internetem.” Akcje pod paskiem (przyciski min. 44 px):

- „Ponów tylko ten krok (Retry)” — domyślny, gdy błąd jest odwracalny (sieć, repo);
- „Pokaż szczegóły (log)” — rozwija expander z logiem;
- „Otwórz terminal ratunkowy” — tekstowa wskazówka: „Naciśnij Ctrl+Alt+F2, aby
  przejść do terminala (tty2).” (nie przycisk — instalator nie przełącza TTY sam).

Dla błędów dyskowych/bootloadera przycisk Ponów jest ukryty (niebezpieczne
powtarzanie w ciemno); pozostaje wyjście przez tty2 (sekcja 11). Instalacja
**nigdy** nie restartuje się sama w połowie kroków dyskowych.

## 10. Ekran 8 — Gotowe

**Cel:** jasny komunikat sukcesu i wybór kolejnego kroku.

**Widgety GTK4:**

| Widget | Zastosowanie |
|---|---|
| `GtkPicture`/`GtkImage` | duży znacznik sukcesu (✓ w zielonym kole Fern, 96 px) |
| `GtkLabel` tytuł | „Fern Linux został zainstalowany” |
| `GtkLabel` podsumowanie | 2–3 zdania: dysk, środowisko, użytkownik — bez żargonu |
| `GtkButton` „Uruchom ponownie (Reboot)” | **domyślny** (Enter), kolor Fern, min. 48 px |
| `GtkButton` „Kontynuuj do live (Continue live)” | opcjonalny — widoczny tylko, gdy build ISO go włącza; zwykły przycisk obok |
| `GtkLabel` pomocniczy | „Po restarcie wyjmij nośnik instalacyjny.” (tylko gdy dotyczy nośnika wymiennego) |

**Układ:** kolumna wyśrodkowana, przyciski jeden pod drugim (Reboot na górze).
Po naciśnięciu przycisków — spinner + tekst „Uruchamianie ponownie…” na tym
samym ekranie (bez czarnego ekranu).

## 11. Tryb awaryjny (awaria instalatora)

### 11.1. Założenie (kontrakt dla uruchamiacza — poza UI)

Instalator jest uruchamiany przez nadzorcę (skrypt/usługę, nie sam proces GTK),
który: (a) restartuje instalator po awarii **3 razy w ciągu 120 s**,
(b) zapisuje stan kreatora (bez haseł!) w `/run` (tmpfs), żeby restart nie kasował
wyborów, (c) po wyczerpaniu restartów pokazuje ekran ratunkowy z 11.2 zamiast
ponownie odpalać instalator. Kryteria te są częścią kontraktu UI — ekran
ratunkowy istnieje, bo instalator mógł przestać istnieć.

### 11.2. Ekran ratunkowy i komunikaty w UI

Ekran ratunkowy **nie jest** stroną `GtkStack` kreatora (kreator nie działa).
Rysuje go nadzorca minimalnym oknem GTK4 (albo tym samym `GtkApplicationWindow`
z osobną stroną „recovery”, jeśli nadzór ją uruchamia). Treść:

- Tytuł: „Instalator ma problem”
- Tekst: „Instalator przestał działać po kilku próbach uruchomienia. Twoje
  wybory zostały zachowane. Możesz uruchomić instalator ponownie albo przejść
  do terminala ratunkowego, żeby zobaczyć szczegóły.”
- Przyciski:
  - „Uruchom ponownie instalator (Restart installer)” — domyślny; zeruje licznik restartów;
  - „Pokaż dziennik (log)” — rozwija `GtkScrolledWindow` z ostatnich linii logu
    (ścieżka wyświetlana w UI, ustala ją nadzorca);
- **Wskazówka tty2 (wymagana przez właściciela) — stały, wyraźny blok pod przyciskami:**
  ikona ⌨ + tekst: „Terminal ratunkowy: naciśnij **Ctrl+Alt+F2**, aby przejść do
  powłoki (tty2). Zaloguj się i sprawdź dziennik instalatora. Aby wrócić do tego
  ekranu, naciśnij **Ctrl+Alt+F1**.” Dane logowania do tty2 pokazuje nadzór na tym
  ekranie (nie zgadujemy ich w specyfikacji UI — do weryfikacji w profilu ISO;
  zalecenie: autologin live albo konto live bez hasła, jawnie napisane na ekranie).

Wskazówka tty2 pojawia się też **prewencyjnie** w dwóch miejscach normalnego UI:
(1) pasek błędu instalacji (9.1) i (2) po drugiej awarii z rzędu — gdy nadzór
przywraca kreator ze stanem zachowanym, na górze głównej kolumny pokazuje się
niewielki pasek `.info`: „Instalator został uruchomiony ponownie z zachowanymi
wyborami. Jeśli problem się powtórzy: Ctrl+Alt+F2 — terminal ratunkowy.”

### 11.3. Zasady

- Po awarii w trakcie **ekranów 1–6** restart przywraca stan (oprócz pól haseł —
  te zawsze puste po restarcie, z etykietą „Wpisz hasło ponownie”).
- Po awarii ekran 7 **nie** auto-restartuje instalacji: po restarcie kreator
  otwiera ekran 7 w stanie błędu bieżącego kroku (lista z ✕, akcje z 9.1).
- Pod żadnym pozorem ekran ratunkowy nie obiecuje, że „dane są bezpieczne”,
  jeśli awaria nastąpiła w trakcie kroków dyskowych — tekst mówi wprost:
  „Jeśli instalacja była w trakcie kopiowania na dysk, sprawdź stan dysku
  w terminalu ratunkowym.”
- Samoczynny restart jest ograniczony (11.1) — pętla restartów z czarnym
  ekranem jest gorsza niż ekran ratunkowy.

## 12. Lista kontrolna odbioru (UI)

- [ ] Kroki 1→8 w kolejności; pasek boczny pokazuje postęp, ukończone klikalne.
- [ ] Dalej aktywne/offline dokładnie jak w mapie przejść (sekcja 2).
- [ ] Wymazanie dysku i usuwanie partycji zawsze z dialogiem potwierdzenia
      (domyślny fokus na Anuluj, przycisk destrukcyjny czerwony).
- [ ] Hasło: dowolne (też puste, z ostrzeżeniem), „Pokaż hasło” działa na obu polach.
- [ ] Bootloader GRUB/triboot wybieralny na ekranie 3, tylko do odczytu na 6.
- [ ] Cały kreator przejezdny samą klawiaturą (Tab/Enter/Alt+←/Alt+→), fokus widoczny.
- [ ] Wszystkie cele klikalne ≥ 44 px; kontrast AA dla tekstu i przycisków.
- [ ] Stany: brak dysku, brak sieci, zła hasło Wi-Fi, błąd kroku instalacji.
- [ ] Awaria instalatora → restart ze stanem; po limitach — ekran ratunkowy
      ze wskazówką Ctrl+Alt+F2 (tty2).
- [ ] Test wizualny w QEMU 1280×800 i 1024×600 (pionowe przewijanie treści).

## Adnotacje

- **Zdecydowałem:** pasek boczny jak w Calamaresie (z logo Fern i klikalnymi
  ukończonymi krokami), bo użytkownik zawsze widzi postęp; wybór bootloadera
  tylko na ekranie dysku (Podsumowanie = odczyt + „Zmień”), żeby nie było dwóch
  edytorów tego samego ustawienia; ostrzeżenie „DE spoza ISO bez sieci” nie blokuje
  Dalej, tylko wraca na Podsumowaniu i w instalacji — spójnie z decyzją „offline
  nie blokuje”; hasła (też puste) nie blokują, tylko ostrzegają — zgodnie z wolną
  polityką haseł Fern.
- **Ryzyko:** jeśli build ISO nie zawiera żadnego środowiska „z ISO” poza labwc,
  badge’e na ekranie 5 będą mylące — listę wbudowanych ustala build, UI tylko ją pokazuje.
- **Do weryfikacji:** dostępność `GtkAlertDialog`/`GtkPasswordEntry` w wersji GTK4
  z ISO; logowanie do tty2 (autologin live?) i skrót powrotu Ctrl+Alt+F1 w Cage;
  reguły dostępności triboot przy BIOS; czy użytkownik bez osobnego hasła roota
  ma dostawać sudo.
