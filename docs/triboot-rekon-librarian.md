# Raport librariana: migawki btrfs i mechanizmy innych dystrybucji (faza 1 Triboot)

Źródła: ArchWiki (Snapper, Btrfs, Timeshift, grub-btrfs, pacman hooks, alpm-hooks), CachyOS Wiki (btrfs_snapshots), dokumentacja Btrfs (Subvolumes, zagnieżdżone subwoluminy, snapshotting barrier), snap-pac man page, NixOS bootloader wiki.

## 1. BTRFS MIGAWKI: Subwoluminy vs Migawki

| Aspekt | Dokumentacja | Źródło |
|--------|-------------|--------|
| Charakter migawki | Domyślnie read-write; można ustawić `ro true` by była read-only | Btrfs Wiki: Subvolume flags - snapshots have `ro=true` by default |
| Workflow Snappera | Stworzenie readonly snapshot, potem stworzenie rw snapshot z niego do rollback | ArchWiki Snapper - "Dusty Mabe" pattern: snapper creates readonly snapshot, then new rw subvolume based on it |
| /home na osobnym subwoluminie | Prawda - snapshotting nie jest rekurencyjne, `/home` nie jest objęty snapshotem `@` | Btrfs Wiki: "snapshotting is not recursive" - nested subvolumes appear as stub (inode 2) |
| /var (w tym `/var/cache/pacman/pkg`) | Ma być osobnym subwoluminem, wykluczonym z migawki systemowej | ArchWiki: "Consider creating subvolumes for ... /var/cache, /var/spool" - pacman db must stay on `@` |
| /var/log | Najlepiej osobny subwolumin, by nie rollbackować logów | ArchWiki: "It is not recommended to create snapshots of logs in /var/log" |
| /tmp | Może być tmpfs lub osobny subwolumin | ArchWiki layout suggestions |
| Rollback mechanizm | `btrfs subvolume snapshot` + rename: `@` → `@.broken`, potem `btrfs subvolume snapshot <readonly> @` | ArchWiki: "Restore / to its previous snapshot" |
| Pułapka: `@snapshots` wewnątrz `@` | Wyklucza rekurencyjne snapshotting - `.snapshots` musi być osobnym mountpointem | ArchWiki suggested layout: `@snapshots` mounted separately to `/.snapshots` |
| Boot z migawki (rootflags) | `rootflags=subvol=@` lub `subvolid=5` + numer subvolumenu | ArchWiki GRUB config examples |

Sekwencja utworzenia i bootowania z migawki:
1. `snapper -c root create --description "post-update"` - tworzy readonly snapshot
2. Przy bootowaniu: GRUB wybiera snapshots_entry z `rootflags=subvol=@` (dla grub-btrfs) lub `overlayfs`
3. Dla rollbacku: `btrfs subvolume rename / @.broken` + `btrfs subvolume snapshot readonly_snap / @`

## 2. JAK ROBIĄ TO INNI

### Snapper + grub-btrfs (openSUSE/Arch)
- Wpis GRUBa: `grub-btrfsd` daemon (wymaga `inotify-tools`) obserwuje `.snapshots`, dodaje wpisy do menu GRUB przy każdej nowej migawce.
- Bootable snapshots bez systemd: działa przez `grub-btrfs-overlayfs` hook w `mkinitcpio.conf` - initramfs z overlayfs pozwala bootować read-only snapshots.
- Co działa bez systemd/dbus-session: `snapper create`, `snapper list`, `snapper delete` - operacje CLI działają bez systemd.
- Timeline/scheduler bez systemd: wymaga `cron` albo ręczne tworzenie; `snapper-timeline.timer` zależy od systemd (ArchWiki Snapper).

### Timeshift (Manjaro/Garuda)
- Migawki rsync vs btrfs: rsync = kopia plików (wolniejsze, więcej miejsca); btrfs = native snapshots (szybsze, mniej miejsca).
- Działanie bez systemd: Timeshift wymaga cronie lub `timeshift-systemd-timer` AUR; bez systemd/cron nie działają automatyczne harmonogramy.
- Boot entries: Timeshift sam nie dodaje wpisów do bootloadera; potrzebne `grub-btrfsd` lub ręczne przywracanie.

### NixOS generacje
- Bootloader listuje wpisy z `/nix/var/nix/profiles/system`; każda generacja to link do store.
- `/etc` to symlink do `/nix/var/nix/profiles/system-*/etc` - działa bez migawek FS.
- Każda generacja ma własny `/nix/var/nix/profiles/system` - rollback to zmiana linku.

Co z powyższego NIE zadziała na Trinit:
- Nie ma systemd do uruchomienia `snapper-timeline.timer` - potrzebny cron lub ręka ręczna
- `grub-btrfsd` wymaga systemd do działania jako usługa - można uruchomić ręcznie lub zastąpić innym mechanizmem
- Timeshift w trybie btrfs wymaga layoutu `@`/`@home`, który trzeba ręcznie skonfigurować
- Brak logind/journald oznacza brak niektórych usług monitorujących stan systemu

## 3. ALTERNATYWY

| Alternatywa | Koszt/Złożoność | Obsługa jądra (linux-zen / linux-cachyos) |
|-------------|-----------------|------------------------------------------|
| LVM snapshots | Średnie - wymaga innego bootloadera lub patched grub; `grub-btrfs` nie obsługuje rollback LVM tak jak btrfs | linux-zen ma wsparcie LVM w kernelu; rollback przez LVM wolniejszy niż btrfs |
| ZFS snapshots + bootenv | Wysokie - wymiana bootloadera na `zfs-bootmenu` lub `grub-zfs-bootenv`; całkowita zmiana systemu plików | CachyOS domyślnie instaluje btrfs z snapperem (wiki.cachyos.org); ZFS nie jest domyślne |
| overlayfs jako mechanizm migawki | Niskie - hook `grub-btrfs-overlayfs` w mkinitcpio; initramfs udostępnia writable warstwę nad read-only snapshot | Działa z linux-zen i linux-cachyos - oba mają moduł btrfs; overlayfs działa na poziomie initramfs |

Wsparcie jądra:
- `linux-zen`: ma wsparcie btrfs wbudowane (modules.builtin zawiera btrfs)
- `linux-cachyos`: domyślnie btrfs z snapperem (wiki.cachyos.org); moduły wbudowane

## 4. HOOKI PACMANA

| Fakt | Źródło |
|------|--------|
| PostTransaction hooks nie uruchomią się, jeśli transakcja nie zostanie dokończona pomyślnie | pacman alpm-hooks(5) |
| AbortOnFail (tylko PreTransaction) może zatrzymać transakcję, jeśli hook wyjdzie non-zero | alpm-hooks(5) |
| snap-pac: PreTransaction tworzy snapshot przed transakcją, ale po syncu bazy pacmana | snap-pac man page |
| Brak domyślnego limitu czasu hooków w pacman | praktyka/alpm-hooks |

Przykładowy hook snap-pac (Pre/Post):
```
[Trigger] Operation = Upgrade/Install/Remove, Type = Package, Target = linux
[Action] When = PreTransaction, Exec = /usr/bin/snapper -c root create --type pre --description "pacman -Syu"
[Action] When = PostTransaction, Exec = /usr/bin/snapper -c root create --type post --pre-number <last_pre_snap>
```

## 5. DEFINICJA „DUŻEJ AKTUALIZACJI"

| Narzędzie | Heurystyka/próg | Liczby z dokumentacji |
|-----------|-----------------|-----------------------|
| Snapper timeline | NUMBER_LIMIT=50, NUMBER_LIMIT_IMPORTANT=10 | ArchWiki Snapper: TIMELINE_LIMIT_HOURLY=5, DAILY=7 |
| Timeshift | Retention Weekly=3 domyślnie | ArchWiki Timeshift: count_weekly=3 |
| Garuda Linux | Migawka przed każdą „dużą aktualizacją" (kernel, glibc, systemd) | własna konfiguracja snappera z limitami cleanup |
| NixOS | Każda generacja = „duża aktualizacja"; nixos-rebuild switch tworzy nową generację | NixOS Wiki |

Najlepsze praktyki: zawsze przy aktualizacji jądra (linux, linux-zen, linux-cachyos), glibc, systemd (jeśli używany); `pacman -Syu` z pakietami kernela zawsze → migawka pre/post.

## Pułapki (Pitfalls)

1. `/etc/machine-id` - musi istnieć przed startem dbus; przy rollbacku z migawki wartość może być nieprawidłowa.
2. Klucze SSH hosta w `/etc/ssh/ssh_host_*` - konflikty przy reconnect po rollbacku.
3. `/var/lib/systemd/random-seed` - stary losowy seed po rollbacku.
4. Dowiązania sprzętowe - urządzenia w `/dev/` po rollbacku mogą się różnić.
5. DKMS po rollbacku kernela - moduły zbudowane dla nowszego kernela nie zadziałają po rollbacku; trzeba przebudować moduły.
6. Baza pacmana w migawce vs rzeczywiste pakiety - rollback FS nie cofa automatycznie bazy pacmana (`/var/lib/pacman`); rozwiązanie: `/var/lib/pacman` musi zostać wykluczone z migawki lub oddzielony na osobny subwolumin, który nie jest rollbackowany. (Uwaga orkiestratora: oracle rekomenduje odwrotnie — bazę pacmana w subwoluminie `@`, żeby cofała się razem z plikami; rozstrzyga pytanie o rozdzielenie /var.)
7. `/etc/fstab` subvolid - po rollbacku numer subvolumenu się zmienia; używać `subvol=` zamiast `subvolid=`.
8. Hostname i machine-id - po rollbackie mogą się różnić.
