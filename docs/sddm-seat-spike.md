# SDDM + seat pod Trinit: spike (2026-12-19)

## Wynik z 2 stycznia 2027

Po instalacji x86_64 w QEMU zadziałało logowanie hasłem w SDDM do sesji
Fern (labwc). Wpis fern.desktop uruchamia trinit --user. Drugi rozruch
i ponowne logowanie również się powiodły. SDDM jest teraz zaznaczony
domyślnie w kreatorze. Automatyczne logowanie nadal obsługuje greetd.

Poniższy test z grudnia dotyczył wcześniejszego wariantu z autologowaniem.

## Cel
Sprawdzić, czy SDDM (wybrany przez właściciela greeter) zadziała pod Trinit
bez systemd-logind, z seatd.

## Środowisko
- Kopia zainstalowanego Fern (`build/vm/verify-012.img` → `build/vm/sddm-spike.img`).
- `sddm 0.21.0-7` z repo, `seatd` z usługi Trinita, `greetd` wyłączony.
- `elogind`: **nie ma go w repo Archa ani w AUR** (sprawdzone 2026-12-19).
- Motyw Fern skopiowany do `/usr/share/sddm/themes/fern`,
  `/etc/sddm.conf.d/fern.conf` z akcjami zasilania przez `trictl`.
- Boot przez OVMF/GRUB, konsola ttyS0.

## Wyniki
| Test | Wynik |
|---|---|
| SDDM jako usługa Trinita | **działa** (`sddm.service running`, `seatd.service running`) |
| Greeter | **działa**: `Xorg ... -seat seat0 vt2`, `/dev/dri/card0` otwarty jako root |
| `loginctl` | nie działa (brak logind) — oczekiwane |
| Autologin SDDM (`[Autologin] User=fern Session=labwc`) | **NIE uruchomił sesji**; greeter został, `state.conf` zapisał wybór |
| Ręczny start sesji: `runuser -u fern -- env XDG_RUNTIME_DIR=/run/user/1000 labwc` po zatrzymaniu SDDM | **działa**: labwc przejął seat przez seatd, wystartowały swaybg i waybar |

## Wniosek
- SDDM potrafi narysować greeter bez logind (Xorg jako root dostaje DRM), ale
  **przekazanie seatu do sesji użytkownika przez SDDM nie zostało udowodnione**
  (autologin nie wstał; SDDM 0.21 opiera session management o API logind).
- Sesja użytkownika (labwc + waybar) działa przez seatd, gdy nikt inny nie
  trzyma seatu.
- **Decyzja praktyczna:** greetd pozostaje domyślnym greeterem dla labwc
  (sprawdzony, `[initial_session]` autologin działa). SDDM zostaje jako
  greeter opcjonalny do dalszej pracy, nie domyślny.

## Do dalszej pracy
- Zbadać, czy SDDM da się skonfigurować do startu sesji bez logind
  (PAM, sddm-helper) albo spakować `elogind` do `[fern]` z AUR (ryzyko konfliktu
  z seatd o ACL).
- Wizualna weryfikacja motywu Fern w greeterze (zrzut ekranu).
