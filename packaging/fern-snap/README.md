# Pakiet `fern-snap` — silnik migawki btrfs Fern Linux

Zawartość:

- `PKGBUILD` — pakiet `fern-snap` (binarki `fern-snap` i `fpkg` z workspace
  `trinit/`, budowanie jak `packaging/trinit/PKGBUILD`:
  `cargo build --release --locked -p fern-snap` z tarballa
  `trinit-0.1.0.tar.gz`).
- `50-fern-snap-pre.hook` — hook alpm `PreTransaction` z `AbortOnFail`
  i `NeedsTargets`: woła `/usr/bin/fern-snap hook-pre` przed każdą
  transakcją; hook decyduje po liście pakietów ze stdin (krytyczne
  pakiety `linux*`/`glibc`/`trinit`/`fpkg`/`fern-snap` albo ≥20 pakietów
  = duża aktualizacja) i robi migawkę tylko wtedy.
- `fern.toml.default` — domyślny `/etc/fern.toml` instalowany przez
  scriptlet wyłącznie przy braku pliku (pakietowo w
  `/usr/share/fern/fern.toml.default`, `backup=()`).
- `fern-snap.install` — scriptlet `post_install`/`post_upgrade` jak wyżej.

Kod binarek: `trinit/fern-snap/` (crate workspace). Test integracyjny na
prawdziwym obrazie btrfs: `trinit/fern-snap/tests/integration-btrfs.sh`.

## Wymagania konfiguracji systemu (ważne)

- **GRUB:** `fern-snap` generuje fragment `/boot/grub.d/40_fern-snapshots`
  (menuentry `@` + wpisy migawki). GRUB go nie czyta sam — trzeba go wciągnąć
  do `grub.cfg`, np. dopisując `source /boot/grub.d/40_fern-snapshots` do
  `/etc/grub.d/40_custom` i uruchamiając `grub-mkconfig -o /boot/grub/grub.cfg`
  (albo wpis `source` w `grub.cfg`). Katalog docelowy zmienia flaga
  `--grub-dir` (testy: `--target-root`).
- **Triboot:** wpisy migawki leżą w `<ESP>/loader/entries/<id>.conf`,
  kopie kernela/initramfs w `<ESP>/EFI/fern/kernels/<id>/`, a domyślny wpis
  bieżącego systemu w `<ESP>/loader/entries/fern.conf` (kopie w
  `<ESP>/EFI/fern/boot/`, regenerowane przy promocji). Ścieżki `linux`
  i `initrd` w `.conf` są absolutne na ESP (`/EFI/fern/...`).
  `loader.conf` (`default`, `timeout`) dostarcza instalator w
  `<ESP>/loader/loader.conf` — Triboot czyta wyłącznie ten katalog
  (potwierdzone bootem z dysku; `EFI/fern/entries` jest ignorowany).
- **Układ:** `@` (system), `@home`, `@snapshots`, `@var_cache`, `@var_log`,
  `@tmp` jako subwoluminy top-level; `@home` i pozostałe muszą być wpisane
  w `fstab` przez `subvol=` (create/promote sprawdzają to preflightem).
- **Quota:** `create`/`prune` włączają quotę btrfs (idempotentnie)
  i czekają na zakończenie rescana; instalator (12b) powinien włączyć ją
  przy zakładaniu układu, żeby pierwszy rescan nie odbywał się w hooku.
- **GRUB a kopie ESP:** kopie kernela na ESP powstają tylko dla
  `--bootloader triboot` (domyślnie); dla `grub` są pomijane, co odnotowuje
  się w metadanych migawki.
- **Lista zmian pakietów:** metadane migawki mają dziś puste
  `package_changes` (transakcja jeszcze się nie wykonała, a pary
  przed/po nie ma gdzie zapisać) — wypełni je faza `fpkg`.
