# Instalator v2 (archinstall-style) + pierwszy boot setup (2026-12-19)

## Cel
Przebudować FE Installer na wzór archinstall, ale bez wyboru użytkownika, DE,
login managera i pakietów aplikacji. Po instalacji reboot. Przy pierwszym
boocie GUI setup: konto, logowanie, pakiety, aktualizacja, wejście do pulpitu
bez reboota.

## Zakres instalatora (z archinstall)
Przenosimy moduły wybrane przez właściciela:
1. **Dysk / partycje / FS** (btrfs z subwoluminami Fern, ESP, mountowanie, quota).
2. **Locale + klawiatura** (pełna lista języków: europejskie + zh, hi, ar, bn, ja;
   wybór layoutu klawiatury).
3. **Strefa czasowa**.
4. **Mirrorlist** (wybór serwerów, np. reflector).
5. **Swap** (swap partycja/plik/zram).
6. **Kernel + bootloader** (GRUB lub Triboot).
7. **Sieć + hostname** (WiFi/ethernet).
8. **Pakiety bazowe** (base, linux-firmware…).

## Czego instalator NIE robi (świadomie)
- Nie tworzy użytkownika.
- Nie wybiera DE ani login managera.
- Nie instaluje pakietów aplikacji; instaluje tylko warstwę sprzętową/usług:
  WiFi, Bluetooth, PipeWire i niezbędne zależności.
- Nie robi konfiguracji pulpitu.

## Flow instalatora
język → klawiatura → strefa → sieć → dysk → mirrorlist → kernel/bootloader →
swap → podsumowanie → instalacja → **reboot**

## Flow pierwszego bootu (GUI setup zamiast greetera)
SDDM jest docelowym greeterem, ale przy PIERWSZYM boocie startuje setup (tty1),
potem SDDM/pulpit bez reboota.

Setup:
1. **Konto użytkownika** (login, hasło, hasło roota).
2. **Wybór logowania** (SDDM domyślnie / autologin / prompt).
3. **Wybór aplikacji i instalacja** — wyszukiwarka wszystkich pakietów pacman
   i AUR (`paru`), kilka preinstalowanych pozycji.
4. **Aktualizacja systemu** — pełny `-Syu` **z migawką Triboot przed**.
5. **Wejście do pulpitu** bez restartu (handoff do sesji).

## Znane błędy do zamknięcia po drodze
- DNS w chrootcie i końcowe odmontowanie celu: naprawione w źródłach
  (`fe-installer 0.1.0-16`, publikacja czeka na keyring).
- SDDM pod Trinit bez systemd-logind: ryzyko (patrz AGENTS.md pułapka 8) —
  wymaga sprawdzenia w QEMU (seatd/elogind).
- `@home`/subwoluminy: kanoniczna usługa `mount-fstab` w `services/system/`.

## Kamienie milowe
1. **Rekonesans archinstall** (dokładna lista modułów i ekranów) + decyzje.
2. **Instalator v2**: ekrany konfiguracji systemu, instalacja base + sprzęt,
   reboot (bez usera/DE).
3. **Setup pierwszego bootu**: konto, logowanie, pakiety (pacman + paru), update
   z migawką, handoff do sesji.
4. **Test QEMU**: instalacja → reboot → setup → pulpit bez reboota.
5. Integracja z ISO i dokumentacją.

## Zasady
- Komendy i ich nazwy konsultujemy z właścicielem przed zmianą.
- Cała logika instalacji w Rust; skrypty pomocnicze minimalne.
- Domyślnie btrfs + subwoluminy Fern + quota; ESP 1 GiB dla Triboota, 512 MiB dla GRUB.
