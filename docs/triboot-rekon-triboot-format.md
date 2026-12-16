# Triboot: format wpisów i mechanika (weryfikacja explorera, faza 1)

Źródła: klon `build/triboot-src/systemd` (gałąź `triboot`), `README-triboot.md`, PKGBUILD pakietu `triboot` w `build/triboot-pkg/`.

## 1. Format — zgodność 1:1 ze systemd-bootem

Klucze wpisów `.conf` (`boot_entry_add_type1` w `src/boot/boot.c`): `title`, `linux`, `initrd`, `options`, `devicetree`, `architecture`, `sort-key`, `profile`, `version`, `machine-id`.

Klucze `loader.conf` (`config_defaults_load_from_file`): `timeout`, `default`, `preferred`, `editor`, `auto-entries`, `auto-firmware`, `auto-poweroff`, `auto-reboot`, `beep`, `reboot-on-error`, `secure-boot-enroll*`, `console-mode`, `log-level`.

Diff gałęzi `triboot` vs upstream: tylko branding (ciągi „systemd-boot” → „triboot” w `boot.c` linie 330, 902, 3415, 3772 oraz `efi-log.c`). **Żadnych zmian parsowania** — te same klucze i logika; stringi `#### LoaderInfo: systemd-boot ####` celowo bez zmian (interoperacyjność).

Uwaga (korekta orchestratora do pkt 3 raportu explorera): twierdzenie „kernel nie musi być na ESP, może być na innej partycji” jest prawdziwe tylko dla partycji FAT widocznych dla firmware UEFI. Firmware **nie czyta btrfs**, więc dla wpisów migawkowych z `--options rootflags=subvol=…` kernel+initramfs muszą fizycznie leżeć na ESP (kopie per migawka) — zgodnie z analizą oracle §3.2. Ścieżki `linux`/`initrd` są **bezwzględne względem korzenia ESP** (np. `/EFI/fern/kernels/<id>/vmlinuz-linux`), nie względem katalogu wpisu: `boot.c:3081` robi `make_file_device_path(entry->device, entry->loader, …)`, a ta funkcja (`device-path-util.c`) dokleja ścieżkę pliku wprost do ścieżki urządzenia ESP, bez żadnego prefiksu ani rozwiązywania względem katalogu wpisu.

## 2. Lokalizacja binarki

- Główna: `EFI/fern/tribootx64.efi` na ESP; konfiguracja **`ESP/loader/loader.conf`**, wpisy **`ESP/loader/entries/*.conf`**. Potwierdzone empirycznie bootem z dysku (2026-12-16): Triboot czyta `\loader\loader.conf` i `\loader\entries\` z korzenia ESP (`boot.c:1664`, `:1758`), niezależnie od katalogu binarki. `README-triboot.md` podaje `EFI/fern/loader/` — to błędne; fern-snap pisał wpisy do `EFI/fern/entries/`, co Triboot ignorował (poprawiane).
- Fallback: `\EFI\BOOT\BOOTX64.EFI`.
- Wpis NVRAM: `efibootmgr -c -d /dev/<esp> -p 1 -L Fern -l '\EFI\fern\tribootx64.efi'`.
- Pakiet `[fern]` instaluje binarkę do `/usr/share/triboot/tribootx64.efi` (PKGBUILD linia 30); na ESP kopiuje ją instalator/narzędzie migawkowe.

## 3. Kernel a btrfs

- Bootloader ładuje pliki wyłącznie przez UEFI Simple File System — partycja btrfs nie ma sterownika w typowym firmware, więc kernel z subwoluminu migawki **nie** jest osiągalny dla Triboota (w przeciwieństwie do GRUB-a, który czyta btrfs sam).
- `root=UUID=…` i `rootflags=subvol=…` w `options` są przekazywane do jądra bez zmian — boot migawki wymaga kopii kernela+initramfs na ESP per migawka (atomowo z utworzeniem migawki, wpis bootloadera jako ostatni krok „commit”).

## 4. Nazwy plików

Pakiet: `/usr/share/triboot/tribootx64.efi`; na ESP: `EFI/fern/tribootx64.efi` (+ fallback `EFI/BOOT/BOOTX64.EFI`). Jedna stała nazwa binarki, bez wariantów wersyjnych.

## 5. Ograniczenia

- Brak jawnego limitu liczby wpisów (sortowanie przez `boot_entry_compare`: profile/sort-key); praktyczny limit to pamięć UEFI i zmienne NVRAM.
- Domyślny wpis: `default`/`preferred` w `loader.conf` oraz zmienne EFI `LoaderEntryDefault`/`LoaderEntryPreferred`.
- `timeout` w `loader.conf` (domyślnie 3 s wg README); mechanizm `tries` istnieje w strukturze wpisu (`boot_entry_parse_tries`).
- Ścieżki w wpisach bezwzględne względem korzenia ESP; kernel z dowolnego katalogu ESP możliwy (np. `/EFI/fern/kernels/<id>/vmlinuz-linux`).
- `rootflags=subvol=` przekazywane przez `options` bez zmian — jądro samo montuje wybrany subwolumin.
