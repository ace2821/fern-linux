# FE Installer — architektura

> Aktualizacja z 1 stycznia 2027. W graficznym FE plan zawiera
> `user: None`. Po weryfikacji celu zapisujemy wyłącznie nazwę środowiska
> w `/var/lib/fern/desktop`. Konto, logowanie i aplikacje dodatkowe
> konfiguruje `fern-setup` podczas pierwszego uruchomienia. Poniższe opisy
> tworzenia konta w FE dotyczą teraz ścieżki CLI.


## 0. Punkt wyjścia i zastrzeżenia

- ISO live (po integracji 2026-12-18): archiso z `init=/usr/bin/trinit` (Trinit jest PID 1 także w live), `getty-tty1` autologin `live` → `.bash_profile` czeka na coldplug udev + `seatd` → `trinit --user` → Cage + FE Installer (FE jako root przez `sudo -n`); `getty-tty2` = shell ratunkowy root; greetd ma guard `/run/archiso` i w live nie startuje. Szczegóły: `docs/iso-integracja.md`.
- FE Installer **nie istnieje w repo** — to zielone pole. Specyfikacją zastępczą dla backendu są folie Calamaresa: `iso/airootfs/etc/calamares/modules/{settings,partition,users,unpackfs,shellprocess,bootloader}.conf`.
- **Kolizja numeracji:** `PLAN.md:385-394` rezerwuje etap 12+ na aktywację gniazdami/timery itd. Podetapy FE oznaczamy 12a–12f zgodnie z poleceniem właściciela, ale PLAN/TODO trzeba przy okazji poprawić, inaczej dwie różne rzeczy będą nazywać się „12”.
- **Triboot nie jest gotowy** (osobny agent; w repo go nie ma) — architektura przewiduje go jako bramkę backendu odkładalną w czasie, nie jako stub w UI.

## 1. Pipeline instalacji i warstwy

### 1.1. Werdykt o komunikacji GUI ↔ backend

Opcje: (a) monolit root, (b) osobny daemon uprzywilejowany + IPC.

**Rekomendacja v1: monolit jako JEDEN proces `fe-installer` z twardą granicą wewnętrzną, każdy krok destrukcyjny jako osobny proces-podrzędny.** Uzasadnienie: instalator i tak działa jako root w live (precedens: Calamares przez `sudo env` w `autostart-live:7`), więc daemon uprzywilejowany nie kupuje bezpieczeństwa — GUI-root i tak może wykonać dowolny syscall; IPC dodałby protokół, autoryzację socketu (wzór: SO_PEERCRED w `trictl`, `PLAN.md:178-181`) i drugi proces do debugowania, nie zmniejszając ryzyka. Prawdziwą korzyścią podziału jest przeżywalność GUI po crashu — tę osiągamy taniej: (i) fazy wykonania to procesy zewnętrzne (`sgdisk`, `mkfs.*`, `unsquashfs`, `pacman`, `mkinitcpio`, `grub-install`), (ii) journal stanu instalacji na dysku, (iii) skrypt-nadzorca restartujący GUI, (iv) backend pisze wyniki faz do pliku-planu, GUI tylko go czyta. Interfejs backendu projektujemy tak, aby dało się go później wyciąć do osobnego procesu bez przepisywania faz.

Granica odpowiedzialności (żaden typ GTK nie przekracza granicy):

| Warstwa | Odpowiedzialność | Czego NIE robi |
|---|---|---|
| **Frontend GTK4** (tylko wątek główny GTK) | ekrany: język → sieć → dysk → użytkownik → DE → podsumowanie-dosłownie → postęp; walidacja formularzy (hasło=powtórzone, nazwa usera); tłumaczenia UI; przyciski destrukcyjne | nie woła `parted/mkfs/pacman`, nie trzyma sekretów poza polem hasła |
| **Model planu** (`InstallPlan`, czyste dane Rust) | dysk-docelowy, układ partycji, user, DE-profil, bootloader, język; serializacja do `/run/fe-installer/plan.toml` | nie zależy od GTK ani `std::process` |
| **Backend / executor** (wątek roboczy, kanał `mpsc` → GUI) | preflight, partycjonowanie, kopiowanie squashfs, czyszczenie śladów live, chroot pacman/mkinitcpio, fstab, bootloader, fsync, journal | nie rysuje UI; każdy krok = proces podrzędny z pipowanym stdout/stderr, timeoutem, anulowaniem (kill grupy procesów) |
| **Nadzorca uruchomienia** (skrypt shell w autostarcie live) | czeka na `/dev/input/by-path` + `/dev/dri/card0`, startuje Cage+FE, restartuje FE po crashu GUI (limit N, potem shell tty2) | nie jest częścią binarki |

Postęp: backend emituje zdarzenia `FazaStart/Krok/Log(i)/PostępBajtów/Ukończono/Błąd(kod)`; GUI mapuje je na pasek i rozwijany log. Log zapisywany równolegle do `/var/log/fe-installer.log` **w live** oraz — po zamontowaniu celu — kopia na cel `/var/log/fern-install.log` (diagnostyka po fakcie).

### 1.2. Pipeline krok po kroku

0. **Start live (przed GUI):** pętla coldplug jak w `customize_airootfs.sh:71-75` (by-path + dri), potem Cage. Bez tego labwc/Cage wstają bez inputu/GPU i wyczerpują limity restartów (pułapka 23/28 w `AGENTS.md`).
1. **Język UI** (PL/EN/DE/ES/RU/TR) + na tej podstawie layout klawiatury sesji instalatora. Uwaga: tłumaczenia RU/TR wymagają fontów z odpowiednimi krojami — DejaVu daje radę, ale trzeba to pokazać na zrzucie QEMU, nie zakładać.
2. **Sieć:** backend sprawdza gotowość NM po nazwie na busie (`org.freedesktop.NetworkManager`, wzór `services/system/network-manager.toml:14-17`); ekran pokazuje urządzenia z `nmcli` (backend woła `nmcli -t -f DEVICE,STATE,CONNECTION device status`, parsuje TSV — nigdy nie zgaduje stanu z GUI). Przycisk „Dalej” odblokowany zawsze, ale na podsumowaniu twardy warunek (§3).
3. **Dysk:** wykaz dysków (§2) → tryb *Wymaż* lub *Edytor* → układ w `InstallPlan`. **Tu nie ma jeszcze żadnych zapisów na dysk.**
4. **Użytkownik:** login (walidacja `^[a-z_][a-z0-9_-]*$`, odrzuca `root` jak `users.conf:257`), hasło dowolne (polityka właściciela, `users.conf:166-217`: bez pwquality, bez minimum), hostname domyślnie `fern-linux` (`users.conf:305`, `shellprocess.conf:8`).
5. **DE/WM:** profile z tabeli backendu (§4, ryzyko 3). Domyślnie labwc (już w squashfs).
6. **Podsumowanie-dosłownie:** pełna lista `/dev/sdX`, partycje z rozmiarami, user, DE, bootloader, ostrzeżenie o sieci. Checkbox destrukcyjny + czerwony przycisk „Zainstaluj”. Focus startowy **nie** na przycisku instalacji.
7. **Wykonanie** (§3): partycje → format → montowanie celu → kopia squashfs → czyszczenie śladów live → user/fstab/locale → pacman DE w chroocie → mkinitcpio → bootloader → weryfikacja → odmontowanie+sync.
8. **Auto-reboot** dopiero po weryfikacji bootowalności (§3.3); przy błędzie — ekran z kodem błędu, ścieżką logu i instrukcją tty2.

## 2. Bezpieczeństwo partycjonowania

Live widzi **wszystkie** dyski hosta — to najgroźniejsza powierzchnia całego projektu. Zasady:

1. **Wykrywanie tylko odczytem:** `lsblk -J` + `blkid` (MODEL, SERIAL, SIZE, TRAN, MOUNTpoints). Backend **nigdy nie montuje** cudzych partycji do sondowania (mount rw = ryzyko; mount ro też zapisuje journal na NTFS/ext4). Wykrywanie „innych OS” ograniczamy do odczytu tablicy partycji i typów FS z `blkid` — bez przeglądania zawartości w v1.
2. **Blokady:** odrzuć (i nie pokazuj jako wybieralnych): dysk zawierający nośnik bootujący live (rodzic urządzenia montującego `/run/archiso/bootmnt` — wyliczany przez `/sys/block/<dev>`/PKNAME, **nie** po nazwie `/dev/sdX`), urządzenia loop/ram/dm-*, dyski bezczynne < wymaganego minimum. W QEMU to znaczy: `-cdrom` to nie dysk; `install.img` jest wybieralny, obraz „ofiary” (drugi dysk testowy) musi pozostać nietknięty — to jest test akceptacyjny 12e.
3. **Wymaż:** `sgdisk --zap-all` + `wipefs -a` tylko na wybranym dysku z planu, potem dopiero tworzenie GPT. Odstęp: `sgdisk` tworzy od 1 MiB, wyrównanie 1 MiB.
4. **Sumienie-dosłownie:** podsumowanie pokazuje kanoniczną ścieżkę z `lsblk` (np. `/dev/sda`, 20 GiB, MODEL=QEMU…), nie samą etykietę „Dysk 1”. Przy wymażu checkbox: „Rozumiem: `/dev/sda` zostanie całkowicie wymazany”.
5. **Edytor v1: tylko utwórz/usuń/sformatuj/przypisz punkt montowania.** Bez resize/move (parted move = osobna klasa katastrof). Walidacja: unikalne mountpointy, wymagany `/` i ESP FAT32 ≥512 MiB (`partition.conf:2-6`), brak nakładek, rozmiary ≥ minimum. Domyślnie root=ext4, swap=brak (jak `partition.conf:7-11`) — LUKS/LVM/Btrfs poza v1.
6. **fsync/sync:** po mkfs, po kopii (sync całego drzewa przed pacmanem nie jest potrzebny, ale `fsync` katalogu docelowego + `sync` przed odmontowaniem tak), po zapisie fstab/bootloadera, `sync` przed rebootem. Używamy `syncfs` na mountpoint celu.
7. **Zanik prądu/sieci:** patrz tabela odwracalności w §3.4. Kluczowe: restart FE wykrywa journal + marker na celu i **zawsze wraca do podsumowania** przed kontynuacją destrukcji — nigdy nie wznawia ślepo.

## 3. Chroot docelowy

### 3.1. Układ i kolejność (backend)

Sztywna kolejność, każda faza idempotentna po sprawdzeniu markera w journalu:

1. partycje + mkfs (ESP FAT32 `/boot/efi`, root ext4) → fstab-generowanie odroczone do po mkfs (UUID z `blkid`);
2. montowanie: root→`/mnt/fe`, ESP→`/mnt/fe/boot/efi` (bindy `/proc,/sys,/dev,/run` dopiero do faz chrootowych — pacman w chroocie ich potrzebuje, kopia nie);
3. **kopia squashfs:** źródło `/run/archiso/bootmnt/fern/x86_64/airootfs.sfs` (jak `unpackfs.conf:4`), realizacja `unsquashfs -d /mnt/fe -x <wykluczenia>` z tą samą listą co Calamares (`/home/live/**`, `/root/packages/**`, `/root/fern-files/**`, `/var/cache/pacman/pkg/**`, `unpackfs.conf:7-11`) — **nie** rsync z żywego `/`, bo żywy `/` zawiera tmpfs/overlay i ślady sesji;
4. **czyszczenie śladów live (brak w Calamaresie — luka!):** skasuj usera `live` i `/etc/sudoers.d/live` (NOPASSWD z `customize_airootfs.sh:28`), zrzutuj hasło roota (`root:root` z `customize_airootfs.sh:20` — root docelowy: **zablokowane konto**, sudo tylko z grupy wheel), usuń `/etc/machine-id` (wygeneruje Trinit przy pierwszym boocie przed dbus — pułapka 5), usuń klucze hosta SSH jeśli są, wyczyść `/var/log` poza własnym logiem, usuń `/home/live` (już wykluczony, ale belt-and-suspenders weryfikacja);
5. użytkownik + grupy (kopia `users.conf:37-55`: wheel, **seat**, video, input, audio — seat jest krytyczny dla seatd, pułapka 19), `/etc/hostname`, `/etc/locale.conf` z języka, `/etc/fstab` po UUID;
6. **pacmany DE w chroocie** (§3.2) — tylko gdy DE tego wymaga i sieć żyje (preflight przed fazą 1!);
7. **mkinitcpio** w chroocie (`mkinitcpio -p linux-zen`, timeout 600 jak `shellprocess.conf:11-12`), conf z live: `HOOKS=(base udev plymouth microcode modconf keyboard keymap consolefont block filesystems fsck)` (`iso/airootfs/etc/mkinitcpio.conf:6`). **MODULES:** lista generowana logiką z `scripts/qemu/build-iso.sh:76-91` (kandydaci vs `modules.builtin` jądra celu) — nie wolno kopiować gotowej listy z live w ciemno, choć jądro to samo;
8. **bootloader** (§3.3);
9. weryfikacja, sync, odmontowanie, reboot.

### 3.2. pacman --root vs chroot

**Decyzja: prawdziwy chroot** (bindy proc/sys/dev/run + kopia resolv.conf), nie `pacman --root` — scriptlety pakietów DE (sysusers, tmpfiles-binaria, hooks) zachowują się inaczej w gołym `--root`.

- **resolv.conf:** w live NM pisze go dynamicznie; w celu jest symlink wiszący w pustkę. Przed pacmanem: zapisz **regularny plik** z live `/etc/resolv.conf` do celu. Po instalacji NM nadpisze przy pierwszym połączeniu — celowo.
- **mirrorlist:** kopia z live (archiso `choose-mirror` mógł ją podmienić). Preflight: `pacman -Sy` w chroocie **przed** kasowaniem dysku (faza „sucha” na żywym systemie jest niemożliwa bez celu — dlatego preflight sieci/mirrorów robimy na live: DNS+HTTPS do mirrorów z `mirrorlist`, kod błędu blokuje wymazanie przy DE sieciowym).
- **keyring:** przed pierwszym `pacman -S` w chroocie: `pacman-key --init` + `--populate archlinux` (cel nie ma keyringa z live; `SigLevel=Required DatabaseOptional` globalnie, `iso/pacman.conf:44`). `[fern]` jest **przed** `[core]` (`iso/pacman.conf:80-85`) z `Optional TrustAll` — świadomy kompromis v0.1, zostaje bez zmian w v1, ale odnotowany jako ryzyko.
- **cache:** `--cachedir /mnt/fe/var/cache/pacman/pkg` (dysk celu, nie tmpfs live), retry ×3 z backoffem; częściowe pobrania pacman wznawia sam.
- **scriptlety a `systemctl`:** część pakietów DE w `post_install` woła `systemctl enable` — bez systemd to albo błąd, albo no-op zależny od guarda pakietu. **Żaden DE nie trafia do UI, póki jego instalacja + boot nie przeszły w QEMU** (kryterium 12d). To jest główne ryzyko współpracy z Arch bez zmian w pakietach.

### 3.3. Bootloader

- **GRUB (v1, jedyny oferowany):** w chroocie edytuj `/etc/default/grub` **idempotentnie** (backend przepisuje linię `GRUB_CMDLINE_LINUX_DEFAULT` w całości zamiast `sed` z `shellprocess.conf:9` — sed po dwóch przebiegach doklejałby parametry) → `grub-install --target=x86_64-efi --efi-directory=/boot/efi --bootloader-id=fern` + fallback `bootx64.efi` (jak `bootloader.conf:83`) → `grub-mkconfig -o /boot/grub/grub.cfg`. Weryfikacja przed rebootem: cfg zawiera `init=/usr/bin/trinit` dla wpisu linux, `efibootmgr` pokazuje `fern`. Bez tego verify = **nie rebootuj**, pokaż błąd.
- **Triboot (gdy gotowy):** ten sam krok backendu w innym wariancie: kopia `ESP/EFI/fern/tribootx64.efi`, `loader.conf` (timeout/default), entries z `init=/usr/bin/trinit`, UUID roota z fstabu. Format entries zgodny ze systemd-boot — **do zweryfikowania z agentem triboota przed kodowaniem**, nie zakładać.

### 3.4. Odwracalność / przerywalność

| Faza | Przerwanie (prąd/kill) | Odzysk po restarcie FE |
|---|---|---|
| partycjonowanie/mkfs | dysk wymazany bezpowrotnie | wykryj stan z journalu → wróć do podsumowania |
| kopia squashfs | cel częściowy | marker `copy-done` tylko po pełnym `unsquashfs` rc=0; inaczej kasuj i kopiuj od nowa |
| pacman DE | baza pacmana potencjalnie niespójna | trzymaj log transakcji; retry pacmana (sam naprawia lock), **nie** kontynuuj do mkinitcpio bez rc=0 |
| mkinitcpio | stary initramfs z kopii może nie odpowiadać celowi | przebuduj (idempotentne), timeout zabija proces, nie cel |
| bootloader | system niebootowalny | krok powtarzalny; dopóki verify nie zielone, nie rebootuj |

## 4. Największe ryzyka i mitygacje

1. **Sieć znika przy DE po wymazaniu dysku** → preflight mirrorów przed fazą destrukcji; DE sieciowe blokowane na podsumowaniu bez sieci; labwc/terminal działają offline (są w squashfs). Nigdy nie odkrywaj braku sieci po `sgdisk`.
2. **Pełny edytor partycji** → v1 bez resize/move (§2.5); test z dyskiem-ofiarą w QEMU (12e).
3. **Brak logind a DE** → seatd daje seat przez libseat kompozytorom wlroots (labwc/Hyprland/niri — do zweryfikowania każdy), ale GNOME/KDE oczekują logind (power, sesje, portale, polkit-session). XFCE/Cinnamon (X11) potrzebują Xorga i działają bez logind częściowo. **UI pokazuje tylko DE z zielonym testem boot+login+siec w QEMU.** Start kolejności: labwc+terminal (już działają) → jeden nowy DE na podetap.
4. **udev coldplug w live przed instalatorem** → ta sama pętla co `.bash_profile` (`customize_airootfs.sh:71-75`) wyniesiona do autostartu FE; GUI pokazuje „przygotowuję sprzęt” zamiast czarnego ekranu; timeout → shell tty2. Dowody zawodności: `services/system/udev-trigger.toml`, `services/system/drm-modules.toml`.
5. **Cage/seatd/VT** → Cage potrzebuje seatd (`services/system/seatd.toml`, `-g seat`) i aktywacji VT (lekcje z `trinit/src/main.rs` o VT_RELDISP dla greetd). **Mitygacja strukturalna: fallback kioskowy na labwc** (jeden fullscreen bez waybara) — labwc jest już udowodniony w QEMU, Cage nie. Cage jest optymalizacją, nie warunkiem.
6. **Wyciek sekretów live do celu** (root:root, live NOPASSWD, machine-id — §3.1 pkt 4). Calamares tego dziś nie robi (i zad. 19 nie zostało przetestowane) — FE musi, z testem w sondzie (`getent passwd`, brak `/etc/sudoers.d/live`, brak `/home/live`).
7. **Chroot-pacman i scriptlety systemd** → §3.2; każdy DE = osobny test QEMU przed ekspozycją w UI.
8. **Niespójność usług w celu:** ISO buduje `/usr/lib/fern/services` **bez** `greetd.toml` (`build-iso.sh:33`), a `customize_airootfs.sh:46-47` kopiuje komplet z `services/system/` włącznie z greetd — przed kodowaniem FE zweryfikować, co faktycznie jest w squashfs, i dla profilu *terminal* świadomie **wyłączyć greetd/labwc i wpiąć getty** (wzór `scripts/qemu/services/getty.toml`), zamiast polegać na bieżącej zawartości.

## 5. Podetapy 12a–12f (kryteria w QEMU)

- **12a — Spike kiosku:** pakiet `cage` w ISO, autostart bez labwc (flaga fallbacku), hello-GUI po polsku, nadzorca+restart, shell tty2. *Gotowe:* `scripts/qemu/run-iso.sh` → zrzut ekranu Cage z FE, input działa, `kill` GUI → FE wraca sam. Jeśli Cage padnie → decyzja: kiosk labwc, koniec spajka.
- **12b — Backend CLI bez GUI:** plan z pliku, wymazanie `install.img`, unsquashfs+czyszczenie live, user, resolv+pacman (jeden pakiet testowy), mkinitcpio, GRUB, boot **z dysku** (nie `-kernel`) do greetd/labwc; sonda `console_probe.py` adaptowana na boot instalacyjny. *Gotowe:* zainstalowany obraz bootuje i loguje się.
- **12c — Kreator v1:** język PL/EN, sieć (nmcli), dysk=tylko wymaż, user, DE ∈ {labwc, terminal}, podsumowanie-dosłownie, postęp+log, auto-reboot. *Gotowe:* klikalna instalacja na `install.img` (odpowiednik TODO zad. 19 dla FE) + reboot do pulpitu/terminala.
- **12d — DE po jednym:** XFCE/Hyprland/... każdy osobno: pakiety → chroot → boot → login → sieć → zrzut. Dopiero potem wpis w UI. Kryterium per DE jak wyżej.
- **12e — Edytor partycji** (§2.5) + test dysku-ofiary.
- **12f — Triboot + i18n:** triboot po gotowości binarki; gettext UI DE/ES/RU/TR; resume/retry polish.
- **Świadomie poza v1:** LUKS, LVM/Btrfs, dual-boot (os-prober jest w ISO, ale nie w v1 UI), resize/move partycji, Secure Boot, BIOS/CSM, aarch64, dostępność (czytniki ekranu).

Calamares **usunięty z ISO** (2026-12-18): FE Installer jest jedynym instalatorem — brak rozpakowywania pakietu, autostartu i configów; zależności Qt/kpmcore wycięte z `packages.x86_64` (`docs/iso-integracja.md`).

## 6. Anty-cele v1 (czego NIE robić)

- Nie budować własnego demona uprzywilejowanego/IPC w v1 (§1.1).
- Nie obiecywać DE, który nie przeszedł bootu w QEMU; nie 7 DE naraz.
- Nie robić resize/move partycji, LUKS, LVM, dual-boot.
- Nie montować cudzych partycji w diagnostyce dysków.
- Nie używać `sed` na `/etc/default/grub` (nieidempotentne).
- Nie kopiować żywego `/` zamiast dekompresji squashfs.
- Nie wymuszać siły hasła (decyzja właściciela, `users.conf:166-217`).
- Nie dodawać zależności GTK (libadwaita) bez wpisu w `docs/decyzje.md` (reguła projektu 12).
- Nie trzymać Calamaresa i FE jako równoległych instalatorów po 12c.

---

## 5 najważniejszych wniosków

1. **Sieć i mirory sprawdzamy przed wymazaniem dysku, nie po** — inaczej DE sieciowy zamienia awarię sieci w utratę starego systemu.
2. **Kopia squashfs wymaga czyszczenia śladów live** (root:root, `live` NOPASSWD, machine-id) — Calamares dziś tego nie robi; bez tego cel jest dziurawy od pierwszego bootu.
3. **Precedens labwc jest cenniejszy niż Cage** — Cage to spike 12a z fallbackiem, a nie kamień węgielny; zimny start zależy od coldplug/dri, które już dziś zawodzą bez pętli oczekiwania.
4. **Żaden DE bez logind nie trafia do UI bez zielonego bootu w QEMU** — scriptlety `systemctl` i oczekiwania GNOME/KDE co do logind to główna niewiadoma, większa niż samo GUI.
5. **Monolit root z podprocesami i journalem wygrywa z daemonem IPC w v1** — IPC kupiłby tu tylko złożoność; granicę projektujemy tak, by dało się ją wyciąć później.

## Adnotacje

- **Zdecydowałem:** monolit root + procesy podrzędne zamiast osobnego daemona — bo GUI-root i tak ma pełne uprawnienia, a koszt IPC nie kupuje bezpieczeństwa. Kiosk: Cage ze spike'iem i fallbackiem na labwc — bo labwc jest udowodniony w QEMU, Cage nie. Root docelowy: konto zablokowane, sudo z grupy wheel — bo squashfs niesie `root:root` z obrazu testowego.
- **Ryzyko:** lista DE w UI właściciela jest szersza niż to, co da się zwalidować — pójście za nią naraz skończy się instalatorem, który instaluje niedziałające środowiska. Cofnięcie: 12d robi jeden DE na raz.
- **Do weryfikacji:** faktyczna zawartość `/usr/lib/fern/services` w squashfs (sprzeczność `build-iso.sh:33` vs `customize_airootfs.sh:46-47`); format entries triboota (u agenta triboota); zachowanie Cage na std VGA QEMU vs virtio-vga-gl (`run-iso.sh:36,45`); czy GNOME/KDE działają na seatd bez logind.
- **Twoja decyzja, jeśli chcesz inaczej:** osobny daemon uprzywilejowany od dnia 1 (koszt: protokół IPC, korzyść: GUI-restart bez utraty joba) albo root z hasłem zamiast zablokowanego konta.
