# Motyw SDDM Fern

Ekran logowania Fern Linux na SDDM: zielone tło, karta z listą użytkowników,
hasłem, wyborem sesji i akcjami zasilania. Bez efektów, bez blura.

## Pliki w repo

```
desktop/sddm/
├── generate-background.py   # generuje grafikę (PIL)
└── fern/                    # motyw -> /usr/share/sddm/themes/fern
    ├── Main.qml             # cały ekran logowania
    ├── ActionButton.qml     # płaski przycisk akcji (restart/wyłączenie)
    ├── theme.conf           # kolory i tło (config.<klucz> w QML)
    ├── metadata.desktop     # opis motywu dla SDDM (MainScript, Theme-API)
    ├── background.png       # 1920x1080, zielony gradient + paproć
    └── logo.png             # logo Fern (z branding/FernLinux-logo.png)
```

Grafikę można wygenerować ponownie:

```sh
python3 desktop/sddm/generate-background.py
```

Skrypt wymaga Pillow. Zapisuje `background.png` (1920x1080) i `logo.png`
(przeskalowane logo Fern z zachowaniem proporcji) w `desktop/sddm/fern/`.

## Instalacja

Skopiuj motyw do katalogu SDDM:

```sh
install -d /usr/share/sddm/themes/fern
cp desktop/sddm/fern/* /usr/share/sddm/themes/fern/
```

Wskaż go w konfiguracji (`/etc/sddm.conf.d/fern.conf`):

```ini
[Theme]
Current=fern
```

Usługa Trinita: `services/system/sddm.toml` (greeter na `/dev/tty1`).
SDDM uruchamiamy zamiast greetd — oba chcą tty1.

## Testowanie

- **Składnia QML (host):** `/usr/lib/qt6/bin/qmllint desktop/sddm/fern/Main.qml`.
  Ostrzeżenia o `config`, `sddm`, `userModel`, `sessionModel` są oczekiwane
  (greeter wstrzykuje je jako właściwości kontekstu), tak samo deprecacja
  starej składni `Connections` (świadomie trzymamy ją dla zgodności Qt5).
- **Podgląd motywu (na pulpicie z SDDM):**
  `sddm-greeter-qt6 --test-mode --theme /usr/share/sddm/themes/fern`
  (na Archu są dwa greeter-y: Qt5 `sddm-greeter` i Qt6 `sddm-greeter-qt6`;
  motyw działa z oboma dzięki importom 2.15).
- **Pełny test w QEMU:** uruchom SDDM usługą Trinita, sprawdź:
  czy karta jest wyśrodkowana, czy widać użytkowników z `userModel`,
  czy logowanie hasłem przechodzi, czy wybór sesji pokazuje dostępne sesje
  (`sessionModel`), czy restart/wyłączenie działa (`sddm.canReboot`,
  `sddm.canPowerOff`), czy nie ma błędu w `journalctl`/konsoli.

Czego nie da się sprawdzić bez SDDM i QEMU: prawdziwy wygląd, logowanie
przez PAM, akcje zasilania, zachowanie z seatd/elogind (SDDM bez
systemd-logind).
