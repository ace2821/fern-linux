# Format `fern.toml` — globalna konfiguracja Fern Linux

`fern.toml` to jeden plik konfiguracyjny całego systemu (migawki, a w przyszłości:
pakiety `fpkg`, kernele, źródła AUR). Autorytatywna kopia żyje w ** `@/etc/fern.toml`**
— wewnątrz subwoluminu systemowego `@`, więc migawka tworzy jego kopię naturalnie
(przez snapshot `@`), a po rollbacku/promocji wraca wersja pliku sprzed aktualizacji.

Ten dokument opisuje **pełny projekt pliku**. Działająca jest dziś tylko sekcja
`[snapshots]` (faza 0 migawki Triboot — czysty model w
`trinit-core/src/snapshot/`, bez executora `btrfs`). Pozostałe sekcje są projektem
na przyszłe funkcje: parser je dziś ignoruje z ostrzeżeniem, nie błędem.

## Pełny przykład (wszystkie sekcje)

```toml
# /etc/fern.toml — Fern Linux
# Sekcje poniżej [snapshots] są na razie tylko projektem formatu:
# parser je ignoruje (z ostrzeżeniem w logu), nic jeszcze nie robią.

[snapshots]
enabled = true
max_count = 10
max_age_days = 14
max_disk_percent = 20
on_error = "fail-closed"

# --- PRZYSZŁOŚĆ: fpkg (wrapper na pacmana) ---
# Migawka przed transakcją. Kształt do dopracowania w fazie 6 migawki;
# dziś executor/hook alpm jeszcze tego nie czyta.
[fpkg]
snapshot_before_update = true
# Tylko „duża” aktualizacja robi migawkę automatycznie (próg = liczba pakietów
# albo rozmiar pobrania — decyzja fazy 6; 0 = zawsze, niezależnie od rozmiaru).
large_update_threshold_packages = 0

# --- PRZYSZŁOŚĆ: wybór kernela ---
# Instalator/FE wybiera pakiet kernela (np. CachyOS) zamiast twardego linux-zen.
# Migawka kernela nie wymaga — obejmuje pliki kernela takie, jakie są.
[kernels]
preferred = "linux-zen"

# --- PRZYSZŁOŚĆ: skaner źródeł AUR ---
[aur]
enabled = false
```

## Sekcja `[snapshots]` (obsługiwana)

| Pole | Typ | Domyślnie | Zakres | Znaczenie |
|---|---|---|---|---|
| `enabled` | bool | `true` | — | Czy migawki są włączone. `false` wstrzymuje tworzenie migawki przed aktualizacją **i** politykę retencji (żadna migawka nie jest usuwana). |
| `max_count` | liczba całkowita | `10` | 1–100 | Maks. liczba migawki. Nadmiar usuwamy od najstarszej (patrz „Retencja”). |
| `max_age_days` | liczba całkowita | `14` | 1–365 | Maks. wiek migawki w dniach. Wiek **ściśle większy** niż limit = kandydat do usunięcia (wiek równy limitowi zostaje). |
| `max_disk_percent` | liczba całkowita | `20` | 1–100 | Maks. procent dysku zajmowany przez wszystkie migawki razem: `100 * suma rozmiarów migawki / rozmiar partycji btrfs`. Nadmiar usuwamy od najstarszej, aż procent wróci do limitu. |
| `on_error` | tekst | `"fail-closed"` | `fail-closed`, `fail-open` | Co zrobić, gdy migawka przed aktualizacją się nie utworzy. `fail-closed` = przerywamy transakcję z czytelnym komunikatem (nie aktualizujemy bez zabezpieczenia). `fail-open` = głośno logujemy i kontynuujemy bez migawki. |

Brak sekcji `[snapshots]` albo brak pola w sekcji oznacza wartość domyślną
z tabeli powyżej. Pusty plik to też poprawna konfiguracja (same domyślne).

### Parser: ścisły dla `[snapshots]`, leniwy dla reszty

Decyzja przyjęta świadomie (i utrwalona w testach modułu):

- **Ścisły dla `[snapshots]`:** błędny typ (`enabled = "tak"`, `max_count = 2.5`),
  wartość spoza zakresu, nieznane pole (`max_countt`) albo nieznana wartość
  `on_error` to **błąd po polsku z nazwą pola** — literówkę widać od razu,
  tak jak w parserze usług TOML (`toml_unit.rs`).
- **Leniwy dla reszty pliku:** sekcje `[fpkg]`, `[kernels]`, `[aur]` i dowolne
  inne sekcje oraz klucze najwyższego poziomu są **ignorowane, nie są błędem**.
  Parser zwraca je jako ostrzeżenia (`FernConfig.warnings`); wywołujący
  (executor/hook) wypisuje każde jako `[ UWAGA] ...`. Dzięki temu przyszłe
  sekcje wolno wpisać do pliku już dziś, a starszy parser ich nie wysypie.
- Biblioteka (`trinit-core`) sama nic nie loguje i nie uruchamia procesów —
  tylko parsuje i waliduje. Wykonanie robi osobne narzędzie executora.

## Zasady migawki

1. **Migawka obejmuje tylko system (`@`).** Nigdy `/home`: `/home` to osobny
   subwolumin `@home`, rollback go nie dotyka i nie cofa. Migawki mieszkają
   top-level jako `@snapshots/<id>` (nie zagnieżdżone w `@`, inaczej migawka
   zawierałaby sama siebie). `/var/lib/pacman` cofa się razem z `@` (inaczej
   baza pacmana rozjeżdżałaby się z plikami), a `/var/cache` i `/var/log`
   są osobnymi subwoluminami poza migawką — przetrwają rollback.
2. **Kopia `fern.toml` w migawce jest przez `@`.** Plik `@/etc/fern.toml`
   migawkuje się razem z systemem. Pułapka semantyczna: jeśli po złej
   aktualizacji wyłączysz migawki w `fern.toml` i zaraz potem wypromujesz
   migawkę sprzed wyłączenia, ustawienie „wyłączone” znika — promocja
   (przyszły executor) powinna to zgłosić diffem configu, nie po cichu.
3. **Metadane migawki żyją poza migawką:** `@snapshots/.meta/<id>.toml`
   (nie podlegają migawkowaniu). Inaczej listowanie migawki wymagałoby
   montowania każdej z nich tylko po to, żeby odczytać opis.
4. **Wyłączalność:** `enabled = false` w bieżącym `@/etc/fern.toml` wyłącza
   tworzenie kolejnych migawki i sprzątanie (retencję). Wpisów bootloadera
   dla istniejących migawki nie kasuje — istniejących migawki wolno dalej
   bootować i promować ręcznie.

## Retencja (polityka usuwania)

Czysta funkcja w `trinit-core::snapshot::retention`: wejście to lista migawki
+ id migawki bootowanej + dzisiejsza data + rozmiar dysku; wyjście to decyzje
„usuń/zostaw” z powodem dla każdej migawki oraz kolejność usuwania.

- Trzy limity działają **razem** (liczba, wiek, procent dysku): migawka spełnia
  politykę tylko wtedy, gdy mieści się we wszystkich trzech.
- Kolejność usuwania: najpierw **uszkodzone** (nieparsowalna data albo zły
  rozmiar — executor przekazuje takie jawnie), potem przekroczenie wieku,
  potem nadmiar liczby, potem nadmiar procentu dysku. W każdym etapie
  **od najstarszej**, przy remisie po `id` (kolejność powtarzalna).
  Pierwsza przyczyna wygrywa.
- **Twarde zabezpieczenia (wygrywają z każdym limitem):**
  - migawka, z której system aktualnie bootuje — nigdy nieusuwalna;
  - **jedyna** migawka `pre-update` na liście — nigdy nieusuwalna
    (gdy jest ich więcej, starsze odejdą według limitów);
  - `enabled = false` — zostawiamy wszystko.
- Limity mogą więc zostać przekroczone, gdy wszystkie pozostałe migawki
  są chronione — to świadome: ochrona ratunku jest ważniejsza niż limit.

## Metadane migawki (`info.toml`)

Jeden plik per migawka, TOML w obie strony (serializacja w module
`snapshot::metadata`). Przykład:

```toml
id = "20261214-183000"
created_at = "2026-12-14T18:30:00+01:00"
reason = "pre-update"
bootloader = "grub"
kernel = "6.12.4-1-zen"
size_gib = 1.5
subvolume_path = "@snapshots/20261214-183000"

[[package_changes]]
name = "linux-zen"
old_version = "6.12.3-1"
new_version = "6.12.4-1"

[[package_changes]]
name = "nowy-pakiet"
new_version = "1.0-1"
```

Pola:

| Pole | Znaczenie |
|---|---|
| `id` | Znacznik czasu migawki; jednocześnie nazwa katalogu `@snapshots/<id>`. |
| `created_at` | Data utworzenia ISO 8601 (data albo data z czasem i strefą `Z`/`±HH:MM`). |
| `reason` | `pre-update`, `manual`, `install` albo `pre-install`. |
| `bootloader` | `grub` albo `triboot`. |
| `kernel` | Wersja kernela, np. `uname -r` w momencie tworzenia. |
| `size_gib` | Rozmiar migawki w GiB — dana wejściowa executora (np. z `btrfs subvolume show`), biblioteka go nie mierzy. |
| `subvolume_path` | Zawsze `@snapshots/<id>` — walidacja odrzuca inne ścieżki (w tym `@home`). |
| `package_changes` | Lista zmian pakietów: `name`, opcjonalnie `old_version` (brak = instalacja pakietu) i opcjonalnie `new_version` (brak = usunięcie pakietu). Przynajmniej jedna wersja musi istnieć; nazwy nie mogą się powtarzać. |

Format jest nasz własny, więc parser jest ścisły: nieznane pole w `info.toml`
to błąd po polsku z nazwą pola.

## Wpisy bootloadera (generowane jako tekst)

Generatory w `trinit-core::snapshot::entries` zwracają czysty tekst;
zapis na ESP robi executor. Wybór migawki jedzie w linii poleceń jądra jako
`rootflags=subvol=@snapshots/<id>` oraz `init=/usr/bin/trinit` —
subwolumin podstawia hook initramfs.

GRUB (kernel czytany z subwoluminu migawki, zero duplikacji):

```text
menuentry 'Fern Linux (migawka 20261214-183000 — przed aktualizacją)' {
    linux /@snapshots/20261214-183000/boot/vmlinuz-linux-zen root=UUID=1111-2222 rootflags=subvol=@snapshots/20261214-183000 ro init=/usr/bin/trinit
    initrd /@snapshots/20261214-183000/boot/initramfs-linux-zen.img
}
```

Triboot / systemd-boot (plik `.conf`; kernel i initramfs muszą leżeć na ESP,
bo ten bootloader nie czyta kernela z btrfs — executor kładzie tam kopie
per migawka):

```text
title Fern Linux (migawka 20261214-183000 — przed aktualizacją)
linux /fern/20261214-183000/vmlinuz-linux-zen
initrd /fern/20261214-183000/initramfs-linux-zen.img
options root=UUID=1111-2222 rootflags=subvol=@snapshots/20261214-183000 ro init=/usr/bin/trinit
```

## Status i granice tej fazy

- Faza 0 (ten dokument + moduł `snapshot`): parser, model, retencja,
  generatory tekstu — wszystko testowane na hoście, bez QEMU i bez roota.
- Poza zakresem: wywołań `btrfs`, zapisu na ESP, hooka alpm/mkinitcpio,
  narzędzia `fern-snap` — to robią osobne binarki/skrypty w kolejnych fazach
  (patrz `docs/triboot-rekon-oracle.md` §5).
- Format entries Triboota zweryfikowano na klonie `build/triboot-src`:
  zgodność 1:1 ze systemd-boot (`.conf`: `title`/`linux`/`initrd`/`options`),
  kernel+initramfs migawki muszą leżeć na ESP jako kopie per migawka —
  patrz `docs/triboot-rekon-triboot-format.md`.
