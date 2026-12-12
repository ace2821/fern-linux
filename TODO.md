# TODO.md — najbliższe zadania (każde na maks. 1 sesję)

Zasada: **jedno zadanie = jeden etap pracy**. Zaczynaj od góry. Zadanie
zrobione → odhacz `[x]`, dopisz datę i jedno zdanie, jak sprawdzić, że działa.
Nie zaczynaj następnego bez "ok" właściciela.

Stan na dziś: **zadania 1–9 zrobione, zadanie 10 (graf) następne**.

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

## 5. [x] Parser INI: kontynuacja linii i wartości — 2026-12-12

Kontynuacja `\` (także dwa backslashe na końcu), wartości z `=` w środku,
pusta wartość, CRLF. Opisane w `docs/decyzje.md` (wraz z punktem
"do weryfikacji z systemd").

**Jak sprawdzić:** `cargo test -p trinit-core` — test
`dwabackslashe_na_koncu_zostawiaja_jeden_znak`.

---

## 6. [x] Parser `ExecStart`: prefiksy i dzielenie argumentów — 2026-12-12

Prefiksy `-`, `@`, `+`, `!`, `:` rozpoznane osobnymi polami. Tokenizer
obsługuje spacje, `"..."`, `'...'` i ucieczkę `\` w cudzysłowie podwójnym.

**Jak sprawdzić:** `cargo test -p trinit-core service::tests`.

---

## 7. [x] Parser `.service`: model usługi — 2026-12-12

`trinit-core/src/unit/service.rs`. Typy `Unit`, `ServiceConfig`,
`InstallConfig`, `ServiceType`, `RestartPolicy`, `ExecCommand`,
`EnvironmentFile`. Nieznane klucze → `warnings`, znane-ignorowane
(piaskownica, `Condition*`) → cisza. Filtr kluczy przetestowany na
322 plikach z Archa.

**Jak sprawdzić:** `cargo test -p trinit-core` — 32 testy jednostkowe
+ 7 integracyjnych.

---

## 8. [x] CLI `trinit-parse` — 2026-12-12

Nowy crate `trinit/trinit-parse`. Wypisuje model usługi po ludzku:
typ, `ExecStart` z flagami, zależności, `WantedBy`, ostrzeżenia.
Działa na wielu plikach naraz.

**Jak sprawdzić:**
`cargo run -p trinit-parse -- /usr/lib/systemd/system/NetworkManager.service`

---

## 9. [x] Model TOML + loader + walidacja — 2026-12-12

`trinit/trinit-core/src/unit/toml_unit.rs` + `docs/format-uslug-toml.md`.
TOML jest tłumaczony na sekcje INI i puszczany przez ten sam parser
(`Unit::from_ini`) — jedno źródło prawdy. Walidacja po polsku: brak
`ExecStart`, nieznana sekcja/klucz, zły `Type`/`Restart`, zły `Environment`.
Surowe wersje `serde = "=1.0.230"`, `toml = "=1.2.3"`.
Przykłady: `services/system/dbus.toml`, `services/system/network-manager.toml`,
`services/user/labwc.toml`.

**Jak sprawdzić:** `cargo test` (53 testy) oraz
`cargo run -p trinit-parse -- ../services/system/dbus.toml`.

---

## 10. [ ] Graf zależności + plan startu

`After`/`Before`/`Requires`/`Wants`/`WantedBy` → graf, sortowanie
topologiczne, wykrywanie cykli, "fale" równoległe. Testy: łańcuch, diament,
cykl, brakująca zależność.

**Jak sprawdzić:** `cargo test -p trinit-core` + CLI wypisuje plan:
`fala 1: dbus` → `fala 2: NetworkManager`.
Budżet: plan dla 322 usług < 5 ms (`scripts/bench-parse.sh`).

---

## 11. [ ] Pomiar bootu w QEMU (etap 6)

Po pierwszym działającym PID 1 zmierzyć i wpisać do `docs/wydajnosc.md`:
- czas od „Run /init as init process” do pierwszej usługi,
- czas do wszystkich usług systemowych,
- porównanie z Arch + systemd i (jeśli dostępny) Arch + dinit,
  ta sama maszyna i konfiguracja QEMU.

**Jak sprawdzić:** logi na `ttyS0` ze znacznikami czasu.

---

## Pomysły na później (nie zaczynać bez "ok")

- `trinit --user` (sesja użytkownika) — potrzebne w etapie 8
- Gniazdo Unix `/run/trinit/control.sock` + `trinitctl status`
- Logi w stylu `[  OK  ]` / `[ FAIL ]`
- Test dymny: boot QEMU w CI (GitHub Actions ma KVM? — do weryfikacji)
