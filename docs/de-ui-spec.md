# BlinkWC: specyfikacja UI v1 (2026-12-19)

Dokument dla implementacji panelu, menu, centrum ustawień i motywu SDDM.
Ustalenia z wywiadu: `docs/de-plan.md`. Wersja v1, motyw ciemny, akcent zielony.

## 1. Zasady ogólne
- Siatka 8 px, promienie: 8 px (przyciski/pola), 12 px (karty), 16 px (menu/okna dialogowe).
- Bez blurów i ciężkich efektów (filozofia Fern: szybko).
- Ikony: Adwaita (v1), rozmiary 16/24/32.
- Typografia: **Inter** dla UI, **JetBrains Mono** dla terminala i logów.
- Język UI v1: PL/EN.

## 2. Paleta (ciemny motyw)
| Rola | Hex |
|---|---|
| tło bazowe | `#0F1F18` |
| powierzchnia | `#16291F` |
| powierzchnia 2 (hover) | `#1E3527` |
| obramowanie | `#2A4433` |
| tekst główny | `#E8F2EA` |
| tekst wtórny | `#9FB8A6` |
| akcent Fern | `#56B870` |
| akcent hover | `#6FD08A` |
| akcent tekst na akcencie | `#0B1710` |
| ostrzeżenie | `#E0A93B` |
| błąd | `#E5534B` |

## 3. Panel górny + dock dolny (fern-panel)
- **Panel: górna krawędź**, wysokość **40 px**, zawsze widoczny (v1), pełna szerokość.
- **Dock: dolna krawędź**, wyśrodkowany, wysokość ~56 px, przypięte aplikacje
  (+ docelowo aktywne okna i chowanie przy nakładaniu; wymaga listy okien z forka).
- Kolejność ustawiona przez właściciela 2026-12-20 (wcześniej planowany jeden dolny panel).
- Tło **czarne** `#000000` z 1 px dolną linią `#222222`, bez cienia (panel); dock czarny półprzezroczysty.
- Elementy od lewej:
  1. **Menu** (32×32, ikona paproci/logo Fern) + podpis „Menu" na szerokich ekranach (>1400 px).
  2. **Taskbar**: przyciski okien, min. 120 px, max. 220 px, elipsa tytułu, wskaźnik aktywnego okna 2 px akcentem.
  3. **Przypięte / szybki launcher**: 3 ikony 24 px (Alacritty, LibreWolf, pliki).
- Od prawej: tray: sieć, głośność, bateria (jeśli jest), zegar `HH:MM` (klik = popup kalendarza), przycisk „pokaż pulpit".
- Wysokość elementów 32 px, paddingi poziome 8 px.

## 4. Menu w stylu Whiskera
- Popup **420×560 px**, zakotwiczony nad przyciskiem Menu, promień 16 px, tło `powierzchnia`, obramowanie 1 px.
- Sekcje:
  1. **Nagłówek**: avatar + nazwa użytkownika + hostname (32 px).
  2. **Wyszukiwanie**: pole 36 px, ikona lupy, skrót `/`; filtruje listę na żywo, Enter uruchamia pierwszy wynik.
  3. **Ulubione**: siatka 5×2 ikon 32 px z podpisem 2 linie.
  4. **Kategorie**: pozioma lista zakładek (Wszystkie, Internet, Multimedia, Biuro, Gry, System, Narzędzia).
  5. **Lista aplikacji**: wiersze 32 px (ikona, nazwa, krótki opis), scroll.
  6. **Ostatnie**: podlista (ostatnie 5) w zakładce „Ostatnie".
  7. **Stopka**: akcje sesji: zablokuj, wyloguj, restart, wyłącz; przycisk ustawień.
- Klawiatura: `/` szukaj, strzałki nawigacja, Enter start, Esc zamknij.
- Prawy klik na aplikacji: „Przypnij do ulubionych", „Dodaj do panelu", „Otwórz w terminalu" (jeśli dotyczy).

## 5. Tray
- Ikony 16 px: sieć (NM), głośność (PipeWire), bateria (UPower, jeśli jest), zegar.
- Klik lewy: szybki popup (lista sieci/urządzeń audio/poziom baterii), klik prawy: menu akcji.
- Popup 320×auto, promień 12 px.

## 6. Centrum ustawień (fern-settings)
- Okno **900×620**, minimum 720×520, promień 16 px, tytuł „Ustawienia Fern".
- Sidebar 220 px, pozycje z ikoną i podpisem; treść przewijana.
- Strony:
  1. **Wygląd**: motyw (Ciemny/Jasny), akcent (6 kolorów + własny), ikony (Adwaita), font (Inter), przezroczystość panelu.
  2. **Tapeta**: siatka miniatur z `branding/tapety/`, „dodaj plik", tryb (wypełnij/dopasuj), podgląd.
  3. **Panel i dock**: pozycja (dół/góra), wysokość (32/40/48), auto-hide, ikony w tray, układ przycisków.
  4. **Konta i hasło**: lista użytkowników, zmiana hasła, avatar, hasło roota (pole z potwierdzeniem).
  5. **Sieć i dźwięk**: lista interfejsów NM + WiFi z popupem hasła, urządzenia audio i głośność.
  6. **Informacje o systemie**: logo, wersja Fern, kernel, CPU/RAM/dysk, licencje, link do strony.
- Każda strona: nagłówek 20 px, grupy kart 12 px, przyciski akcji po prawej.

## 7. SDDM: motyw Fern
- Tło: spokojny zielony gradient (`#0F1F18` → `#1E4D36`), delikatny geometryczny wzór/paproć, vignette; logo Fern wyśrodkowane u góry (280 px szerokości, proporcje zachowane).
- Lista użytkowników: avatar 96 px w kole, nazwa 16 px; wybrany użytkownik podświetlony akcentem.
- Pole hasła: 360×44, `#16291F`, obramowanie `obramowanie`, focus = akcent; przycisk „Zaloguj" 360×40 w akcencie.
- Błąd logowania: tekst `błąd` 13 px pod polem.
- Dolny pasek: wybór sesji (plik), przyciski suspend/restart/wyłącz.
- Klawiatura: Enter = zaloguj, Tab = przełączanie.

## 7a. Pliki motywu
`desktop/sddm/fern/`: `Main.qml`, `theme.conf`, `metadata.desktop`, `background.png` (1920×1080), `logo.png`, generator tła w `desktop/sddm/generate-background.py`.

## 8. Komponenty do implementacji (v1)
| Komponent | Priorytet | Opis |
|---|---|---|
| fern-panel | 1 | panel, taskbar, tray, zegar |
| menu Whisker-like | 1 | popup z wyszukiwaniem/kategoriami/ulubionymi |
| SDDM + motyw | 1 | ekran logowania |
| fern-settings | 2 | 6 stron minimalnych |
| motyw/akcent | 2 | integracja z GTK i panelem |
| powiadomienia | 3 | poza v1 |
| tłumaczenia DE | 3 | PL/EN w v1 |

## 9. Poza v1
- Powiadomienia, własne ikony, gesty dotykowe, jasny motyw dopracowany, tłumaczenia DE na inne języki, wielomonitorowe dopracowanie.
