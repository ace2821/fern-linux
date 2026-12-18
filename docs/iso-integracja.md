# ISO live: integracja FE Installera (etap 12, ostatni krok przed budową)

Stan na 2026-12-18. Ten dokument opisuje **co jest wpięte w profil ISO**
(`iso/`) i **co zostaje do sprawdzenia po pierwszym boocie**. Architektura
samego instalatora: `docs/fe-installer-architektura.md`, UI:
`docs/fe-installer-ui.md`.

## 1. Łańcuch bootu live (po integracji)

```
GRUB/systemd-boot -> initramfs archiso -> init=/usr/bin/trinit (PID 1!)
  trinit (system) startuje usługi z /usr/lib/fern/services:
    udev, udev-trigger, drm-modules, seatd, dbus, network-manager,
    getty-tty1 (tty1: autologin live)   <- wejście do sesji
    getty-tty2 (tty2: autologin root)   <- shell ratunkowy
    getty (ttyS0), greetd* , ...
  getty-tty1 -> login live -> /home/live/.bash_profile:
    czeka na /dev/dri/card0 + /dev/input/by-path + /run/seatd.sock
    exec trinit --user
  trinit --user (live) -> fe-installer.toml:
    /usr/local/bin/fe-kiosk: pętla nadzorcy `cage -s -- fe-kiosk --inner`
    cage (live, seatd) -> sudo -n env WAYLAND_DISPLAY=... fe-installer (ROOT)
```

`*` greetd ma guard `[ -d /run/archiso ] && exit 0` w `ExecStart`:
w live **nie** startuje (tty1 należy do kiosku), a w zainstalowanym systemie
(run/archiso nie istnieje) jest normalnym ekranem logowania. Trinit 0.1
ignoruje `Condition*`, więc guard jest w poleceniu, nie w `[Unit]`.

## 2. Co jest wpięte

| Element | Plik | Uwagi |
|---|---|---|
| Kiosk Cage + FE | `services/user/fe-installer.toml` + `iso/airootfs/usr/local/bin/fe-kiosk` | pętla nadzorcy + `Restart=always`; Cage jako live, FE jako root przez `sudo -n` (backend partycjonuje dysk); `LIBSEAT_BACKEND=seatd`, `WLR_RENDERER_ALLOW_SOFTWARE=1` |
| Autologin tty1 | `iso/airootfs/root/customize_airootfs.sh` (nadpisuje `getty-tty1.toml`) | tylko live: guard `/run/archiso` |
| Shell ratunkowy tty2 | jw. (`getty-tty2.toml`) | autologin root, tylko live |
| Konto live | jw. | grupy `seat,video,input,audio,wheel` (+`render`, jeśli istnieje); `sudo` NOPASSWD tylko live |
| Sesja instalatora | `fe-kiosk` + `.bash_profile` | Cage jako live; `sudo -n env ... fe-installer` = root, bo backend partycjonuje dysk; pipewire zostaje usługą live |
| `/etc/fern.toml` | pakiet `fern-snap` (scriptlet `.INSTALL`) | domyślny plik tylko gdy brak; trafia do squashfs i na cel |
| Repo `[fern]` | `iso/pacman.conf` | przed `[core]`, `Optional TrustAll` (v0.1) |
| Quota btrfs | `btrfs-progs` + backend `btrfs quota enable` | po instalacji backend weryfikuje `btrfs qgroup show`; rescan robi jądro w tle (§4) |
| Calamares | **usunięty** | brak rozpakowywania pakietu, brak autostartu, brak configów; zależności Qt/kpmcore usunięte z `packages.x86_64` |

## 3. Pakiety (packages.x86_64)

Pakiety `[fern]`: `fe-installer` (był już w profilu), `triboot`
(`/usr/share/triboot/tribootx64.efi`), `fern-snap` (`/etc/fern.toml`, `fpkg`,
hook alpm).

Usunięte jako wyłącznie calamaresowe: `kcoreaddons`, `kpmcore`,
`libpwquality`, `qt6-declarative`, `qt6-svg`, `yaml-cpp`.

Każda binarka wołana przez backend (`trinit/fe-installer/src/*.rs`) ma
dostawcę w rozwiązanej transakcji ISO (sprawdzone przez bazy plików
core/extra + `fern.files`):

| binarki | dostawca |
|---|---|
| `wipefs mount umount blkid lsblk partx sfdisk hwclock kill agetty` | `util-linux` (base) |
| `chroot sync env` | `coreutils` (base) |
| `unsquashfs` | `squashfs-tools` |
| `mkinitcpio` | `mkinitcpio` |
| `mkfs.vfat` | `dosfstools` |
| `mkfs.btrfs btrfs` | `btrfs-progs` |
| `sgdisk` | `gptfdisk` |
| `grub-install grub-mkconfig` | `grub` |
| `efibootmgr` | `efibootmgr` |
| `pacman pacman-key` | `pacman` (base) |
| `nmcli`, `NetworkManager` | `networkmanager` |
| `locale-gen` | `glibc` (base) |
| `useradd passwd chpasswd userdel groupdel` | `shadow` (base) |
| `udevadm`, `systemd-udevd` | `systemd` (base) |
| `partprobe` | `parted` |
| `reboot` | `systemd-sysvcompat` (base) |
| `sudo` | `sudo` |
| `seatd`, `cage`, `greetd`, `dbus-daemon`, `modprobe`, `pgrep` | `seatd`, `cage`, `greetd`, `dbus`, `kmod`, `procps-ng` |
| `fe-installer`, `fern-snap`, `fpkg`, `tribootx64.efi`, `trinit`, `trinitd` | `[fern]` |

`arch-install-scripts` zostaje jako narzędzie live (m.in. `arch-chroot` do
naprawy z tty2) — FE go nie woła (`chroot` jest z coreutils).

## 4. Co zostaje do zrobienia po pierwszym boocie (QEMU)

1. **Cage startuje**: `scripts/qemu/run-iso.sh` + zrzut ekranu
   (`console_probe.py --iso --screenshot`) pokazuje ekran języka FE.
2. **FE ma roota**: `ps -o user=,pid= -C fe-installer` w tty2 pokazuje
   `root`; preflight przechodzi (bez „brak wymaganego narzędzia”
   i bez EPERM przy `sgdisk`/`mount`).
3. **FE widzi squashfs**: sonda/probing pokazuje
   `/run/archiso/bootmnt/fern/x86_64/airootfs.sfs` jako obecne.
4. **FE widzi dyski**: lista pokazuje `install.img` (dysk-ofiara) i **nie**
   pokazuje nośnika ISO ani dysku z `/run/archiso/bootmnt`.
5. **Sieć**: ekran sieci listuje interfejsy `nmcli` (NetworkManager z live);
   Wi-Fi wymaga karty w QEMU (opcjonalne w `run-iso.sh`).
6. **tty2**: `Ctrl+Alt+F2` daje root shell, `Ctrl+Alt+F1` wraca do Cage.
7. **Nadzorca**: `pkill -x fe-installer` → FE wraca po ~1 s.
8. **Pełny przebieg instalacji** na `build/vm/install.img` (GRUB i Triboot),
   potem boot z dysku: greetd/tuigreet, **bez** autologinu root na tty2
   (guard `/run/archiso`) i **bez** użytkownika `live`.
9. **/etc/fern.toml** jest w live i na celu; `btrfs qgroup show /` na celu
   działa (quota). Jeśli qgroup jest pusty: `btrfs quota rescan -w /`.
10. **Rozmiar ISO** ≤ 2,7 GB (skrypt build-iso sprawdza po zbudowaniu).
11. **Triboot**: backend tworzy ESP 512 MiB (`partitioning.rs`), a
    `docs/decyzje.md` (2026-12-16) ustala 1 GiB dla nowych instalacji z
    Tribootem (kopie kernela per migawka). Do decyzji po pierwszym boocie:
    podnieść `ESP_SIZE_MIB` w fe-installerze albo zmienić decyzję.

Znane ryzyka (nie blokują integracji):

- `fern-snap` hook alpm jest `Target = *` + fail-closed: w live (`/` to
  overlay, nie btrfs) duża transakcja pacmana w tty2 może zostać przerwana;
  podczas instalacji domyślnego profilu (labwc/terminal) pacman DE nie jest
  wołany, więc nie dotyczy to ścieżki ISO.
- `pacman -Syu` na zainstalowanym systemie z DE innym niż wbudowane uruchomi
  hook migawki w chroocie celu — sprawdzić przy 12d.
- `packaging/fe-installer/PKGBUILD` deklaruje tylko `gtk4` i `networkmanager`;
  narzędzia backendu (sgdisk, btrfs-progs, dosfstools, grub, efibootmgr,
  squashfs-tools, mkinitcpio, …) dostarcza ISO. Docelowo przenieść je do
  `depends` pakietu i opublikować nową wersję.
- Wiszący symlink `hv_fcopy_daemon.service` w airootfs (archiso, pakiet
  `hyperv` dostarcza `hv_fcopy_uio_daemon`) — sprzed tej zmiany, nieszkodliwy
  przy Trinicie jako PID 1.

## 5. Komendy

Budowa ISO (do wykonania przez właściciela; wymaga `sudo`):

```bash
cd /home/oliwier/FernLinux
./scripts/qemu/build-iso.sh        # mkarchiso + limit 2,7 GB
```

Uruchomienie w QEMU:

```bash
./scripts/qemu/run-iso.sh          # grafika egl-headless, serial do build/vm
python3 scripts/qemu/console_probe.py --iso --screenshot build/vm/iso-fe.png \
    "sleep 20; pgrep -a cage; pgrep -a fe-installer"
```

## 6. Walidacja bez budowania (2026-12-18, wykonana)

- `trinit-parse` na wszystkich `services/**/*.toml` (w tym `greetd` i
  `fe-installer`) — bez błędów (tylko znane ostrzeżenia o `Type=dbus`).
- `bash -n iso/airootfs/root/customize_airootfs.sh` i
  `iso/airootfs/usr/local/bin/fe-kiosk`.
- Wszystkie 160 pozycji `packages.x86_64` istnieje w core/extra/multilib
  (`pacman -Si`) albo w `[fern]` (`pacman -Si` na pobranej `fern.db` z tymczasowym
  configiem): `fe-installer 0.1.0-11`, `triboot 263rc3-1`,
  `fern-snap 0.1.0-3`, `trinit 0.1.0-2`.
- Pełna transakcja pacmana dla `packages.x86_64` rozwiązuje się do 659 pakietów.
- Każda binarka backendu i usług ma dostawcę w tej transakcji (§3).
- Ścieżki `file_permissions` z `profiledef.sh` istnieją w `iso/airootfs`.
- Symlinki airootfs: cel `resolv.conf` jest runtime'owy (systemd-resolved),
  `hv_fcopy_daemon.service` to istniejąca wcześniej wadliwa symlinka archiso;
  reszta OK.
- Limitu rozmiaru nie da się zmierzyć bez budowy; poprzednie ISO 1,69 GB przy
  limicie 2,7 GB, a zmiany raczej zmniejszają obraz (Calamares + Qt out,
  triboot/fern-snap ~1 MB in).

## 7. Weryfikacja w QEMU (2026-12-18, wykonana)

ISO `build/vm/fern-linux-2026.12.18-x86_64.iso`, 1 625 948 160 B (1,6 GiB),
pakiety w live: `fe-installer 0.1.0-13`, `trinit 0.1.0-3`.

- **Cage + FE**: `cage -s -- /usr/local/bin/fe-kiosk --inner`,
  `fe-installer` jako root; jedno wyjście DRM (`card0-Virtual-1`,
  bez `vkms`).
- **Brak ucięcia UI przy 1280x800**: pełne okno, wszystkie przyciski języka
  oraz „Pomoc/Przejrzyj/Wstecz/Dalej" (`build/vm/iso-fe-final.png`).
- **Squashfs / dysk-ofiara**: FE widzi `/run/archiso/bootmnt/fern/x86_64/airootfs.sfs`,
  nośnik jako `sr0`, dysk-ofiarę jako `vda` (bez `fd0`).
- **Sieć**: `nmcli` listuje `ens3` connected; „Źródła pakietów" bez ✗.
- **tty2**: root shell; **restart FE**: `pkill -x fe-installer` → nadzorca
  przywraca kiosk po ~4 s.
- **Instalacja CLI** na pusty obraz 20 GiB: GRUB (profil terminal i labwc)
  oraz Triboot (labwc) — 7/7 kroków, boot przez OVMF do greetd/tuigreet,
  bez usera `live`, root zablokowany, `/etc/fern.toml` i qgroup na celu OK;
  ESP 1 GiB dla Triboota, 512 MiB dla GRUB.
- **Nadpisania `/etc/fern/services`**: zweryfikowane w live drugim `trinitd`
  z `--override-dir` → wersja z `/etc` wygrywa w całości.
- **Poweroff**: `trictl poweroff` kończy QEMU kodem 0.

Pozostało: pełny przebieg instalacji klikany przez GUI (sendkey) oraz test
Wi-Fi na maszynie z kartą.
