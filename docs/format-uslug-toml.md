# Format usług PlateOS (TOML)

To nasz własny, „ładny” format. Pliki `.service` z pakietów Archa czytamy
osobno i **nigdy ich nie modyfikujemy** — TOML jest tylko dla usług PlateOS.

## Gdzie leżą pliki

| Katalog | Kto czyta | Przeznaczenie |
|---|---|---|
| `/usr/lib/plateos/services/` | root | usługi systemowe PlateOS |
| `/etc/plateos/services/` | root | nadpisania administratora (mają priorytet) |
| `~/.config/plateos/services/` | użytkownik | usługi sesji (`trinit --user`) |

## Nazwa usługi

Nazwa bierze się z nazwy pliku: `dbus.toml` → `dbus.service`.
Dzięki temu `After = ["dbus.service"]` w innym pliku trafia w tę usługę,
tak samo jak w plikach z pakietów Archa.

## Przykład (minimum)

```toml
[Service]
ExecStart = "/usr/bin/labwc"
```

Tyle wystarczy. Reszta ma sensowne domyślne wartości.

## Pełny przykład

```toml
[Unit]
Description = "System bus DBus"
After = ["network.target"]
Wants = ["network.target"]

[Service]
Type = "notify"
ExecStart = "/usr/bin/dbus-broker-launch --scope system --audit"
ExecStop = "/usr/bin/dbus-broker-launch --scope system --audit --stop"
User = "messagebus"
Group = "messagebus"
Restart = "on-failure"
RestartSec = 2
Environment = ["DBUS_SYSTEM_BUS_ADDRESS=unix:path=/run/dbus/system_bus_socket"]
EnvironmentFile = ["-/etc/plateos/dbus.env"]
WorkingDirectory = "/"
RemainAfterExit = false

[Install]
WantedBy = ["multi-user.target"]
```

## Pola

### `[Unit]` — opis i zależności

| Pole | Typ | Znaczenie |
|---|---|---|
| `Description` | tekst | opis dla człowieka, np. w `trictl status` |
| `After` | lista tekstów | uruchom **po** tych usługach (tylko kolejność) |
| `Before` | lista tekstów | uruchom **przed** tymi usługami |
| `Requires` | lista tekstów | twarda zależność: jeśli tamta padnie, ta też jest zatrzymana |
| `Wants` | lista tekstów | miękka zależność: jeśli tamta padnie, ta działa dalej |
| `BindsTo` | lista tekstów | twarda zależność jak `Requires`, dodatkowo: awaria tamtej zatrzymuje tę |
| `PartOf` | lista tekstów | propagacja stop/restart (częściowo) |
| `OnFailure` | lista tekstów | usługi startowane po awarii tej usługi |
| `Upholds` | lista tekstów | podtrzymywanie tamtych usług (częściowo) |
| `Condition*…` | tekst | warunek (AND); prefiks `!` neguje, `|` = trigger OR |
| `Assert*…` | tekst | asercja: niespełnienie = błąd usługi |

Różnica `Requires` vs `Wants` jest ważna:
**`Requires` = „bez tego nie ma sensu”**, **`Wants` = „miło by było”**.

### `[Service]` — co i jak uruchomić

| Pole | Typ | Domyślnie | Znaczenie |
|---|---|---|---|
| `ExecStart` | tekst | **wymagane** | polecenie startowe (składnia jak w systemd) |
| `ExecStop` | tekst | brak | polecenie zatrzymania |
| `Type` | tekst | `simple` | `simple`, `oneshot`, `forking`, `notify`, `dbus`, `exec`, `idle` |
| `User` | tekst | root | użytkownik procesu |
| `Group` | tekst | grupa użytkownika | grupa procesu |
| `Restart` | tekst | `no` | `no`, `on-success`, `on-failure`, `always` |
| `RestartSec` | liczba (sekundy) | `0.1` | ile czekać przed restartem |
| `Environment` | lista `NAZWA=wartość` | puste | zmienne środowiska |
| `EnvironmentFile` | lista ścieżek | puste | pliki z `NAZWA=wartość`; `-` = brak pliku to nie błąd |
| `WorkingDirectory` | tekst | `/` | katalog roboczy |
| `RemainAfterExit` | bool | `false` | czy usługa zostaje „aktywna” po zakończeniu |
| `PIDFile` | tekst | brak | dla `Type = "forking"` |
| `BusName` | tekst | brak | dla `Type = "dbus"` |
| `WatchdogSec` | liczba (sekundy) | brak | usługa musi wysyłać `WATCHDOG=1` (notify) |
| `SuccessExitStatus` | lista kodów/sygnałów | `[0]` + sygnały | zakończenia uznawane za sukces |
| `RestartPreventExitStatus` | lista | puste | blokują restart |
| `RestartForceExitStatus` | lista | puste | wymuszają restart |
| `ExecStopPost` | lista poleceń | puste | wykonywane po zatrzymaniu |

### `[Install]` — gdzie podpiąć

| Pole | Typ | Znaczenie |
|---|---|---|
| `WantedBy` | lista tekstów | targety, które mają uruchamiać tę usługę |

W 0.1 znamy targety `multi-user.target` i `network.target`.
Inne (np. `bluetooth.target`) są traktowane jak pusty cel — nie wywalają startu.

## Składnia `ExecStart`

Ta sama co w systemd:

```toml
ExecStart = "/usr/bin/foo --opcja \"wartość ze spacją\""
```

Prefiksy (można łączyć):

| Prefiks | Znaczenie |
|---|---|
| `-` | błąd uruchomienia nie jest błędem usługi |
| `@` | pierwszy argument staje się `argv[0]` |
| `+` / `!` | pełne uprawnienia (ignoruje `User=`) — **używaj świadomie** |
| `:` | nie rozwijaj `$ZMIENNYCH` w argumentach |

## Zasady walidacji

Plik TOML jest **surowy** — w przeciwieństwie do `.service` z pakietów:

- brak `ExecStart` → **błąd**,
- nieznana sekcja albo literówka w nazwie pola → **błąd z nazwą pola**,
- nieznany `Type` / `Restart` → **błąd z listą dozwolonych wartości**,
- `Environment` bez `=` → **błąd**,
- komentarze `#` są dozwolone (to TOML).

Komunikaty są po polsku i mówią, co poprawić.

## Czego jeszcze nie ma (świadomie)

- `$ZMIENNE` i `%specyfikatory` w `ExecStart` — dojdzie później,
- `ExecStartPre=`/`ExecStartPost=` — jeszcze nieobsługiwane (luka w zgodności),
- `Condition*`, piaskownica (`Protect*`), limity — pomijane,
- timery, sockety, mounty — osobny etap.
