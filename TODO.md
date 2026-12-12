# TODO.md — najbliższe zadania (każde na maks. 1 sesję)

Zasada: **jedno zadanie = jeden etap pracy**. Zaczynaj od góry. Zadanie
zrobione → odhacz `[x]`, dopisz datę i jedno zdanie, jak sprawdzić, że działa.
Nie zaczynaj następnego bez "ok" właściciela.

Stan na dziś: **zadania 1 zrobione, 2 do zrobienia (czeka na zgodę)**.

---

## 1. [x] Struktura repo + dokumenty — 2026-12-12

Powstały: `AGENTS.md`, `PLAN.md`, `TODO.md`, katalogi, `.gitignore`,
repozytorium git.

**Jak sprawdzić:** `ls -R ~/PlateOS` pokazuje strukturę z `AGENTS.md`.

---

## 2. [ ] Doinstalować narzędzia (wymaga zgody właściciela)

Bez tego nie ruszymy etapów 5+. Proponowane polecenia (Arch):

```bash
sudo pacman -S --needed rustup qemu-full archiso edk2-ovmf
rustup default stable
rustup target add x86_64-unknown-linux-musl
```

**Jak sprawdzić:** `cargo --version`, `qemu-system-x86_64 --version`,
`mkarchiso -v --help` (pierwsze linie bez błędu).

**Uwaga:** to zmienia system poza folderem projektu → **czekamy na zgodę**.

---

## 3. [ ] Szkielet Cargo workspace

Trzy puste binarki: `trinit` (PID 1), `trinitd` (menedżer), `trinitctl`.
Wspólna biblioteka `trinit-core` na model usług i parser.
Ustawienia workspace: edition 2021, `panic = "abort"` dla release,
profil release `opt-level = "z"`, `strip = true`.
Na końcu: `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`.

**Jak sprawdzić:** `cargo run -p trinit -- --help` wypisuje "Trinit 0.1".

---

## 4. [ ] Parser INI: sekcje, klucze, komentarze

Plik `trinit/trinit-core/src/unit/ini.rs`. Obsługa `[Sekcja]`, `klucz=wartość`,
komentarzy `#` i `;`, pustych linii, wielu wystąpień klucza.
Testy jednostkowe (min. 8 przypadków).

**Jak sprawdzić:** `cargo test -p trinit-core` — zielone.

---

## 5. [ ] Parser INI: kontynuacja linii i wartości

Obsługa `\` na końcu linii (łączenie), białych znaków wokół `=`,
wartości w cudzysłowach, pustego `Klucz=` (reset listy w systemd).
Testy z fixtures.

**Jak sprawdzić:** `cargo test -p trinit-core` + test na prawdziwym
`/usr/lib/systemd/system/dbus.service`.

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
