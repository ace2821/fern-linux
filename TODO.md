# TODO.md — najbliższe zadania (każde na maks. 1 sesję)

Zasada: **jedno zadanie = jeden etap pracy**. Zaczynaj od góry. Zadanie
zrobione → odhacz `[x]`, dopisz datę i jedno zdanie, jak sprawdzić, że działa.
Nie zaczynaj następnego bez "ok" właściciela.

Stan na dziś: **zadania 1–4 zrobione, zadanie 5 następne**.

---

## 1. [x] Struktura repo + dokumenty — 2026-12-12

Powstały: `AGENTS.md`, `PLAN.md`, `TODO.md`, katalogi, `.gitignore`,
repozytorium git.

**Jak sprawdzić:** `ls -R ~/PlateOS` pokazuje strukturę z `AGENTS.md`.

---

## 2. [x] Doinstalować narzędzia — 2026-12-12

Zainstalowane: `rustup` (Rust 1.100.1, stable), `qemu-desktop`, `archiso`,
`edk2-ovmf` (QEMU/archiso — patrz adnotacja w commicie etapu 1; jeśli
któryś pakiet się nie pobrał, powtórz:
`sudo pacman -S --needed qemu-desktop archiso edk2-ovmf`).

**Jak sprawdzić:** `cargo --version` → `cargo 1.100.1`;
`qemu-system-x86_64 --version`; `mkarchiso -v --help` (pierwsze linie bez błędu).

**Uwaga:** instalacja wyszła poza folder projektu (za zgodą właściciela).
Odinstalowanie: `sudo pacman -Rns rustup qemu-desktop archiso edk2-ovmf`.

---

## 3. [x] Szkielet Cargo workspace — 2026-12-12

Workspace: `trinit-core` (biblioteka), `trinit` (PID 1, szkielet),
`trinitd` (menedżer, szkielet), `trinitctl` (narzędzie, szkielet).
Profil release: `panic = "abort"`, `opt-level = "z"`, `lto`, `strip`.
`trinit-core` ma `#![forbid(unsafe_code)]`.

**Jak sprawdzić:** `cargo run -p trinit` wypisuje "Trinit 0.1 — PID 1 (szkielet)".

---

## 4. [x] Parser INI: sekcje, klucze, komentarze — 2026-12-12

Plik `trinit/trinit-core/src/unit/ini.rs`. Obsługa `[Sekcja]`, `klucz=wartość`,
komentarzy `#` i `;`, pustych linii, wielu wystąpień klucza, końców linii
CRLF. 14 testów jednostkowych + 2 integracyjne na prawdziwych plikach Archa.

**Jak sprawdzić:** `cd trinit && cargo test` — 16 testów zielonych.
Dodatkowo: `target/debug/trinitctl parse <plik.service>` na 313 plikach
z `/usr/lib/systemd/system/` — 0 błędów.

---

## 5. [ ] Parser INI: kontynuacja linii i wartości

**Status:** kontynuacja linii i cytowanie w wartościach są już zrobione
w zadaniu 4 (łączenie `\` jednym odstępem, testy). Zostaje:
- upewnić się, że wartości z `\` w środku (np. `ExecStart=/bin/sh -c "a \\"`)
  nie psują parsowania — dopisać przypadek testowy,
- udokumentować w `docs/decyzje.md` zachowanie dla linii kończącej się
  dwoma backslashami (`\\` na końcu to też kontynuacja — sprawdzić, jak
  zachowuje się systemd, i opisać).

**Jak sprawdzić:** `cargo test -p trinit-core` + wpis w `docs/decyzje.md`.

---

## 6. [ ] Parser `ExecStart`: prefiksy i dzielenie argumentów

Prefiksy `-`, `@`, `+`, `!`; dzielenie po spacjach z poszanowaniem
cudzysłowów; ścieżka + argumenty jako `Vec<String>`.
Testy: `-@/usr/bin/foo "a b" c`.

**Jak sprawdzić:** `cargo test -p trinit-core` — przypadki z `docs/decyzje.md`.

---

## 7. [ ] Parser `.service`: model usługi

Typy `Unit`, `ServiceConfig`, `InstallConfig`, enumy `ServiceType`
i `RestartPolicy`. Mapowanie kluczy: `Description`, `ExecStart`, `ExecStop`,
`User`, `Group`, `Restart`, `RestartSec`, `After`, `Before`, `Requires`,
`Wants`, `Environment`, `EnvironmentFile`, `WorkingDirectory`, `Type`,
`RemainAfterExit`, `WantedBy`.
Nieznane klucze: zapisane jako "nierozpoznane" (nie wywalają parsera).

**Jak sprawdzić:** testy na 5 plikach z `/usr/lib/systemd/system/`.

---

## 8. [ ] CLI `trinit-parse`

Małe narzędzie: `trinit-parse <plik.service>` wypisuje sparsowaną usługę
(czytelnie, po ludzku). Służy tylko do debugowania.
Do repo kopiujemy 5 fixtures z Archa (`trinit/tests/fixtures/`).

**Jak sprawdzić:** `cargo run -p trinit-parse -- trinit/tests/fixtures/dbus.service`
pokazuje sensowny `ExecStart` i zależności.

---

## 9. [ ] Model TOML + loader + walidacja

`docs/format-uslug-toml.md` z przykładem, loader `serde` + `toml`,
walidacja z czytelnymi błędami po polsku. TOML i `.service` dają ten sam typ.

**Jak sprawdzić:** `cargo test` + CLI czyta `services/system/*.toml`.

---

## 10. [ ] Graf zależności + plan startu

`After`/`Before`/`Requires`/`Wants`/`WantedBy` → graf, sortowanie
topologiczne, wykrywanie cykli, "fale" równoległe. Testy: łańcuch, diament,
cykl, brakująca zależność.

**Jak sprawdzić:** `cargo test -p trinit-core` + CLI wypisuje plan:
`fala 1: dbus` → `fala 2: NetworkManager`.

---

## Pomysły na później (nie zaczynać bez "ok")

- `trinit --user` (sesja użytkownika) — potrzebne w etapie 8
- Gniazdo Unix `/run/trinit/control.sock` + `trinitctl status`
- Logi w stylu `[  OK  ]` / `[ FAIL ]`
- Test dymny: boot QEMU w CI (GitHub Actions ma KVM? — do weryfikacji)
