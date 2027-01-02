# Fern Linux — 2 stycznia 2027

## Waybar i sesja labwc

Kliknięcie godziny otwiera centrum sterowania. Kliknięcie tytułu utworu
lub prawy przycisk na dowolnej ikonie odtwarzacza otwiera panel multimediów.
Lewy przycisk na ikonach zachowuje działanie poprzedni, pauza, następny.
Dolny dock pozostaje w tym samym procesie Waybara.

- W `desktop/labwc/` dostosowałem skrypty użytkownika do profilu Ferna.
  Oba okna GTK4 korzystają z layer-shell. Wspólny `panel.sh` sprawdza,
  do którego okna należy zapisany PID. Ścieżki zależą od katalogu domowego
  i środowiska sesji. Hasło Wi-Fi trafia na wejście nmcli. Usunąłem prywatną
  nazwę sieci i zapis dziennika w katalogu innego programu.
- W `desktop/waybar/config.jsonc` zdefiniowałem kliknięcia i włączyłem
  kodowanie znaków specjalnych w metadanych. W `scripts/qemu/build-iso.sh`,
  `iso/profiledef.sh` i obu pełnych listach pakietów dodałem pliki sesji,
  uprawnienia skryptu, narzędzia Bluetooth i DDC/CI oraz biblioteki GTK.
- Początkowo oba okna działały, ale Waybar nie miał sesji D-Bus.
  Usługa `services/user/labwc.toml` uruchamia teraz kompozytor przez
  dbus-run-session, kiedy zmienna DBUS_SESSION_BUS_ADDRESS jest pusta.
  Wspólny adres jest potrzebny do obsługi odtwarzaczy MPRIS.
- Zapytania do LRCLIB i lyrics.ovh wymagają kliknięcia „Pobierz tekst”.
  Okładka może pochodzić z adresu przekazanego przez odtwarzacz. Pamięć
  podręczna panelu jest w `~/.cache/media-panel/`.

## Logowanie

SDDM jest zaznaczony w kreatorze przy pierwszym uruchomieniu profilu
graficznego. Zachowałem greetd, autologowanie oraz konsolę w profilu
terminalowym. Zmiany dotyczą `trinit/fern-setup/src/gui.rs` i pakietu
fern-setup 0.1.0-5. Do pełnych obrazów dołączyłem SDDM, Qt 6, Xorg
i sesję `fern.desktop` wywołującą `trinit --user`. W metadanych
istniejącego motywu wskazałem Qt 6. W chroot użytkownik sddm otrzymuje
grupy seat i video.

Po instalacji FE wyłącza osobną jednostkę sddm, żeby dwa procesy nie
zajęły tej samej konsoli. Istniejąca jednostka `greetd.service` odczytuje
`login=sddm` ze znacznika konfiguracji i uruchamia SDDM przez exec.
Dlatego w wyniku `trictl status` widać nazwę greetd także przy graficznym
ekranie hasła. Proces można rozpoznać przez `pgrep -a sddm`.
Wybór pozostaje na dysku. Nie zmieniałem ustawień na istniejących kontach
ani trybu instalacji CLI z podanym kontem.

## Weryfikacja

1. Przeszło 317 testów Rust, cargo fmt i Clippy z ostrzeżeniami traktowanymi
   jako błędy. Testy sterowania Trinitem wymagały lokalnych gniazd Unix.
2. W obu pełnych ISO z 2 stycznia sprawdziłem zawartość SquashFS
   i start FE Installera w QEMU. Sumy SHA-256 konfiguracji usługi labwc,
   skryptu odtwarzacza i konfiguracji Waybara w systemie live odpowiadają
   źródłom z wersji `1edcb34`. Oba obrazy zawierają SDDM 0.21.0-7
   i fern-setup 0.1.0-5.
3. Na x86_64 z KVM i OVMF zainstalowałem labwc i GRUB na pustym dysku
   20 GiB. Bez ISO kreator zaproponował SDDM. Utworzyłem konto i po wpisaniu
   hasła uruchomiłem sesję Fern (labwc). Na pierwszej maszynie sprawdziłem
   też ponowne logowanie po restarcie i poprawkę D-Bus. Na drugiej powtórzyłem
   instalację z gotowego ISO. Pliki na świeżym koncie mają identyczne sumy
   jak w źródłach. Oba panele otworzyłem z belki. Odtwarzacz testowy MPRIS
   udostępniał tylko metadane i sterowanie. Waybar pokazał tytuł, a program
   odebrał wywołania Previous, PlayPause i Next. Sprawdziłem również
   otwieranie panelu prawym przyciskiem oraz zamykanie okien.
4. ARM64 uruchomił się w QEMU virt z UEFI i wyświetlił instalator.
   Po zamknięciu usług w systemie live na procesorach max i Cortex-A72
   firmware EDK II zgłosiło błąd obsługi pamięci przy wywołaniu EFI.
   Z EDK II silent i highmem=off przeszedłem instalację labwc na dysku
   20 GiB. Przy restarcie po zatrzymaniu Trinita pojawiły się błędy
   odczytu sr0 i SquashFS. Z dysku bez ISO wystartował kreator konta.
   Zalogowałem się przez SDDM do labwc i otworzyłem centrum sterowania.
   Sterowanie odtwarzaczem sprawdziłem na x86_64.
   Nie sprawdzałem fizycznej karty Wi-Fi, Bluetooth, baterii ani DDC/CI
   na zewnętrznym monitorze.
5. W obu wersjach językowych dokumentacji jest po 19 rozdziałów.
   Sprawdziłem osiem stron, odnośniki wewnętrzne, wygląd w Firefoksie,
   opublikowane pliki HTML, arkusz stylów i zrzuty. Poprawiłem przykład
   filtrowania listy usług, bo trictl status zwraca cały wykaz.
6. Profile Minimal pozostają z 1 stycznia. Pełne instalacje z 2 stycznia
   zawierają panele i SDDM. Wydania testowe są przeznaczone do QEMU.
   Pobieranie na stronie korzysta z bezpośrednich adresów plików
   w GitHub Releases. Pakiety Ferna pozostają niepodpisane.

Poniższe wpisy opisują wcześniejsze wersje i wyniki ich testów.

---

# Fern Linux — wyniki testów z 1 stycznia 2027

## Najważniejsze ustalenia

1. **Instalacja i dane**. W poprzednim etapie FE wymagał poprawek ochrony
   nośnika live, wycofywania nieudanych operacji i czyszczenia konta live.
   Pełny przebieg na pustym dysku VirtIO opisuję w części o pierwszym
   uruchomieniu. Formatowanie partycji pozostaje nieodwracalne.
2. **ARM64**. Jądro Arch Linux ARM przy próbie startu w QEMU odrzuciło
   system plików SquashFS skompresowany Zstandardem. Dla AArch64
   `scripts/qemu/prepare-aarch64.sh` wybiera gzip. Profil używa UEFI,
   `linux-aarch64`, konsoli ttyAMA0 oraz osobnej bazy pakietów.
   `bootloader.rs` obsługuje GRUB dla ARM64, a `system_copy.rs` i fern-setup
   używają kluczy archlinuxarm. Nie sprawdzałem fizycznych płytek ARM.
3. **Uprawnienia**. mkarchiso nie zachowywał bitu wykonywania skryptu
   pfetch ani skryptów pulpitu. W `iso/profiledef.sh` i
   `iso-minimal/prepare.sh` odpowiednie pliki mają jawny tryb 0755.
4. **Logo w terminalu**. Fastfetch i pfetch-rs używają plików ANSI.
   Neofetch wliczał sekwencje ANSI do szerokości grafiki. Osobny plik
   ze znacznikami barw Neofetch zachowuje szerokość 24 kolumn i odstęp 3.
   Wariant pfetch ma 15 kolumn. Neofetch pozostaje opcjonalny.
   Neofetch 7.1.0 wyświetlił zielony kontur, białe wypełnienie i przesunięcie
   tekstu o 27 kolumn.

## Strona projektu

`website/` i repozytorium `fern-linux-site` zawierają po cztery strony
w obu językach. Nagłówek korzysta ze zdjęcia
`branding/tapety/wallhaven-j3515p.jpg`. Lokalna kontrola objęła osiem
dokumentów, przełączniki języka, odnośniki, kotwice i zasoby CSS.
W Firefoksie sprawdziłem układ przy 390, 1024 i 1440 pikselach.
Porównałem obie strony główne i CSS z plikami na GitHub Pages.

## Litery w terminalu

Duży monogram FE ma 24 kolumny i 20 wierszy. Mniejsza litera E znajduje
się pod środkową kreską F i wystaje na prawo o trzy kolumny. W pfetch
została pojedyncza litera F o rozmiarze 15 × 12. Oba warianty mają
białą powierzchnię, zielony obrys i krótki cień w prawo i w dół.
W trybie 16 kolorów pierwotna zieleń wyświetlała się jako turkus.
Obniżyłem składową niebieską po porównaniu obu palet w konsoli ARM.
Weryfikacja objęła zrzut terminala Foot oraz porównanie wierszy i sześciu
kolorów w wyjściu wszystkich trzech programów.

## Trinit i FE Installer

- PID 1 i menedżer usług mieszały polskie komunikaty z angielskimi
  etykietami. Zmieniłem treść w `trinit/trinit/src/main.rs` i
  `trinit/trinitd/src/manager.rs`. Ostrzeżenia, pomijanie usług i ich
  zakończenie mają teraz etykiety WARN, SKIP, DONE i STOPPED.
  `trinit/console.rs` zachowuje barwy stanu na terminalu.
- Przetłumaczyłem także błędy INI i TOML oraz ostrzeżenia o zależnościach
  w `trinit/trinit-core/src/unit/` i `trinit/trinit-core/src/graph.rs`.
  Narzędzia korzystające ze wspólnego parsera też mogą pokazać te diagnozy
  po angielsku. Zachowałem język pomocy, poleceń sterujących i treści
  dostarczanych przez usługi.
- W `trinit/fe-installer/src/main.rs` i `style.css` zmieniłem zielone
  powierzchnie na jasne szarości, grafit i niebieskie akcenty. Pasek
  boczny ma jednolite tło bez tapety. Zieleń została w logo i pozytywnych
  statusach. Mniejszy logotyp, podpis wyboru języka i trzy kolumny
  wyników porządkują stronę powitalną. Skorygowałem opis jednego dysku.
  Dziennik pozostaje przewijany. Zachowałem sześć stron, sześć języków
  i dotychczasowe potwierdzenia wymazania dysku.
- W katalogu `packaging/` podniosłem wydania do trinit 0.1.0-6
  i fe-installer 0.1.0-22, fern-settings 0.1.0-6 i fern-setup 0.1.0-4.

## Weryfikacja tej wersji

Przeszło 316 testów Rust, `cargo fmt --all --check` i Clippy z ostrzeżeniami
traktowanymi jako błędy. Testy `trinit/trinitd/tests/` sprawdzają nowe
komunikaty, w tym start z polskim LANG i uszkodzonym plikiem usługi.
Brak pomiaru czasu startu powoduje teraz błąd testu.

W osobnej maszynie QEMU z Trinitem jako PID 1 sprawdziłem start dwóch
zależnych usług, komunikaty po angielsku i czyste wyłączenie. Na terminalu
statusy zachowały kolory. Potok i NO_COLOR nie zawierały kodów ANSI.
W sesji testowej labwc FE przeszedł 18 pomiarów układu przy 1280×800,
1024×600 i 800×600. Kreator fern-setup przeszedł test pięciu stron.
W sesji bez pulpitu gospodarza GDK zgłosiło niedostępność portalu Inhibit.
Pomiary nie wykazały elementów poza oknem ani ostrzeżeń o rozmiarze GTK.

## Próby rozruchu ISO z 1 stycznia

| Architektura i wariant | QEMU z UEFI | Wynik w sesji live |
| --- | --- | --- |
| x86_64 pełny | KVM, OVMF | Otworzyło się okno FE Installer 0.1.0-22. |
| x86_64 Minimal | KVM, OVMF | Powłoka, pacstrap i pfetch są dostępne. Brak pakietów fe-installer i archinstall. |
| AArch64 pełny | virt, EDK II | Otworzyło się okno FE Installer 0.1.0-22. |
| AArch64 Minimal | virt, EDK II | Powłoka, pacstrap i pfetch są dostępne. Brak pakietów fe-installer i archinstall. |

W czterech sesjach porównałem sumy SHA-256 plików logo z katalogu
`/usr/share/fern` z odpowiednimi plikami w `branding/`. Każda kopia zgadza
się ze źródłem. Dla każdej architektury użyłem osobnego obrazu dysku.
Sposób zbudowania i uruchomienia ISO oraz wybór pliku przez FERN_ISO
opisuje README.md. Próba samego startu kończy się przed wyborem dysku
w FE lub po wyświetleniu konsoli w Minimal.

Jedna próba budowania pełnego ARM64 została przerwana. Po wznowieniu
kopia ISO zgadzała się z sumą z maszyny budującej, lecz jądro i initramfs
w obrazie były puste. Odrzuciłem ten wynik. W nowej kompilacji, w czystym
katalogu, sprawdziłem rozmiary obu plików i uruchomiłem ISO od początku.

W sesji live ARM64 pacman ostrzegał o braku pobranych baz repozytoriów.
Odczyt wersji lokalnych pakietów działał. Skrypt fern-firstboot przywraca
indeksy core i extra przy pierwszym uruchomieniu z dysku. Wyszukiwanie
w kreatorze po instalacji na ARM wymaga odrębnego testu.

W trakcie prób ARM64 po zatrzymaniu usług przez Trinit i komunikacie
„Power down” jądro zgłosiło błąd wywołania EFI w QEMU. Wymaga to
weryfikacji z innym wydaniem EDK II i na sprzęcie. Nie potwierdziłem
instalacji na dysk na ARM64. Pełny test instalacji, konta, aktualizacji
i logowania do labwc dotyczy wcześniejszego obrazu x86_64 opisanego
niżej. Dla ostatnich obrazów sprawdziłem start live w UEFI.

Obrazy testowe i SHA256SUMS kieruję do szkicu wydania v2027.01.01-test.
Wysyłka jest osobnym procesem. Publiczne strony pobierania w obu językach
zawierają odnośniki do źródeł. Sprawdziłem również zgodność tych stron
i zrzutu z Minimal z plikami udostępnianymi przez GitHub Pages.

## Obrazy i pakiety

Użyłem maszyn budujących Arch w QEMU/KVM z lokalną kopią pakietów.
Programy dla ARM skompilowałem dla aarch64-unknown-linux-gnu.
Skrypty pakietów ARM w chroot działały przez QEMU user i binfmt_misc
w maszynie budującej. Pliki na dysku gospodarza nie były celem instalacji.
Wersje narzędzi i paczek w repozytoriach zmieniają się, więc późniejsza
budowa może dać inne sumy kontrolne.

Na GitHubie są źródła systemu, obie wersje strony, przepisy budowania
oraz oddzielne indeksy pacmana. Pobrałem oba indeksy z GitHub Pages
i porównałem bajt po bajcie z wynikiem repo-add. Sprawdziłem sumy SHA-256
wszystkich plików wskazanych przez bazy fern.db i fern.files.
Pakiety Ferna nadal nie są podpisane. Podpisy pakietów dystrybucji
bazowych pozostają wymagane. Warianty Minimal obu architektur uruchamiają
lokalną powłokę roota i zawierają pacstrap, bez FE i archinstall.

## Do decyzji

- Przed stabilnym wydaniem przygotować podpisy pakietów, potwierdzić
  warunki dystrybucji tapet i przetestować Wi-Fi oraz fizyczne urządzenia.
- Ustalić, czy wspierać konkretne płytki ARM i które. Obecny profil
  dotyczy wirtualnej maszyny ARM64 z UEFI i VirtIO.
- BlinkWC, Triboot i historyczne pliki Calamares zachowałem. Wybór,
  czy dalej je rozwijać, pozostaje otwarty. Triboot jest dostępny na x86_64.
- mkarchiso ostrzega o przyszłym wycofaniu customize_airootfs.sh.
  Przeniesienie tych czynności do haków pacmana można zaplanować osobno.

Poniższe wpisy są historią wcześniejszych testów. Numery pakietów,
stan publikacji i opisy ekranów z tych wpisów dotyczą ówczesnych obrazów.

---

# Fern Linux • pulpit i pierwsze uruchomienie • 1 stycznia 2027

Ta część zastępuje wcześniejszy opis sesji labwc i podziału obowiązków
między FE i fern-setup. Audyt poprzedniej wersji znajduje się poniżej.

## Instalacja i konfiguracja

- Instalator graficzny prowadzi przez język, sieć, dysk, środowisko,
  podsumowanie i instalację. Zachowane są oba potwierdzenia wymazania.
  Przy instalacji z GUI konto root jest zablokowane, konto live usunięte.
  FE zapisuje wybrany profil w `/var/lib/fern/desktop`. Tryb CLI z jawnym
  kontem nadal służy do automatycznych instalacji testowych.
- Użyłem istniejącego programu `trinit/fern-setup`. Po zwolnieniu tty1
  przez Plymouth usługa `services/system/firstboot-setup.toml` uruchamia
  skrypt `iso/airootfs/usr/local/bin/fern-firstboot` i kreator w Cage.
  Zamknięcie bez zapisu ponawia konfigurację. Znacznik `setup.done`
  powstaje po pomyślnym wykonaniu operacji. Po wyjściu z Cage Trinit
  uruchamia logowanie. Domyślnie wymagane jest hasło.
- Karta 4:3 ma maksymalnie 960×720 pikseli. W tle widać tapetę pulpitu
  przyciemnioną czarną warstwą o kryciu 50%. Zachowałem pięć kroków
  kreatora, a także możliwość wyboru logowania automatycznego.
  Aplikacja ukrywa niedostępne opcje. Wyszukiwanie używa `pacman -Ss`,
  wyróżnia kolejnością dokładne nazwy, zachowuje zaznaczenia i umożliwia
  ich wycofanie. Wyszukiwanie korzysta z lokalnych indeksów core i extra.
  Instalowanie dodatkowych programów i aktualizacja wymagają sieci.
- Pełną aktualizację można zaznaczyć w czwartym kroku. Wykonuje ją
  istniejący `fpkg -Syu --noconfirm`. Domyślnie jest wyłączona, żeby
  można było przejść konfigurację offline. Pakiety z repozytoriów są
  instalowane przed utworzeniem użytkownika. Przy błędzie można wrócić
  do listy, poprawić wybór i ponowić próbę.
- Test pobrania htop wykrył niedziałające dowiązanie do systemd-resolved.
  `iso/airootfs/etc/resolv.conf` korzysta teraz z DNS NetworkManagera.
  W `iso/airootfs/root/customize_airootfs.sh` zachowałem indeksy dla
  wyszukiwarki i odświeżyłem fontconfig po instalacji czcionek.

## Pulpit i rozruch

- Adaptacja plików właściciela z labwc, Fuzzela i Waybara znajduje się
  w `desktop/`. Zastosowałem jego tapetę górską, ciemne ramki okien,
  pięć pulpitów i niebieskie zaznaczenia. Górna belka zawiera launcher,
  pulpity, sterowanie multimediami, zegar i zasilanie. Dolny dock to drugi
  panel tego samego procesu Waybar. Otwiera Nemo, Firefoksa i Foot oraz
  pokazuje aktywne okna. Menu prawego przycisku używa krótkich etykiet.
  Skróty opisuje README. Plików osobistej konfiguracji nie zmieniałem.
- Przeniosłem elementy działające z Trinitem. Nie kopiowałem osobistych
  skryptów centrum sterowania, okna multimediów, zmiany ekranów ani poleceń
  logind. Zasilanie korzysta z trictl przez sudo. Dla terminala i przeglądarki
  ustawiłem zmienne środowiskowe, a dla katalogów i stron WWW skojarzenia MIME.
- `trinit/console.rs` koloruje tylko etykiety PID 1 i trinitd w terminalu.
  Kolory są wyłączane przez NO_COLOR, TERM=dumb oraz przekierowanie wyjścia.
  Na ekranie graficznym wpisy może zasłaniać Plymouth. W GRUB dla systemu
  z dysku działa splash. Motyw Plymouth wyświetla dostarczoną paproć
  z `branding/fern-symbol.png` oraz biały napis po prawej. Napis jest
  gotowym rastrem JetBrains Mono Bold, więc nie wymaga ładowania fontu
  w initramfs.
- Przepisy pakietów otrzymały wydania trinit 0.1.0-5, fe-installer
  0.1.0-20 i fern-setup 0.1.0-4. Pakiety użyte w ISO zbudowałem lokalnie.
  Standardowe repozytorium [fern] nie zostało opublikowane ponownie.

## Weryfikacja nowej wersji

Przeszło 315 testów Rust, formatowanie, Clippy, sprawdzenie XML, TOML i JSON,
18 pomiarów FE oraz pięć stron kreatora. W pseudoterminalu sprawdziłem
obecność sekwencji kolorów, w potoku i z NO_COLOR ich brak. W QEMU podczas
pierwszej próby potwierdziłem też obsługę błędu pobierania i powrót do wyboru
aplikacji bez konieczności ponownej instalacji.

Dla karty 4:3 sprawdziłem rozmiary 800×600, 1024×600, 1280×800 i 1920×1080.
Dwa mniejsze ekrany dały kartę 740×554, pozostałe 960×720.
Po naprawieniu DNS i odświeżeniu fontów ponownie przeszedłem instalację
labwc w QEMU/KVM z OVMF, 3500 MiB RAM, 3 vCPU, dyskiem VirtIO 20 GiB
i siecią NAT. Sprawdziłem poniższe czynności.

1. FE przeszedł do podsumowania po wyborze pulpitu i ukończył instalację.
   Po odłączeniu ISO zadziałał start z dysku. Widać było znak paproci
   z białym napisem Fern Linux w Plymouth oraz kreator zamiast logowania.
2. Wyszukałem htop i zaznaczyłem go w wynikach. Włączyłem też aktualizację.
   Dziennik potwierdził uruchomienie fpkg i tworzenie migawki przed aktualizacją.
   Pacman przy pełnej aktualizacji nie znalazł nowszych pakietów.
   Zainstalował dodatkowo htop 3.5.3-1. Potwierdziłem wersję przez pacman -Q.
3. Po zakończeniu kreatora pojawił się greetd. Zalogowałem się i sprawdziłem
   Super, Super+E, uruchomienie Foot z docka oraz menu prawego przycisku.
   We wcześniejszym przebiegu również Super+B uruchomił Firefoksa.
   Po restarcie użytkownik i htop pozostały na dysku, a kreator się nie powtórzył.
4. Po kolejnym rozruchu wykryłem komunikat ModemManagera nad polem hasła.
   Sprawdziłem w tej VM uruchomienie ModemManagera przez Trinit przed
   NetworkManagerem. Po ponownym starcie ekran był czysty. Komunikat
   znalazł się w `/run/trinit/log/modem-manager.log`, usługa działała,
   a DNS nadal rozwiązywał adresy. Do profilu ISO dodałem sprawdzony plik
   `iso/airootfs/usr/lib/fern/services/modem-manager.toml`.


**Gotowy obraz** ma nazwę `fern-linux-2026.12.31-setup-x86_64.iso`.
Data pochodzi z zegara maszyny budującej. Plik ma 2 077 622 272 B.
Suma SHA-256 wynosi `70d90ab3bb122bc1457cd1df5887a0754b53d6e31a859301e9fb4102891d443a`.

### Adnotacje do nowej wersji

Próby pełnej instalacji i aktualizacji dotyczą UEFI, labwc, GRUB oraz
wirtualnego Ethernetu. Ostatni przebieg budowy dodaje wyłącznie powyższy
plik Trinita dla ModemManagera, przetestowany na zainstalowanym systemie.
W ostatnim obrazie dodatkowo sprawdziłem start live w QEMU.
Nie testowałem fizycznych modemów, połączeń Wi-Fi, pozostałych pulpitów,
odtwarzania migawek ani aktualizacji wymagającej wymiany jądra.
W Nemo część etykiet jest angielska. Przed rozpowszechnianiem należy ustalić
prawa do tapety z konfiguracji użytkownika. Pozostają też wcześniejsze
uwagi o kontach diagnostycznych i podpisach pakietów. To obraz testowy.
Poprzedni obraz i dysk użytkownika zachowałem osobno. Bez commitów i publikacji.

Proponowane commity to „Przekazanie konta z FE do fern-setup”,
„Przywrócenie DNS i indeksów pacmana przy pierwszym starcie”,
„Motyw labwc z górnym panelem i dockiem”, „Kolorowe statusy i znak Fern
w Plymouth” oraz „Przeniesienie diagnostyki modemu z konsoli do logu”.

---

# Audyt Fern Linux • 31 grudnia 2026

Punkt wyjścia to czysty master 34b4dd1 w fern-linux. Przegląd objął 313 pozycji Git
(243 pliki tekstowe, 32 dowiązania, 38 zasobów binarnych). Całość przeszła skan
struktury i treści, ręczny przegląd skupił się na ścieżkach budowy, startu i instalacji.
Osobne repozytoria witryny, pakietów i Triboota nie wchodzą w zakres zmian.

## 1. Co znalazłem, od największego ryzyka

1. FE rozpoznawał dysk po pierwszym elemencie po „block” w ścieżce sysfs. Na NVMe
   ścieżka może nie zawierać takiego elementu. Zbiór dysków chronionych mógł być
   niepełny, a walidator zastępował nieudane rozpoznanie nazwą celu. Tryb pliku
   mógł też wymazać plik przed wykryciem braku urządzeń partycji.
2. Przy natychmiastowym restarcie zniknęła zmiana pliku w testowym systemie.
   Trinit opróżniał stdout, po czym bez synchronizacji danych wywoływał reboot.
3. Trinitd budował prawidłowe fale, ale wysyłał wszystkie przed odebraniem choćby
   jednego zakończenia oneshot. Coldplug, montowanie /home i logowanie mogły się
   ścigać. Sygnały gotowości rejestrowano już po starcie usług zależnych.
4. FE zakłada konto, a firstboot-setup zakłada brak konta. Brakowało uzgodnienia
   stanu po instalacji. Dodatkowo bazowy SDDM restartował się po poprawnym
   pominięciu i mógł zająć tty1 mimo wyboru innego logowania. Test po instalacji
   ujawnił, że Plymouth zostawał na tty1 i przechwytywał część klawiszy, a logi
   o zakończeniu osieroconych procesów nachodziły na pole logowania.
5. Anulowanie i limity czasu w FE zależały od ciszy na stdout. Przerwanie
   instalacji zostawiało montowania zgodnie z przyjętym trybem diagnostycznym. Weryfikacja GRUB dopuszczała brak kopii EFI.
6. Budowa pobiera gotowe pakiety z [fern]. Zmiany Rust same nie trafiają do ISO.
   Skrypt sugerował brak instalatora bez Calamaresa, zależał od starego rootfs
   i mógł uznać starszy obraz za wynik bieżącej próby. Przepis fern-setup pomijał GTK.
7. README, PLAN i TODO mieszają stany z kilku wydań. W profilu docelowym labwc
   uruchamia dolny Waybar i Fuzzel. BlinkWC z fern-panel jest odrębną sesją
   testową. Ścieżki do niej i do zasobów ustawień zależały od komputera autora.

**Istnieje w kodzie** — PID 1, parser TOML i .service, graf, sterowanie trictl,
nadzór usług, kiosk Cage z FE, instalacja GPT/Btrfs z limitami miejsca, GRUB i Triboot,
migawki fern-snap z hookiem i fpkg, panel, ustawienia oraz GUI fern-setup.
Historyczne starty QEMU w docs/iso-integracja.md dotyczą starszych pakietów.
**Niedokończone** — ręczny edytor partycji (przycisk nieaktywny), przekazanie
sesji SDDM, integracja BlinkWC, porównanie wydajności, instalator v2.
**Na etapie planu** — pełny eksport konfiguracji przez fern.toml (działa
sekcja snapshots), fork fern-wm, pełna aktywacja gniazdami, timery i podpisy
repozytorium. Obecne Optional TrustAll ogranicza zaufanie do pakietów Fern.

## 2. Naprawy w kodzie

| Problem | Zmiana | Pliki |
| --- | --- | --- |
| Wybór dysku i ochrona danych | Rozpoznawanie NVMe po końcu ścieżki sysfs, sprawdzenie urządzeń nadrzędnych, montowań, swapu i trybu tylko do odczytu. GUI i backend sprawdzają cel. Ponowna kontrola pochodzenia i numerów partycji przed formatowaniem. | `trinit/fe-installer/src/{installer_backend,partitioning,btrfs_subvolumes,main}.rs` |
| Obraz testowy | Potwierdzenie istniejącą flagą `--yes` także dla pliku, odmowa pracy na dowiązaniach i obrazie już zajętym przez loop. Podłączenie przez losetup z odczytem tablicy i żądanie odłączenia przy wyjściu. Usunięta nieużywana próba odczytu całego dysku do RAM. | `installer_backend.rs`, `partitioning.rs`, `main.rs` instalatora |
| Utrata ostatnich zapisów | PID 1 po zatrzymaniu menedżera wywołuje sync przed reboot i poweroff. | `trinit/trinit/src/main.rs` |
| Kolejność usług | Graf zachowuje poprzedników po rozstrzygnięciu cykli. Menedżer czeka na zakończenie oneshot lub gotowość usługi i nadal uruchamia niezależne gałęzie równolegle. Uwzględnia nieudaną twardą zależność. | `trinit/trinit-core/src/graph.rs`, `trinit/trinitd/src/manager.rs`, `trinit/trinitd/tests/manager_start.rs` |
| Przypadkowe uruchomienie inita | Tryb systemowy wymaga PID 1. Zachowany tryb użytkownika. Benchmark sprawdza wyniki poleceń i osobno opisuje koszt kontroli PID. | `trinit/trinit/src/main.rs`, `scripts/bench-parse.sh` |
| Klawiatura i ekran logowania | Zwolnienie konsoli przez Plymouth przed sprawdzeniem znacznika konfiguracji. Komunikaty o zebraniu potomków trafiają do /run/trinit/log/trinit.log, a diagnostyka greetd do jego dziennika. | `services/system/{firstboot-setup,greetd}.toml`, `trinit/trinit/src/main.rs` |
| Konto i logowanie | FE zapisuje znacznik po weryfikacji, wybiera jeden program logowania, obsługuje brak wybranego greetera. SDDM nie ponawia poprawnego pominięcia. Walidacja danych przed zapisem, kontrola strefy i poprawny wybór pojedynczego locale. | `trinit/fe-installer/src/{user_setup,installer_backend}.rs`, `trinit/fern-setup/src/main.rs`, `services/system/{firstboot-setup,sddm}.toml` |
| Błędy podczas instalacji | Kontrola czasu i anulowania również przy ciągłym wyjściu procesu. Brak awaryjnego pliku EFI GRUB oznacza błąd. Utrata sieci przy synchronizacji wyłącznie dla dodatków nie przerywa już rozpoczętej instalacji bazowej. | `trinit/fe-installer/src/{installer_backend,bootloader,system_copy}.rs` |
| Powtarzalność budowy | Osobny katalog profilu, sprawdzenie narzędzi, jedno źródło usług live, ikona Fern, kontrola nowego wyniku i limitu 2,7 GB przed przeniesieniem. Uporządkowane ustawienia modułów initramfs i architektury. | `scripts/qemu/build-iso.sh`, `iso/profiledef.sh`, `iso/airootfs/{etc/mkinitcpio.conf,root/customize_airootfs.sh}` |
| Testy i ścieżki | QEMU odrzuca dowiązanie w miejscu dysku, obsługuje brak EGL i zwraca status procesu. Poprawiona lokalizacja zasobów ustawień i skryptów sesji. | `scripts/qemu/{run-iso.sh,console_probe.py}`, `scripts/blinkwc-*.sh`, `desktop/blinkwc/labwc/autostart`, `trinit/fern-settings/src/main.rs` |
| Pakowanie | Zwiększone numery wydań, dodana brakująca zależność GTK4 konfiguratora. FE ma wydanie 19, ponieważ w repozytorium pakietów było już 18. | `packaging/{trinit,fe-installer,fern-setup,fern-settings}/PKGBUILD` |

## 3. Nowy wygląd

Zachowałem znak paproci, zielone akcenty Fern (#2e7d32 i #1b5e20),
DejaVu Sans i ikony Adwaita. Nowa tapeta `branding/tapety/fern-lake.png`
powstała w ImageGen. Przedstawia paprocie nad jeziorem. Stara fotografia
nadal trafia do katalogu tapet. Autostart respektuje własną tapetę użytkownika.

- **Instalator** ma ciemnozielony pasek z numerami etapów, wyróżnieniem
  bieżącej strony i fragmentem tapety. Na jasnym tle rozdzieliłem wyniki
  sprawdzania sprzętu od dziennika. Poprawiłem kolor tekstu na przyciskach,
  fokus, kontrast ostrzeżeń i proporcje ilustracji. Podgląd labwc jest
  zrzutem rzeczywistej sesji testowej. Kolejność ekranów pozostała taka sama.
  Arkusz `trinit/fe-installer/src/style.css` jest wkompilowany przez `main.rs`.
- **Pulpit** ma nadal dolny Waybar, przycisk Menu, listę okien i wskaźniki
  po prawej. Nowe są wykończenie panelu, podpisy CPU i RAM, zaznaczenie
  aktywnego okna, przyciski i nagłówki labwc oraz jasny Fuzzel. Usunięty
  nieobsługiwany klucz `border.color` uniemożliwiał uruchomienie Menu w teście.
  Autostart zakłada katalog pamięci podręcznej wymagany przez Fuzzel.
  Zmiany w `desktop/{waybar,fuzzel,labwc}`, `desktop/gtk3-settings.ini`,
  `services/user/labwc.toml`, `trinit/fern-setup/src/gui.rs` i skryptach
  `scripts/qemu/build-{iso,rootfs,rootfs-btrfs}.sh`. Zachowałem dotychczasowe komponenty i lekki sposób renderowania.

## 4. Budowa i weryfikacja

- Rust 1.100.1, zablokowane zależności z Cargo.lock, 10 pakietów workspace.
  `cargo test --workspace --locked` dało 313 zaliczeń, 0 błędów i 0 pominięć.
  Przeszły kompilacja, `cargo fmt --all --check` i Clippy dla wszystkich
  celów z ostrzeżeniami jako błędami. Polecenia są w README.
- `scripts/bench-parse.sh` na Fedorze, 352 pliki usług, mediana 7 prób.
  Parsowanie 10,466 ms, plan 12,170 ms, kontrola PID 1,908 ms.
  Przy jednoczesnej pracy QEMU i testowej sesji pulpitu parsowanie zajęło
  21,051 ms, plan 32,022 ms. Wynik zależy od obciążenia gospodarza.
  Plik wykonywalny PID 1 przed pakowaniem ma 472 800 B. Pomiar dotyczy
  działania parsera i planowania, a nie czasu startu systemu.
- W osobnym minimalnym obrazie QEMU z Trinitem jako PID 1 druga usługa
  zaobserwowała wynik pierwszej dopiero po zakończeniu jej pracy.
  `trictl status` i `trictl poweroff` zadziałały.
- W testowym labwc z renderowaniem programowym FE wykonał 24 pomiary
  (8 ekranów przy 1280×800, 1024×600 i 800×600), bez przekroczeń okna.
  Uruchomiłem także Waybar, foot i Fuzzel. Test profilu z atrapą mkarchiso
  przyjął nowy wynik, odrzucił brak wyniku mimo starszego ISO oraz zbyt duży plik.
- Pierwsza próba z filtrami XZ dla x86 i ARM przekroczyła limit 20 minut
  w maszynie budującej. W `iso/profiledef.sh` ustawiłem kompresję SquashFS
  przez Zstandard na poziomie 8. W `iso/airootfs/etc/mkinitcpio.conf.d/archiso.conf`
  zmieniłem poziom XZ z 9e na 6. Pierwszy pełny przebieg z tymi parametrami
  zajął 154 s. Limit rozmiaru ISO pozostał bez zmian.
- Test live ujawnił uszkodzenia odświeżania EGL/kms_swrast, widoczne na Bochs
  i VirtIO. W `iso/airootfs/usr/local/bin/fe-kiosk` i `services/user/labwc.toml`
  zastosowałem Pixman przy identyfikatorze producenta QEMU, jeśli użytkownik
  sam nie wybrał renderera. Na sprzęcie fizycznym pozostaje wybór domyślny.
  Skrypty testowe ISO korzystają z Q35 i VirtIO. FE i profil startowy live
  wykrywają również card1 i kolejne numery DRM. Dodałem test nazw urządzeń.
- Gospodarz pracował na Fedorze. Rust i biblioteki do budowania znajdowały
  się w katalogu roboczym. W osobnej VM na KVM uruchomiłem narzędzia Archa
  i mkarchiso. Do makepkg przekazałem binaria release z tego drzewa
  (`--repackage`, bez ponownej kompilacji w gościu). Pakiety wybrał pacman
  z tymczasowego repozytorium przed [fern]. Pakiety Archa i ich podpisy
  udostępniłem z lokalnego lustra. Zmiany adresów dotyczyły wyłącznie
  roboczego profilu tej budowy. Nie publikowałem pakietów.
- Gotowe ISO `fern-linux-2026.12.31-x86_64.iso` ma 1 712 357 376 B
  (około 1,59 GiB). Ostatnia pełna budowa w VM zajęła około 184 s.
  SHA-256 po skopiowaniu zgadza się z wynikiem z maszyny budującej.
  `79edcf56d4849c8f4de006689de373bcc15101d197ad1a12cd6808dba486a039`.
- QEMU z KVM, Q35, OVMF, 3 vCPU, 3500 MiB RAM, VirtIO VGA,
  osobny dysk VirtIO 20 GiB, bez sieci. System live uruchomił się
  z jądrem linux-zen 7.3.11, Trinitem jako PID 1 i kioskiem Cage.
  Wersje pakietów to trinit 0.1.0-4, fe-installer 0.1.0-19,
  fern-setup 0.1.0-3 i fern-settings 0.1.0-6.
- Przeszedłem kolejne ekrany FE w QEMU myszką i klawiaturą. Instalacja
  offline z labwc, kontem użytkownika, logowaniem z hasłem i GRUB zakończyła
  się sukcesem. Próba zapisu wpisu rozruchowego NVRAM nie powiodła się.
  FE automatycznie ponowił instalację z `--no-nvram` i zweryfikował
  `EFI/BOOT/BOOTX64.EFI`. OVMF uruchomił system z dysku bez ISO.
  W końcowej próbie nie trzeba było ręcznie naprawiać systemu w gościu.
- Po zalogowaniu działały labwc, swaybg i Waybar. Otworzyłem Menu myszką,
  uruchomiłem Foot, sprawdziłem konto poleceniem `whoami`, zmaksymalizowałem
  i zamknąłem okno przyciskami na pasku tytułu.
- Bezpośrednio przed `trictl reboot` zapisałem pliki w /home/fern i /etc.
  Po starcie odczytałem obie wartości. Btrfs zamontował podwoluminy @ i @home
  z /dev/vda2. Na ekranie logowania pozostało zapamiętane konto. Po podaniu
  hasła sesja ruszyła ponownie. PID 1 to trinit, Plymouth zakończony, hasło roota
  zablokowane, reguła sudo live usunięta, znacznik setup.done potwierdza labwc.
  Sprawdziłem również zamknięcie przez `trictl poweroff`.
- W zainstalowanym systemie `pacman-conf -l` pokazał tylko core i extra.
  Lista serwerów zawiera publiczne lustra Archa. Repozytorium z budowy
  nie przeszło do systemu. Aktualizacje własnych pakietów z [fern] wymagają
  osobnej konfiguracji. Nie sprawdzałem pobierania aktualizacji przez sieć.
- W oddzielnej próbie z BIOS zamiast OVMF uruchomiłem ISO do ekranu języka.
  Na konsoli potwierdziłem działanie Trinita, Cage i FE. Ta próba dotyczyła
  tylko live. Instalację i start z dysku sprawdziłem w trybie UEFI.

### Jak powtórzyć test

1. Na Archu zbudować pakiety z bieżących źródeł i umieścić je w lokalnym
   repozytorium przed [fern] w roboczej konfiguracji budowy lub użyć
   przekazanego ISO. Budowa korzysta z `scripts/qemu/build-iso.sh`.
   Standardowe [fern] nie zawiera tych lokalnych poprawek.
2. Uruchomić ISO w QEMU z OVMF, własną kopią zmiennych UEFI i nowym
   pustym obrazem VirtIO. Spodziewany jest ekran wyboru języka FE.
   Wybrać labwc, logowanie z hasłem, własne konto i GRUB. Przy braku sieci
   odznaczyć dodatki. Potwierdzać wymazanie tylko pustego dysku VM.
3. Po sukcesie uruchomić ponownie tę samą VM bez ISO. Oczekiwany jest jeden
   ekran logowania. Po wpisaniu danych powinien pojawić się pulpit z dolnym
   panelem. Kliknąć Menu i uruchomić Foot. Sprawdzić maksymalizację,
   zamknięcie okna i zapis pliku po restarcie.

## 5. Co pozostawiłem bez zmian

- Nie przepisywałem Trinita ani FE. Nie zmieniałem kroku ręcznego
  partycjonowania, instalatora v2, prototypu panelu, formatu fern.toml,
  fpkg i logiki migawek. To osobne zadania lub zmiany architektury.
- Montowania po błędzie FE pozostają dostępne do diagnostyki zgodnie
  z `docs/fe-installer-architektura.md`. Nie należy ponawiać instalacji
  na zajętym celu. Po sukcesie FE odmontowuje cel.
- Nie sprawdzałem instalacji na rzeczywistym dysku, pobierania dodatkowych
  środowisk, Wi-Fi, SDDM, Triboota, przywracania migawek ani pełnego trybu
  obrazu loop. Testy tych ścieżek w Rust nie zastępują uruchomienia sprzętu.
  Build zgłaszał brak opcjonalnych firmware wybranych kontrolerów i czcionki
  konsolowej. Nie były potrzebne do startu w sprawdzonej VM.
- Nie zmieniałem polityki podpisów [fern], kont diagnostycznych ani
  ratunkowej konsoli root w live. ISO jest przeznaczone do testów.
  Nie było żadnego commita, wysyłania do GitHub ani instalacji na gospodarzu.

## 6. Do decyzji

| Temat | Rekomendacja | Uzasadnienie |
| --- | --- | --- |
| Podpisy [fern], uprawnienia i konta live | Naprawić przed publicznym wydaniem | Obecnie dozwolone są niepodpisane pakiety Fern, a live ma przewidywalne dane logowania i uprzywilejowaną konsolę. |
| Budowa z bieżącego kodu, publikacja i aktualizacje pakietów | Naprawić przed wydaniem | Następna standardowa budowa może pobrać stare binaria. Trzeba ustalić, czy skonfigurować podpisane [fern] na stałe po instalacji. |
| Zastąpienie wycofywanego przez archiso mechanizmu customize_airootfs.sh | Zaplanować migrację | Używana wersja go wykonuje, ale zgłasza ostrzeżenie o przyszłym usunięciu. |
| FE i fern-setup | Zostawić obecny podział do decyzji o v2 | FE zakłada konto, a konfigurator pozostał dla obrazów bez znacznika. |
| BlinkWC i fern-panel | Zostawić w testach | Włączenie równolegle z Waybar dublowałoby interfejs. |
| Historyczne pliki Calamaresa | Rozważyć archiwizację lub usunięcie po przeglądzie | Stanowią jeszcze opis części zachowania backendu. Nie trafiają do gotowej sesji instalatora. |
| Edytor partycji, eksport całej konfiguracji, pozostałe funkcje Trinita | Później | Wymagają osobnego zakresu i testów. |

## Adnotacje

Sam wybrałem sposób weryfikacji na Fedorze, kompresję i kolorystykę
uzupełniającą. Utrzymałem obecną ścieżkę labwc, konto z FE i układ ekranów.
Najważniejsza zmiana dla osób uruchamiających CLI to obowiązkowe potwierdzenie
`--yes` także dla obrazu. Nowa tapeta nie nadpisuje istniejącej tapety
użytkownika. Zmiany są w drzewie roboczym i można je przeglądać plik po pliku.

Proponowane osobne commity obejmują ochronę dysku w FE, kolejność usług,
synchronizację przed wyłączeniem, przekazanie tty1, budowę i pakiety,
motyw instalatora, motyw labwc i dokumentację testów.

**Ryzyko i wycofanie zmian.** Do czasu testów sprzętowych używać pustych
obrazów VM. Formatowanie celu niszczy dane. Cofnięcie zmian w kodzie
nie przywraca zawartości dysku. Poprzedni wygląd można odtworzyć z plików
motywu z 34b4dd1 i przebudować pakiet FE oraz ISO. Dla samej tapety
wystarczy własny plik `~/.config/fern/wallpaper.jpg`.

Przykładowe tytuły osobnych commitów to „FE sprawdza pochodzenie partycji
przed formatowaniem”, „Trinitd czeka na gotowość zależności”, „Trinit
synchronizuje dane przed restartem”, „Plymouth zwalnia tty1 przed logowaniem”,
„Budowa sprawdza nowy obraz ISO”, „FE otrzymuje motyw Fern” i „labwc
używa wspólnych kolorów Fern”.
