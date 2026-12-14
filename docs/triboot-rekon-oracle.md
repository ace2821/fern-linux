# Raport ORACLE: architektura „migawki Triboot" dla Fern Linux

## 0. Werdykt w jednym zdaniu

Pomysł jest wykonalny bez systemd (btrfs + alpm hook + mkinitcpio hook + wpisy bootloadera), **ale dziś w repo nie istnieje ani jedna z warstw, na których miałby stanąć**: nie ma btrfs jako układu instalacji, nie ma backendu FE Installera, nie ma `fern.toml`, nie ma `fpkg`, nie ma wyboru kernela, a „Triboot" w repo oznacza **bootloader** (fork systemd-boot), nie narzędzie migawkowe — ta kolizja nazw to pierwsze rozjazdy do wyjaśnienia.

---

## 1. Punkty styku z resztą systemu — stan faktyczny

### 1.1. Trinit PID 1 — montuje za późno, żeby cokolwiek wybrać

- `trinit/trinit/src/main.rs`: `main()` (l.568–578) woła tylko `mount_virtual_filesystems()` (l.86–125: `/proc`, `/sys`, `/dev`, `/dev/pts`, `/run`), `create_directories()`, `ensure_machine_id()` (l.168), `set_hostname_from_file()`, po czym spawni `trinitd`. **PID 1 nie montuje roota, nie czyta `fstab`, nie parsuje linii poleceń jądra** (jedyny wyjątek: własny `--user`, l.570).
- Montowanie roota robi dziś wyłącznie initramfs: hooki `base udev … block filesystems fsck` (`iso/airootfs/etc/mkinitcpio.conf:6`, testowo `scripts/qemu/build-rootfs.sh:118`). Root jest zamontowany **przed** switch-root, czyli przed startem PID 1.
- Konsekwencja architektoniczna: **selekcja migawki nie może mieszkać w PID 1 ani w `trinitd`** — to byłoby po fakcie. Jedyna poprawna warstwa to (a) parametr jądra z bootloadera (`rootflags=subvol=…` rozumiany przez hooki mkinitcpio) albo (b) własny hook mkinitcpio (latehook przed switch-root), który montuje top-level btrfs i podstawia subwolumin. Dodatkowo trzeba dopiąć coś, co w ogóle montuje subwoluminy `/home`, `/var/cache` itd. po starcie — dziś nikt tego nie robi (brak konsumenta `fstab`), więc albo hook initramfosowy, albo usługa oneshot w Trinicie montująca wg `fstab` (decyzja do podjęcia, patrz §3).

### 1.2. FE Installer — jest UI, nie ma backendu

- `trinit/fe-installer/src/main.rs` to wyłącznie szkielet GTK4 (język/sieć/dysk/użytkownik/DE/bootloader-radio GRUB|Triboot l.1080–1081, 3678–3715). Sam kod przyznaje: `preview_backend_note` „backend instalacji (12b) nie jest jeszcze podpięty" (l.672), animowane kroki instalacji to atrapa (l.3730–3731). **Nie ma `InstallPlan`, `sgdisk`, `mkfs`, `grub-install`, kopiowania squashfs** — jedyne procesy zewnętrzne to `nmcli`.
- Realnym instalatorem dziś jest Calamares: `partition.conf:11` domyślny FS = **ext4**, ESP 512 MiB, swap = brak; `unpackfs.conf` rozpakowuje squashfs; `shellprocess.conf:9–11` dopisuje `init=/usr/bin/trinit` do GRUB-a i robi `mkinitcpio -p linux-zen`. Architektura FE (`docs/fe-installer-architektura.md` §3.1, §5) zakłada ext4 i świadomie wyrzuca „LUKS, LVM/Btrfs poza v1" (l.113).
- Wniosek: układ btrfs+subwoluminy trzeba wprowadzić **jako zmianę architektury instalatora przed jego backendem (12b)**, a nie „dodać potem". Po napisaniu back-endu pod ext4 migracja na btrfs oznacza przepisanie faz partycjonowania, montowania i `fstab`.

### 1.3. Bootloader — GRUB działa, Triboot jest deklaracją spoza repo

- GRUB: realny (`iso/packages.x86_64:38`, `bootloader.conf` Calamaresa, `shellprocess.conf`). Wariant migawkowy = generowany plik `cfg` doklejany do `grub.cfg` (GRUB czyta btrfs i kernel z subwoluminu).
- Triboot: **w tym repo nie ma jego kodu, PKGBUILD-a ani wpisu w `iso/packages.x86_64`**. Istnieje tylko: wpis w `TODO.md:294–295` („ZROBIONY (fork `ace2821/triboot`, pakiet w [fern]), boot na VM jeszcze bez testu"), sprzeczny z `docs/fe-installer-architektura.md:8` („Triboot nie jest gotowy — w repo go nie ma") i formatem entries „do zweryfikowania" (l.82, 143) oraz radio w UI. Dokumenty są wewnętrznie niespójne — przed kodowaniem generatora entries trzeba pobrać fork i ustalić, czy trzyma format systemd-boot (`.conf`: `title/linux/initrd/options`), czy własny.
- Kluczowa różnica: systemd-boot/Triboot **nie czyta kernela z btrfs** — kernel i initramfs muszą leżeć na ESP. GRUB może. To prowadzi wprost do decyzji §3.2.

### 1.4. `fpkg` i hook pacmana — nie istnieją

- Zero wystąpień `fpkg` w całym repo. `docs/komendy.md` zna tylko `trictl`, `trinit-parse`, `trinitd`. Aktualizacje to dziś goły `pacman` (instalacja DE w chroocie wg architektury §3.2, repo `[fern]` z `iso/pacman.conf`).
- Jedyny hook pacmana w repo to stockowy `zzzz99-remove-custom-hooks-from-airootfs.hook` (ISO live), a w `iso/pacman.conf:17` linia `HookDir` jest zakomentowana. Nie ma żadnego hooka transakcyjnego Fern.
- Zmiana w projekcie: **akceptacja „przed `fpkg -Syu`" jest dziś nietestowalna** — testować trzeba `pacman -Syu`, a wykrywanie „dużej aktualizacji" (próg rozmiaru/liczby pakietów) wymaga warstwy, która widzi plan transakcji **przed** jej startem. Alpm hook `PreTransaction` tego nie daje wprost (nie zna listy pakietów) — patrz §2 i §5.

### 1.5. `fern.toml` — nie istnieje

- Glob/grep: brak pliku i brak odwołań. Istnieją jedynie TOML-e usług (`services/system/*.toml`: dbus, seatd, greetd, udev…), ich loader `trinit-core/src/unit/toml_unit.rs` oraz zapowiedź `/etc/fern/services/*.toml` w `AGENTS.md`. Globalny plik konfiguracyjny systemu zgodny z opisem właściciela (migawki, kernele, źródła AUR) **nie jest nigdzie zdefiniowany ani parsowany**.
- Konsekwencja: „migawka trzyma kopię `fern.toml`" i „wyłączalne w `fern.toml`" wymagają najpierw zaprojektowania tego pliku (sekcje, parser, walidacja) — to jest osobny, mały podprojekt, a nie istniejący punkt styku. Na szczęście `serde`/`toml` są już przypięte w workspace (`docs/decyzje.md` l.206–214), więc parser to czysta biblioteka wg wzoru `toml_unit.rs`.

### 1.6. Wybór kernela CachyOS i skaner AUR — nie istnieją

- Kernel jest wszędzie twardy: `linux-zen` (`iso/packages.x86_64:53`, `shellprocess.conf:11` `mkinitcpio -p linux-zen`, architektura §3.1 pkt 7). W FE UI nie ma ekranu kernela (są: język, sieć, dysk, user, DE×8, extras, podsumowanie). Wzmianki AUR dotyczą wyłącznie buildu Calamaresa (`scripts/qemu/build-iso.sh:8,59`, `customize_airootfs.sh:34`).
- Skutek pozytywny: migawka **nie wymaga** wyboru kernela — obejmuje pliki kernela takie, jakie są. Wybór kernela CachyOS to osobna funkcja (pakiet `linux-cachyos*` + presety mkinitcpio per kernel + macierz wpisów bootloadera kernel×migawka), którą należy odłożyć po mechanizmie migawki (patrz §5).

### 1.7. Pozostałe fakty przydatne do projektu

- `btrfs-progs` jest w ISO (`iso/packages.x86_64:11`), ale **nie wiadomo, czy trafi do systemu docelowego** (lista ISO ≠ lista celu; cel to kopia squashfs) — do zweryfikowania przy budowie obrazu celu.
- Workspace (`trinit/Cargo.toml:14–21`): `trinit-core`, `trinit`, `trinitd`, `trictl`, `trinit-parse`, `fe-installer`. `trinit-core` ma `#![forbid(unsafe_code)]` i zasadę „nie uruchamia procesów" (`trinit-core/src/lib.rs:7–10`) — to ogranicza, gdzie wolno trzymać executor migawki.
- Trinit nie ma timerów ani `.mount` (etap 13+, `PLAN.md:396–404`, `AGENTS.md` §9) — automatyczne sprzątanie nie może polegać na timerze systemowym; musi się dziać przy tworzeniu migawki / na żądanie.

### Tabela rozjazdów (założenia właściciela vs repo)

| Założenie | Stan faktyczny | Skutek |
|---|---|---|
| `fpkg -Syu` istnieje, robi migawkę przed transakcją | brak `fpkg`; goły pacman | test akceptacji przepisujemy na pacman; próg „dużej aktualizacji" = osobna decyzja |
| `fern.toml` istnieje | nie istnieje | najpierw projekt minimalnego pliku + parser |
| instalator wybiera kernel CachyOS | tylko `linux-zen`, hardcoded | odłożyć; migawka działa dla każdego kernela |
| skaner AUR | brak (AUR = tylko build Calamaresa) | poza zakresem migawki |
| Triboot = mechanizm migawki | Triboot = bootloader (fork spoza repo, niespójne docs) | rozróżnić nazwy; format entries niezweryfikowany |
| FE Installer instaluje system | tylko UI (12a); backend 12b nie istnieje | btrfs trzeba wpisać do architektury 12b przed kodowaniem |
| instalacja na btrfs | ext4 (Calamares `partition.conf`, arch. §5 „btrfs poza v1") | zmiana decyzji architektonicznej |

---

## 2. Wspólna biblioteka vs osobne narzędzia

Zasada podziału wynika wprost z istniejącego kontraktu `trinit-core` (czyste funkcje, bez procesów, bez `unsafe`) oraz z precedensu FE Installera: kroki destrukcyjne = osobne procesy podrzędne z journalem (`docs/fe-installer-architektura.md` §1.1).

### 2.1. Do wspólnej biblioteki (czysty model, testowalny bez QEMU i bez roota)

Nowy moduł w `trinit-core`, np. `snapshot/`:

- **Model migawki**: id (timestamp), data, powód (`pre-update`/`manual`/`pre-install`), rozmiar (z `btrfs subvolume show` parsowany jako dane wejściowe — parsowanie czystego tekstu), lista zmian (pakiety: nazwa+wersje przed/po — dane z pacmana parsowane jako tekst).
- **Model i parser `fern.toml`** (co najmniej sekcja `[snapshots]`: włączone, limit — liczba/dni/GiB, zachowanie przy błędzie): walidacja z błędami po polsku, wzór: `toml_unit.rs`. Parser jest wspólny dla narzędzia migawkowego, hooka, instalatora i ewentualnie przyszłego `fpkg` — jedno źródło prawdy.
- **Polityka retencji**: funkcja czysta „mając listę migawok i datę dziś, które usunąć" (zabezpieczenie: nigdy nie usuwa migawki aktualnie bootowanej — patrz §4).
- **Metadane migawki** (`info.toml` per migawka): serializacja/deserializacja czystych danych; zapis fizyczny wykonuje executor.
- **Generatory wpisów bootloadera jako czysty tekst**: GRUB (wpis `menuentry` z `rootflags=subvol=…`) i Triboot/systemd-boot (plik `.conf`) — generowanie tekstu to czysta funkcja; zapis na ESP robi executor. Dzięki temu instalator i narzędzie migawkowe generują identyczny format.

Czego **nie** wkładać do `trinit-core`: wywołań `btrfs`, `mount`, `pacman`, zapisu na ESP. To złamałoby zasadę z `lib.rs` i wciągnęło ciężkie zależności do biblioteki używanej przez parser usług.

### 2.2. Osobne binarki i artefakty

- **Nowe narzędzie root `fern-snap`** (nowy crate w workspace, np. `trinit/fern-snap`): CLI — `create --reason`, `list`, `delete`, `prune`, `promote`, tryby dla hooka. Executor woła `btrfs` CLI (`btrfs-progs` już jest w profilu ISO) jako procesy podrzędne, każdy krok z sync i weryfikacją rc, wzór: architektura FE §1.1. Nazwa komendy podlega regule 0a z `AGENTS.md` (konsultacja z właścicielem przed utworzeniem) — raport jej nie przesądza.
- **Tryb initramfs tego samego narzędzia albo mała siostrzana binarka statyczna**: kod ścieżki krytycznej przy boocie powinien być jak najmniejszy i statyczny (jak `trinit` na musl, `PLAN.md` etap 6), dołączany do initramfs przez hook instalacyjny mkinitcpio (`BINARIES=`). Pełne CLI w initramfs to niepotrzebna powierzchnia błędu.
- **Hook mkinitcpio** (`/usr/lib/initcpio/hooks/fern-snapshot` + `install/fern-snapshot`): mały, shellowy z konstrukcji mkinitcpio (tu shell jest wymuszony przez mechanizm, nie przez wybór) — montuje top-level, podstawia wybrany subwolumin / wykonuje promocję, gdy parametr poleceń tak każe. Alternatywa bez własnego hooka: wyłącznie `rootflags=` z bootloadera (patrz §3.3) — wtedy hook jest potrzebny tylko do promocji i montowania pozostałych subwoluminów.
- **Hook alpm** (`/usr/share/libalpm/hooks/…` → `fern-snap` w trybie pre-transaction): instalowany przez pakiet, działa bez systemd (pacman sam go odpala). Uwaga: katalog hooków systemowych, nie `/etc/pacman.d/hooks` z `pacman.conf` (to katalog conf).
- **FE Installer (12b)**: tylko woła `fern-snap` (albo ten sam executor jako bibliotekę procesu instalatora) przy pierwszej instalacji; nie implementuje migawki drugi raz. Naturalny jest tu podział z architektury FE: plan (`InstallPlan`) trzyma układ subwoluminów jako dane; executor wykonuje.
- **PID 1 i `trinitd`: bez zmian.** Ewentualny jedyny dodatek: montowanie `fstab`-owych subwoluminów jako usługa oneshot TOML (`services/system/…`) — décider w §3.1. Świadomie **nie** dokładamy logiki migawki do PID 1 (narusza zasadę „PID 1 tylko montuje wirtualne, nadzoruje, gasi").

### 2.3. Proponowana struktura w workspace

- `trinit-core/src/snapshot/{model.rs, config.rs, retention.rs, metadata.rs, entries.rs}` — czysty model+parser+polityka+generatory tekstu.
- `trinit/fern-snap/` — nowy crate-binarka (CLI + executor `btrfs`/ESP). Wpis do `Cargo.toml` workspace i do `docs/decyzje.md` (nowa zależność od CLI `btrfs` to decyzja, nie biblioteka).
- `iso/airootfs/usr/lib/initcpio/{hooks,install}/fern-snapshot`, wpis do `HOOKS=` w confie celu (nie live ISO — live ma własny `mkinitcpio.conf.d/archiso.conf`).
- Hook alpm w overlayu ISO/pakiecie, analogicznie do usług TOML w `services/`.
- Decyzje o migawkach (układ, format entries, retencja) → `docs/decyzje.md`; format `fern.toml` → nowy dokument w `docs/` wzorem `format-uslug-toml.md`.

Granica jest ostra: **biblioteka decyduje „co", binarki „jak"; hook initramfosowy jest jedyną częścią w shellu i ma robić minimum** (montuj/podstaw), reszta logiki (retencja, walidacja) zostaje w Rust testowalnym na hoście.

---

## 3. Decyzje trudne do odwrócenia (ranking)

### 3.1. [nr 1] Układ partycji i subwoluminów

Proponowane drzewo (jeden btrfs na partycji systemowej; ESP osobno, FAT32):

- ESP `/boot/efi` (FAT32, 512 MiB–1 GiB) — bootloadery; przy Triboot także kernele (patrz 3.2).
- `@` → `/` (system, w tym `/etc` i `/var/lib` — celowo **razem** z korzeniem).
- `@home` → `/home` (osobny; rollback go nie dotyka).
- `@snapshots` → `/snapshots` top-level, **nie zagnieżdżony w `@`** (migawki `@snapshots/<id>`; zagnieżdżenie powodowałoby rekurencyjne migawki i problem „migawka migawki").
- `@var_cache` → `/var/cache`, `@var_log` → `/var/log` (osobne, poza migawkami — uzasadnienie w §4).
- `@tmp` → `/tmp` (osobny; opcjonalnie z `nodatacow`).
- Swap: plik-subwolumin albo osobna partycja — decyzja instalatora (dziś Calamares: brak swapa); poza zakresem migawki.

Uzasadnienie kluczowego wyboru: `/var/lib/pacman` (baza pacmana) **musi** cofać się razem z `@`, inaczej po rollbacku pacman twierdzi, że pakiety są nowe, a pliki ma stare. Odwrotnie `/var/cache` (pobrane `.pkg` — po cofnięciu przydają się do ponownej instalacji) i `/var/log` (diagnoza przyczyny awarii, która właśnie spowodowała rollback) muszą rollback **przetrwać** — stąd osobne subwoluminy montowane nad `@`.

Konsekwencje dla instalatora: wymaż-mode tworzy partycje ESP+btrfs i drzewo subwoluminów, montuje `@` na cel, kopiuje squashfs do `@`, montuje resztę, pisze `fstab` po UUID z opcjami `subvol=`, tworzy pierwszą migawkę `install`, generuje wpisy bootloadera. Tryb ręczny nadpisuje układ — instalator musi walidować, że układ „obsługuje migawki" (jest `@snapshots`), albo świadomie instalować bez migawki i oznaczyć to w podsumowaniu. To jest zmiana architektury FE §2.5/§3.1 i Calamaresa-by-pass: **decyzja o btrfs jest faktycznie decyzją o instalatorze**.

Odwracalność: zerowa na zainstalowanym systemie (przejście ext4→btrfs = reinstall). Dlatego decyzja musi zapaść przed 12b.

### 3.2. [nr 2] Gdzie mieszka kernel i format wpisu per migawka

Dwie niespójne ze sobą prawdy:

- **GRUB** czyta kernel z btrfs: wpis migawki może wskazywać `/boot/vmlinuz-linux-zen` **wewnątrz subwoluminu migawki** — zero duplikacji, migawka samowystarczalna. Wpis: `linux /@snapshots/<id>/boot/vmlinuz… root=UUID=… rootflags=subvol=@snapshots/<id> ro`.
- **Triboot/systemd-boot** nie czyta z btrfs: kernel+initramfs muszą leżeć na ESP (albo być w UKI). Wpis migawki wymaga **kopii kernela i initramfs na ESP per migawka** (FAT nie ma hardlinków; ~50–150 MB × liczba migawkek zjada ESP) albo jednego kernela „ratunkowego" niezależnego od migawki (ryzyko mismatchu modułów — §4).

Format entries Triboota jest dziś niezweryfikowany (fork spoza repo, sprzeczne zapisy w docs) — do ustalenia przed pisaniem generatora: czy jest to `.conf` systemd-boot 1:1.

Rekomendacja: generator w `trinit-core::snapshot::entries` ma dwa warianty („grub-btrfs" i „esp-copy") wybierane przez wybrany bootloader z `InstallPlan`; instalator oferujący Triboot informuje o koszcie ESP. To jest decyzja trudna, bo format zapisu na ESP po instalacji trudno zmienić bez utraty historii wpisów.

### 3.3. [nr 3] Miejsce selekcji migawki

Rekomendacja (w kolejności pierwszeństwa):

1. **Bootloader jako główna powierzchnia wyboru** — wpis per migawka obok normalnego; działa „bez działającego systemu", zgodnie ze specyfikacją. GRUB i Triboot obsługują to natywnie.
2. **Kernel cmdline jako nośnik decyzji** (`rootflags=subvol=…`, opcjonalnie własny `fern.snapshot=<id>`) — to on niesie wybór z bootloadera do initramfs; współdzielony przez oba bootloadery i przez testy QEMU `-kernel/-append` bez bootloadera.
3. **Hook initramfs jako wykonawca** — montuje wybrany subwolumin (i ewentualnie wykonuje promocję, wariant §3.4). Brak własnego menu w initramfs w v1.
4. **Menu Trinita odrzucam**: PID 1 startuje po switch-roocie na już zamontowanym roocie (§1.1); menu w PID 1 oznaczałoby drugi switch-root i łamało zasadę małego PID 1.

### 3.4. [nr 4] Semantyka rollbacku: boot readonly + promocja vs rename-swap przy boocie

- Wariant A „boot z migawki readonly, promocja świadoma": bootloader wskazuje migawkę ro; system wstaje (do diagnozowania), a trwała zmiana następuje dopiero komendą `promote` wykonaną z działającego (migawkowego) systemu: rename `@`→`@failed-<data>`, migawka→`@` (po zdjęciu ro). Boot sam niczego nie niszczy — najbezpieczniejszy, zgodny z „nic po cichu".
- Wariant B „rename-swap w initramfs przy każdym boocie z wpisem migawkowym": prostszy UX (wybór migawki = rollback), ale boot niszczący poprzedni `@` w momencie, gdy użytkownik może chLetieć tylko zajrzeć; błąd w hooku = bricks na ścieżce bootu.

Rekomendacja: **A jako domyślna semantyka**, B ewentualnie jako jawna flaga (`fern.rollback=<id>` w cmdline) wykonywana przez hook — nigdy automatycznie samym wpisem bootloadera. Promocja musi zachować porzucony `@` jako migawkę `failed` (żeby dało się cofnąć cofnięcie), a nie kasować.

Uwaga UX: boot readonly z `/var` w `@` oznacza, że zapisy do systemów spoza wydzielonych subwoluminów (logi usług w systemie bez journala idą do plików menedżera w `/run` — tmpfs; `/var/log` mają osobny subwolumin) muszą działać; pacman w sesji readonly **nie** może działać (i słusznie — promocja przed aktualizacjami).

### 3.5. [nr 5] Przechowywanie `fern.toml` per migawka

- Bieżący/authoritative `fern.toml` żyje w bieżącym `@/etc/fern.toml` — migawka `@` kopiuje go naturalnie (jest w subwoluminie). Po rollbacku/promocji wraca wersja sprzed aktualizacji — dokładnie wymagany efekt testu („`fern.toml` pasuje").
- **Metadane migawki** (data, powód, lista zmian, kopia `fern.toml` w momencie tworzenia do audytu/diffa) trzymamy **poza** migawką: `@snapshots/.meta/<id>.toml` (nie podlega migawkowaniu). Inaczej lista migawkek wymaga montowania każdej migawki ro, żeby odczytać jej opis.
- Pułapka semantyczna: jeśli użytkownik po złej aktualizacji wyłącza migawki w `fern.toml`, a potem promuje migawkę sprzed wyłączenia, ustawienie „wyłączone" znika. Promocja powinna to raportować (diff configu przed/ho), nie po cichu nadpisywać — element „nic po cichu".

---

## 4. Ryzyka danych przy rollbacku (najgorszy błąd)

1. **`/home` nietknięte** — tylko przy osobnym `@home` (§3.1); nesting `@home` w `@` (klasyczny błąd układów) oznaczałby, że migawki rosną z danymi użytkownika i rollback je cofa. Test akceptacji musi to realnie sprawdzać (plik w `/home` sprzed i po).
2. **`/var` rozszczepione — świadomie**: `/var/lib/pacman` cofa się z `@` (poprawnie), `/var/cache` i `/var/log` przetrwają. Ryzyka: (a) cache po rollbacku zawiera paczki „z przyszłości" — nieszkodliwe, pacman je zignoruje; (b) logi po rollbacku opisują system, którego już nie ma — pożądane diagnostycznie; (c) usługi piszące w inne miejsca `/var/lib` (np. bazy NetworkManagera, polkit) cofają się — akceptowalne, ale trzeba to nazwać w dokumentacji.
3. **`machine-id` i klucze hosta w `/etc` (w `@`) cofają się wraz z migawką.** `ensure_machine_id()` w PID 1 nadpisuje tylko brakującą/nieważną wartość (l.168–205), więc po promocji system wróci do starego ID — dbus/NM/polkit zobaczą „stare" urządzenie; klucze SSH hosta też wracają do stanu sprzed aktualizacji. Skutek praktyczny mały (chybahint że migawka jest sprzed pierwszego bootu — wtedy ID się wygeneruje na nowo), ale musi być uświadomiona decyzja: albo akceptujemy cofanie `/etc` w całości, albo wydzielamy `/etc/machine-id` bindem — rekomenduję akceptację + zapis w dokumentacji (mniej magii).
4. **Kernel/modules mismatch — najczęstszy sposób, by rollback nie bootował**: wpis wskazuje kernel z migawki, ale initramfs/ESP-kopie (Triboot) mogą pochodzić z innej wersji; dodatkowo DKMS/moduły spoza drzewa kernela (np. moduły `linux-cachyos` po zmianie kernela) i `mkinitcpio` presety per kernel. Mitygacja: migawka ma być samowystarczalna (GRUB: kernel w subwoluminie; Triboot: kopie na ESP tworzone atomowo z migawką), a hook/bootloader ma weryfikować parę kernel↔initramfs^W (nazwa pliku z wersją jądra zgodna z `uname -r` migawki — do sprawdzenia w teście).
5. **Atomowość tworzenia**: `btrfs subvolume snapshot -r` jest atomowe, ale reszta procedury (zapis `info.toml`, kopia kernela na ESP, wpis bootloadera) nie. kolejność: snapshot → fsync metadanych → zapis ESP (tmp+rename) → wpis bootloadera na końcu jako „commit". Migawka bez wpisu jest osierocona (sprzątanie przy `prune`); wpis bez migawki = martwy wpis (bootloader ma go nie pokazywać?) — sprzątanie i `list` muszą te dwa stany rozróżniać.
6. **Brak miejsca w trakcie transakcji pacmana**: migawka CoW jest sama tania, ale duża aktualizacja po niej pisze nowe wersje plików — przy pełnym dysku pacman umiera w połowie, a migawka „przed" ratuje. Gorszy wariant: migawka nie może powstać (brak miejsca na metadane/ESP) — wtedy decyzja fail-closed (przerywamy aktualizację, komunikat) vs fail-open (aktualizujemy bez ochrony) jest pytaniem do właściciela (§6). Dodatkowo: retencja musi liczyć GiB, nie tylko liczbę migawki, inaczej „limit 5" przy dużych aktualizacjach zapełni dysk.
7. **Retencja usuwa ratunek**: prune przy tworzeniu kolejnej migawki nie może usunąć migawki, z której system aktualnie bootuje (wariant A bootu readonly), ani jedynej migawki `pre-update` dla aktualizacji w toku. Polityka czystej funkcji (§2.1) musi to modelować jako twardą regułę, nie heurystykę.
8. **Błąd migawki nie zostawia stanu pośredniego**: każde niepowodzenie etapu (snapshot ok, ESP fail) kończy się albo pełnym wycofaniem (delete nieupublicznionej migawki, brak wpisu), albo czytelnym raportem stanu częściowego. „Widoczne, nie po cichu" = hook zwraca błąd z nazwą etapu.

---

## 5. Proponowana kolejność prac (z kryteriami w QEMU)

Zasada nadrzędna: **Triboot-migawka nie jest blokowana przez `fpkg` ani wybór kernela CachyOS** — idzie na gołym pacmanie i `linux-zen`; `fpkg`/skaner AUR/wybór kernela to osobne, późniejsze funkcje nad tym samym mechanizmem. Blokowana jest natomiast przez: (a) decyzję o btrfs w instalatorze, (b) nieistniejący backend FE 12b (dla testu „świeża instalacja"), (c) niezweryfikowany format entries Triboota (tylko dla wariantu Triboot).

- **Faza 0 — decyzje i model (bez kodu wykonawczego).** Wpisy w `docs/decyzje.md`: układ subwoluminów, semantyka rollbacku (§3.4), miejsce selekcji (§3.3), format metadanych. Projekt minimalnego `/etc/fern.toml` (`[snapshots]`) + dokument formatu. Czysty model w `trinit-core::snapshot` (model, parser configu, retencja, generatory entries jako tekst) z testami jednostkowymi na hoście. *Kryterium:* `cargo test` zielone; tabele retencji dla przypadków brzegowych (migawka bootowana, limit GiB).
- **Faza 1 — ręczny obraz btrfs i boot migawki bez instalatora.** Adaptacja `scripts/qemu/build-rootfs.sh` do obrazu btrfs z drzewem z §3.1 (obejście FE/Calamaresa), initramfs z hookingiem/`rootflags`. Test: `qemu -kernel/-initrd` z `rootflags=subvol=@snapshots/<id>` (readonly) wstaje do greetd/labwc; zwykły boot bez parametru wstaje do `@`; `/home` montowane z `@home` w obu. *Kryterium:* dwa booty, `findmnt` pokazuje właściwe subwoluminy, plik w `/home` macie nietknięty.
- **Faza 2 — `fern-snap create/list/delete/prune` + metadane.** Executor `btrfs`, zapis `.meta/<id>.toml` (data/powód/rozmiar/lista zmian), retencja wg polityki z fazy 0, test wstrzykiwania błędu (np. sztuczny fail zapisu ESP) → stan wycofany, brak wpisu. *Kryterium:* lista czytelna w konsoli; prune nie usuwa bootowanej migawki; przerwanie w połowie nie zostawia wpisu-widma.
- **Faza 3 — automatyka przed aktualizacją (bez `fpkg`).** Hook alpm `PreTransaction` wołający `fern-snap` (decyzja o progu na tym etapie: migawka dla każdej transakcji — CoW tania; próg „dużej aktualizacji" odkładamy do fazy 6, bo hook nie zna planu transakcji). Fail-closed wg konfiguracji z fazy 0. *Kryterium:* `pacman -S <pakiet>` w QEMU tworzy migawkę `pre-update` **przed** zmianą plików (sprawdzane `pacman -Q` wewnątrz migawki zamontowanej ro); wymuszenie błędu migawki przerywa transakcję komunikatem.
- **Faza 4 — wpisy bootloadera.** GRUB: generowany cfg migawkowy (kernel z subwoluminu). Triboot: po pobraniu forku i ustaleniu formatu entries — wariant z kopiami kernela na ESP per migawka; test bootu z dysku (nie `-kernel`) z menu GRUB/Tiiboot. *Kryterium:* z menu bootloadera bootuje i migawka (ro), i wynik promocji; martwe wpisy znikają po `delete`.
- **Faza 5 — integracja z FE Installerem 12b.** Backend (który dziś nie istnieje — praca równoległa/warunkująca) dostaje układ btrfs w `InstallPlan`, tworzy drzewo, pierwszą migawkę `install`, kopię `fern.toml`, wpisy bootloadera; Calamares pozostaje ścieżką awaryjną do zielonego 12c jak dziś. *Kryterium:* pełny test akceptacji właściciela na świeżej instalacji w QEMU (instalacja → aktualizacja → zepsucie → restart → wybór migawki → system sprzed aktualizacji, `/home` bez zmian, `fern.toml` zgodny z migawką). **Ta faza jest zablokowana do czasu backendu 12b** — fazy 1–4 świadomie go nie potrzebują.
- **Faza 6 — wygody (opcjonalnie, po zielonej fazie 6).** Wrapper `fpkg` (nazwa/flagi do konsultacji wg reguły 0a): podgląd transakcji pacmana przed decyzją (próg „dużej aktualizacji", lista zmian w komunikacie migawki). Dopiero tu wraca pomysł „automatycznie tylko przed dużą aktualizacją". Analogicznie osobno: wybór kernela (CachyOS), skaner AUR — żaden nie jest potrzebny mechanizmowi migawki,arówno a oba dokładają macierz testów (kernel×migawka×bootloader).
- **Jawnie poza v1 migawki:** LUKS, snapshoty `/home`, zdalne migawki, harmonogram czasowy (Trinit nie ma timerów), menu w initramfs.

---

## 6. Pytania do właściciela (nowe, wynikające z architektury) — max 3

1. **Promocja od razu czy w dwóch krokach?** Czy wybór migawki przy boocie ma od razu (rename-swap w initramfs) cofać system, czy bootować migawkę readonly, a trwałe cofnięcie wymagać osobnej, świadomej promocji w działającym systemie? *Rekomendacja: dwa kroki (boot ro + `promote`)* — boot niczego nie niszczy, da się obejrzeć stan i cofnąć cofnięcie; koszt: jedna dodatkowa czynność użytkownika po boocie ratunkowym.
2. **Czy akceptujesz rozszczepienie `/var`?** Znaczy: pakiety i baza pacmana cofają się z systemem (konieczne), ale `/var/cache` (pobrane pakiety) i `/var/log` zostają po rollbacku — logi pokażą awaryjną aktualizację, cache przyspieszy ponowną próbę. Racche *Rekomendacja: tak* — alternatywa (całe `/var` w migawce) traci logi diagnostyczne i każe pobierać wszystko od nowa; koszt to świadomość, że część stanu usług w `/var/lib` też się cofnie.
3. **Co przy braku miejsca / błędzie migawki przed dużą aktualizacją i jak liczyć limit?** Czy aktualizacja ma się zatrzymać (fail-closed, „nie aktualizujemy bez zabezpieczenia") czy iść dalej bez migawki (głośno fail-open)? I czy limit to liczba migawkek, dni, czy GiB? *Rekomendacja: fail-closed z czytelnym komunikatem i możliwością wyłączenia w `fern.toml`; limit jako kombinacja dni + GiB* (sama liczba przy dużych aktualizacjach zapełnia dysk), konfigurowalna jedna wartością na początek.

Pominięte celowo (nie są pytaniami projektowymi): nazwa narzędzia migawkowego (kolizja „Triboot" = bootloader wymaga decyzji nazewniczej, ale to sprawa reguły 0a/komendy.md przy fazie 2, nie blokada architektury).

---

## Adnotacje

- **Zdecydowałem:** selekcja migawki w bootloaderze/cmdline+hooku initramfs, nie w PID 1 — bo PID 1 startuje po zamontowaniu roota (`trinit/src/main.rs`). Rozdział biblioteka/executor wg istniejącej zasady `trinit-core`. Rollback dwustopniowy (promocja) zamiast automatycznego rename-swap przy boocie.
- **Ryzyko:** największe rozjazdy — nieistniejące `fpkg`/`fern.toml`/wybór kernela/backend FE i spoza-repo Triboot ze sprzecznymi zapisami (`TODO.md:294` vs `docs/fe-installer-architektura.md:8,82`). Gdyby fork Triboota nie trzymał formatu systemd-boot, generator entries z fazy 4 wymaga przepracowania tylko w warstwie tekstowej biblioteki.
- **Do weryfikacji:** (1) czy hooki mkinitcpio z `udev` honorują `rootflags=subvol=` dla btrfs bez systemd — sprawdzić w fazie 1; (2) zachowanie pacmana, gdy hook `PreTransaction` zwraca błąd (abort transakcji?) — zweryfikować w QEMU w fazie 3; (3) faktyczny format entries i model parsowania cmdline w forku `ace2821/triboot`; (4) czy `btrfs-progs` trafia do obrazu celu z squashfs (jest w ISO — cel to inktruktura (jest w INK???) — cel to inna lista).
- **Do weryfikacji:** (1) czy hooki mkinitcpio z `udev` honorują `rootflags=subvol=` dla btrfs bez systemd — sprawdzić w fazie 1; (2) zachowanie pacmania, gdy hook rondPreTransaction zwraca błąd (abort transakcji?) — zweryfikować w QEMU w fazie 3; (3) faktyczny format entries i model parsowania cmdline w forku `ace2821/triboot`; (4) czy `btrfs-progs` trafia do obrazu celu z squashfs (jest w ISO — cel to inna lista).
