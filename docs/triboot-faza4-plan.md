# Triboot: faza 4 — boot z dysku i bramki przed ISO (plan oracle, 2026-12-15)

Cel: udowodnić boot z dysku (bez `-kernel`) dla GRUB i Triboota oraz zamknąć
migawki/rollback/`@failed` na prawdziwym FAT32 ESP. Do wykonania przed
budową ISO.

## Bramki

| # | Bramka | Wymaganie |
|---|---|---|
| 4a | GRUB bootuje z dysku | OVMF, ESP vfat, `grub-install`, fragment w `grub.cfg`, marker `fern.test=boot-disk-grub` w `/proc/cmdline`, `findmnt` wszystkich subwoluminów, `/home` nietknięty |
| 4b | Triboot bootuje z dysku | `EFI/fern/tribootx64.efi`, `EFI/fern/loader/loader.conf`, domyślny `fern.conf` z ESP-absolutnymi ścieżkami, marker `fern.test=boot-disk-triboot` |
| 4c | Migawka readonly z dysku | `create A`, boot wpisu A: `/` ro, brak pliku utworzonego po snapshocie, `/home` rw, `rootflags=subvol=@snapshots/<A>` |
| 4d | Promocja + `@failed` + powrót | `promote A` → boot nowego `@`; boot wpisu `@failed`; `promote` z powrotem → stan wraca; GRUB: `grub-mkconfig` przed rebootem |
| 4e | Power-off na FAT32 | `kill -9` QEMU w punktach commitu; `fsck.vfat -n`; brak wpisów-widm; wznowienie promocji z dziennika |
| 4f | Delete/prune, pełny ESP | brak martwych wpisów; pełny ESP = czytelny błąd preflight bez stanu częściowego; auto-prune |
| 4g | Pełny `-Syu` + dwa triggery hooka | krytyczny pakiet i ≥20 pakietów |

## Dowód, że to boot z dysku (nie `-kernel`)

1. argv QEMU zapisany w logu bez tokenów `-kernel`, `-initrd`, `-append`.
2. W gościu `/sys/firmware/efi` istnieje.
3. Marker `fern.test=boot-disk-*` występuje wyłącznie w wpisie na dysku.
4. Kontrola negatywna: zmiana tytułu wpisu / nazwy kernela na kopii obrazu
   zatrzymuje boot.

## Macierz zaliczenia

| Przypadek | GRUB | Triboot |
|---|---|---|
| default boot z dysku | musi | musi |
| migawka A readonly | musi | musi |
| po promocji nowy `@` | musi | musi |
| wpis `@failed` bootowalny | musi | musi |
| `@failed` promowany z powrotem | musi | musi |
| delete → brak martwego wpisu | musi | musi |
| power-off na FAT → boot działa | musi | musi |
| pełny ESP → czytelny błąd | musi | musi |

## Ustawienia obrazu testowego fazy 4

- ESP 1 GiB, `mkfs.vfat -F 32`, montowany `/boot/efi` (`umask=0077`).
- Pakiety: `grub`, `efibootmgr`, `triboot`, `fern-snap`, `dosfstools`.
- Runner: `scripts/qemu/run-btrfs-disk.sh` (OVMF z `/usr/share/edk2/x64/`,
  kopia `OVMF_VARS` per przebieg, bez `-kernel`).
- `@snapshots` montowany pod `/.snapshots`.

## Uwagi

- `loader.conf`: `EFI/fern/loader/loader.conf` (kod `boot.c:1664`); ścieżki
  `linux`/`initrd` w wpisach są bezwzględne względem korzenia ESP.
- `grub.cfg` musi być regenerowany po każdej zmianie migawek (W-4/K-3).
- Po fazie 4: trigger 20 pakietów, FE Installer 12c na dysku-ofierze,
  dopiero potem ISO.
