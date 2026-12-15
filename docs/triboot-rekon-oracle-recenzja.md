# Recenzja bezpieczeństwa rollbacku Triboot (oracle, przed publikacją pakietu)

Zakres: `trinit/fern-snap/src/**`, `trinit/trinit-core/src/snapshot/**`, `packaging/fern-snap/**`, test integracyjny. Werdykt: architektura sensowna, kod w żadnej ścieżce nie rusza `@home`/`@var_cache`/`@var_log`/`@tmp`, id migawki walidowane przed złożeniem ścieżki. **Do publikacji pakietu — NIE, są 3 blokery krytyczne.**

## KRYTYCZNE

- **K-1. Promocja: okno bez `@` po kill -9/utracie zasilania** (`snapshots.rs:cmd_promote`): po `mv @ → @failed-<ts>` i śmierci procesu zostaje brak `@`, niewidoczny dla `collect_snapshots` (skanuje tylko `@snapshots/`) `@failed` bez metadanych i wpisów — system niebootowalny bez ręcznego `mv` z live. Zalecenie: trwały dziennik intencji promocji w top-level (atomowo + sync, z etapami), wykrywanie niedokończonej promocji na starcie operacji mutujących, `@failed` rejestrowany jako pełna migawka (ro snapshot do `@snapshots/<ts>-failed` + meta + kopie kernela ESP + wpisy) = „cofnij cofnięcie”.
- **K-2. Brak blokady współbieżności** (cały `snapshots.rs`): wyścigi create/create (TOCTOU w `unique_snapshot_id`; przegrany cleanup usuwa migawkę zwycięzcy przez `snapshot_created=true`), create/prune (wpis-widmo Triboota), dwie promocje (ostatni zapis fragmentu GRUB wygrywa). Zalecenie: jedna ekskluzywna blokada (`flock` np. `/run/fern-snap/lock`) obejmująca każdą operację mutującą, tryb nieblokujący z czytelnym błędem; atomowa rezerwacja id.
- **K-3. Domyślny wpis Triboota dla `@` nigdy nieregenerowany**: powstają tylko wpisy per-migawka; po promocji/aktualizacji kernela domyślny wpis może wskazywać stary kernel z ESP przy nowych modułach (klasyczny mismatch). Dla GR UB fragment pisany domyślnie do `<esp>/grub.d/40_fern-snapshots`, a żaden kod go nie konsumuje w rzeczywistym `grub.cfg`. Zalecenie: przy promocji regenerować kopie kernela/initramfs bieżącego `@` na ESP + domyślny wpis Triboota (`subvol=@`); dla GRUB dopiąć włączenie fragmentu (+ test bootu z dysku obu bootloaderów).

## WYSOKIE

- **W-1. Metadane przed „commit”**: migawka przerwana po zapisie meta wygląda na zdrową (brak kopii kernela ESP/wpisu). Zalecenie: znacznik ukończenia (meta publikowana atomowo przed wpisem albo pole complete), `collect_snapshots` weryfikuje istnienie subwoluminu i kopii ESP; niepełne = uszkodzone/osierocone.
- **W-2. Retencja może usunąć jedyną migawkę; `size_gib` stale liczony raz**: ochrona „jedynej pre-update” nie obejmuje jedynej manual/install; dwie stare pre-update obie do usunięcia. Rozmiar exclusive tuż po snapshocie ≈ meta — limit procentowy martwy. Zalecenie: nigdy nie usuwać ostatniej ani najnowszej migawki; `prune` przelicza rozmiary na żywo (`show -b` per migawka).
- **W-3. Para kernel/initramfs alfabetycznie** (`find_kernel_files`): może wziąć fallback-initramfs; meta (`uname -r`) może kłamać. Zalecenie: wybór po zgodności wersji z kernelem z metadanych/`uname -r`, odrzucać niejednoznaczne.
- **W-4. ESP bez preflightu miejsca i bez auto-prune**: ~10 migawkek × 100–200 MB > typowe ESP; `create` pada późno, hook fail-closed blokuje aktualizacje do ręcznego czyszczenia; kopie ESP robione też dla GRUB (zbędne). Zalecenie: preflight miejsca (ESP + partycja btrfs) przed snapshotem, auto-prune po udanym create, kopie ESP tylko dla ścieżki Triboota.
- **W-5. Root bez czyszczenia środowiska**: `FERN_SNAP_BIN` honorowane przez proces root, narzędzia po nazwie z PATH. Zalecenie: ignorować env-hijack dla roota, bezpieczne PATH/absolutne ścieżki narzędzi, kontrola euid=0 dla operacji mutujących.
- **W-6. Symlinki pod `@snapshots/<id>`**: `btrfs subvolume delete` podąża za symlinkiem; `atomic_write` tmp przewidywalna nazwa. Zalecenie: weryfikacja tożsamości subwoluminu (UUID z metadanych, brak symlinka po `symlink_metadata`), tmp z `O_EXCL` i losową nazwą.
- **W-7. Błędy po punkcie bez powrotu raportowane jak porażki**: `sync_disk()?`/`collect_snapshots()?` po utworzeniu nowego `@` zwracają błąd bez dopisku „promocja wykonana” — automatyka może ponowić. Zalecenie: po utworzeniu `@` każdy błąd = raport stanu końcowego; rozważyć odmowę promocji migawki bootowanej.
- **W-8. Cichy rollback `/etc`**: raportowana tylko różnica `snapshots.enabled`. Brak raportu: machine-id (równe/różne), klucze hosta SSH, `/etc/NetworkManager/system-connections`, pełny diff `[snapshots]`, zakres cofanych danych. Zalecenie: raport przed/po promocji (bez drukowania wartości sekretów).

## ŚREDNIE

- **S-1.** Brak `sync` przed snapshotem (`sync_disk` dopiero po) — brak gwarancji spójności aplikacyjnej dla ręcznego create; zalecenie: sync PRZED, komunikat bez fsfreeze.
- **S-2.** Trwałość na FAT: błąd fsync katalogu ignorowany; zalecenie: błąd etapu albo `syncfs` ESP przed krokiem commit; test power-off na FAT w QEMU.
- **S-3.** Błędy sprzątania po create częściowo połykane (`let _ =`) → osierocone metadane-widma; zalecenie: każdy błąd sprzątania do raportu.
- **S-4.** `prune` przerywa się na pierwszym błędzie i nie regeneruje fragmentu GRUB → martwe wpisy; zalecenie: kontynuować plan, zbierać błędy, regeneracja w każdym wyjściu.
- **S-5.** Ochrona migawki bootowanej zależy od kruchego parsowania `/proc/cmdline`; przy niejednoznacznym zapisie odmawiać prune/delete zamiast zakładać boot z `@`.
- **S-6.** Flagi `--top/--esp/...` w `sudo fpkg` poszerzają uprawnienia poza katalog instalacyjny; zalecenie: w trybie fpkg/hooka odrzucać/whitelistować flagi testowe.
- **S-7.** Brak weryfikacji, że `@home` itd. to osobne subwoluminy top-level (zwykły katalog w `@` byłby cofany rollbackiem). Zalecenie: preflight w executorze/instalatorze jako błąd etapu.
- **S-8.** `package_changes` zawsze puste — raport promocji wprowadza w błąd; wypełniać z transakcji (hook widzi nazwy; wersje „przed” z bazy pacmana PRZED transakcją) albo usunąć obietnicę z dokumentacji.
- **S-9.** Heurystyka hooka pomija ryzykowne aktualizacje spoza listy krytycznej (np. mesa/sterowniki przy <20 pakietów w -Syu); do nazwania w dokumentacji użytkownika; zweryfikować w QEMU dwa triggery (libalpm).
- **S-10.** Globalny `sync` po każdym kroku ciężki; rozważyć `syncfs` właściwego FS.

## NISKIE

- **N-1.** Metadane/opisy 0644 (root-owned 0755 katalog) — zalecenie 0600 dla `.meta/*` i `.desc`; opis widoczny w `ps`/logach.
- **N-2.** Znaki kontrolne/ESC w `--description` wypisywane wprost przez `list` (tylko `\n/\r` czyszczone) — odrzucać/neutralizować.
- **N-4.** Scriptlet: `cp` bez jawnego chmod/właściciela, podążanie za dangling symlinkiem przy braku pliku.
- **N-5.** PKGBUILD bez `check()`; sumy `SKIP` (świadome, własne źródła — ustalić źródło tarballa przy publikacji); dopisać jawne zależności `mount`/`sync`/`mv` (bazowe pakiety, teraz tylko pośrednie).
- **N-6.** `cmd_hook_pre` czyta config dwukrotnie (decyzja vs create) — ujednolicić; wiek od UTC vs lokalny przy granicy dnia.

## Warunki publikacji (oracle)

1. Blokada współbieżności (K-2). 2. Promocja odporna na przerwanie + bootowalny `@failed` (K-1). 3. Domyślny wpis Triboota regenerowany przy promocji + udowodniony fragment GRUB + test bootu z dysku obu bootloaderów na prawdziwym FAT32 (K-3, S-2). 4. Znacznik ukończenia + walidacja istnienia w `collect_snapshots` (W-1). 5. Retencja: ochrona ostatniej/najnowszej, żywe przeliczanie rozmiarów w prune, preflight ESP, auto-prune po create (W-2, W-4). 6. Para kernel/initramfs po wersji (W-3). 7. Higiena procesu root (W-5). 8. Weryfikacja tożsamości subwoluminu + `O_EXCL` tmp (W-6). 9. Raport skutków rollbacku (W-8) + annotowane błędy po punkcie bez powrotu (W-7). 10. Testy fault-injection: kill -9/power-off na każdym etapie create/promote, równoległe operacje, pełne ESP, uszkodzone metadane w trakcie prune, promocja bootowanej, boot z dysku po promocji (GRUB+Triboot), plik /home sprzed/po, zgodność pary kernel↔initramfs↔moduły.
