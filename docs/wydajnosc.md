# Wydajność Trinita

Wymóg właściciela: **Trinit ma być szybki jak runit albo dinit.**

Ten plik mówi, co to konkretnie znaczy, ile obecnie kosztujemy i jakie
są budżety. Nie porównujemy „na oko”.

---

## Co naprawdę decyduje o czasie bootu

W typowym systemie czas od włączenia do pulpitu to w większości **usługi**,
a nie init:

- ~1 s — firmware + bootloader + jądro,
- kilkaset ms — montowanie systemów plików, `udev`, initramfs,
- **init** — od kilku do kilkudziesięciu ms,
- kilka sekund — dbus, NetworkManager, sesja graficzna, kompozytor.

runit i dinit są szybkie, bo mają mały narzut własny (pojedyncze ms)
i startują niezależne usługi równolegle. Nie dlatego, że „piszą w C”.

Dlatego Trinit musi mieć:

1. **mały narzut startu** (parsowanie + plan + fork),
2. **równoległy start** niezależnych usług,
3. **zero zbędnej pracy** w pętli głównej (bez odpytywania w kółko),
4. **brak ciężkich zależności runtime** (żadnego asynchronicznego runtime,
   żadnego journala, żadnego D-Bus w PID 1).

---

## Zmierzone (2026-12-12, ten komputer, QEMU jeszcze nie wchodzi w grę)

Metoda: `scripts/bench-parse.sh` (build `--release`, 2 rozgrzewki + 7 prób; budżety oceniamy po medianie).

| Co | Wynik |
|---|---|
| Parsowanie **322** plików `.service` z Archa (jeden proces) | mediana **~10,0 ms** |
| Parsowanie + graf + plan startu (322 usług, 22 fal) | mediana **~10,5 ms** (min 9,1, max 14,0 w ostatniej serii) |
| Start procesu `trinit` (szkielet, bez pracy) | **1,3–1,6 ms** |
| Rozmiar `trinit` (dynamiczny, bez musl) | ~276 KB |
| Rozmiar `trinit-parse` (z `serde` + `toml`) | ~672 KB |
| Rozmiar `trinitd` (z `nix` + `signal-hook`, dynamiczny) | ~905 KB |

Dla porównania: samo wczytanie stron z dysku i start `dbus`/`NetworkManager`
to dziesiątki–setki milisekund. Nasz narzut jest **poniżej szumu**.

**Uwaga:** to jeszcze nie jest czas bootu systemu. Prawdziwy pomiar
„jądro → usługi gotowe” będzie w etapie 6, w QEMU.

---

## Budżety (nie przekraczać bez dyskusji)

| Miara | Budżet | Jak sprawdzić |
|---|---|---|
| Parsowanie wszystkich usług (release) | **< 20 ms** | `scripts/bench-parse.sh` |
| Parsowanie + plan (release) | **< 20 ms** | `scripts/bench-parse.sh` |
| Narzut PID 1 → pierwsza usługa startuje | **< 50 ms** | logi z czasem w etapie 6 |
| Czas do „wszystkie usługi systemowe gotowe” | **< 2 s** w QEMU (bez sieci) | znaczniki czasu na konsoli |
| Rozmiar `trinit` (statyczny musl) | **< 1 MB** | `ls -lh` |
| Zależności runtime | **0** (tylko libc/musl) | `ldd` |

---

## Zasady dla kolejnych modeli (obowiązkowe)

1. **Nie dodawaj asynchronicznego runtime** (`tokio`, `async-std`, `smol`).
   Do startu procesów wystarczą wątki i `waitpid`.
2. **Nie uruchamiaj powłoki** (`sh -c`) do obsługi usług — tylko `execve`
   po podzieleniu argumentów. Powłoka to dodatkowe ~2–5 ms na usługę.
3. **Startuj równolegle.** Krytyczna ścieżka = najdłuższa zależność,
   nie suma czasów. To zadanie etapu 4/5.
4. **Parsuj raz.** Wszystkie pliki wczytujemy na starcie do pamięci;
   w pętli zdarzeń nie ma miejsca na czytanie plików.
5. **Nie odpytuj w pętli** (`while { sleep 10ms }`) — czekaj na zdarzenia
   (`waitpid`, `signalfd`, `poll`). Puste budzenie co 10 ms to zmarnowane
   CPU i gorsze czasy.
6. **Nie loguj przez fork/exec** na każdą linię. Zapisujemy do pliku
   i na konsolę bezpośrednio.
7. **Mierz po każdej zmianie**, która dotyka parsera albo pętli startu:
   `scripts/bench-parse.sh`. Wynik zapisz w tym pliku, jeśli się zmieni.
8. **Profil release** (`opt-level = "z"`, LTO, strip) zostaje. Nie zmieniaj
   na `opt-level = 3` „bo szybciej” — różnica w ns, a binarka rośnie.

---

## Jak porównamy się z dinit/runit (etap 6)

W QEMU, ta sama maszyna, ten sam kernel, trzy inity:

- Arch z systemd (punkt odniesienia),
- Arch z dinit (z pakietu AUR/repo, jeśli dostępny),
- Fern Linux z Trinitem.

Miara: czas od komunikatu jądra „Run /init as init process” do pierwszej
gotowej usługi i do gotowej sesji. Znaczniki czasu wypisujemy na `ttyS0`.

Wynik trafi do tego pliku jako tabela. **Dopóki tego nie zmierzymy,
nie twierdzimy, że jesteśmy szybsi.**

---

## Mierzenie zgodności z pakietami systemd (2026-12-12)

Narzędzie: `trinit-parse --compat [katalog]`. Wynik to **miara**, nie
obietnica.

```bash
cd ~/FernLinux/trinit
cargo run -q -p trinit-parse -- --compat /usr/lib/systemd/system
```

Pierwszy pomiar (przed uwzględnieniem celów `.target` i cykli):

| Co | Wynik |
|---|---:|
| zbadane pliki `.service` | 385 |
| pełna | 44 (5,7%) |
| częściowa | 269 (69,9%) |
| niezgodna | 94 (24,4%) |
| **ocena** | **40,6%** |

Po uwzględnieniu celów `.target` (cykle w plikach z Archa są teraz
przywracane jako ostrzeżenia, nie błędy) wynik:

| Co | Wynik |
|---|---:|
| zbadane pliki `.service` | 385 |
| pełna | 44 (11,4%) |
| częściowa | 247 (64,2%) |
| niezgodna | 94 (24,4%) |
| **ocena** | **43,5%** |

Główne przyczyny częściowych/niezgodnych: `Condition*`/`Assert*`
(187 jednostek), szablony `foo@.service` (78), zależności od `.socket`
(44) i `.mount` (56), pomijane klucze (`WatchdogSec` itd.).

**Sweet spot 80–90% nie został osiągnięty i nie zostaliśmy o niemno.
To świadome, zliczane w pomiarze. Największy potencjał do podwyższenia
oceny (w kolejnych etapach, bez obiecania): obsługa `Condition*`,
targety (`WantedBy`), usługi typu `oneshot`/`notify`/`forking` oraz
wybór "co startować" (tylko usługi w transakcji bootu, nie wszystkie
zainstalowane).

---

### Pomiar po etapie 5b (2026-12-12, poprawiony mianownik)

`--compat` liczy teraz tylko pliki definicji najwyższego poziomu
(322; wcześniej rekurencja liczyła też symlinki z `*.target.wants/`).

| Miara | Wynik |
|---|---:|
| wszystkie definicje (322) | **56,5%** (133 pełna / 98 częściowa / 91 niezgodna) |
| transakcja bootu multi-user.target (45 usług) | **83,3%** (32 / 11 / 2) |

Niezgodne w transakcji bootu: tylko `systemd-networkd` i
`systemd-udevd` (`Sockets=` — aktywacja gniazdami, etap 12).
Wynik surowy ciągnie w dół głównie 78 szablonów `foo@.service`
(oraz zależności `.socket` ×38 i `.mount` ×49) — to świadoma
statystyka wszystkich plików, nie bootu.

**Sweet spot 80–90% został zmierzony dla transakcji bootu (83,3%).**
Nie twierdzimy, że wszystkie 322 pliki działają w tym stopniu.

### Wstępne czasy bootu w QEMU (etap 6, 2026-12-12)

Boot: `scripts/qemu/run.sh` (KVM, `-append "... init=/usr/bin/trinit"`).

| Odcinek | Czas |
|---|---:|
| jądro -> switch-root (initramfs na hookach udev) | ~0,7–0,9 s (z hookami systemd było ~2,7 s) |
| PID 1 -> start trinitd | **2–8 ms** |
| wykonanie fal startu (3 usługi smoke) | **4 ms** |

Budżet „PID 1 -> pierwsza usługa < 50 ms” jest spełniony z dużym
zapasem. Initramfs testowy przeszedł na hooki udev (bez systemd):
switch-root ~0,71 s zamiast ~2,7 s. Pełne porównanie z systemd/dinit
nadal jest zadaniem 11.
