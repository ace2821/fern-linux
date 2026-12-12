# Komendy Fern Linux

Ustalone z właścicielem projektu. **Nie zmieniaj nazw ani flag bez pytania**
(zasada 0a w `AGENTS.md`).

## `trictl` — sterowanie Trinitem

Nazwa to `trictl` (nie `trinitctl`, nie `sv`). Styl podobny do `systemctl`,
ale bez udawania, że jesteśmy systemd.

| Komenda | Znaczenie | Stan |
|---|---|---|
| `trictl status` | co działa, co padło, co jest w trakcie | działa (5c) |
| `trictl start <usługa>` | uruchom jedną usługę | działa (5c) |
| `trictl stop <usługa>` | zatrzymaj jedną usługę | działa (5c) |
| `trictl restart <usługa>` | zatrzymaj i uruchom ponownie | działa (5c) |
| `trictl reload` | przeładuj usługi notify-reload (SIGUSR1) | działa (5c) |
| `trictl poweroff` | grzeczne wyłączenie (PID 1 wyłącza maszynę w QEMU od etapu 6) | działa (5c, 6) |
| `trictl reboot` | restart komputera (RB_AUTOBOOT przez PID 1) | działa (5c, 6) |
| `trictl --version` | wersja | działa |

`trictl` rozmawia z `trinitd` przez gniazdo Unix
`/run/trinit/control.sock` (zmienna `TRINIT_CONTROL_SOCK` je zmienia,
np. w testach). Dostęp mają tylko właściciel menedżera i root
(`SO_PEERCRED`).

Aktualny `status` (jedna linia na usługę):

```text
dbus.service running 412 3s
network-manager.service running 501 2s
bluetooth.service failed - -
```

## `trinit-parse` — podgląd i diagnostyka

Nic nie uruchamia, nie wymaga roota. Dwa tryby:

| Komenda | Znaczenie |
|---|---|
| `trinit-parse <plik.service\|plik.toml>` | pokazuje, jak Trinit rozumie usługę |
| `trinit-parse --plan <katalog\|pliki>` | pokazuje fale startu i braki w zależnościach |

Przykład planu:

```text
Plan startu: 3 usług w 2 falach

Fala 1 (równolegle, 2):
  dbus.service
  labwc.service

Fala 2 (równolegle, 1):
  network-manager.service
```

## `trinitd` — menedżer usług

Uruchamiany przez PID 1. Na hoście można go wywołać ręcznie, np. do
testów. Nie wymaga gniazda sterowania.

| Komenda | Znaczenie | Stan |
|---|---|---|
| `trinitd <katalog>` | startuje usługi z katalogu według planu | działa (część 1) |
| `trinitd <katalog> --log-dir <katalog>` | gdzie zapisywać logi usług | działa |
| `trinitd <katalog> --target <target>` | transakcja bootu (tylko WantedBy + Requires/Wants) | działa (5b) |
| `trinitd --version` | wersja | działa |

Etap 5b: startuje typy simple/exec/idle/oneshot/forking/notify/
notify-reload/dbus, działa `User`/`Group`, `Restart=`, watchdog,
warunki i transakcja targetu. Sygnały do menedżera: `SIGTERM`/`SIGINT`
= stop, `SIGUSR1` = reload usług notify-reload.

Logi: `trinitd` wypisuje `[START ]`, `[ READY ]`, `[RESTART]`,
`[RELOAD]`, `[  OK  ]`, `[ FAIL ]`, `[ KONIEC]`, `[ POMIN]`,
`[ UWAGA]`, `[STOP  ]`, `[ ZATRZYMANY]`, `[ POST ]`; plik na usługę.
Proces zatrzymany przez menedżera na `SIGTERM` nie jest błędem.

Przykład:

```bash
trinitd /tmp/uslugi --log-dir /tmp/uslugi-logs
```

## `trinit` — PID 1

Nie ma komend dla użytkownika. Uruchamia go jądro (`init=/usr/bin/trinit`).
Sterowanie wyłączeniem odbywa się przez `trictl poweroff` / `trictl reboot`.

## `trinitd` — menedżer

Uruchamiany przez `trinit` jako proces potomny. Nie wywołujemy go ręcznie
w docelowym systemie (w testach na hoście — tak, etap 5). Komendy
(`trinitd <katalog>`) opisuje sekcja powyżej.

## Skrypty pomocnicze

| Skrypt | Do czego |
|---|---|
| `scripts/bench-parse.sh` | mierzy narzut parsowania i planu (`docs/wydajnosc.md`) |
| `scripts/qemu/run.sh` | uruchamia Fern Linux w QEMU (etap 6; tryb `stdio` = konsola interaktywna) |
| `scripts/qemu/console_probe.py` | automatyczna sonda konsoli gościa: komendy + poweroff |
