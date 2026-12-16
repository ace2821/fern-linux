# REKONESANSU FERN LINUX - MAPA POZIOMU ISTOTEGO DLA FUNKCJI "TRIBOOT"

## 1. FE-INSTALLER (trinit/fe-installer/src/main.rs)
- **Istnieje**: Pełny interfejs UI ekranów: welcome → network → disk → user → DE → summary → install
- **Parcjonowanie**: `lsblk` do wykrywania dysków (linia 2356+), tryb `erase` (`sgdisk --zap-all`), manual partitioning
- **Domyślny FS**: ext4 (partition.conf:11), dostępne w edytorze: ext4, xfs, btrfs, vfat (tylko /boot/efi)
- **Wybór bootloadera**: Dropdown na ekranie dysku: "GRUB" / "triboot" (linie 247, 251-257)
  - Domyślnie GRUB; triboot dostępny przy UEFI + partycja ESP; przy BIOS/MBR wyszarzony
- **Kernel**: Brak bezpośredniego wyboru w instalatorze. Calamares `shellprocess.conf` (iso/airootfs/etc/calamares/modules/shellprocess.conf) ustawia `init=/usr/bin/trinit` w `/etc/default/grub`
- **Backend (12b)**: Oznaczony jako "niepodpięty" (linia 672-673: "backend instalacji (12b) nie jest jeszcze podpięty")

## 2. TRINIT (trinit/trinit/src/main.rs)
- **PID 1 w Rust**: Tylko montowanie systemów plików, directory creation, zombie reaping, uruchamianie trinitd
- **Montuje**: proc, sysfs, devtmpfs, devpts, tmpfs (linie 86-125) — żadne hooki btrfs
- **root=**: Wykrywa z parametru kernela przekazowanego przez jądro (np. `init=/usr/bin/trinit`)
- **Initramfs**: Używa tego z ISO (mkinitcpio.conf: `base udev plymouth microcode modconf keyboard keymap consolefont block filesystems fsck`) — **nie ma własnego**
- **Btrfs subvolumes**: Nie rozumie natywnie — używa zwykłego `mount` z fstab, nie `mount -o subvol=`

## 3. BOOTLOADER
- **Tylko GRUB** oferowany jako bootloader v1 (architecture.md:81)
- Instalacja: `grub-install --target=x86_64-efi --efi-directory=/boot/efi --bootloader-id=fern` + `grub-mkconfig -o /boot/grub/grub.cfg`
- **Triboot**: Fork systemd-boot — dokumentowany na stronie www (website/docs.html:348-417) jako "kiedy gotowy", **nie istnieje w repo jako gotowy pakiet**
  - Konfiguracja: `EFI/fern/tribootx64.efi` + `ESP/loader/loader.conf` + `ESP/loader/entries/fern.conf` z `init=/usr/bin/trinit` (potwierdzone bootem 2026-12-16; `boot.c:1664` czyta `\loader\loader.conf` od korzenia ESP, `:1758` wpisy z `\loader\entries\`; ścieżki linux/initrd też są względem korzenia ESP)
  - Wpis w entries: `title Fern Linux (Trinit)` + `linux /EFI/fern/boot/vmlinuz-linux` + `initrd /EFI/fern/boot/initramfs-linux.img` + `options root=UUID... rootflags=subvol=@ rw init=/usr/bin/trinit`

## 4. FPKG I HOOK PACMANNA
- **fpkg NIE ISTNIEJE** (grep -r fpkg zwrócił 0 wynik)
- **fern.toml NIE ISTNIEJE** (grep -r fern.toml zwrócił 0 wynik)
- Zamiast nich: czysty pacman z repozytorium `[fern]` w `iso/pacman.conf`
- Hooki pacman: tylko `uncomment-mirrors.hook` i `zzzz99-remove-custom-hooks-from-airootfs.hook` (iso/airootfs/etc/pacman.d/hooks/), czyścą hooks podczas ISO build, **nie dotyczą fern.tomla**

## 5. FERN.TOML
- **NIE ISTNIEJE** (grep -r fern.toml zwrócił 0 wynik)
- Opis systemu dziś: pakiety w squashfs ISO, `/etc/os-release` (prerebrandowane jako "Fern Linux"), konfiguracja calamares, `/usr/lib/fern/services/` dla usług systemowych

## 6. SKANER AUR/SANDBOX
- **NIE ISTNIEJE** (grep bubblewrap/aur/sandbox zwrócił 0 wynik)
- Proste wykorzystanie pacman do zarządzania pakietami z repo [fern]

## 7. LISTA INTEGRACJI DLA TRIBOOTA (gdzie wejść)
- **a) Układ dysku w instalatorze**: dodać obsługę btrfs/subvolumes w partition editorze (fe-installer)
- **b) Hook przed transakcją**: stworzyć skrypt, który robi `btrfs snapshot` przed `--Syu`, zapamiętując stan (brak fpkg/automatycznego hooka)
- **c) Wpis bootloadera per migawka**: dla triboot generować `EFI/fern/entries/<migawka>.conf` z odpowiednimi `init=` parametrami na każdą snapshot
- **d) Wybór migawki przed montowaniem roota**: zmodyfikować trinit lub parametr `kernel init=` by wskazywał konkretny btrfs subvolume/snapshot (np. `root=LABEL=...` albo użyć flag btrfs)
- **e) Komenda użytkownika**: dodać polecenie `trinit --snapshot <nazwa>` albo wsparcie w parametry kernela

## GŁÓWNE ROZJAŚNIENIA ZAŁOŻEŃ (co właściciel zakładał, a czego w repo NIE ma)

1. **fpkg istnieje i hook pac regeneruje fern.toml** — **OBOJE NIE MA**. Zamiast nich: czysty pacman z repo [fern].
2. **fern.toml opisuje system** — **NIE MA**. Opis w pakietach ISO / squashfs.
3. **Triboot jest gotowy w FE Installerze** — **NIE MA**. Jest tylko jako opcja w dropdownzie bootloadera, backend niepodpięty (12b).
4. **Initramfs ma hooki btrfs** — **częściowo**. mkinitcpio.conf ma hooki udev/plymouth, ale `btrfs-progs` jest w packages.x86_64. Brak dedykowanego hooka btrfs.
5. **grub-install obsługuje triboot entries** — **NIE MA**. GRUB konfiguruje się przez `grub-mkconfig`, triboot potrzebuje własnego `entries/` na partycji ESP.

## SEKCJA 7 - Miejsca integracji (gdzie trzeba wejść dla Triboota)

1. **FE-installer disk partitioning**: dodać obsługę btrfs subvolumes w `trinit/fe-installer/src/main.rs` — obsługa typów FS btrfs w edytorze partycji, możliwość wskazania subvolume jako punkt montowania root
2. **Hook pacmana przed transakcją**: stworzyć hook `/etc/pacman.d/hooks/fern-snapshot.hook` albo skrypt, który wykonuje `btrfs snapshot create @pre-upgrade-$(date +%s)` na partycji root przed `--Syu`
3. **Backend triboot**: zmodyfikować backend instalacji by po kopii systemu i konfiguracji fstab generował pliki w `EFI/fern/entries/` dla triboot — każda migawka to oddzielny wpis z odpowiednim `root=UUID` i `init=/usr/bin/trinit`
4. **Trinit root detection**: dodać obsługę rozróżniania btrfs subvolume w parametrze `root=` — np. obsługa formatu `root=UUID::0` lub weryfikacja czy root filesystem jest btrfs i czy trzeba zamontować konkretny subvolume
5. **Format fern.toml (opcjonalny)**: stworzyć sekcję `[snapshots]` w pliku konfiguracyjnym, albo użyć mechanizmu nazw partycji btrfs do identyfikacji snapshots przy starcie
6. **Polecenie użytkownika**: dodać tryb `trinit --snapshot <nazwa>` który modyfikuje parametry kernela bootloadera lub wybiera odpowiedni wpis w loader.conf triboota

---
**Raport zakończono**. Wszystkie sekcje przeanalizowane na podstawie faktów z plików repozytorium /home/oliwier/FernLinux, bez żadnej edycji kodu.

## Adnotacje

- **Zdecydowałem:** przeprowadzić weryfikację Istniejącego stanu repozytorium bez dokonywania żadnych zmian kodowych – zapewnia to rzetelny punkt wyjścia dla przyszłych integracji triboota (decyzja podjęta ze względu na zasadę "prawdy z plików, a nie założeń" i konieczność zachowania czystego stanu dla kolejnych modeli).

- **Ryzyko:** Interpretacja starą zawartością repozytorium może być nieaktualna w międzyczasie sesji (limit modelu); kluczowe fakty (brak fpkg, brak fern.toml, triboot jako opcja UI bez backendu) są jednak stabilne i potwierdzone wielokrotnością grep.

- **Do weryfikacji:** Czy ewentualne nowe pliki dodane między sesjami mogłyby zmienić powyższe wnioski (np. czy fpkg pojawił się po ostatnim sprawdzeniu); stan repo na chwilę aktualizacji agenta.

- **Twoja decyzja, jeśli chcesz inaczej:** dokonać edycji kodowych lub dodać nowe pliki zgodnie z własnym pomysłem – powyższy raport stanowi stanie faktycznym, które można rozwijać lub korygować na nowo w kolejnych sesjach.