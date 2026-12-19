# Ryzyka nowego etapu: DE Fern, instalator v2, setup 1. bootu (oracle, 2026-12-19)

Wagi: **krytyczne** = utrata danych / niebootowalny system / kompromitacja;
**wysokie** = funkcja nie zadziała lub będzie niestabilna; **średnie** =
zadziała z ograniczeniami; **niskie** = kosmetyka/utrzymanie.

## 1. SDDM pod Trinit bez systemd-logind
- **A1 (wysokie):** SDDM z Archa jest budowany pod logind (`pam_systemd`);
  `seatd` nie zastąpi API logind. Przed wdrożeniem spike w 4 wariantach:
  W1 seatd+greeter X11, W2 seatd+greeter Wayland, W3 seatd+elogind,
  W4 tylko elogind. Jeśli nie zadziała: przebudowa SDDM z elogind albo
  greetd dla labwc i SDDM tylko dla Plazmy. Do zielonego testu greetd
  zostaje fallbackiem.
- **A2 (wysokie):** dwa menedżery seatu (seatd + elogind) kłócą się o ACL
  na `/dev/dri` i input. Jeden menedżer na system; jawnie ustawić
  `LIBSEAT_BACKEND` sesji i udokumentować.
- **A3 (wysokie):** sesja Wayland bez `XDG_RUNTIME_DIR`/PAM. Wrapper
  `fern-session`: utwórz `/run/user/$UID` (0700), ustaw XDG_*, potem
  `exec /usr/bin/trinit --user`.
- **A4 (średnie):** QEMU std VGA bez GL = „SDDM nie działa”. Testować na
  `virtio-vga-gl` + `WLR_RENDERER_ALLOW_SOFTWARE=1`, zrzuty sondą w gościu.
- **A5 (średnie):** brak systemd-sysusers/tmpfiles: jawnie utworzyć usera
  `sddm`, `/var/lib/sddm`, `/etc/sddm.conf.d`, grupy seatu.
- **A6 (średnie):** `Restart=on-failure` z RestartSec 1 = pętla migania.
  RestartSec ≥ 2, licznik prób, fallback getty/tuigreet po N porażkach.
- **A7 (średnie):** SDDM domyślnie woła systemctl. `/etc/sddm.conf.d/fern.conf`:
  `HaltCommand=/usr/bin/trictl poweroff`, `RebootCommand=/usr/bin/trictl reboot`.

## 2. Fork labwc (`fern-wm`)
- **B1 (wysokie, długoterminowo):** rozjazd z upstreamem i ABI wlroots.
  Osobne repo-fork z remotem `upstream`, łatki jako `git format-patch`,
  rebase na tagi, CI na Archu. Nie trzymać drzewa C w monorepo.
- **B2 (wysokie):** koszt utrzymania > możliwości. Najpierw DE v1 **bez
  forka** (konfiguracja labwc, panel, motyw); fork tylko gdy konkretna zmiana
  kodu jest konieczna i uzasadniona w `decyzje.md`.
- **B3 (średnie):** pakowanie `fern-wm` bez agresywnego `replaces labwc`,
  session file, GPL-2 źródła publiczne.
- **B4 (niskie):** usługa wskazuje starą nazwę — wrapper `/usr/bin/fern-wm`.

## 3. Handoff setup → sesja bez reboota
- **C1 (wysokie):** race tty1/DRM. Setup jako `Type=oneshot` (start = proces
  zakończony), SDDM `After=firstboot-setup.service`, wrapper zwalnia VT.
  Przetestować 10× i z `kill -9`.
- **C2 (wysokie):** autologin przed utworzeniem usera. Sztywna kolejność:
  `useradd` → `getent passwd` → SDDM config → marker (tmp+rename+fsync) →
  exit; kroki idempotentne.
- **C3 (wysokie):** `-Syu` w setupie podmienia działającego trinita/jądro.
  Albo exec SDDM bezpośrednio, albo wykluczyć `trinit*`+kernel z pierwszego
  `-Syu`; sesję startować po aktualizacji.
- **C4 (średnie):** marker nieatomowy / setup nieidempotentny.
- **C5 (średnie):** brak sieci na 1. boocie. Setup działa offline; handoff
  do pulpitu nigdy nie zależy od sieci.
- **C6 (średnie):** dwa greeterzy na tty1 — setup wymusza dokładnie jeden.
- **C7 (średnie):** równoległe pacman/paru (db.lck) — serializować.

## 4. Instalator v2: dane
- **D1 (krytyczne):** pomylony dysk. Wykrywanie live medium przez
  `/run/archiso/bootmnt` → `/sys/block`/PKNAME, wykluczyć loop/ram/dm/zram,
  pokazać MODEL/SERIAL/SIZE, potwierdzenie wpisaniem nazwy dysku.
  Test: dysk-ofiara z danymi nietknięty.
- **D2 (krytyczne):** bootloader pada po mkfs, a instalator rebootuje.
  Bramka verify przed rebootem: `grub.cfg` z `init=/usr/bin/trinit` +
  `rootflags=subvol=@`, `efibootmgr`, pliki ESP; błąd = bez rebootu.
- **D3 (wysokie):** btrfs+quota. Włączyć quota zaraz po mkfs (przed kopią),
  limit ustawić świadomie po instalacji; przy błędzie rescanu `quota disable`
  i ponowić, nie kontynuować w niespójnym stanie. Ustalić, czego dotyczy 20%.
- **D4 (wysokie):** zła mapa subwoluminów/fstab/UUID → emergency shell.
  fstab z `blkid`, walidacja każdego wpisu, `findmnt --verify`,
  `/var/lib/pacman` w `@`.
- **D5 (wysokie):** mkinitcpio bez btrfs/virtio. MODULES z `modules.builtin`,
  hooki udev, weryfikacja `lsinitcpio` przed rebootem.
- **D6 (średnie):** swapfile na btrfs/hibernacja. Domyślnie swap partycja;
  swapfile tylko `chattr +C`, bez kompresji, poza snapshotem.
- **D7 (wysokie):** martwy mirrorlist po wymazaniu. Preflight przed destrukcją.
- **D8 (średnie):** nakładki mountpointów, brak ESP, 512 MiB vs 1 GiB.
- **D9 (średnie):** wznowienie po prądzie. Marker per faza, po restarcie
  zawsze podsumowanie, nie ślepe wznowienie.
- **D10 (średnie):** scriptlety systemd w chroot. Zbierać błędy, mapować
  potrzebne usługi na TOML.

## 5. paru/AUR w setupie
- **E1 (krytyczne):** NIGDY paru/makepkg jako root. Build jako user,
  instalacja `pacman -U`. Bez sudo do systemu.
- **E2 (wysokie):** zaufanie do AUR. Tylko po akcji użytkownika, podgląd
  PKGBUILD/.install/źródeł/sum, bez `--noconfirm` dla AUR, sandbox jeśli możliwy.
- **E3 (wysokie):** paru nie ma w systemie na 1. boocie. Spakować do `[fern]`
  albo odłożyć AUR po setupie.
- **E4 (średnie):** PGP/checksumy bez pomijania.
- **E5 (średnie):** AUR instaluje unity systemd, których Trinit nie uruchomi.

## 6. Wspólne
- **F1 (wysokie):** `-Syu` bez działającej migawki → fail-closed, czytelny
  komunikat, retry; migawka też przed AUR.
- **F2 (średnie):** rollback cofa machine-id/klucze SSH. machine-id przed
  pierwszą migawką; świadoma akceptacja cofania.
- **F3 (niskie):** motyw SDDM w QEMU na std VGA może nie rysować.

## Kolejność wdrożenia
1. Spike seatu dla SDDM (W1–W4), decyzja w `decyzje.md`; greetd fallbackiem.
2. Handoff minimum: oneshot setup + marker + SDDM `After=` + wrapper sesji.
3. Setup: pakiety repo i update z migawką (obsłużyć trinit/kernel).
4. Instalator v2: btrfs+quota+bootloader+verify, dysk-ofiara nietknięty.
5. AUR/paru na końcu (build jako user, review, `pacman -U`).
6. DE: najpierw branding/konfiguracja stock labwc, fork tylko gdy konieczny.

Każdy etap kończy zielony test QEMU + wpis w `TODO.md`/`decyzje.md`.
