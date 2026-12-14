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
