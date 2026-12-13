# Fern Linux — repozytorium pakietów (pacman)

Repozytorium pacmanowe dystrybucji Fern Linux. Obecnie zawiera tylko
pakiet **`trinit`** (własny init: PID 1 + menedżer usług).

## Użycie

W `/etc/pacman.conf` dopisz przed `[core]` ekrany repo:

```ini
[fern]
SigLevel = Optional TrustAll
Server = https://ace2821.github.io/fern-linux-pkgs
```

i zainstaluj: `sudo pacman -Sy trinit`

Uwaga: `TrustAll` jest tymczasowe (v0.1). Podpisywanie pakietów
kluczem GPG repo jest planowane; do tego czasu repo jest niepodpisane.

## Publikowanie nowej wersji trinita

Z checkoutu FernLinux: `./scripts/publish-pkgs.sh` — buduje pakiet
z `trinit/`, wrzuca źródła na gałąź `main`, a pakiet i bazę repo
(`fern.db.tar.gz`) na gałąź `gh-pages` (GitHub Pages).
