# BlinkWC: plan i decyzje z wywiadu (2026-12-19)

**Nazwa DE: BlinkWC** (decyzja właściciela, 2026-12-20). Komponenty: BlinkWC Panel,
BlinkWC Menu, BlinkWC Settings. Nazwy techniczne crate/plików pozostają `fern-*`.

## Wizja
Własne DE Fern dla live ISO i użytkowników po instalacji, inspirowane Fedora KDE
(domyślnym). Kompozytor: **fork labwc** (osobny fork w `ace2821`, pakiet np.
`fern-wm`). Panel, menu i centrum ustawień piszemy sami w Rust/GTK4.

## Decyzje właściciela (wywiad)
- **Kompozytor:** własny fork labwc, nie warstwa na cudzym.
- **Układ:** jeden dolny panel, stały (~40 px), bez górnego paska.
- **Panel:** własny program Rust/GTK4 (nie waybar, nie xfce4-panel).
- **Menu:** własna implementacja w wyglądzie i UX Whisker Menu (wyszukiwanie,
  kategorie, ulubione, ostatnie, akcje sesji, przypięte).
- **Elementy DE v1:** panel z menu i taskbarem, tray (sieć/audio/zegar),
  launcher, centrum ustawień. Powiadomienia i motywy: później.
- **Motyw:** domyślnie ciemny, akcent zielony Fern.
- **Aplikacje DE:** Alacritty (terminal), LibreWolf (przeglądarka), edytor
  tekstu, podglądarka obrazów.
- **Live = installed:** to samo DE w live i po instalacji (w live dodatkowo
  instalator).
- **Centrum ustawień:** wygląd (motyw, akcent, ikony), tapeta, panel i dock,
  konta i hasło, sieć i dźwięk, informacje o systemie.
- **Login manager:** SDDM jako główny greeter, z własnym motywem Fern
  (zielone, „basicowe" tło).
- **Języki:** instalator/setup — wszystkie europejskie + chiński (mandaryński),
  hindi, arabski, bengalski, japoński + wybór klawiatury. Nasze DE na razie
  PL/EN (reszta później).

## Architektura docelowa (szkic)
```
fern-wm (fork labwc, C)        <- kompozytor, sesja Wayland
fern-panel (Rust/GTK4)         <- dolny panel: menu Whisker-like, taskbar, tray
fern-settings (Rust/GTK4)      <- centrum ustawień
fern-theme                    <- motywy, ikony, tapety, SDDM theme
sddm + motyw Fern             <- ekran logowania
```

## Kamienie milowe
1. **Specyfikacja UI/UX** DE (panel, menu, ustawienia, SDDM) + przegląd ryzyk.
2. **Fork labwc** (`fern-wm`): klon, branding, build, test bootu w QEMU.
3. **Szczątkowe DE na labwc**: SDDM z motywem Fern, sesja ładowana poprawnie.
4. **fern-panel v1**: dolny panel, taskbar, tray, menu Whisker-like.
5. **fern-settings v1**: wygląd, tapeta, panel, konta, sieć/dźwięk, info.
6. **Integracja z ISO** i pełny przebieg w QEMU.

Do weryfikacji później: powiadomienia, tłumaczenia DE, ikony własne.
