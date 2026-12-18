//! FE Installer — własny instalator Fern Linux (etap 12).
//!
//! Startuje od razu po boocie ISO, na cały ekran (kompozytor Cage,
//! bez pulpitu). Układ wg odręcznego szkicu właściciela (całość jasna):
//! biały pasek boczny z małą paprocią, nagłówkiem „Instalacja” i gołą
//! listą kroków po lewej; biała kolumna główna z tytułem strony, treścią
//! (`GtkStack`), zielonym paskiem postępu oraz przyciskami
//! Pomoc / Przerwij / Wstecz / Dalej na dole. Ekrany: powitalny (logo +
//! WITAJ + wybór języka) → Internet → Partycjonowanie → Środowisko
//! Graficzne → Użytkownik → Dodatkowe Programy → Podsumowanie → Instalacja.
//! Ekran instalacji jest podpięty do prawdziwego backendu (12b) z
//! `installer_backend` (partycjonowanie, btrfs, kopiowanie squashfs,
//! użytkownik, initramfs, bootloader) przez kanał zdarzeń.
//! Uruchomienie z `--install-to` działa bez GUI (backend CLI do testów).

mod bootloader;
mod btrfs_subvolumes;
mod fstab_generator;
mod installer_backend;
mod partitioning;
mod reboot;
mod self_test;
mod system_copy;
mod user_setup;

use gtk4::prelude::*;
use gtk4::{glib, Application, ApplicationWindow, Button, CheckButton, CssProvider, Label};
use installer_backend::{
    de_default_login, Bootloader, InstallEvent, InstallPlan, LoginMode, UserPlan,
};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::{mpsc, Arc};
use std::time::Duration;

/// Squashfs systemu live na nośniku ISO (archiso).
const LIVE_SQUASHFS: &str = "/run/archiso/bootmnt/fern/x86_64/airootfs.sfs";

/// Domyślny dziennik instalacji w systemie live.
const LIVE_LOG: &str = "/var/log/fe-installer.log";

/// Binarka Triboota w systemie docelowym.
const TRIBOOT_EFI: &str = "/usr/share/triboot/tribootx64.efi";

/// Logo Fern wbudowane w binarkę (kopie z `branding/` w repo):
/// kwadratowa paproć 512×512 oraz logo powitalne Calamaresa 1200×300
/// (zielona paproć + ciemny napis „Fern Linux” w obrazie — bez osobnej
/// etykiety). Wbudowane `include_bytes!`, więc działają też poza ISO
/// (np. na hoście deweloperskim) — bez odwołań do ścieżek z ISO.
const FERN_LOGO_PNG: &[u8] = include_bytes!("../assets/fern-logo.png");
const WELCOME_LOGO_PNG: &[u8] = include_bytes!("../assets/welcome-logo.png");

/// Podglądy pulpitów DE (flat design, 640×400, generowane skryptem PIL
/// do `assets/previews/`), wbudowane w binarkę — bez plików w runtime.
const PREVIEW_LABWC: &[u8] = include_bytes!("../assets/previews/labwc.png");
const PREVIEW_GNOME: &[u8] = include_bytes!("../assets/previews/gnome.png");
const PREVIEW_KDE: &[u8] = include_bytes!("../assets/previews/kde.png");
const PREVIEW_XFCE: &[u8] = include_bytes!("../assets/previews/xfce.png");
const PREVIEW_CINNAMON: &[u8] = include_bytes!("../assets/previews/cinnamon.png");
const PREVIEW_HYPRLAND: &[u8] = include_bytes!("../assets/previews/hyprland.png");
const PREVIEW_NIRI: &[u8] = include_bytes!("../assets/previews/niri.png");
const PREVIEW_TERMINAL: &[u8] = include_bytes!("../assets/previews/terminal.png");

/// Bajty PNG podglądu środowiska o wartości `value` (`labwc`, `gnome`, …).
fn de_preview_bytes(value: &str) -> &'static [u8] {
    match value {
        "gnome" => PREVIEW_GNOME,
        "kde" => PREVIEW_KDE,
        "xfce" => PREVIEW_XFCE,
        "cinnamon" => PREVIEW_CINNAMON,
        "hyprland" => PREVIEW_HYPRLAND,
        "niri" => PREVIEW_NIRI,
        "terminal" => PREVIEW_TERMINAL,
        _ => PREVIEW_LABWC,
    }
}

/// Mała KWADRATOWA paproć Fern (sidebar 40 px, nagłówki stron 28 px)
/// z wbudowanych bajtów PNG (`gdk::Texture::from_bytes`).
/// Tylko `set_pixel_size` (bez sztywnego `set_size_request`): przy
/// kwadracie semantyka pixel_size jest jednoznaczna, a rozmiar nadal
/// zależy od skali/DPI motywu. Szerokie obrazy (logo powitalne,
/// previewy DE) NIGDY tędy — idą przez `drawing_with_pixbuf_cell`
/// (`GtkDrawingArea`), bo `GtkImage` z paintable o proporcjach 4:1
/// wychodził poza ekran (pomiar w gościu Cage: alloc stacka ≈2000,
/// logo ucinane z prawej).
fn fern_square_image(px: i32) -> Option<gtk4::Image> {
    let texture = gtk4::gdk::Texture::from_bytes(&glib::Bytes::from_static(FERN_LOGO_PNG)).ok()?;
    let image = gtk4::Image::from_paintable(Some(&texture));
    image.set_pixel_size(px);
    Some(image)
}

/// Dekodowanie PNG z bajtów do Pixbufa (PixbufLoader) — potrzebne,
/// bo rysujemy własnym cairo w `GtkDrawingArea` (patrz niżej).
fn decode_pixbuf(bytes: &'static [u8]) -> Option<gtk4::gdk_pixbuf::Pixbuf> {
    use gtk4::gdk_pixbuf::prelude::PixbufLoaderExt;
    let loader = gtk4::gdk_pixbuf::PixbufLoader::new();
    loader.write(bytes).ok()?;
    loader.close().ok()?;
    loader.pixbuf()
}

/// Widget obrazka o SZTYWNYM rozmiarze naturalnym `width`×`height`
/// (`GtkDrawingArea` z content_width/height) rysujący aktualny
/// Pixbuf ze współdzielonej komórki przeskalowany do alokacji.
/// Dlaczego nie GtkImage/GtkPicture: skalowanie paintable przez
/// `set_pixel_size` różni się między wersjami GTK (w ISO dawało
/// wysokość 480 przy logo 1200×300 → szerokość 1920 px i przelew
/// poza ekran; na nowszym GTK na hoście szerokość), a `GtkPicture`
/// ignoruje size_request przy naturalnej szerokości paintable
/// (rysował logo w 1200 px). DrawingArea ma naturalny rozmiar
/// dokładnie z content_width/height w każdej wersji GTK4.
fn drawing_with_pixbuf_cell(
    cell: Rc<RefCell<Option<gtk4::gdk_pixbuf::Pixbuf>>>,
    width: i32,
    height: i32,
) -> gtk4::DrawingArea {
    use gtk4::gdk::prelude::GdkCairoContextExt;
    let area = gtk4::DrawingArea::builder()
        .content_width(width)
        .content_height(height)
        .build();
    let cell = Rc::clone(&cell);
    area.set_draw_func(move |_, cr, w, h| {
        let pixbuf = cell.borrow().clone();
        if let Some(pixbuf) = pixbuf {
            let _ = cr.save();
            cr.scale(
                w as f64 / pixbuf.width().max(1) as f64,
                h as f64 / pixbuf.height().max(1) as f64,
            );
            cr.set_source_pixbuf(&pixbuf, 0.0, 0.0);
            let _ = cr.paint();
            let _ = cr.restore();
        }
    });
    area
}

/// Duży logotyp powitalny Calamaresa (1200×300, proporcja 4:1).
fn welcome_logo_drawing(width: i32, height: i32) -> Option<gtk4::DrawingArea> {
    let pixbuf = decode_pixbuf(WELCOME_LOGO_PNG)?;
    let cell = Rc::new(RefCell::new(Some(pixbuf)));
    Some(drawing_with_pixbuf_cell(cell, width, height))
}

/// Języki kreatora (decyzja właściciela: PL/EN/DE/ES/RU/TR).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Lang {
    Pl,
    En,
    De,
    Es,
    Ru,
    Tr,
}

impl Lang {
    const ALL: [Lang; 6] = [Lang::Pl, Lang::En, Lang::De, Lang::Es, Lang::Ru, Lang::Tr];

    fn label(self) -> &'static str {
        match self {
            Lang::Pl => "Polski",
            Lang::En => "English",
            Lang::De => "Deutsch",
            Lang::Es => "Español",
            Lang::Ru => "Русский",
            Lang::Tr => "Türkçe",
        }
    }

    /// Locale systemu docelowego dla języka kreatora.
    fn locale(self) -> &'static str {
        match self {
            Lang::Pl => "pl_PL.UTF-8",
            Lang::En => "en_US.UTF-8",
            Lang::De => "de_DE.UTF-8",
            Lang::Es => "es_ES.UTF-8",
            Lang::Ru => "ru_RU.UTF-8",
            Lang::Tr => "tr_TR.UTF-8",
        }
    }

    /// Mapa klawiatury konsoli (vconsole) dla języka kreatora.
    fn keymap(self) -> &'static str {
        match self {
            Lang::Pl => "pl",
            Lang::En => "us",
            Lang::De => "de",
            Lang::Es => "es",
            Lang::Ru => "ru",
            Lang::Tr => "tr",
        }
    }
}

/// Pakiety DE do doinstalowania w chroocie. Puste = środowisko jest
/// w squashfs (labwc, terminal). Lista dla pozostałych DE to szkic:
/// żaden nie przeszedł testu bootu w QEMU (etap 12d), UI ostrzega o sieci.
fn desktop_packages(de: &str) -> Vec<String> {
    let packages: &[&str] = match de {
        "gnome" => &["gnome"],
        "kde" => &["plasma-meta"],
        "xfce" => &["xfce4"],
        "cinnamon" => &["cinnamon"],
        "hyprland" => &["hyprland"],
        "niri" => &["niri"],
        _ => &[],
    };
    packages.iter().map(|pkg| pkg.to_string()).collect()
}

/// Opcje ekranu „Dodatkowe Programy”: (klucz i18n, nazwa pakietu Archa,
/// domyślnie zaznaczone). Tylko pakiety z oficjalnych repozytoriów
/// (bez multilib, np. steam wymagałby włączenia multilib w pacman.conf).
const EXTRA_PACKAGES: [(&str, &str, bool); 7] = [
    ("extra_firefox", "firefox", true),
    ("extra_libreoffice", "libreoffice-fresh", true),
    ("extra_vlc", "vlc", false),
    ("extra_gimp", "gimp", false),
    ("extra_git", "git", false),
    ("extra_htop", "htop", false),
    ("extra_neovim", "neovim", false),
];

///(Tłumaczenia minimalne na potrzeby szkieletu; pełny zestaw tekstów
/// dokładamy ze specyfikacją UI. Klucze: tytuł, przyciski, nagłówki,
/// kroki paska bocznego, pomoc oraz szablony sieci (`{}` = nazwa urządzenia).
/// Dla DE/ES/RU/TR teksty są best-effort; PL/EN są obowiązkowe.)
fn t(lang: Lang, key: &str) -> &'static str {
    match (lang, key) {
        (_, "title") => "FE Installer — Fern Linux",
        (_, "next") => match lang {
            Lang::Pl => "Dalej",
            Lang::En => "Next",
            Lang::De => "Weiter",
            Lang::Es => "Siguiente",
            Lang::Ru => "Далее",
            Lang::Tr => "İleri",
        },
        (_, "back") => match lang {
            Lang::Pl => "Wstecz",
            Lang::En => "Back",
            Lang::De => "Zurück",
            Lang::Es => "Atrás",
            Lang::Ru => "Назад",
            Lang::Tr => "Geri",
        },
        (_, "help") => match lang {
            Lang::Pl => "Pomoc",
            Lang::En => "Help",
            Lang::De => "Hilfe",
            Lang::Es => "Ayuda",
            Lang::Ru => "Помощь",
            Lang::Tr => "Yardım",
        },
        (_, "abort") => match lang {
            Lang::Pl => "Przerwij",
            Lang::En => "Abort",
            Lang::De => "Abbrechen",
            Lang::Es => "Abortar",
            Lang::Ru => "Прервать",
            Lang::Tr => "Vazgeç",
        },
        (_, "help_text") => match lang {
            Lang::Pl => "Sieć nie jest wymagana — możesz kontynuować instalację offline. Ukończone kroki oznaczone ✓ w pasku po lewej możesz kliknąć, aby do nich wrócić. Przerwij zamyka instalator.",
            Lang::En => "Network is not required — you can continue the installation offline. Completed steps marked ✓ in the sidebar can be clicked to go back. Abort closes the installer.",
            Lang::De => "Netzwerk ist nicht erforderlich — Sie können die Installation offline fortsetzen. Abgeschlossene Schritte mit ✓ in der Seitenleiste können Sie anklicken, um zurückzukehren. Abbrechen schließt das Installationsprogramm.",
            Lang::Es => "La red no es necesaria: puede continuar la instalación sin conexión. Los pasos completados marcados con ✓ en la barra lateral se pueden pulsar para volver. Abortar cierra el instalador.",
            Lang::Ru => "Сеть не требуется — установку можно продолжить офлайн. Завершённые шаги, отмеченные ✓ на боковой панели, можно нажать, чтобы вернуться. Прервать закрывает установщик.",
            Lang::Tr => "Ağ gerekli değildir — kurulumu çevrimdışı sürdürebilirsiniz. Kenar çubuğunda ✓ ile işaretli tamamlanmış adımlara tıklayarak geri dönebilirsiniz. Vazgeç kurulumu kapatır.",
        },
        (_, "preparation") => match lang {
            Lang::Pl => "Przygotowanie",
            Lang::En => "Preparation",
            Lang::De => "Vorbereitung",
            Lang::Es => "Preparación",
            Lang::Ru => "Подготовка",
            Lang::Tr => "Hazırlık",
        },
        (_, "installation") => match lang {
            Lang::Pl => "Instalacja",
            Lang::En => "Installation",
            Lang::De => "Installation",
            Lang::Es => "Instalación",
            Lang::Ru => "Установка",
            Lang::Tr => "Kurulum",
        },
        (_, "step_language") => match lang {
            Lang::Pl => "Język",
            Lang::En => "Language",
            Lang::De => "Sprache",
            Lang::Es => "Idioma",
            Lang::Ru => "Язык",
            Lang::Tr => "Dil",
        },
        (_, "step_network") => match lang {
            Lang::Pl => "Sieć",
            Lang::En => "Network",
            Lang::De => "Netzwerk",
            Lang::Es => "Red",
            Lang::Ru => "Сеть",
            Lang::Tr => "Ağ",
        },
        (_, "step_disk") => match lang {
            Lang::Pl => "Dysk",
            Lang::En => "Disk",
            Lang::De => "Datenträger",
            Lang::Es => "Disco",
            Lang::Ru => "Диск",
            Lang::Tr => "Disk",
        },
        (_, "step_user") => match lang {
            Lang::Pl => "Użytkownik",
            Lang::En => "User",
            Lang::De => "Benutzer",
            Lang::Es => "Usuario",
            Lang::Ru => "Пользователь",
            Lang::Tr => "Kullanıcı",
        },
        (_, "step_de") => match lang {
            Lang::Pl => "Środowisko",
            Lang::En => "Desktop environment",
            Lang::De => "Desktop-Umgebung",
            Lang::Es => "Entorno de escritorio",
            Lang::Ru => "Рабочее окружение",
            Lang::Tr => "Masaüstü ortamı",
        },
        (_, "step_summary") => match lang {
            Lang::Pl => "Podsumowanie",
            Lang::En => "Summary",
            Lang::De => "Zusammenfassung",
            Lang::Es => "Resumen",
            Lang::Ru => "Сводка",
            Lang::Tr => "Özet",
        },
        (_, "step_install") => match lang {
            Lang::Pl => "Instalacja",
            Lang::En => "Installation",
            Lang::De => "Installation",
            Lang::Es => "Instalación",
            Lang::Ru => "Установка",
            Lang::Tr => "Kurulum",
        },
        // --- nowe klucze wg szkicu właściciela (ekran powitalny + sidebar) ---
        (_, "welcome") => match lang {
            Lang::Pl => "WITAJ",
            Lang::En => "WELCOME",
            Lang::De => "WILLKOMMEN",
            Lang::Es => "BIENVENIDO",
            Lang::Ru => "ДОБРО ПОЖАЛОВАТЬ",
            Lang::Tr => "HOŞ GELDİN",
        },
        (_, "step_internet") => match lang {
            Lang::Pl => "Internet",
            Lang::En => "Internet",
            Lang::De => "Internet",
            Lang::Es => "Internet",
            Lang::Ru => "Интернет",
            Lang::Tr => "İnternet",
        },
        (_, "step_partitioning") => match lang {
            Lang::Pl => "Partycjonowanie",
            Lang::En => "Partitioning",
            Lang::De => "Partitionierung",
            Lang::Es => "Particionado",
            Lang::Ru => "Разбиение",
            Lang::Tr => "Bölümleme",
        },
        (_, "step_de_title") => match lang {
            Lang::Pl => "Środowisko Graficzne",
            Lang::En => "Desktop Environment",
            Lang::De => "Desktop-Umgebung",
            Lang::Es => "Entorno de escritorio",
            Lang::Ru => "Графическое окружение",
            Lang::Tr => "Grafik Ortamı",
        },
        (_, "step_extras") => match lang {
            Lang::Pl => "Dodatkowe Programy",
            Lang::En => "Additional Programs",
            Lang::De => "Zusätzliche Programme",
            Lang::Es => "Programas adicionales",
            Lang::Ru => "Дополнительные программы",
            Lang::Tr => "Ek Programlar",
        },
        (_, "extras_title") => match lang {
            Lang::Pl => "Dodatkowe Programy",
            Lang::En => "Additional Programs",
            Lang::De => "Zusätzliche Programme",
            Lang::Es => "Programas adicionales",
            Lang::Ru => "Дополнительные программы",
            Lang::Tr => "Ek Programlar",
        },
        (_, "extra_firefox") => match lang {
            Lang::Pl => "Firefox (przeglądarka internetowa)",
            Lang::En => "Firefox (web browser)",
            Lang::De => "Firefox (Webbrowser)",
            Lang::Es => "Firefox (navegador web)",
            Lang::Ru => "Firefox (веб-браузер)",
            Lang::Tr => "Firefox (web tarayıcısı)",
        },
        (_, "extra_libreoffice") => match lang {
            Lang::Pl => "LibreOffice (pakiet biurowy)",
            Lang::En => "LibreOffice (office suite)",
            Lang::De => "LibreOffice (Office-Paket)",
            Lang::Es => "LibreOffice (suite ofimática)",
            Lang::Ru => "LibreOffice (офисный пакет)",
            Lang::Tr => "LibreOffice (ofis paketi)",
        },
        (_, "extra_vlc") => match lang {
            Lang::Pl => "VLC (odtwarzacz multimediów)",
            Lang::En => "VLC (media player)",
            Lang::De => "VLC (Mediaplayer)",
            Lang::Es => "VLC (reproductor multimedia)",
            Lang::Ru => "VLC (медиаплеер)",
            Lang::Tr => "VLC (medya oynatıcı)",
        },
        (_, "extra_gimp") => match lang {
            Lang::Pl => "GIMP (edytor grafiki)",
            Lang::En => "GIMP (image editor)",
            Lang::De => "GIMP (Bildbearbeitung)",
            Lang::Es => "GIMP (editor de imágenes)",
            Lang::Ru => "GIMP (графический редактор)",
            Lang::Tr => "GIMP (görüntü düzenleyici)",
        },
        (_, "extra_git") => match lang {
            Lang::Pl => "Git (kontrola wersji)",
            Lang::En => "Git (version control)",
            Lang::De => "Git (Versionsverwaltung)",
            Lang::Es => "Git (control de versiones)",
            Lang::Ru => "Git (контроль версий)",
            Lang::Tr => "Git (sürüm kontrolü)",
        },
        (_, "extra_htop") => match lang {
            Lang::Pl => "htop (monitor procesów)",
            Lang::En => "htop (process monitor)",
            Lang::De => "htop (Prozessmonitor)",
            Lang::Es => "htop (monitor de procesos)",
            Lang::Ru => "htop (монитор процессов)",
            Lang::Tr => "htop (süreç izleyici)",
        },
        (_, "extra_neovim") => match lang {
            Lang::Pl => "Neovim (edytor tekstu)",
            Lang::En => "Neovim (text editor)",
            Lang::De => "Neovim (Texteditor)",
            Lang::Es => "Neovim (editor de texto)",
            Lang::Ru => "Neovim (текстовый редактор)",
            Lang::Tr => "Neovim (metin düzenleyici)",
        },
        (_, "extras_note") => match lang {
            Lang::Pl => "Programy instalują się po środowisku graficznym. Wymagają połączenia z siecią; błąd pobierania nie przerywa instalacji systemu.",
            Lang::En => "Programs are installed after the desktop environment. They need a network connection; a download error does not abort the system installation.",
            Lang::De => "Die Programme werden nach der Desktop-Umgebung installiert. Sie benötigen eine Netzwerkverbindung; ein Downloadfehler bricht die Systeminstallation nicht ab.",
            Lang::Es => "Los programas se instalan después del entorno de escritorio. Requieren conexión de red; un error de descarga no interrumpe la instalación del sistema.",
            Lang::Ru => "Программы устанавливаются после графического окружения. Нужна сеть; ошибка загрузки не прерывает установку системы.",
            Lang::Tr => "Programlar masaüstü ortamından sonra kurulur. Ağ bağlantısı gerekir; indirme hatası sistem kurulumunu durdurmaz.",
        },
        (_, "ethernet_connected") => match lang {
            Lang::Pl => "Połączono przez Ethernet: {}",
            Lang::En => "Connected via Ethernet: {}",
            Lang::De => "Verbunden über Ethernet: {}",
            Lang::Es => "Conectado por Ethernet: {}",
            Lang::Ru => "Подключено по Ethernet: {}",
            Lang::Tr => "Ethernet ile bağlandı: {}",
        },
        (_, "wifi_title") => match lang {
            Lang::Pl => "Sieci Wi-Fi",
            Lang::En => "Wi-Fi networks",
            Lang::De => "WLAN-Netzwerke",
            Lang::Es => "Redes Wi-Fi",
            Lang::Ru => "Сети Wi-Fi",
            Lang::Tr => "Wi-Fi ağları",
        },
        (_, "network_title") => match lang {
            Lang::Pl => "Internet",
            Lang::En => "Internet",
            Lang::De => "Internet",
            Lang::Es => "Internet",
            Lang::Ru => "Интернет",
            Lang::Tr => "İnternet",
        },
        (_, "refresh") => match lang {
            Lang::Pl => "Odśwież",
            Lang::En => "Refresh",
            Lang::De => "Aktualisieren",
            Lang::Es => "Actualizar",
            Lang::Ru => "Обновить",
            Lang::Tr => "Yenile",
        },
        (_, "disk_title") => match lang {
            Lang::Pl => "Partycjonowanie",
            Lang::En => "Partitioning",
            Lang::De => "Partitionierung",
            Lang::Es => "Particionado",
            Lang::Ru => "Разбиение",
            Lang::Tr => "Bölümleme",
        },
        (_, "user_title") => match lang {
            Lang::Pl => "Użytkownik",
            Lang::En => "User",
            Lang::De => "Benutzer",
            Lang::Es => "Usuario",
            Lang::Ru => "Пользователь",
            Lang::Tr => "Kullanıcı",
        },
        (_, "de_title") => match lang {
            Lang::Pl => "Środowisko Graficzne",
            Lang::En => "Desktop environment",
            Lang::De => "Desktop-Umgebung",
            Lang::Es => "Entorno de escritorio",
            Lang::Ru => "Рабочее окружение",
            Lang::Tr => "Masaüstü ortamı",
        },
        (_, "summary_title") => match lang {
            Lang::Pl => "Podsumowanie",
            Lang::En => "Summary",
            Lang::De => "Zusammenfassung",
            Lang::Es => "Resumen",
            Lang::Ru => "Сводка",
            Lang::Tr => "Özet",
        },
        (_, "language_title") => match lang {
            Lang::Pl => "Wybierz język",
            Lang::En => "Select language",
            Lang::De => "Sprache wählen",
            Lang::Es => "Seleccionar idioma",
            Lang::Ru => "Выберите язык",
            Lang::Tr => "Dil seçin",
        },
        // --- sondowanie systemu (ekran powitalny, styl YaST „System Probing”) ---
        (_, "probing_title") => match lang {
            Lang::Pl => "Sondowanie systemu",
            Lang::En => "System probing",
            Lang::De => "Systemprüfung",
            Lang::Es => "Exploración del sistema",
            Lang::Ru => "Проверка системы",
            Lang::Tr => "Sistem taraması",
        },
        (_, "probing_disks") => match lang {
            Lang::Pl => "Dyski twarde",
            Lang::En => "Hard disks",
            Lang::De => "Festplatten",
            Lang::Es => "Discos duros",
            Lang::Ru => "Жёсткие диски",
            Lang::Tr => "Sabit diskler",
        },
        (_, "probing_network") => match lang {
            Lang::Pl => "Sieć",
            Lang::En => "Network",
            Lang::De => "Netzwerk",
            Lang::Es => "Red",
            Lang::Ru => "Сеть",
            Lang::Tr => "Ağ",
        },
        (_, "probing_input") => match lang {
            Lang::Pl => "Urządzenia wejścia",
            Lang::En => "Input devices",
            Lang::De => "Eingabegeräte",
            Lang::Es => "Dispositivos de entrada",
            Lang::Ru => "Устройства ввода",
            Lang::Tr => "Giriş aygıtları",
        },
        (_, "probing_graphics") => match lang {
            Lang::Pl => "Grafika",
            Lang::En => "Graphics",
            Lang::De => "Grafik",
            Lang::Es => "Gráficos",
            Lang::Ru => "Графика",
            Lang::Tr => "Grafik",
        },
        (_, "probing_sources") => match lang {
            Lang::Pl => "Źródła pakietów",
            Lang::En => "Package sources",
            Lang::De => "Paketquellen",
            Lang::Es => "Fuentes de paquetes",
            Lang::Ru => "Источники пакетов",
            Lang::Tr => "Paket kaynakları",
        },
        (_, "probing_live") => match lang {
            Lang::Pl => "Nośnik instalacyjny (ISO)",
            Lang::En => "Installation media (ISO)",
            Lang::De => "Installationsmedium (ISO)",
            Lang::Es => "Medio de instalación (ISO)",
            Lang::Ru => "Установочный носитель (ISO)",
            Lang::Tr => "Kurulum ortamı (ISO)",
        },
        (_, "probing_disks_detail") => match lang {
            Lang::Pl => "{} dyski: {} {}",
            Lang::En => "{} disks: {} {}",
            Lang::De => "{} Datenträger: {} {}",
            Lang::Es => "{} discos: {} {}",
            Lang::Ru => "{} дисков: {} {}",
            Lang::Tr => "{} disk: {} {}",
        },
        (_, "probing_no_disks") => match lang {
            Lang::Pl => "nie znaleziono dysków",
            Lang::En => "no disks found",
            Lang::De => "keine Datenträger gefunden",
            Lang::Es => "no se encontraron discos",
            Lang::Ru => "диски не найдены",
            Lang::Tr => "disk bulunamadı",
        },
        (_, "probing_net_ethernet") => match lang {
            Lang::Pl => "ethernet: {}",
            Lang::En => "ethernet: {}",
            _ => "ethernet: {}",
        },
        (_, "probing_net_wifi") => match lang {
            Lang::Pl => "{} sieci Wi-Fi",
            Lang::En => "{} Wi-Fi networks",
            Lang::De => "{} WLAN-Netzwerke",
            Lang::Es => "{} redes Wi-Fi",
            Lang::Ru => "{} сетей Wi-Fi",
            Lang::Tr => "{} Wi-Fi ağı",
        },
        (_, "probing_net_none") => match lang {
            Lang::Pl => "brak sieci",
            Lang::En => "no network",
            Lang::De => "kein Netzwerk",
            Lang::Es => "sin red",
            Lang::Ru => "нет сети",
            Lang::Tr => "ağ yok",
        },
        (_, "probing_net_error") => match lang {
            Lang::Pl => "nmcli: brak danych",
            Lang::En => "nmcli: no data",
            _ => "nmcli: no data",
        },
        (_, "probing_input_detail") => match lang {
            Lang::Pl => "/dev/input/by-path obecne",
            Lang::En => "/dev/input/by-path present",
            _ => "/dev/input/by-path present",
        },
        (_, "probing_graphics_detail") => match lang {
            Lang::Pl => "/dev/dri/card0 obecne",
            Lang::En => "/dev/dri/card0 present",
            _ => "/dev/dri/card0 present",
        },
        (_, "probing_missing") => match lang {
            Lang::Pl => "{} — brak",
            Lang::En => "{} — missing",
            Lang::De => "{} — fehlt",
            Lang::Es => "{} — ausente",
            Lang::Ru => "{} — отсутствует",
            Lang::Tr => "{} — yok",
        },
        (_, "probing_live_detail") => match lang {
            Lang::Pl => "/run/archiso/bootmnt obecne",
            Lang::En => "/run/archiso/bootmnt present",
            _ => "/run/archiso/bootmnt present",
        },
        (_, "probing_live_absent") => match lang {
            Lang::Pl => "poza ISO (/run/archiso/bootmnt brak)",
            Lang::En => "outside ISO (/run/archiso/bootmnt missing)",
            _ => "outside ISO (/run/archiso/bootmnt missing)",
        },
        (_, "probing_log_start") => match lang {
            Lang::Pl => "Rozpoczynanie sondowania systemu…",
            Lang::En => "Starting system probing…",
            Lang::De => "Systemprüfung wird gestartet…",
            Lang::Es => "Iniciando la exploración del sistema…",
            Lang::Ru => "Начало проверки системы…",
            Lang::Tr => "Sistem taraması başlatılıyor…",
        },
        // --- panele logu ---
        (_, "log_network_title") => match lang {
            Lang::Pl => "Log sieci",
            Lang::En => "Network log",
            Lang::De => "Netzwerkprotokoll",
            Lang::Es => "Registro de red",
            Lang::Ru => "Журнал сети",
            Lang::Tr => "Ağ günlüğü",
        },
        (_, "log_install_title") => match lang {
            Lang::Pl => "Log instalacji",
            Lang::En => "Installation log",
            Lang::De => "Installationsprotokoll",
            Lang::Es => "Registro de instalación",
            Lang::Ru => "Журнал установки",
            Lang::Tr => "Kurulum günlüğü",
        },
        (_, "log_connectivity") => match lang {
            Lang::Pl => "connectivity check: {}",
            Lang::En => "connectivity check: {}",
            _ => "connectivity check: {}",
        },
        (_, "log_no_device_data") => match lang {
            Lang::Pl => "nmcli device status: brak danych",
            Lang::En => "nmcli device status: no data",
            _ => "nmcli device status: no data",
        },
        // --- łączenie Wi-Fi (ekran Internet, popup hasła) ---
        (_, "connect") => match lang {
            Lang::Pl => "Połącz",
            Lang::En => "Connect",
            Lang::De => "Verbinden",
            Lang::Es => "Conectar",
            Lang::Ru => "Подключить",
            Lang::Tr => "Bağlan",
        },
        (_, "connected_status") => match lang {
            Lang::Pl => "Połączono",
            Lang::En => "Connected",
            Lang::De => "Verbunden",
            Lang::Es => "Conectado",
            Lang::Ru => "Подключено",
            Lang::Tr => "Bağlandı",
        },
        (_, "wifi_open") => match lang {
            Lang::Pl => "otwarta",
            Lang::En => "open",
            Lang::De => "offen",
            Lang::Es => "abierta",
            Lang::Ru => "открытая",
            Lang::Tr => "açık",
        },
        (_, "wifi_none_found") => match lang {
            Lang::Pl => "Nie znaleziono sieci Wi-Fi.",
            Lang::En => "No Wi-Fi networks found.",
            Lang::De => "Keine WLAN-Netzwerke gefunden.",
            Lang::Es => "No se encontraron redes Wi-Fi.",
            Lang::Ru => "Сети Wi-Fi не найдены.",
            Lang::Tr => "Wi-Fi ağı bulunamadı.",
        },
        (_, "wifi_password_title") => match lang {
            Lang::Pl => "Połączenie z siecią {}",
            Lang::En => "Connecting to {}",
            Lang::De => "Verbindung mit {}",
            Lang::Es => "Conexión a {}",
            Lang::Ru => "Подключение к {}",
            Lang::Tr => "{} ağına bağlanılıyor",
        },
        (_, "wifi_password_prompt") => match lang {
            Lang::Pl => "Podaj hasło sieci {}:",
            Lang::En => "Enter the password for {}:",
            Lang::De => "Geben Sie das Passwort für {} ein:",
            Lang::Es => "Introduzca la contraseña de {}:",
            Lang::Ru => "Введите пароль для {}:",
            Lang::Tr => "{} parolasını girin:",
        },
        (_, "connecting_to") => match lang {
            Lang::Pl => "Łączenie z {}…",
            Lang::En => "Connecting to {}…",
            Lang::De => "Verbinde mit {}…",
            Lang::Es => "Conectando a {}…",
            Lang::Ru => "Подключение к {}…",
            Lang::Tr => "{} bağlanıyor…",
        },
        (_, "connection_failed") => match lang {
            Lang::Pl => "Nie udało się połączyć: {}",
            Lang::En => "Connection failed: {}",
            Lang::De => "Verbindung fehlgeschlagen: {}",
            Lang::Es => "Error de conexión: {}",
            Lang::Ru => "Не удалось подключиться: {}",
            Lang::Tr => "Bağlantı başarısız: {}",
        },
        (_, "connection_cancelled") => match lang {
            Lang::Pl => "Anulowano łączenie",
            Lang::En => "Connection cancelled",
            Lang::De => "Verbindung abgebrochen",
            Lang::Es => "Conexión cancelada",
            Lang::Ru => "Подключение отменено",
            Lang::Tr => "Bağlantı iptal edildi",
        },
        (_, "cancel") => match lang {
            Lang::Pl => "Anuluj",
            Lang::En => "Cancel",
            Lang::De => "Abbrechen",
            Lang::Es => "Cancelar",
            Lang::Ru => "Отмена",
            Lang::Tr => "İptal",
        },
        (_, "preview_backend_note") => match lang {
            Lang::Pl => "Podgląd interfejsu — backend instalacji (12b) nie jest jeszcze podpięty.",
            Lang::En => "Interface preview — the installation backend (12b) is not connected yet.",
            Lang::De => "Oberflächenvorschau — das Installations-Backend (12b) ist noch nicht verbunden.",
            Lang::Es => "Vista previa de la interfaz: el backend de instalación (12b) aún no está conectado.",
            Lang::Ru => "Предпросмотр интерфейса — бэкенд установки (12b) ещё не подключён.",
            Lang::Tr => "Arayüz önizlemesi — kurulum arka ucu (12b) henüz bağlı değil.",
        },
        // --- partycjonowanie ---
        (_, "disk_select_label") => match lang {
            Lang::Pl => "Wybierz dysk:",
            Lang::En => "Select a disk:",
            Lang::De => "Datenträger wählen:",
            Lang::Es => "Seleccione un disco:",
            Lang::Ru => "Выберите диск:",
            Lang::Tr => "Bir disk seçin:",
        },
        (_, "disk_boot_unavailable") => match lang {
            Lang::Pl => "dysk startowy ISO: niedostępny",
            Lang::En => "ISO boot disk: unavailable",
            Lang::De => "ISO-Startdatenträger: nicht verfügbar",
            Lang::Es => "disco de arranque ISO: no disponible",
            Lang::Ru => "загрузочный диск ISO: недоступен",
            Lang::Tr => "ISO önyükleme diski: kullanılamıyor",
        },
        (_, "disk_mode_title") => match lang {
            Lang::Pl => "Tryb instalacji:",
            Lang::En => "Installation mode:",
            Lang::De => "Installationsmodus:",
            Lang::Es => "Modo de instalación:",
            Lang::Ru => "Режим установки:",
            Lang::Tr => "Kurulum modu:",
        },
        (_, "disk_mode_erase") => match lang {
            Lang::Pl => "Wymaż dysk (GPT)",
            Lang::En => "Erase disk (GPT)",
            Lang::De => "Datenträger löschen (GPT)",
            Lang::Es => "Borrar disco (GPT)",
            Lang::Ru => "Очистить диск (GPT)",
            Lang::Tr => "Diski sil (GPT)",
        },
        (_, "disk_mode_manual") => match lang {
            Lang::Pl => "Ręczne partycje",
            Lang::En => "Manual partitioning",
            Lang::De => "Manuelle Partitionierung",
            Lang::Es => "Particionado manual",
            Lang::Ru => "Ручное разбиение",
            Lang::Tr => "El ile bölümleme",
        },
        (_, "disk_mode_manual_note") => match lang {
            Lang::Pl => "(edytor w kolejnym etapie)",
            Lang::En => "(editor in the next stage)",
            Lang::De => "(Editor in der nächsten Phase)",
            Lang::Es => "(editor en la siguiente etapa)",
            Lang::Ru => "(редактор на следующем этапе)",
            Lang::Tr => "(düzenleyici sonraki aşamada)",
        },
        (_, "disk_erase_warning") => match lang {
            Lang::Pl => "Uwaga: tryb wymazywania usuwa wszystkie partycje i dane z wybranego dysku.",
            Lang::En => "Warning: erase mode deletes all partitions and data on the selected disk.",
            Lang::De => "Achtung: Der Löschmodus entfernt alle Partitionen und Daten auf dem gewählten Datenträger.",
            Lang::Es => "Advertencia: el modo de borrado elimina todas las particiones y datos del disco seleccionado.",
            Lang::Ru => "Внимание: режим очистки удаляет все разделы и данные на выбранном диске.",
            Lang::Tr => "Uyarı: silme modu seçili diskteki tüm bölümleri ve verileri siler.",
        },
        (_, "disk_none_found") => match lang {
            Lang::Pl => "Nie znaleziono dysków.",
            Lang::En => "No disks found.",
            Lang::De => "Keine Datenträger gefunden.",
            Lang::Es => "No se encontraron discos.",
            Lang::Ru => "Диски не найдены.",
            Lang::Tr => "Disk bulunamadı.",
        },
        (_, "disk_model_unknown") => match lang {
            Lang::Pl => "model nieznany",
            Lang::En => "unknown model",
            Lang::De => "unbekanntes Modell",
            Lang::Es => "modelo desconocido",
            Lang::Ru => "неизвестная модель",
            Lang::Tr => "bilinmeyen model",
        },
        (_, "next_need_disk") => match lang {
            Lang::Pl => "Wybierz dysk, aby przejść dalej.",
            Lang::En => "Select a disk to continue.",
            Lang::De => "Wähle einen Datenträger, um fortzufahren.",
            Lang::Es => "Selecciona un disco para continuar.",
            Lang::Ru => "Выберите диск, чтобы продолжить.",
            Lang::Tr => "Devam etmek için bir disk seçin.",
        },
        (_, "erase_confirm_title") => match lang {
            Lang::Pl => "Wymazać dysk «{}»?",
            Lang::En => "Erase disk «{}»?",
            Lang::De => "Datenträger «{}» löschen?",
            Lang::Es => "¿Borrar el disco «{}»?",
            Lang::Ru => "Стереть диск «{}»?",
            Lang::Tr => "«{}» diski silinsin mi?",
        },
        // --- użytkownik ---
        (_, "user_fullname") => match lang {
            Lang::Pl => "Imię i nazwisko",
            Lang::En => "Full name",
            Lang::De => "Vor- und Nachname",
            Lang::Es => "Nombre completo",
            Lang::Ru => "Полное имя",
            Lang::Tr => "Ad Soyad",
        },
        (_, "user_login") => match lang {
            Lang::Pl => "Nazwa użytkownika",
            Lang::En => "Username",
            Lang::De => "Benutzername",
            Lang::Es => "Nombre de usuario",
            Lang::Ru => "Имя пользователя",
            Lang::Tr => "Kullanıcı adı",
        },
        (_, "user_fullname_required") => match lang {
            Lang::Pl => "Podaj imię i nazwisko, aby przejść dalej.",
            Lang::En => "Enter your full name to continue.",
            Lang::De => "Gib deinen Vor- und Nachnamen ein, um fortzufahren.",
            Lang::Es => "Introduce tu nombre completo para continuar.",
            Lang::Ru => "Введите имя и фамилию, чтобы продолжить.",
            Lang::Tr => "Devam etmek için ad ve soyadınızı girin.",
        },
        (_, "user_login_invalid") => match lang {
            Lang::Pl => "Login: małe litery a–z, cyfry, _ i -, musi zaczynać się od litery lub _.",
            Lang::En => "Username: lowercase a–z, digits, _ and -, must start with a letter or _.",
            Lang::De => "Benutzername: kleine Buchstaben a–z, Ziffern, _ und -, muss mit Buchstabe oder _ beginnen.",
            Lang::Es => "Usuario: minúsculas a–z, dígitos, _ y -, debe empezar por letra o _.",
            Lang::Ru => "Логин: строчные a–z, цифры, _ и -, должен начинаться с буквы или _.",
            Lang::Tr => "Kullanıcı adı: küçük a–z, rakam, _ ve -, harf veya _ ile başlamalı.",
        },
        (_, "user_password") => match lang {
            Lang::Pl => "Hasło",
            Lang::En => "Password",
            Lang::De => "Passwort",
            Lang::Es => "Contraseña",
            Lang::Ru => "Пароль",
            Lang::Tr => "Parola",
        },
        (_, "user_password_repeat") => match lang {
            Lang::Pl => "Powtórz hasło",
            Lang::En => "Repeat password",
            Lang::De => "Passwort wiederholen",
            Lang::Es => "Repita la contraseña",
            Lang::Ru => "Повторите пароль",
            Lang::Tr => "Parolayı tekrarlayın",
        },
        (_, "user_show_password") => match lang {
            Lang::Pl => "Pokaż hasło",
            Lang::En => "Show password",
            Lang::De => "Passwort anzeigen",
            Lang::Es => "Mostrar contraseña",
            Lang::Ru => "Показать пароль",
            Lang::Tr => "Parolayı göster",
        },
        (_, "user_hide_password") => match lang {
            Lang::Pl => "Ukryj hasło",
            Lang::En => "Hide password",
            Lang::De => "Passwort ausblenden",
            Lang::Es => "Ocultar contraseña",
            Lang::Ru => "Скрыть пароль",
            Lang::Tr => "Parolayı gizle",
        },
        (_, "user_separate_root") => match lang {
            Lang::Pl => "Osobne hasło administratora (root)",
            Lang::En => "Separate administrator (root) password",
            Lang::De => "Eigenes Administrator-(Root-)Passwort",
            Lang::Es => "Contraseña separada de administrador (root)",
            Lang::Ru => "Отдельный пароль администратора (root)",
            Lang::Tr => "Ayrı yönetici (root) parolası",
        },
        (_, "user_root_password") => match lang {
            Lang::Pl => "Hasło administratora (root)",
            Lang::En => "Administrator (root) password",
            Lang::De => "Administrator-(Root-)Passwort",
            Lang::Es => "Contraseña de administrador (root)",
            Lang::Ru => "Пароль администратора (root)",
            Lang::Tr => "Yönetici (root) parolası",
        },
        (_, "user_passwords_mismatch") => match lang {
            Lang::Pl => "Hasła nie są zgodne",
            Lang::En => "Passwords do not match",
            Lang::De => "Passwörter stimmen nicht überein",
            Lang::Es => "Las contraseñas no coinciden",
            Lang::Ru => "Пароли не совпадают",
            Lang::Tr => "Parolalar eşleşmiyor",
        },
        (_, "user_password_empty_warn") => match lang {
            Lang::Pl => "Hasło jest puste — każdy zaloguje się bez hasła",
            Lang::En => "Password is empty — anyone can log in without a password",
            Lang::De => "Das Passwort ist leer — jeder kann sich ohne Passwort anmelden",
            Lang::Es => "La contraseña está vacía: cualquiera podrá iniciar sesión sin contraseña",
            Lang::Ru => "Пароль пуст — любой сможет войти без пароля",
            Lang::Tr => "Parola boş — herkes parola olmadan oturum açabilir",
        },
        (_, "user_root_empty_warn") => match lang {
            Lang::Pl => "Hasło administratora (root) jest puste",
            Lang::En => "The administrator (root) password is empty",
            Lang::De => "Das Administrator-(Root-)Passwort ist leer",
            Lang::Es => "La contraseña de administrador (root) está vacía",
            Lang::Ru => "Пароль администратора (root) пуст",
            Lang::Tr => "Yönetici (root) parolası boş",
        },
        // --- środowisko graficzne ---
        (_, "de_opt_labwc") => match lang {
            Lang::Pl => "labwc — pulpit Fern, wbudowany w ISO",
            Lang::En => "labwc — Fern desktop, built into the ISO",
            Lang::De => "labwc — Fern-Desktop, in der ISO enthalten",
            Lang::Es => "labwc — escritorio Fern, integrado en la ISO",
            Lang::Ru => "labwc — рабочий стол Fern, встроен в ISO",
            Lang::Tr => "labwc — Fern masaüstü, ISO'ya gömülü",
        },
        (_, "de_opt_gnome") => match lang {
            Lang::Pl => "GNOME — wymaga sieci do pobrania",
            Lang::En => "GNOME — requires network to download",
            Lang::De => "GNOME — erfordert Netzwerk zum Herunterladen",
            Lang::Es => "GNOME — requiere red para descargarlo",
            Lang::Ru => "GNOME — требуется сеть для загрузки",
            Lang::Tr => "GNOME — indirmek için ağ gerekir",
        },
        (_, "de_opt_kde") => match lang {
            Lang::Pl => "KDE Plasma — wymaga sieci do pobrania",
            Lang::En => "KDE Plasma — requires network to download",
            Lang::De => "KDE Plasma — erfordert Netzwerk zum Herunterladen",
            Lang::Es => "KDE Plasma — requiere red para descargarlo",
            Lang::Ru => "KDE Plasma — требуется сеть для загрузки",
            Lang::Tr => "KDE Plasma — indirmek için ağ gerekir",
        },
        (_, "de_opt_xfce") => match lang {
            Lang::Pl => "XFCE — wymaga sieci do pobrania",
            Lang::En => "XFCE — requires network to download",
            Lang::De => "XFCE — erfordert Netzwerk zum Herunterladen",
            Lang::Es => "XFCE — requiere red para descargarlo",
            Lang::Ru => "XFCE — требуется сеть для загрузки",
            Lang::Tr => "XFCE — indirmek için ağ gerekir",
        },
        (_, "de_opt_cinnamon") => match lang {
            Lang::Pl => "Cinnamon — wymaga sieci do pobrania",
            Lang::En => "Cinnamon — requires network to download",
            Lang::De => "Cinnamon — erfordert Netzwerk zum Herunterladen",
            Lang::Es => "Cinnamon — requiere red para descargarlo",
            Lang::Ru => "Cinnamon — требуется сеть для загрузки",
            Lang::Tr => "Cinnamon — indirmek için ağ gerekir",
        },
        (_, "de_opt_hyprland") => match lang {
            Lang::Pl => "Hyprland — wymaga sieci do pobrania",
            Lang::En => "Hyprland — requires network to download",
            Lang::De => "Hyprland — erfordert Netzwerk zum Herunterladen",
            Lang::Es => "Hyprland — requiere red para descargarlo",
            Lang::Ru => "Hyprland — требуется сеть для загрузки",
            Lang::Tr => "Hyprland — indirmek için ağ gerekir",
        },
        (_, "de_opt_niri") => match lang {
            Lang::Pl => "Niri — wymaga sieci do pobrania",
            Lang::En => "Niri — requires network to download",
            Lang::De => "Niri — erfordert Netzwerk zum Herunterladen",
            Lang::Es => "Niri — requiere red para descargarlo",
            Lang::Ru => "Niri — требуется сеть для загрузки",
            Lang::Tr => "Niri — indirmek için ağ gerekir",
        },
        (_, "de_opt_terminal") => match lang {
            Lang::Pl => "Tylko terminal",
            Lang::En => "Terminal only",
            Lang::De => "Nur Terminal",
            Lang::Es => "Solo terminal",
            Lang::Ru => "Только терминал",
            Lang::Tr => "Yalnızca terminal",
        },
        (_, "de_name_labwc") => "labwc",
        (_, "de_name_gnome") => "GNOME",
        (_, "de_name_kde") => "KDE Plasma",
        (_, "de_name_xfce") => "XFCE",
        (_, "de_name_cinnamon") => "Cinnamon",
        (_, "de_name_hyprland") => "Hyprland",
        (_, "de_name_niri") => "Niri",
        (_, "de_name_terminal") => match lang {
            Lang::Pl => "Tylko terminal",
            Lang::En => "Terminal only",
            Lang::De => "Nur Terminal",
            Lang::Es => "Solo terminal",
            Lang::Ru => "Только терминал",
            Lang::Tr => "Yalnızca terminal",
        },
        // Krótkie opisy pod podglądem wybranego środowiska (ekran Środowisko).
        (_, "de_desc_labwc") => match lang {
            Lang::Pl => "Lekki pulpit Fern (Wayland), wbudowany w ISO — szybki i prosty.",
            Lang::En => "Lightweight Fern desktop (Wayland), built into the ISO — fast and simple.",
            Lang::De => "Leichter Fern-Desktop (Wayland), in der ISO enthalten — schnell und einfach.",
            Lang::Es => "Escritorio Fern ligero (Wayland), integrado en la ISO: rápido y sencillo.",
            Lang::Ru => "Лёгкий рабочий стол Fern (Wayland), встроен в ISO — быстрый и простой.",
            Lang::Tr => "Hafif Fern masaüstü (Wayland), ISO'ya gömülü — hızlı ve basit.",
        },
        (_, "de_desc_gnome") => match lang {
            Lang::Pl => "Nowoczesny pulpit GNOME — wymaga sieci do pobrania.",
            Lang::En => "Modern GNOME desktop — requires network to download.",
            Lang::De => "Moderner GNOME-Desktop — erfordert Netzwerk zum Herunterladen.",
            Lang::Es => "Escritorio GNOME moderno: requiere red para descargarlo.",
            Lang::Ru => "Современный рабочий стол GNOME — требуется сеть для загрузки.",
            Lang::Tr => "Modern GNOME masaüstü — indirmek için ağ gerekir.",
        },
        (_, "de_desc_kde") => match lang {
            Lang::Pl => "Bogaty w ustawienia KDE Plasma — wymaga sieci do pobrania.",
            Lang::En => "Feature-rich KDE Plasma — requires network to download.",
            Lang::De => "Funktionsreicher KDE Plasma — erfordert Netzwerk zum Herunterladen.",
            Lang::Es => "KDE Plasma con muchas opciones: requiere red para descargarlo.",
            Lang::Ru => "KDE Plasma с множеством настроек — требуется сеть для загрузки.",
            Lang::Tr => "Zengin özellikli KDE Plasma — indirmek için ağ gerekir.",
        },
        (_, "de_desc_xfce") => match lang {
            Lang::Pl => "Lekkie i sprawdzone XFCE — wymaga sieci do pobrania.",
            Lang::En => "Lightweight, proven XFCE — requires network to download.",
            Lang::De => "Leichtes, bewährtes XFCE — erfordert Netzwerk zum Herunterladen.",
            Lang::Es => "XFCE ligero y probado: requiere red para descargarlo.",
            Lang::Ru => "Лёгкое проверенное XFCE — требуется сеть для загрузки.",
            Lang::Tr => "Hafif ve güvenilir XFCE — indirmek için ağ gerekir.",
        },
        (_, "de_desc_cinnamon") => match lang {
            Lang::Pl => "Klasyczny pulpit Cinnamon — wymaga sieci do pobrania.",
            Lang::En => "Classic Cinnamon desktop — requires network to download.",
            Lang::De => "Klassischer Cinnamon-Desktop — erfordert Netzwerk zum Herunterladen.",
            Lang::Es => "Escritorio Cinnamon clásico: requiere red para descargarlo.",
            Lang::Ru => "Классический рабочий стол Cinnamon — требуется сеть для загрузки.",
            Lang::Tr => "Klasik Cinnamon masaüstü — indirmek için ağ gerekir.",
        },
        (_, "de_desc_hyprland") => match lang {
            Lang::Pl => "Kafelekowy kompozytor Hyprland dla zaawansowanych — wymaga sieci.",
            Lang::En => "Tiling Hyprland compositor for advanced users — requires network.",
            Lang::De => "Kachel-Compositor Hyprland für Fortgeschrittene — erfordert Netzwerk.",
            Lang::Es => "Compositor Hyprland en mosaico para usuarios avanzados: requiere red.",
            Lang::Ru => "Плиточный композитор Hyprland для опытных — требуется сеть.",
            Lang::Tr => "İleri kullanıcılar için döşeme Hyprland — ağ gerekir.",
        },
        (_, "de_desc_niri") => match lang {
            Lang::Pl => "Kompozytor Niri z poziomymi pasami okien — wymaga sieci.",
            Lang::En => "Niri compositor with horizontal window strips — requires network.",
            Lang::De => "Niri-Compositor mit horizontalen Fensterstreifen — erfordert Netzwerk.",
            Lang::Es => "Compositor Niri con franjas horizontales de ventanas: requiere red.",
            Lang::Ru => "Композитор Niri с горизонтальными полосами окон — требуется сеть.",
            Lang::Tr => "Yatay pencere şeritli Niri — ağ gerekir.",
        },
        (_, "de_desc_terminal") => match lang {
            Lang::Pl => "Sam terminal, bez środowiska graficznego — działa też offline.",
            Lang::En => "Terminal only, no graphical environment — also works offline.",
            Lang::De => "Nur Terminal, keine grafische Umgebung — funktioniert auch offline.",
            Lang::Es => "Solo terminal, sin entorno gráfico: funciona también sin conexión.",
            Lang::Ru => "Только терминал, без графического окружения — работает и офлайн.",
            Lang::Tr => "Yalnızca terminal, grafik ortam yok — çevrimdışı da çalışır.",
        },
        // --- logowanie (ekran Środowisko) ---
        (_, "login_title") => match lang {
            Lang::Pl => "Logowanie",
            Lang::En => "Login",
            Lang::De => "Anmeldung",
            Lang::Es => "Inicio de sesión",
            Lang::Ru => "Вход в систему",
            Lang::Tr => "Oturum açma",
        },
        (_, "login_autologin") => match lang {
            Lang::Pl => "Autologin do pulpitu (bez ekranu logowania)",
            Lang::En => "Autologin to desktop (no login screen)",
            Lang::De => "Autologin zum Desktop (ohne Anmeldebildschirm)",
            Lang::Es => "Inicio automático (sin pantalla de acceso)",
            Lang::Ru => "Автовход в рабочий стол (без экрана входа)",
            Lang::Tr => "Masaüstüne otomatik giriş (oturum ekranı yok)",
        },
        (_, "login_prompt") => match lang {
            Lang::Pl => "Prompt logowania (greetd + tuigreet)",
            Lang::En => "Login prompt (greetd + tuigreet)",
            Lang::De => "Anmeldeeingabe (greetd + tuigreet)",
            Lang::Es => "Petición de acceso (greetd + tuigreet)",
            Lang::Ru => "Приглашение входа (greetd + tuigreet)",
            Lang::Tr => "Oturum istemi (greetd + tuigreet)",
        },
        (_, "login_greeter") => match lang {
            Lang::Pl => "Greeter środowiska ({})",
            Lang::En => "Desktop greeter ({})",
            Lang::De => "Desktop-Greeter ({})",
            Lang::Es => "Greeter del escritorio ({})",
            Lang::Ru => "Гритер окружения ({})",
            Lang::Tr => "Masaüstü greeter ({})",
        },
        (_, "login_default_greeter") => match lang {
            Lang::Pl => "Domyślny greeter tego środowiska: {}. Wybór powyżej go nadpisuje.",
            Lang::En => "Default greeter for this desktop: {}. The choice above overrides it.",
            Lang::De => "Standard-Greeter dieser Umgebung: {}. Die Auswahl oben überschreibt ihn.",
            Lang::Es => "Greeter predeterminado de este entorno: {}. La elección de arriba lo sustituye.",
            Lang::Ru => "Гритер по умолчанию для этого окружения: {}. Выбор выше его переопределяет.",
            Lang::Tr => "Bu ortamın varsayılan greeter'ı: {}. Yukarıdaki seçim onu geçersiz kılar.",
        },
        (_, "login_no_greeter") => match lang {
            Lang::Pl => "To środowisko nie ma własnego greetera — domyślnie greetd/tuigreet.",
            Lang::En => "This desktop has no own greeter — greetd/tuigreet by default.",
            Lang::De => "Diese Umgebung hat keinen eigenen Greeter — standardmäßig greetd/tuigreet.",
            Lang::Es => "Este entorno no tiene greeter propio: greetd/tuigreet por defecto.",
            Lang::Ru => "У этого окружения нет своего гритера — по умолчанию greetd/tuigreet.",
            Lang::Tr => "Bu ortamın kendi greeter'ı yok — varsayılan greetd/tuigreet.",
        },
        (_, "login_terminal_note") => match lang {
            Lang::Pl => "Terminal: logowanie tekstowe (getty) na tty1.",
            Lang::En => "Terminal: text login (getty) on tty1.",
            Lang::De => "Terminal: Textanmeldung (getty) auf tty1.",
            Lang::Es => "Terminal: acceso de texto (getty) en tty1.",
            Lang::Ru => "Терминал: текстовый вход (getty) на tty1.",
            Lang::Tr => "Terminal: tty1 üzerinde metin girişi (getty).",
        },
        // --- podsumowanie / bootloader ---
        (_, "summary_k_language") => match lang {
            Lang::Pl => "Język",
            Lang::En => "Language",
            Lang::De => "Sprache",
            Lang::Es => "Idioma",
            Lang::Ru => "Язык",
            Lang::Tr => "Dil",
        },
        (_, "summary_k_network") => match lang {
            Lang::Pl => "Sieć",
            Lang::En => "Network",
            Lang::De => "Netzwerk",
            Lang::Es => "Red",
            Lang::Ru => "Сеть",
            Lang::Tr => "Ağ",
        },
        (_, "summary_k_disk") => match lang {
            Lang::Pl => "Dysk",
            Lang::En => "Disk",
            Lang::De => "Datenträger",
            Lang::Es => "Disco",
            Lang::Ru => "Диск",
            Lang::Tr => "Disk",
        },
        (_, "summary_k_mode") => match lang {
            Lang::Pl => "Tryb dysku",
            Lang::En => "Disk mode",
            Lang::De => "Datenträgermodus",
            Lang::Es => "Modo de disco",
            Lang::Ru => "Режим диска",
            Lang::Tr => "Disk modu",
        },
        (_, "summary_k_user") => match lang {
            Lang::Pl => "Użytkownik",
            Lang::En => "User",
            Lang::De => "Benutzer",
            Lang::Es => "Usuario",
            Lang::Ru => "Пользователь",
            Lang::Tr => "Kullanıcı",
        },
        (_, "summary_k_de") => match lang {
            Lang::Pl => "Środowisko",
            Lang::En => "Desktop environment",
            Lang::De => "Desktop-Umgebung",
            Lang::Es => "Entorno de escritorio",
            Lang::Ru => "Рабочее окружение",
            Lang::Tr => "Masaüstü ortamı",
        },
        (_, "summary_k_bootloader") => match lang {
            Lang::Pl => "Bootloader",
            Lang::En => "Bootloader",
            Lang::De => "Bootloader",
            Lang::Es => "Cargador de arranque",
            Lang::Ru => "Загрузчик",
            Lang::Tr => "Önyükleyici",
        },
        (_, "summary_k_login") => match lang {
            Lang::Pl => "Logowanie",
            Lang::En => "Login",
            Lang::De => "Anmeldung",
            Lang::Es => "Inicio de sesión",
            Lang::Ru => "Вход",
            Lang::Tr => "Oturum açma",
        },
        (_, "summary_k_packages") => match lang {
            Lang::Pl => "Dodatkowe programy",
            Lang::En => "Additional programs",
            Lang::De => "Zusätzliche Programme",
            Lang::Es => "Programas adicionales",
            Lang::Ru => "Дополнительные программы",
            Lang::Tr => "Ek programlar",
        },
        (_, "login_mode_autologin") => match lang {
            Lang::Pl => "Autologin (bez ekranu logowania)",
            Lang::En => "Autologin (no login screen)",
            Lang::De => "Autologin (ohne Anmeldebildschirm)",
            Lang::Es => "Inicio automático (sin pantalla de acceso)",
            Lang::Ru => "Автовход (без экрана входа)",
            Lang::Tr => "Otomatik giriş (oturum ekranı yok)",
        },
        (_, "login_mode_prompt") => match lang {
            Lang::Pl => "Prompt logowania (greetd + tuigreet)",
            Lang::En => "Login prompt (greetd + tuigreet)",
            Lang::De => "Anmeldeeingabe (greetd + tuigreet)",
            Lang::Es => "Petición de acceso (greetd + tuigreet)",
            Lang::Ru => "Приглашение входа (greetd + tuigreet)",
            Lang::Tr => "Oturum istemi (greetd + tuigreet)",
        },
        (_, "login_mode_greeter") => match lang {
            Lang::Pl => "Greeter środowiska ({})",
            Lang::En => "Desktop greeter ({})",
            Lang::De => "Desktop-Greeter ({})",
            Lang::Es => "Greeter del escritorio ({})",
            Lang::Ru => "Гритер окружения ({})",
            Lang::Tr => "Masaüstü greeter ({})",
        },
        (_, "login_mode_terminal") => match lang {
            Lang::Pl => "Konsola tekstowa (getty)",
            Lang::En => "Text console (getty)",
            Lang::De => "Textkonsole (getty)",
            Lang::Es => "Consola de texto (getty)",
            Lang::Ru => "Текстовая консоль (getty)",
            Lang::Tr => "Metin konsolu (getty)",
        },
        (_, "summary_packages_none") => match lang {
            Lang::Pl => "brak",
            Lang::En => "none",
            Lang::De => "keine",
            Lang::Es => "ninguno",
            Lang::Ru => "нет",
            Lang::Tr => "yok",
        },
        (_, "summary_disk_none") => match lang {
            Lang::Pl => "nie wybrano",
            Lang::En => "not selected",
            Lang::De => "nicht gewählt",
            Lang::Es => "no seleccionado",
            Lang::Ru => "не выбрано",
            Lang::Tr => "seçilmedi",
        },
        (_, "summary_net_ethernet") => match lang {
            Lang::Pl => "Ethernet: {}",
            Lang::En => "Ethernet: {}",
            _ => "Ethernet: {}",
        },
        (_, "summary_net_wifi") => match lang {
            Lang::Pl => "Wi-Fi ({} sieci)",
            Lang::En => "Wi-Fi ({} networks)",
            Lang::De => "WLAN ({} Netzwerke)",
            Lang::Es => "Wi-Fi ({} redes)",
            Lang::Ru => "Wi-Fi ({} сетей)",
            Lang::Tr => "Wi-Fi ({} ağ)",
        },
        (_, "summary_net_offline") => match lang {
            Lang::Pl => "offline (brak sieci)",
            Lang::En => "offline (no network)",
            Lang::De => "offline (kein Netzwerk)",
            Lang::Es => "sin conexión (sin red)",
            Lang::Ru => "офлайн (нет сети)",
            Lang::Tr => "çevrimdışı (ağ yok)",
        },
        (_, "summary_bootloader_title") => match lang {
            Lang::Pl => "Bootloader:",
            Lang::En => "Bootloader:",
            Lang::De => "Bootloader:",
            Lang::Es => "Cargador de arranque:",
            Lang::Ru => "Загрузчик:",
            Lang::Tr => "Önyükleyici:",
        },
        (_, "bootloader_grub") => "GRUB",
        (_, "bootloader_triboot") => "Triboot",
        (_, "summary_confirm_erase") => match lang {
            Lang::Pl => "Rozumiem — dysk {} zostanie wymazany",
            Lang::En => "I understand — disk {} will be erased",
            Lang::De => "Verstanden — Datenträger {} wird gelöscht",
            Lang::Es => "Entiendo: el disco {} se borrará",
            Lang::Ru => "Понимаю — диск {} будет очищен",
            Lang::Tr => "Anlıyorum — {} diski silinecek",
        },
        (_, "summary_confirm_none") => match lang {
            Lang::Pl => "Rozumiem — wybrany dysk zostanie wymazany",
            Lang::En => "I understand — the selected disk will be erased",
            Lang::De => "Verstanden — der gewählte Datenträger wird gelöscht",
            Lang::Es => "Entiendo: el disco seleccionado se borrará",
            Lang::Ru => "Понимаю — выбранный диск будет очищен",
            Lang::Tr => "Anlıyorum — seçili disk silinecek",
        },
        // --- kroki instalacji (podgląd; backend 12b) ---
        (_, "inst_step_prepare") => match lang {
            Lang::Pl => "Przygotowanie partycji",
            Lang::En => "Partition preparation",
            Lang::De => "Partitionierung vorbereiten",
            Lang::Es => "Preparación de particiones",
            Lang::Ru => "Подготовка разделов",
            Lang::Tr => "Bölüm hazırlığı",
        },
        (_, "inst_step_copy") => match lang {
            Lang::Pl => "Kopiowanie systemu z ISO",
            Lang::En => "Copying the system from the ISO",
            Lang::De => "System von der ISO kopieren",
            Lang::Es => "Copiando el sistema desde la ISO",
            Lang::Ru => "Копирование системы с ISO",
            Lang::Tr => "Sistem ISO'dan kopyalanıyor",
        },
        (_, "inst_step_configure") => match lang {
            Lang::Pl => "Konfiguracja systemu (użytkownik, fstab)",
            Lang::En => "System configuration (user, fstab)",
            Lang::De => "Systemkonfiguration (Benutzer, fstab)",
            Lang::Es => "Configuración del sistema (usuario, fstab)",
            Lang::Ru => "Настройка системы (пользователь, fstab)",
            Lang::Tr => "Sistem yapılandırması (kullanıcı, fstab)",
        },
        (_, "inst_step_de") => match lang {
            Lang::Pl => "Instalowanie środowiska: {}",
            Lang::En => "Installing desktop environment: {}",
            Lang::De => "Desktop-Umgebung installieren: {}",
            Lang::Es => "Instalando el entorno de escritorio: {}",
            Lang::Ru => "Установка рабочего окружения: {}",
            Lang::Tr => "Masaüstü ortamı kuruluyor: {}",
        },
        (_, "inst_step_initramfs") => match lang {
            Lang::Pl => "Generowanie initramfs",
            Lang::En => "Generating initramfs",
            Lang::De => "Initramfs erstellen",
            Lang::Es => "Generando initramfs",
            Lang::Ru => "Создание initramfs",
            Lang::Tr => "Initramfs oluşturuluyor",
        },
        (_, "inst_step_bootloader") => match lang {
            Lang::Pl => "Instalacja bootloadera: {}",
            Lang::En => "Installing bootloader: {}",
            Lang::De => "Bootloader installieren: {}",
            Lang::Es => "Instalando el cargador de arranque: {}",
            Lang::Ru => "Установка загрузчика: {}",
            Lang::Tr => "Önyükleyici kuruluyor: {}",
        },
        (_, "inst_step_save_log") => match lang {
            Lang::Pl => "Zapisywanie logu instalacji",
            Lang::En => "Saving the installation log",
            Lang::De => "Installationsprotokoll speichern",
            Lang::Es => "Guardando el registro de instalación",
            Lang::Ru => "Сохранение журнала установки",
            Lang::Tr => "Kurulum günlüğü kaydediliyor",
        },
        // --- ekran instalacji z prawdziwym backendem (12b) ---
        (_, "install_status") => match lang {
            Lang::Pl => "Teraz: {} ({} z 7)…",
            Lang::En => "Now: {} ({} of 7)…",
            Lang::De => "Jetzt: {} ({} von 7)…",
            Lang::Es => "Ahora: {} ({} de 7)…",
            Lang::Ru => "Сейчас: {} ({} из 7)…",
            Lang::Tr => "Şimdi: {} ({} / 7)…",
        },
        (_, "install_done") => match lang {
            Lang::Pl => "Instalacja zakończona pomyślnie. Możesz uruchomić ponownie.",
            Lang::En => "Installation finished successfully. You can reboot now.",
            Lang::De => "Installation erfolgreich beendet. Sie können jetzt neu starten.",
            Lang::Es => "Instalación finalizada correctamente. Puede reiniciar.",
            Lang::Ru => "Установка успешно завершена. Можно перезагрузиться.",
            Lang::Tr => "Kurulum başarıyla tamamlandı. Yeniden başlatabilirsiniz.",
        },
        (_, "install_failed") => match lang {
            Lang::Pl => "Błąd: {}",
            Lang::En => "Error: {}",
            Lang::De => "Fehler: {}",
            Lang::Es => "Error: {}",
            Lang::Ru => "Ошибка: {}",
            Lang::Tr => "Hata: {}",
        },
        (_, "install_tty2_hint") => match lang {
            Lang::Pl => "Naciśnij Ctrl+Alt+F2, aby przejść do terminala ratunkowego (tty2).",
            Lang::En => "Press Ctrl+Alt+F2 to open the rescue terminal (tty2).",
            Lang::De => "Drücken Sie Ctrl+Alt+F2 für das Rettungsterminal (tty2).",
            Lang::Es => "Pulse Ctrl+Alt+F2 para abrir el terminal de rescate (tty2).",
            Lang::Ru => "Нажмите Ctrl+Alt+F2, чтобы открыть аварийный терминал (tty2).",
            Lang::Tr => "Kurtarma terminali (tty2) için Ctrl+Alt+F2'ye basın.",
        },
        (_, "install_reboot") => match lang {
            Lang::Pl => "Uruchom ponownie",
            Lang::En => "Reboot",
            Lang::De => "Neu starten",
            Lang::Es => "Reiniciar",
            Lang::Ru => "Перезагрузить",
            Lang::Tr => "Yeniden başlat",
        },
        (_, "install_confirm_title") => match lang {
            Lang::Pl => "Zainstalować Fern Linux?",
            Lang::En => "Install Fern Linux?",
            Lang::De => "Fern Linux installieren?",
            Lang::Es => "¿Instalar Fern Linux?",
            Lang::Ru => "Установить Fern Linux?",
            Lang::Tr => "Fern Linux kurulsun mu?",
        },
        (_, "install_confirm_detail") => match lang {
            Lang::Pl => "Wszystkie dane na dysku {} zostaną usunięte. Tej operacji nie można cofnąć.",
            Lang::En => "All data on disk {} will be erased. This cannot be undone.",
            Lang::De => "Alle Daten auf Datenträger {} werden gelöscht. Das kann nicht rückgängig gemacht werden.",
            Lang::Es => "Se borrarán todos los datos del disco {}. Esta operación no se puede deshacer.",
            Lang::Ru => "Все данные на диске {} будут удалены. Это нельзя отменить.",
            Lang::Tr => "{} diskindeki tüm veriler silinecek. Bu işlem geri alınamaz.",
        },
        (_, "install_confirm_yes") => match lang {
            Lang::Pl => "Zainstaluj",
            Lang::En => "Install",
            Lang::De => "Installieren",
            Lang::Es => "Instalar",
            Lang::Ru => "Установить",
            Lang::Tr => "Kur",
        },
        (_, "install_abort_title") => match lang {
            Lang::Pl => "Przerwać instalację?",
            Lang::En => "Abort the installation?",
            Lang::De => "Installation abbrechen?",
            Lang::Es => "¿Abortar la instalación?",
            Lang::Ru => "Прервать установку?",
            Lang::Tr => "Kurulum iptal edilsin mi?",
        },
        (_, "install_abort_detail") => match lang {
            Lang::Pl => "Przerwanie w trakcie zapisów na dysk może zostawić system niezdatny do użytku. Kontynuować?",
            Lang::En => "Aborting during disk writes may leave the system unusable. Continue?",
            Lang::De => "Ein Abbruch während der Schreibvorgänge kann das System unbrauchbar machen. Fortfahren?",
            Lang::Es => "Abortar durante la escritura en disco puede dejar el sistema inutilizable. ¿Continuar?",
            Lang::Ru => "Прерывание во время записи на диск может сделать систему неработоспособной. Продолжить?",
            Lang::Tr => "Disk yazma sırasında iptal etmek sistemi kullanılamaz bırakabilir. Devam edilsin mi?",
        },
        (_, "install_abort_yes") => match lang {
            Lang::Pl => "Przerwij instalację",
            Lang::En => "Abort installation",
            Lang::De => "Installation abbrechen",
            Lang::Es => "Abortar instalación",
            Lang::Ru => "Прервать установку",
            Lang::Tr => "Kurulumu iptal et",
        },
        (_, "install_abort_no") => match lang {
            Lang::Pl => "Nie, kontynuuj",
            Lang::En => "No, continue",
            Lang::De => "Nein, weiter",
            Lang::Es => "No, continuar",
            Lang::Ru => "Нет, продолжить",
            Lang::Tr => "Hayır, devam et",
        },
        (_, "install_no_plan") => match lang {
            Lang::Pl => "Uzupełnij dane przed instalacją: dysk, imię, login i zgodne hasła.",
            Lang::En => "Fill in the data before installing: disk, name, login and matching passwords.",
            Lang::De => "Vervollständigen Sie die Angaben vor der Installation: Datenträger, Name, Login und übereinstimmende Passwörter.",
            Lang::Es => "Complete los datos antes de instalar: disco, nombre, usuario y contraseñas coincidentes.",
            Lang::Ru => "Заполните данные перед установкой: диск, имя, логин и совпадающие пароли.",
            Lang::Tr => "Kurulumdan önce verileri tamamlayın: disk, ad, kullanıcı adı ve eşleşen parolalar.",
        },
        (_, "install_cancel_requested") => match lang {
            Lang::Pl => "Żądano przerwania instalacji…",
            Lang::En => "Abort requested…",
            Lang::De => "Abbruch angefordert…",
            Lang::Es => "Aborto solicitado…",
            Lang::Ru => "Запрошено прерывание…",
            Lang::Tr => "İptal istendi…",
        },
        _ => "",
    }
}

/// Kolejność ekranów wg szkicu właściciela: powitalny (logo + język) →
/// Internet → Partycjonowanie → Środowisko Graficzne → Użytkownik →
/// Dodatkowe Programy → Podsumowanie → Instalacja.
const PAGES: [&str; 8] = [
    "welcome", "network", "disk", "de", "user", "extras", "summary", "install",
];

/// Klucze tłumaczeń dużych tytułów stron (równoległe do `PAGES`).
/// Tytuł strony powitalnej („welcome”) nie jest pokazywany w nagłówku
/// kolumny głównej — duży napis WITAJ stoi w treści ekranu powitalnego.
const PAGE_TITLE_KEYS: [&str; 8] = [
    "welcome",
    "network_title",
    "disk_title",
    "de_title",
    "user_title",
    "extras_title",
    "summary_title",
    "step_install",
];

/// Strony mające wpis w sidebarze (indeksy w `PAGES`): Internet …
/// Podsumowanie. Ekran powitalny (0) i Instalacja (7) wpisu nie mają.
const SIDEBAR_PAGES: [usize; 6] = [1, 2, 3, 4, 5, 6];

/// Klucz tłumaczenia kroku sidebara dla strony o indeksie `page`
/// (puste dla stron bez wpisu: powitalnej i instalacji).
fn sidebar_key(page: usize) -> &'static str {
    match page {
        1 => "step_internet",
        2 => "step_partitioning",
        3 => "step_de_title",
        4 => "step_user",
        5 => "step_extras",
        6 => "step_summary",
        _ => "",
    }
}

/// Klucze nazw pozycji sondowania systemu (ekran powitalny, kolejność
/// sprawdzania sekwencyjnego co ~450 ms — jak „System Probing” w YaST).
const PROBING_KEYS: [&str; 6] = [
    "probing_disks",
    "probing_network",
    "probing_input",
    "probing_graphics",
    "probing_sources",
    "probing_live",
];

/// Indeksy paneli logu w `AppState::log_panels` (kolejność tworzenia
/// paneli w `build_ui`: sondowanie → sieć → instalacja).
const LOG_PROBING: usize = 0;
const LOG_NETWORK: usize = 1;
const LOG_INSTALL: usize = 2;

/// Jeden dysk fizyczny z `lsblk` (nazwa bez `/dev/`, rozmiar jak w lsblk,
/// model z reszty linii — model może zawierać spacje).
#[derive(Clone)]
struct DiskInfo {
    /// Nazwa urządzenia, np. `sda`.
    name: String,
    /// Pełna ścieżka, np. `/dev/sda`.
    device: String,
    /// Rozmiar tekstowy z lsblk, np. `512G`.
    size: String,
    /// Model dysku (pusty, gdy lsblk go nie podaje).
    model: String,
    /// Dysk startowy ISO / z zamontowanym `/` — niedostępny do wymazania.
    unavailable: bool,
}

/// Stan aplikacji trzymany wspólnie przez callbacki GTK (Rc — jeden wątek GUI).
struct AppState {
    lang: Cell<Lang>,
    page: Cell<usize>,
    labels: RefCell<Vec<(Label, &'static str)>>,
    buttons: RefCell<Vec<(Button, &'static str)>>,
    /// Checkboxy strony „Dodatkowe Programy” (etykieta do retranslacji).
    checks: RefCell<Vec<(CheckButton, &'static str)>>,
    /// Checkboxy ekranu „Dodatkowe Programy”: przycisk + nazwa pakietu.
    extra_checks: RefCell<Vec<(CheckButton, &'static str)>>,
    /// Przyciski wyboru języka na ekranie powitalnym (do podświetlenia
    /// aktualnie wybranego języka klasą `suggested-action`).
    lang_buttons: RefCell<Vec<(Button, Lang)>>,
    /// Kroki paska bocznego: przycisk + indeks strony z `SIDEBAR_PAGES`.
    sidebar_steps: RefCell<Vec<(Button, usize)>>,
    /// Widgety potrzebne przy zmianie strony/języka; ustawiane w `build_ui`.
    page_title: RefCell<Option<Label>>,
    stack: RefCell<Option<gtk4::Stack>>,
    progress: RefCell<Option<gtk4::ProgressBar>>,
    back_button: RefCell<Option<Button>>,
    next_button: RefCell<Option<Button>>,
    net_label: RefCell<Option<Label>>,
    /// Okno główne (transient dla popupu hasła Wi-Fi) oraz kontenery
    /// listy sieci Wi-Fi i etykieta statusu łączenia (ekran Internet).
    main_window: RefCell<Option<ApplicationWindow>>,
    wifi_list: RefCell<Option<gtk4::Box>>,
    wifi_scroll: RefCell<Option<gtk4::ScrolledWindow>>,
    net_status: RefCell<Option<Label>>,
    /// Radiobuttony GTK4 to grupowane `GtkCheckButton` (klasy
    /// GtkRadioButton w GTK4 nie ma) — tu: środowiska i bootloader,
    /// etykieta z klucza i18n do retranslacji.
    radios: RefCell<Vec<(CheckButton, &'static str)>>,
    /// Panele logu: (etykieta tekstowa, przewijany kontener) w kolejności
    /// LOG_PROBING / LOG_NETWORK / LOG_INSTALL.
    log_panels: RefCell<Vec<(Label, gtk4::ScrolledWindow)>>,
    /// Pozycje checklisty sondowania: etykieta + klucz nazwy (PL).
    probing_items: RefCell<Vec<(Label, &'static str)>>,
    /// Szczegóły pozycji sondowania po sprawdzeniu (puste = oczekuje).
    probing_details: RefCell<Vec<String>>,
    /// Wynik sondowania per pozycja: (sprawdzono, OK).
    probing_results: RefCell<Vec<(bool, bool)>>,
    /// Czy animacja sondowania trwa (ochrona przed podwójnym startem).
    probing_running: Cell<bool>,
    /// Opcje dysków: przycisk wyboru + dane dysku (etykieta dynamiczna).
    disk_options: RefCell<Vec<(CheckButton, DiskInfo)>>,
    /// Wybrany dysk (`/dev/…`) i tryb partycjonowania (`erase`/`manual`).
    selected_disk: RefCell<Option<String>>,
    partition_mode: RefCell<String>,
    /// Radio trybu ręcznego (etykieta składana z dwóch kluczy).
    manual_mode_radio: RefCell<Option<CheckButton>>,
    /// Wybrane środowisko graficzne (`labwc`, `gnome`, …) i bootloader.
    selected_de: RefCell<String>,
    selected_bootloader: RefCell<String>,
    /// Radio sposobu logowania (ekran Środowisko): przycisk + klucz i18n.
    login_radios: RefCell<Vec<(CheckButton, &'static str)>>,
    /// Radio greetera środowiska (dynamiczna etykieta, ukrywane bez greetera).
    de_greeter_radio: RefCell<Option<CheckButton>>,
    /// Kontener sekcji „Logowanie” (wrażliwość w profilu terminal).
    login_box: RefCell<Option<gtk4::Box>>,
    /// Podpowiedź pod sekcją „Logowanie” (domyślny greeter DE / terminal).
    login_hint: RefCell<Option<Label>>,
    /// Wybrany sposób logowania.
    selected_login: RefCell<LoginMode>,
    /// Podgląd pulpitu wybranego środowiska (ekran Środowisko): obrazek
    /// z wbudowanych bajtów PNG + etykieta z krótkim opisem DE.
    de_preview_image: RefCell<Option<gtk4::DrawingArea>>,
    /// Aktualny Pixbuf podglądu DE (komórka współdzielona z draw
    /// callbackiem DrawingArea; podmieniana w `refresh_de_preview`).
    de_preview_pixbuf: Rc<RefCell<Option<gtk4::gdk_pixbuf::Pixbuf>>>,
    de_preview_label: RefCell<Option<Label>>,
    /// Mała paproć przy nagłówku strony (widoczna na Podsumowaniu i
    /// Instalacji; ustawiana w `go_to` obok tytułu strony).
    title_fern: RefCell<Option<gtk4::Image>>,
    /// Pola haseł formularza użytkownika (widgety potrzebne do
    /// set_visibility/sensitivity; pola imienia i loginu trzyma GtkGrid,
    /// a checkbox roota — wektor `checks` do retranslacji).
    user_password_entry: RefCell<Option<gtk4::Entry>>,
    user_password_repeat_entry: RefCell<Option<gtk4::Entry>>,
    root_password_entry: RefCell<Option<gtk4::Entry>>,
    root_password_label: RefCell<Option<Label>>,
    user_validation_label: RefCell<Option<Label>>,
    show_password_button: RefCell<Option<Button>>,
    password_visible: Cell<bool>,
    separate_root: Cell<bool>,
    /// Wartości formularza użytkownika aktualizowane na `connect_changed`
    /// (hasła trzymamy tylko do walidacji — nigdy ich nie logujemy ani
    /// nie pokazujemy w podsumowaniu).
    user_fullname_val: RefCell<String>,
    user_login_val: RefCell<String>,
    user_password_val: RefCell<String>,
    user_password_repeat_val: RefCell<String>,
    user_root_password_val: RefCell<String>,
    /// Etykieta podsumowania i checkbox potwierdzenia wymazania.
    summary_label: RefCell<Option<Label>>,
    confirm_erase_check: RefCell<Option<CheckButton>>,
    /// Ostrzeżenie pod podsumowaniem: brakuje danych do instalacji.
    summary_warning: RefCell<Option<Label>>,
    /// Ekran instalacji: etykiety kroków, lokalny pasek postępu,
    /// licznik ukończonych kroków i strażnik przebiegu.
    install_step_labels: RefCell<Vec<Label>>,
    install_progress: RefCell<Option<gtk4::ProgressBar>>,
    install_texts: RefCell<Vec<String>>,
    install_completed: Cell<usize>,
    install_running: Cell<bool>,
    /// Backend 12b: kanał zdarzeń, flaga anulowania, stan przebiegu.
    install_status_label: RefCell<Option<Label>>,
    install_error_label: RefCell<Option<Label>>,
    install_reboot_button: RefCell<Option<Button>>,
    install_rx: RefCell<Option<mpsc::Receiver<InstallEvent>>>,
    install_cancel: RefCell<Option<Arc<AtomicBool>>>,
    /// Instalacja już wystartowała (chroni przed ponownym startem po powrocie
    /// na stronę) i zakończyła się sukcesem (przycisk reboot).
    install_started: Cell<bool>,
    install_succeeded: Cell<bool>,
    /// Widgety układu globalnego potrzebne do responsywności (<900 px)
    /// i do trybu `--self-test` (pomiar alokacji): pasek boczny,
    /// kompaktowy pasek górny w trybie wąskim, stack w przewijanym
    /// oknie, pasek nawigacji, kolumna główna, logo powitalne/paska
    /// bocznego oraz ekran DE do przełączania orientacji.
    sidebar: RefCell<Option<gtk4::Box>>,
    sidebar_logo: RefCell<Option<gtk4::Image>>,
    main_box: RefCell<Option<gtk4::Box>>,
    nav: RefCell<Option<gtk4::Box>>,
    stack_scroll: RefCell<Option<gtk4::ScrolledWindow>>,
    narrow_bar: RefCell<Option<gtk4::Box>>,
    narrow_label: RefCell<Option<Label>>,
    narrow_progress: RefCell<Option<gtk4::ProgressBar>>,
    welcome_logo: RefCell<Option<gtk4::DrawingArea>>,
    de_box: RefCell<Option<gtk4::Box>>,
    /// Komunikat pod przyciskami nawigacji: dlaczego „Dalej” jest nieaktywny
    /// (pusty = brak blokady).
    next_hint: RefCell<Option<Label>>,
    /// Zatwierdzony dialog wymazania dla bieżącej kombinacji dysk:tryb
    /// (`/dev/sda:erase`); zmiana dysku albo trybu zeruje potwierdzenie.
    erase_confirmed: RefCell<Option<String>>,
    /// Tryb `--self-test`: nie uruchamiać prawdziwej instalacji na ekranie 7.
    self_test: Cell<bool>,
}

impl AppState {
    /// Przerysowanie wszystkich tekstów po zmianie języka.
    /// `&Rc<Self>`, bo odświeżenie sieci (lista Wi-Fi) potrzebuje `Rc`
    /// do callbacków przycisków „Połącz” w budowanych wierszach.
    fn retranslate(self: &Rc<Self>) {
        let lang = self.lang.get();
        for (label, key) in self.labels.borrow().iter() {
            label.set_text(t(lang, key));
        }
        for (button, key) in self.buttons.borrow().iter() {
            button.set_label(t(lang, key));
        }
        for (check, key) in self.checks.borrow().iter() {
            set_check_text(check, t(lang, key));
        }
        for (radio, key) in self.radios.borrow().iter() {
            set_check_text(radio, t(lang, key));
        }
        self.refresh_manual_mode_label();
        self.refresh_language_buttons();
        self.refresh_sidebar();
        self.refresh_disk_radios();
        for idx in 0..self.probing_items.borrow().len() {
            self.refresh_probing_label(idx);
        }
        self.refresh_user_widgets();
        self.refresh_install_labels();
        self.refresh_de_preview();
        self.refresh_login_options();
        if let Some(title) = self.page_title.borrow().clone() {
            title.set_text(t(lang, PAGE_TITLE_KEYS[self.page.get()]));
        }
        self.refresh_network();
        if self.page.get() == 6 {
            self.refresh_summary();
        } else {
            self.refresh_confirm_label();
        }
        self.refresh_narrow_bar();
        self.refresh_next_sensitivity();
    }

    /// Etykieta radia trybu ręcznego: nazwa + dopisek o kolejnym etapie.
    fn refresh_manual_mode_label(&self) {
        let lang = self.lang.get();
        if let Some(radio) = self.manual_mode_radio.borrow().clone() {
            let label = format!(
                "{} {}",
                t(lang, "disk_mode_manual"),
                t(lang, "disk_mode_manual_note")
            );
            radio.set_label(Some(&label));
        }
    }

    /// Dopisanie linii do panelu logu z czasem `[HH:MM:SS]` (log paneli
    /// trzymamy maks. 120 linii, przewijanie na dół po dopisaniu).
    fn write_log(&self, panel: usize, text: &str) {
        let (label, scrolled) = {
            let panels = self.log_panels.borrow();
            match panels.get(panel) {
                Some(pair) => pair.clone(),
                None => return,
            }
        };
        let line = format!("[{}] {text}", log_timestamp());
        let current = label.text().to_string();
        let mut lines: Vec<String> = if current.is_empty() {
            Vec::new()
        } else {
            current.lines().map(str::to_string).collect()
        };
        lines.push(line);
        let excess = lines.len().saturating_sub(120);
        if excess > 0 {
            lines.drain(0..excess);
        }
        label.set_text(&lines.join("\n"));
        glib::idle_add_local_once(move || {
            let adjustment = scrolled.vadjustment();
            adjustment.set_value(adjustment.upper());
        });
    }

    /// Wyczyszczenie panelu logu (restart animacji instalacji).
    fn clear_log(&self, panel: usize) {
        let panels = self.log_panels.borrow();
        if let Some((label, _)) = panels.get(panel) {
            label.set_text("");
        }
    }

    /// Odświeżenie jednej pozycji checklisty sondowania z bieżącego stanu
    /// (oczekująca „… nazwa”, sprawdzona „✓/✗ nazwa — szczegół”).
    fn refresh_probing_label(&self, idx: usize) {
        let lang = self.lang.get();
        let items = self.probing_items.borrow();
        let Some((label, key)) = items.get(idx) else {
            return;
        };
        let name = t(lang, key);
        let results = self.probing_results.borrow();
        let details = self.probing_details.borrow();
        let (done, ok) = results.get(idx).copied().unwrap_or((false, false));
        let detail = details.get(idx).map(String::as_str).unwrap_or("");
        let text = if done {
            let symbol = if ok { "✓" } else { "✗" };
            if detail.is_empty() {
                format!("{symbol} {name}")
            } else {
                format!("{symbol} {name} — {detail}")
            }
        } else {
            format!("… {name}")
        };
        label.set_text(&text);
    }

    /// Start animacji sondowania: pozycje resetowane do „…”, potem co
    /// ~450 ms jedna pozycja jest sprawdzana (prawdziwe dane z systemu,
    /// argv bez powłoki) i dopisywana do checklisty oraz logu. Strażnik
    /// `probing_running` chroni przed podwójnym startem timeouta.
    fn start_probing(self: &Rc<Self>) {
        if self.probing_running.get() {
            return;
        }
        self.probing_running.set(true);
        let count = PROBING_KEYS.len();
        *self.probing_details.borrow_mut() = vec![String::new(); count];
        *self.probing_results.borrow_mut() = vec![(false, false); count];
        for idx in 0..count {
            self.refresh_probing_label(idx);
        }
        log_line(self, LOG_PROBING, t(self.lang.get(), "probing_log_start"));
        let state = Rc::clone(self);
        let index = Rc::new(Cell::new(0usize));
        glib::timeout_add_local(Duration::from_millis(450), {
            let index = Rc::clone(&index);
            move || {
                let idx = index.get();
                if idx >= PROBING_KEYS.len() {
                    state.probing_running.set(false);
                    return glib::ControlFlow::Break;
                }
                let lang = state.lang.get();
                let (ok, detail) = probing_check(idx, lang);
                if let Some(slot) = state.probing_details.borrow_mut().get_mut(idx) {
                    *slot = detail.clone();
                }
                if let Some(slot) = state.probing_results.borrow_mut().get_mut(idx) {
                    *slot = (true, ok);
                }
                state.refresh_probing_label(idx);
                let symbol = if ok { "✓" } else { "✗" };
                let name = t(lang, PROBING_KEYS[idx]);
                if detail.is_empty() {
                    log_line(&state, LOG_PROBING, &format!("{symbol} {name}"));
                } else {
                    log_line(&state, LOG_PROBING, &format!("{symbol} {name} — {detail}"));
                }
                index.set(idx + 1);
                if idx + 1 >= PROBING_KEYS.len() {
                    state.probing_running.set(false);
                    glib::ControlFlow::Break
                } else {
                    glib::ControlFlow::Continue
                }
            }
        });
    }

    /// Etykiety opcji dysków po zmianie języka (nazwa, rozmiar, model,
    /// ewentualny badge dysku startowego ISO).
    fn refresh_disk_radios(&self) {
        let lang = self.lang.get();
        for (radio, info) in self.disk_options.borrow().iter() {
            set_check_text(radio, &disk_label_text(lang, info));
        }
    }

    /// Podgląd pulpitu wybranego środowiska: obrazek z wbudowanych
    /// bajtów PNG aktualnego DE + krótki opis w bieżącym języku.
    /// Wołane przy zmianie radia DE oraz po retranslacji.
    fn refresh_de_preview(&self) {
        let value = self.selected_de.borrow().clone();
        if let Some(pixbuf) = decode_pixbuf(de_preview_bytes(&value)) {
            *self.de_preview_pixbuf.borrow_mut() = Some(pixbuf);
        }
        if let Some(area) = self.de_preview_image.borrow().clone() {
            area.queue_draw();
        }
        if let Some(label) = self.de_preview_label.borrow().clone() {
            let lang = self.lang.get();
            let mut text = t(lang, de_desc_key(&value)).to_string();
            // Opis DE mówi też, który greeter jest dla niego domyślny.
            if let Some(mode) = de_default_login(&value) {
                text.push('\n');
                text.push_str(&fill1(
                    t(lang, "login_default_greeter"),
                    mode.greeter_name(),
                ));
            }
            label.set_text(&text);
        }
    }

    /// Sekcja „Logowanie”: pokazuje radio greetera tylko dla DE, który go
    /// ma (SDDM/GDM/LightDM), chowa je i wraca do autologinu po zmianie DE,
    /// a w profilu terminal blokuje wybór (tam jest getty).
    fn refresh_login_options(&self) {
        let lang = self.lang.get();
        let desktop = self.selected_de.borrow().clone();
        let own = de_default_login(&desktop);
        let terminal = desktop == "terminal";

        if let Some(radio) = self.de_greeter_radio.borrow().clone() {
            match own {
                Some(mode) if !terminal => {
                    radio.set_visible(true);
                    set_check_text(
                        &radio,
                        &fill1(t(lang, "login_greeter"), mode.greeter_name()),
                    );
                    if *self.selected_login.borrow() == mode {
                        radio.set_active(true);
                    } else if self.selected_login.borrow().is_display_manager() {
                        // Greeter innego środowiska nie pasuje do tego DE.
                        *self.selected_login.borrow_mut() = LoginMode::Autologin;
                        if let Some((first, _)) = self.login_radios.borrow().first() {
                            first.set_active(true);
                        }
                    }
                }
                _ => {
                    radio.set_visible(false);
                    if self.selected_login.borrow().is_display_manager() {
                        *self.selected_login.borrow_mut() = LoginMode::Autologin;
                        if let Some((first, _)) = self.login_radios.borrow().first() {
                            first.set_active(true);
                        }
                    }
                }
            }
        }

        if let Some(hint) = self.login_hint.borrow().clone() {
            let text = if terminal {
                t(lang, "login_terminal_note").to_string()
            } else {
                match own {
                    Some(mode) => fill1(t(lang, "login_default_greeter"), mode.greeter_name()),
                    None => t(lang, "login_no_greeter").to_string(),
                }
            };
            hint.set_text(&text);
        }
        if let Some(login_box) = self.login_box.borrow().clone() {
            login_box.set_sensitive(!terminal);
        }
    }

    /// Wybrane na ekranie „Dodatkowe Programy” nazwy pakietów.
    fn selected_extra_packages(&self) -> Vec<String> {
        self.extra_checks
            .borrow()
            .iter()
            .filter(|(check, _)| check.is_active())
            .map(|(_, package)| package.to_string())
            .collect()
    }

    /// Aktualizacja etykiety przycisku pokaż/ukryj hasło po retranslacji
    /// (tekst zależy od bieżącego stanu widoczności).
    fn refresh_user_widgets(&self) {
        if let Some(button) = self.show_password_button.borrow().clone() {
            let lang = self.lang.get();
            let key = if self.password_visible.get() {
                "user_hide_password"
            } else {
                "user_show_password"
            };
            button.set_label(t(lang, key));
        }
        self.validate_user();
    }

    /// Walidacja formularza użytkownika (tylko etykieta pod formularzem):
    /// różne hasła → czerwony błąd; puste hasło → bursztynowe ostrzeżenie
    /// (NIE blokuje Dalej — polityka właściciela). Wywoływana na
    /// `connect_changed` każdego pola oraz po retranslacji.
    fn validate_user(&self) {
        let Some(label) = self.user_validation_label.borrow().clone() else {
            return;
        };
        let lang = self.lang.get();
        let password = self.user_password_val.borrow().clone();
        let repeat = self.user_password_repeat_val.borrow().clone();
        label.remove_css_class("error-text");
        label.remove_css_class("warn-text");
        if password != repeat {
            label.set_text(t(lang, "user_passwords_mismatch"));
            label.add_css_class("error-text");
        } else if password.is_empty() {
            label.set_text(t(lang, "user_password_empty_warn"));
            label.add_css_class("warn-text");
        } else if self.separate_root.get() && self.user_root_password_val.borrow().is_empty() {
            label.set_text(t(lang, "user_root_empty_warn"));
            label.add_css_class("warn-text");
        } else {
            label.set_text("");
        }
        self.refresh_next_sensitivity();
    }

    /// Tekst wybranego dysku do podsumowania (odbudowany w bieżącym
    /// języku z opcji dysków; `None`, gdy nic nie wybrano).
    fn current_disk_text(&self) -> Option<String> {
        let device = self.selected_disk.borrow().clone()?;
        let lang = self.lang.get();
        for (_, info) in self.disk_options.borrow().iter() {
            if info.device == device {
                return Some(disk_label_text(lang, info));
            }
        }
        Some(device)
    }

    /// Etykieta + wrażliwość checkboxa potwierdzenia wymazania na
    /// podsumowaniu (tylko przy trybie wymazywania; checkbox wyłącznie
    /// informacyjny — właściwym potwierdzeniem jest dialog przed startem).
    fn refresh_confirm_label(&self) {
        let Some(check) = self.confirm_erase_check.borrow().clone() else {
            return;
        };
        let lang = self.lang.get();
        let erase = self.partition_mode.borrow().as_str() == "erase";
        check.set_sensitive(erase);
        let text = match self.selected_disk.borrow().clone() {
            Some(device) => fill1(t(lang, "summary_confirm_erase"), &device),
            None => t(lang, "summary_confirm_none").to_string(),
        };
        check.set_label(Some(&text));
    }

    /// Klucz bieżącej kombinacji `dysk:tryb` dla potwierdzenia wymazania
    /// (dialog na ekranie dysku waży tylko raz na tę kombinację).
    fn erase_key(&self) -> String {
        format!(
            "{}:{}",
            self.selected_disk.borrow().as_deref().unwrap_or(""),
            self.partition_mode.borrow()
        )
    }

    /// Czy bieżąca kombinacja dysk:tryb została już potwierdzona dialogiem.
    fn erase_is_confirmed(&self) -> bool {
        let key = self.erase_key();
        self.erase_confirmed.borrow().as_deref() == Some(key.as_str())
    }

    /// Zerowanie potwierdzenia wymazania po zmianie dysku albo trybu.
    fn reset_erase_confirmation(&self) {
        *self.erase_confirmed.borrow_mut() = None;
    }

    /// Powód blokady „Dalej” na bieżącym ekranie (klucz i18n) albo `None`,
    /// gdy przejście jest dozwolone. Zgodnie z mapą przejść specyfikacji:
    /// dysk wymaga wybranego dysku, użytkownik poprawnych danych, a
    /// podsumowanie kompletnego planu instalacji. Puste hasło NIE blokuje
    /// (polityka właściciela) — ostrzega tylko etykieta walidacji.
    fn next_block_reason(&self) -> Option<&'static str> {
        match self.page.get() {
            2 => {
                if self.selected_disk.borrow().is_none() {
                    Some("next_need_disk")
                } else {
                    None
                }
            }
            4 => {
                if self.user_fullname_val.borrow().trim().is_empty() {
                    Some("user_fullname_required")
                } else if installer_backend::validate_login(self.user_login_val.borrow().trim())
                    .is_err()
                {
                    Some("user_login_invalid")
                } else if *self.user_password_val.borrow()
                    != *self.user_password_repeat_val.borrow()
                {
                    Some("user_passwords_mismatch")
                } else if self.separate_root.get()
                    && self.user_root_password_val.borrow().is_empty()
                {
                    Some("user_root_empty_warn")
                } else {
                    None
                }
            }
            6 => {
                if self.build_install_plan().is_none() {
                    Some("install_no_plan")
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// Włącz/wyłącz „Dalej” wg `next_block_reason` i pokaż powód pod
    /// przyciskami (nigdy „aktywny po cichu” przy niepoprawnych danych).
    fn refresh_next_sensitivity(&self) {
        let page = self.page.get();
        let reason = self.next_block_reason();
        if let Some(next) = self.next_button.borrow().clone() {
            let allowed = page != 7 && page + 1 < PAGES.len() && reason.is_none();
            next.set_sensitive(allowed);
        }
        if let Some(hint) = self.next_hint.borrow().clone() {
            if page == 7 {
                hint.set_text("");
                hint.set_visible(false);
            } else if let Some(key) = reason {
                hint.set_text(t(self.lang.get(), key));
                hint.set_visible(true);
            } else {
                hint.set_text("");
                hint.set_visible(false);
            }
        }
    }

    /// Responsywność (spec 1.1): przy szerokości < 900 px pasek boczny zwija
    /// się do kompaktowego paska górnego; minimalna szerokość treści jest
    /// dopasowana do faktycznej kolumny głównej (nigdy nie wymusza
    /// przepełnienia), a ekran środowiska graficznego przechodzi na układ
    /// pionowy, gdy podgląd nie mieści się obok listy.
    fn apply_layout_for_width(&self, width: i32) {
        if width <= 0 {
            return;
        }
        let narrow = width < 900;
        if let Some(sidebar) = self.sidebar.borrow().clone() {
            sidebar.set_visible(!narrow);
        }
        if let Some(bar) = self.narrow_bar.borrow().clone() {
            bar.set_visible(narrow);
        }
        // Zewnętrzna szerokość sidebara: width_request 260 + marginesy 16+16.
        let sidebar_outer = if narrow { 0 } else { 292 };
        let available = (width - sidebar_outer - 64).max(0);
        if let Some(scroll) = self.stack_scroll.borrow().clone() {
            scroll.set_min_content_width(available.clamp(320, 680));
        }
        if let Some(de_box) = self.de_box.borrow().clone() {
            // Poniżej 700 px podgląd 320 px nie mieści się obok listy DE.
            de_box.set_orientation(if available < 700 {
                gtk4::Orientation::Vertical
            } else {
                gtk4::Orientation::Horizontal
            });
        }
        self.refresh_narrow_bar();
    }

    /// Treść kompaktowego paska górnego w trybie wąskim (krok + postęp).
    fn refresh_narrow_bar(&self) {
        let lang = self.lang.get();
        let page = self.page.get();
        let title = if page == 0 {
            t(lang, "welcome")
        } else {
            t(lang, PAGE_TITLE_KEYS[page])
        };
        if let Some(label) = self.narrow_label.borrow().clone() {
            label.set_text(&format!("{} / {}: {title}", page + 1, PAGES.len()));
        }
        if let Some(progress) = self.narrow_progress.borrow().clone() {
            progress.set_fraction((page + 1) as f64 / PAGES.len() as f64);
        }
    }

    /// Budowa podsumowania z zebranych wyborów (prawdziwe dane: język,
    /// bieżący nmcli dla sieci, wybrany dysk, login, środowisko,
    /// bootloader). Wywoływana przy wejściu na stronę podsumowania.
    fn refresh_summary(&self) {
        let lang = self.lang.get();
        let disk = self
            .current_disk_text()
            .unwrap_or_else(|| t(lang, "summary_disk_none").to_string());
        let mode_key = if self.partition_mode.borrow().as_str() == "erase" {
            "disk_mode_erase"
        } else {
            "disk_mode_manual"
        };
        let login = self.user_login_val.borrow().clone();
        let login_text = if !login.is_empty() {
            login
        } else {
            // Brak loginu: pokaż wpisane imię (jeśli jest), inaczej „—”.
            let fullname = self.user_fullname_val.borrow().clone();
            if fullname.is_empty() {
                "—".to_string()
            } else {
                fullname
            }
        };
        let desktop = self.selected_de.borrow().clone();
        let de_name = de_display_name(lang, &desktop);
        let login_mode_text = login_summary_text(lang, &desktop, *self.selected_login.borrow());
        let extra_packages = self.selected_extra_packages();
        let extras_text = if extra_packages.is_empty() {
            t(lang, "summary_packages_none").to_string()
        } else {
            extra_packages.join(", ")
        };
        let bootloader = self.selected_bootloader.borrow().clone();
        let lines = [
            format!("{}: {}", t(lang, "summary_k_language"), lang.label()),
            format!(
                "{}: {}",
                t(lang, "summary_k_network"),
                network_summary_text(lang)
            ),
            format!("{}: {disk}", t(lang, "summary_k_disk")),
            format!("{}: {}", t(lang, "summary_k_mode"), t(lang, mode_key)),
            format!("{}: {login_text}", t(lang, "summary_k_user")),
            format!("{}: {de_name}", t(lang, "summary_k_de")),
            format!("{}: {login_mode_text}", t(lang, "summary_k_login")),
            format!("{}: {extras_text}", t(lang, "summary_k_packages")),
            format!("{}: {bootloader}", t(lang, "summary_k_bootloader")),
        ];
        if let Some(label) = self.summary_label.borrow().clone() {
            label.set_text(&lines.join("\n"));
        }
        // Czy da się wystartować instalację (komplet danych)?
        if let Some(warning) = self.summary_warning.borrow().clone() {
            let complete = self.build_install_plan().is_some();
            warning.set_text(t(lang, "install_no_plan"));
            warning.set_visible(!complete);
        }
        self.refresh_confirm_label();
    }

    /// Etykiety kroków instalacji wg bieżącego języka i wyborów.
    /// Po starcie backendu etykiety są własnością zdarzeń backendu
    /// (retranslacja ich nie nadpisuje).
    fn refresh_install_labels(&self) {
        if self.install_started.get() {
            return;
        }
        let lang = self.lang.get();
        let texts = install_step_texts(
            lang,
            &self.selected_de.borrow(),
            &self.selected_bootloader.borrow(),
        );
        *self.install_texts.borrow_mut() = texts.clone();
        for (label, text) in self.install_step_labels.borrow().iter().zip(texts.iter()) {
            label.set_text(&format!("… {text}"));
        }
    }

    /// Ustawienie prefiksu stanu przy kroku instalacji (⟳ / ✓ / ✕ / …).
    fn set_install_label(&self, idx: usize, prefix: &str) {
        let texts = self.install_texts.borrow();
        let labels = self.install_step_labels.borrow();
        if let (Some(label), Some(text)) = (labels.get(idx), texts.get(idx)) {
            label.set_text(&format!("{prefix}{text}"));
        }
    }

    /// Plan instalacji z bieżących wyborów kreatora; `None` gdy dane
    /// niekompletne (komunikat pokaże `start_install`).
    fn build_install_plan(&self) -> Option<InstallPlan> {
        let disk = self.selected_disk.borrow().clone()?;
        let fullname = self.user_fullname_val.borrow().trim().to_string();
        if fullname.is_empty() {
            return None;
        }
        let login = self.user_login_val.borrow().trim().to_lowercase();
        installer_backend::validate_login(&login).ok()?;
        let password = self.user_password_val.borrow().clone();
        if password != *self.user_password_repeat_val.borrow() {
            return None;
        }
        let root_password = if self.separate_root.get() {
            let root = self.user_root_password_val.borrow().clone();
            if root.is_empty() {
                return None;
            }
            Some(root)
        } else {
            None
        };
        let lang = self.lang.get();
        let desktop = self.selected_de.borrow().clone();
        let bootloader = if self.selected_bootloader.borrow().as_str() == "Triboot" {
            Bootloader::Triboot
        } else {
            Bootloader::Grub
        };
        Some(InstallPlan {
            target_disk: PathBuf::from(disk),
            bootloader,
            user: UserPlan {
                login,
                fullname,
                password,
                root_password,
            },
            hostname: "fern-linux".to_string(),
            locale: lang.locale().to_string(),
            keymap: lang.keymap().to_string(),
            timezone: "UTC".to_string(),
            packages: desktop_packages(&desktop),
            login: *self.selected_login.borrow(),
            additional_packages: self.selected_extra_packages(),
            desktop,
            source_squashfs: PathBuf::from(LIVE_SQUASHFS),
            mountpoint: PathBuf::from("/mnt/fe"),
            log_path: PathBuf::from(LIVE_LOG),
            triboot_efi_source: PathBuf::from(TRIBOOT_EFI),
            test_mode: false,
            reboot_after: false,
        })
    }

    /// Start PRAWDZIWEJ instalacji (backend 12b) w wątku roboczym.
    /// Strażnik `install_started` chroni przed podwójnym startem.
    fn start_install(self: &Rc<Self>) {
        if self.install_running.get() || self.install_started.get() {
            return;
        }
        let Some(plan) = self.build_install_plan() else {
            let lang = self.lang.get();
            if let Some(label) = self.install_error_label.borrow().clone() {
                label.set_text(t(lang, "install_no_plan"));
                label.set_visible(true);
            }
            return;
        };
        self.refresh_install_labels();
        self.install_started.set(true);
        self.install_running.set(true);
        self.install_completed.set(0);
        self.clear_log(LOG_INSTALL);
        if let Some(progress) = self.install_progress.borrow().clone() {
            progress.set_fraction(0.0);
        }
        if let Some(error) = self.install_error_label.borrow().clone() {
            error.set_text("");
            error.set_visible(false);
        }
        if let Some(status) = self.install_status_label.borrow().clone() {
            status.set_text("");
        }
        if let Some(button) = self.install_reboot_button.borrow().clone() {
            button.set_visible(false);
        }

        let (tx, rx) = mpsc::channel();
        *self.install_rx.borrow_mut() = Some(rx);
        let cancel = Arc::new(AtomicBool::new(false));
        *self.install_cancel.borrow_mut() = Some(cancel.clone());
        let plan_for_thread = plan.clone();
        std::thread::spawn(move || {
            let ctx = installer_backend::Ctx::new(
                Some(tx.clone()),
                cancel,
                Some(plan_for_thread.log_path.clone()),
                false,
                plan_for_thread.test_mode,
            );
            let result = installer_backend::run_install(&plan_for_thread, &ctx);
            let _ = tx.send(InstallEvent::Finished(result));
        });
        self.poll_install_events();
    }

    /// Odbiór zdarzeń backendu bez blokowania GTK; dopóki instalacja trwa,
    /// planuje kolejne sprawdzenie za 120 ms.
    fn poll_install_events(self: &Rc<Self>) {
        let events: Vec<InstallEvent> = {
            let rx = self.install_rx.borrow();
            match rx.as_ref() {
                Some(rx) => {
                    let mut events = Vec::new();
                    while let Ok(event) = rx.try_recv() {
                        events.push(event);
                    }
                    events
                }
                None => Vec::new(),
            }
        };
        for event in events {
            self.handle_install_event(event);
        }
        if self.install_running.get() {
            let state = Rc::clone(self);
            glib::timeout_add_local_once(Duration::from_millis(120), move || {
                state.poll_install_events();
            });
        }
    }

    /// Jedno zdarzenie backendu → etykiety kroków, pasek, log, błąd.
    fn handle_install_event(self: &Rc<Self>, event: InstallEvent) {
        match event {
            InstallEvent::StepStarted(step) => {
                let idx = step.index();
                self.set_install_label(idx, "⟳ ");
                if let Some(status) = self.install_status_label.borrow().clone() {
                    let text = fill_n(
                        t(self.lang.get(), "install_status"),
                        &[step.name().to_string(), (idx + 1).to_string()],
                    );
                    status.set_text(&text);
                }
            }
            InstallEvent::StepFinished { step, ok } => {
                if ok {
                    self.install_completed.set(step.index() + 1);
                    self.set_install_label(step.index(), "✓ ");
                } else {
                    self.set_install_label(step.index(), "✕ ");
                }
            }
            InstallEvent::Log(text) => self.write_log(LOG_INSTALL, &text),
            InstallEvent::Progress(fraction) => {
                if let Some(progress) = self.install_progress.borrow().clone() {
                    progress.set_fraction(fraction);
                }
            }
            InstallEvent::Finished(result) => self.on_install_finished(result),
        }
    }

    /// Koniec instalacji: sukces (przycisk reboot) albo błąd diagnostyczny
    /// (komunikat + wskazówka tty2, bez rebootu).
    fn on_install_finished(self: &Rc<Self>, result: installer_backend::Result<()>) {
        self.install_running.set(false);
        let lang = self.lang.get();
        match result {
            Ok(()) => {
                self.install_succeeded.set(true);
                if let Some(progress) = self.install_progress.borrow().clone() {
                    progress.set_fraction(1.0);
                }
                if let Some(status) = self.install_status_label.borrow().clone() {
                    status.set_text(t(lang, "install_done"));
                }
                if let Some(button) = self.install_reboot_button.borrow().clone() {
                    button.set_visible(true);
                }
                log_line(self, LOG_INSTALL, t(lang, "install_done"));
            }
            Err(error) => {
                if let Some(status) = self.install_status_label.borrow().clone() {
                    status.set_text("");
                }
                if let Some(label) = self.install_error_label.borrow().clone() {
                    let text = format!(
                        "{}\n{}",
                        fill1(t(lang, "install_failed"), &error.message),
                        t(lang, "install_tty2_hint")
                    );
                    label.set_text(&text);
                    label.set_visible(true);
                }
                log_line(
                    self,
                    LOG_INSTALL,
                    &format!("{}: {error}", t(lang, "install_failed")),
                );
            }
        }
    }

    /// Opis wybranego dysku do dialogów wymazania: `/dev/sda (MODEL, 20G)`.
    fn selected_disk_descriptor(&self) -> String {
        let Some(device) = self.selected_disk.borrow().clone() else {
            return "?".to_string();
        };
        for (_, info) in self.disk_options.borrow().iter() {
            if info.device == device {
                let model = if info.model.is_empty() {
                    t(self.lang.get(), "disk_model_unknown").to_string()
                } else {
                    info.model.clone()
                };
                return format!("{device} ({model}, {})", info.size);
            }
        }
        device
    }

    /// Modalny dialog potwierdzenia wymazania dysku: tytuł z nazwą dysku,
    /// treść z modelem i rozmiarem, domyślny przycisk = Anuluj.
    /// Akceptacja ustawia potwierdzenie dla bieżącej kombinacji dysk:tryb
    /// i przechodzi do strony `target`.
    fn confirm_erase_then(self: &Rc<Self>, target: usize) {
        let lang = self.lang.get();
        let device = self
            .selected_disk
            .borrow()
            .clone()
            .unwrap_or_else(|| "?".to_string());
        let dialog = gtk4::AlertDialog::builder()
            .message(fill1(t(lang, "erase_confirm_title"), &device))
            .detail(fill1(
                t(lang, "install_confirm_detail"),
                &self.selected_disk_descriptor(),
            ))
            .buttons([t(lang, "cancel"), t(lang, "install_confirm_yes")])
            .cancel_button(0)
            .default_button(0)
            .build();
        let state = Rc::clone(self);
        let parent = self.main_window.borrow().clone();
        dialog.choose(
            parent.as_ref(),
            None::<&gtk4::gio::Cancellable>,
            move |result| {
                if let Ok(1) = result {
                    *state.erase_confirmed.borrow_mut() = Some(state.erase_key());
                    state.go_to(target);
                }
            },
        );
    }

    /// Dialog potwierdzenia przed instalacją (operacja destrukcyjna).
    /// Domyślny przycisk = Anuluj; instalacja startuje dopiero po potwierdzeniu.
    /// Podsumowanie jest ostatnią szansą przeczytania, więc dialog jest tu
    /// celowo powtórzony także po potwierdzeniu na ekranie dysku (spec 8).
    fn confirm_and_install(self: &Rc<Self>) {
        if self.build_install_plan().is_none() {
            self.refresh_summary();
            return;
        }
        let lang = self.lang.get();
        let dialog = gtk4::AlertDialog::builder()
            .message(t(lang, "install_confirm_title"))
            .detail(fill1(
                t(lang, "install_confirm_detail"),
                &self.selected_disk_descriptor(),
            ))
            .buttons([t(lang, "cancel"), t(lang, "install_confirm_yes")])
            .cancel_button(0)
            .default_button(0)
            .build();
        let state = Rc::clone(self);
        let parent = self.main_window.borrow().clone();
        dialog.choose(
            parent.as_ref(),
            None::<&gtk4::gio::Cancellable>,
            move |result| {
                if let Ok(1) = result {
                    state.go_to(7);
                }
            },
        );
    }

    /// „Przerwij”: poza instalacją zamyka aplikację; w trakcie pyta
    /// (destrukcyjne przerwanie) i dopiero potem ustawia flagę anulowania.
    fn request_abort(self: &Rc<Self>, app: &Application) {
        if !self.install_running.get() {
            app.quit();
            return;
        }
        let lang = self.lang.get();
        let dialog = gtk4::AlertDialog::builder()
            .message(t(lang, "install_abort_title"))
            .detail(t(lang, "install_abort_detail"))
            .buttons([t(lang, "install_abort_no"), t(lang, "install_abort_yes")])
            .cancel_button(0)
            .default_button(0)
            .build();
        let state = Rc::clone(self);
        let parent = self.main_window.borrow().clone();
        dialog.choose(
            parent.as_ref(),
            None::<&gtk4::gio::Cancellable>,
            move |result| {
                if let Ok(1) = result {
                    if let Some(cancel) = state.install_cancel.borrow().clone() {
                        cancel.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                    log_line(
                        &state,
                        LOG_INSTALL,
                        t(state.lang.get(), "install_cancel_requested"),
                    );
                }
            },
        );
    }

    /// Podświetlenie przycisku aktualnie wybranego języka na ekranie
    /// powitalnym (zielony `suggested-action`; pozostałe zwykłe białe).
    fn refresh_language_buttons(&self) {
        let selected = self.lang.get();
        for (button, lang) in self.lang_buttons.borrow().iter() {
            if *lang == selected {
                button.add_css_class("suggested-action");
            } else {
                button.remove_css_class("suggested-action");
            }
        }
    }

    /// Odświeżenie oznaczeń i klas CSS kroków paska bocznego (gołe
    /// etykiety bez pudełek): ukończone „✓ nazwa” (zielone), bieżący
    /// tylko pogrubiony ciemnozielony tekst (bez symbolu i bez tła),
    /// przyszłe szare. Na ekranie powitalnym (strona 0) wszystkie kroki
    /// są przygaszone — żaden nie jest bieżący ani ukończony.
    fn refresh_sidebar(&self) {
        let lang = self.lang.get();
        let page = self.page.get();
        for (button, idx) in self.sidebar_steps.borrow().iter() {
            let name = t(lang, sidebar_key(*idx));
            let (text, class) = if page != 0 && *idx < page {
                (format!("✓ {name}"), "sidebar-step-done")
            } else if *idx == page {
                (format!("  {name}"), "sidebar-step-current")
            } else {
                (format!("  {name}"), "sidebar-step-future")
            };
            button.set_label(&text);
            button.remove_css_class("sidebar-step-done");
            button.remove_css_class("sidebar-step-current");
            button.remove_css_class("sidebar-step-future");
            button.add_css_class(class);
        }
    }

    /// Ponowne policzenie ekranu sieci na nowo (obie gałęzie: Ethernet/Wi-Fi).
    /// Gałąź Ethernet bez zmian (tylko status, zero listy Wi-Fi). Gałąź
    /// Wi-Fi przebudowuje od nowa listę sieci z przyciskami „Połącz”
    /// (nowe widgety przy każdym odświeżeniu, w tym z `retranslate`).
    /// Przy okazji dopisuje świeże linie do panelu logu sieci (urządzenia
    /// z nmcli device status + wynik connectivity check) — panel jest
    /// historią odświeżeń, więc linie się dokładają z czasem [HH:MM:SS].
    fn refresh_network(self: &Rc<Self>) {
        let lang = self.lang.get();
        if let Some(device) = ethernet_connected_device() {
            if let Some(label) = self.net_label.borrow().clone() {
                label.set_text(&fill1(t(lang, "ethernet_connected"), &device));
            }
            self.clear_wifi_list();
            if let Some(scroll) = self.wifi_scroll.borrow().clone() {
                scroll.set_visible(false);
            }
            if let Some(status) = self.net_status.borrow().clone() {
                status.set_text("");
                status.set_visible(false);
            }
        } else {
            if let Some(label) = self.net_label.borrow().clone() {
                label.set_text(t(lang, "wifi_title"));
            }
            if let Some(scroll) = self.wifi_scroll.borrow().clone() {
                scroll.set_visible(true);
            }
            if let Some(status) = self.net_status.borrow().clone() {
                status.set_visible(true);
            }
            self.rebuild_wifi_rows(lang);
        }
        let devices = device_status_lines();
        if devices.is_empty() {
            self.write_log(LOG_NETWORK, t(lang, "log_no_device_data"));
        } else {
            for line in devices {
                self.write_log(LOG_NETWORK, &line);
            }
        }
        match connectivity_state() {
            Ok(state) => {
                self.write_log(LOG_NETWORK, &fill1(t(lang, "log_connectivity"), &state));
            }
            Err(error) => self.write_log(LOG_NETWORK, &error),
        }
    }

    /// Usunięcie wszystkich wierszy sieci z kontenera listy Wi-Fi.
    fn clear_wifi_list(&self) {
        if let Some(list) = self.wifi_list.borrow().clone() {
            while let Some(child) = list.first_child() {
                list.remove(&child);
            }
        }
    }

    /// Przebudowa listy sieci Wi-Fi od nowa: wiersz = SSID (pogrubienie
    /// i „●”, gdy połączona) + sygnał „85%” + zabezpieczenie tekstem +
    /// przycisk „Połącz” (dla połączonej: etykieta „Połączono”).
    /// Kolejność jak nmcli, połączona sieć wymuszona na górze.
    fn rebuild_wifi_rows(self: &Rc<Self>, lang: Lang) {
        self.clear_wifi_list();
        let Some(list) = self.wifi_list.borrow().clone() else {
            return;
        };
        let networks = list_wifi_networks();
        match networks {
            Some(networks) if !networks.is_empty() => {
                for network in &networks {
                    list.append(&self.make_wifi_row(lang, network));
                }
            }
            _ => {
                // Brak sieci albo nmcli niedostępne — uczciwy komunikat
                // w etykiecie statusu (lista zostaje pusta).
                if let Some(status) = self.net_status.borrow().clone() {
                    status.set_text(t(lang, "wifi_none_found"));
                }
            }
        }
    }

    /// Jeden wiersz sieci Wi-Fi (patrz `rebuild_wifi_rows`).
    fn make_wifi_row(self: &Rc<Self>, lang: Lang, network: &WifiNetwork) -> gtk4::Box {
        let row = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(12)
            .build();
        // Nazwa: połączona pogrubiona (markup + escape), z „●”.
        // Zawijana i ograniczona, żeby długi SSID (do 32 znaków) nie
        // wypychał przycisku „Połącz” poza kolumnę (hscrollbar Never).
        let name = Label::builder()
            .halign(gtk4::Align::Start)
            .wrap(true)
            .wrap_mode(gtk4::pango::WrapMode::WordChar)
            .max_width_chars(28)
            .build();
        name.set_hexpand(true);
        name.set_tooltip_text(Some(&network.ssid));
        let escaped = glib::markup_escape_text(&network.ssid);
        if network.in_use {
            name.set_markup(&format!("● <b>{escaped}</b>"));
        } else {
            name.set_markup(&escaped);
        }
        row.append(&name);
        let signal = Label::builder()
            .label(format!("{}%", network.signal))
            .halign(gtk4::Align::Start)
            .build();
        row.append(&signal);
        let security_text = if is_secured_security(&network.security) {
            network.security.clone()
        } else {
            t(lang, "wifi_open").to_string()
        };
        let security = Label::builder()
            .label(security_text)
            .halign(gtk4::Align::Start)
            .build();
        row.append(&security);
        if network.in_use {
            // Już połączona: etykieta zamiast przycisku. Etykieta jest
            // nieprzyciskiwalna z natury (nie ustawiamy jej niewrażliwej,
            // żeby Adwaita nie wyszarzała tekstu — kolor zostaje zielony
            // przez klasę connected-label).
            let connected = Label::builder()
                .label(t(lang, "connected_status"))
                .halign(gtk4::Align::End)
                .build();
            connected.add_css_class("connected-label");
            row.append(&connected);
        } else {
            let connect_button = Button::with_label(t(lang, "connect"));
            connect_button.set_halign(gtk4::Align::End);
            {
                let st = Rc::clone(self);
                let ssid = network.ssid.clone();
                let security = network.security.clone();
                connect_button.connect_clicked(move |btn| {
                    st.connect_wifi(&ssid, &security, btn);
                });
            }
            row.append(&connect_button);
        }
        row
    }

    /// Klik „Połącz” na wierszu sieci: zabezpieczona → popup z hasłem,
    /// otwarta → łączenie od razu.
    fn connect_wifi(self: &Rc<Self>, ssid: &str, security: &str, button: &Button) {
        if is_secured_security(security) {
            self.show_wifi_password_dialog(ssid, button);
        } else {
            self.attempt_wifi_connect(ssid, None, button);
        }
    }

    /// Modalny popup hasła Wi-Fi (transient dla okna głównego):
    /// tytuł wg i18n, pole hasła, „Połącz” (suggested) / „Anuluj”;
    /// Enter w polu działa jak „Połącz”.
    fn show_wifi_password_dialog(self: &Rc<Self>, ssid: &str, button: &Button) {
        let lang = self.lang.get();
        let dialog = gtk4::Window::builder()
            .title(fill1(t(lang, "wifi_password_title"), ssid))
            .modal(true)
            .resizable(false)
            .default_width(380)
            .build();
        if let Some(main) = self.main_window.borrow().clone() {
            dialog.set_transient_for(Some(&main));
        }
        let content = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(12)
            .margin_top(16)
            .margin_bottom(16)
            .margin_start(16)
            .margin_end(16)
            .build();
        let prompt = Label::builder()
            .label(fill1(t(lang, "wifi_password_prompt"), ssid))
            .halign(gtk4::Align::Start)
            .wrap(true)
            .build();
        content.append(&prompt);
        let entry = gtk4::Entry::builder()
            .visibility(false)
            .input_purpose(gtk4::InputPurpose::Password)
            .hexpand(true)
            .build();
        content.append(&entry);
        let buttons = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(12)
            .halign(gtk4::Align::End)
            .build();
        let cancel = Button::with_label(t(lang, "cancel"));
        {
            let st = Rc::clone(self);
            let win = dialog.clone();
            cancel.connect_clicked(move |_| {
                win.close();
                if let Some(status) = st.net_status.borrow().clone() {
                    status.set_text(t(st.lang.get(), "connection_cancelled"));
                }
            });
        }
        buttons.append(&cancel);
        let connect = Button::with_label(t(lang, "connect"));
        connect.add_css_class("suggested-action");
        {
            let st = Rc::clone(self);
            let win = dialog.clone();
            let entry = entry.clone();
            let ssid = ssid.to_string();
            let btn = button.clone();
            connect.connect_clicked(move |_| {
                st.confirm_wifi_password(&win, &entry, &ssid, &btn);
            });
        }
        buttons.append(&connect);
        content.append(&buttons);
        dialog.set_child(Some(&content));
        // Enter w polu hasła = przycisk „Połącz”.
        {
            let st = Rc::clone(self);
            let win = dialog.clone();
            let entry2 = entry.clone();
            let ssid = ssid.to_string();
            let btn = button.clone();
            entry.connect_activate(move |_| {
                st.confirm_wifi_password(&win, &entry2, &ssid, &btn);
            });
        }
        dialog.present();
        entry.grab_focus();
    }

    /// Potwierdzenie hasła z popupu: czyta hasło z pola, zamyka dialog
    /// i próbuje połączenia z hasłem.
    fn confirm_wifi_password(
        self: &Rc<Self>,
        dialog: &gtk4::Window,
        entry: &gtk4::Entry,
        ssid: &str,
        button: &Button,
    ) {
        let password = entry.text().to_string();
        dialog.close();
        self.attempt_wifi_connect(ssid, Some(&password), button);
    }

    /// Próba połączenia z siecią (synchronicznie, jak reszta kodu):
    /// przycisk zablokowany na czas łączenia, wynik (stdout/stderr —
    /// pierwsza sensowna linia) trafia do logu sieci i etykiety statusu;
    /// po sukcesie lista przebudowuje się (sieć oznaczona połączoną).
    fn attempt_wifi_connect(self: &Rc<Self>, ssid: &str, password: Option<&str>, button: &Button) {
        let lang = self.lang.get();
        button.set_sensitive(false);
        if let Some(status) = self.net_status.borrow().clone() {
            status.set_text(&fill1(t(lang, "connecting_to"), ssid));
        }
        let (ok, detail, via_sudo) = wifi_connect(ssid, password);
        if via_sudo {
            log_line(self, LOG_NETWORK, &format!("nmcli (sudo): connect {ssid}"));
        }
        log_line(self, LOG_NETWORK, &format!("{ssid}: {detail}"));
        if ok {
            // Przebudowa listy (sieć połączona na górze z „Połączono”);
            // status nadpisujemy detalem nmcli PO odświeżeniu.
            self.refresh_network();
            if let Some(status) = self.net_status.borrow().clone() {
                status.set_text(&detail);
            }
        } else {
            button.set_sensitive(true);
            if let Some(status) = self.net_status.borrow().clone() {
                status.set_text(&fill1(t(lang, "connection_failed"), &detail));
            }
        }
    }

    /// Przejście do strony o indeksie `idx`: stack, duży tytuł (ukryty
    /// na ekranie powitalnym — tam WITAJ stoi w treści), pasek postępu
    /// (ułamek `(page+1)/liczba stron`), wrażliwość Wstecz/Dalej, kroki
    /// boczne. Wejście na stronę sieci odświeża jej treść (Ethernet/Wi-Fi),
    /// powitalną startuje sondowanie systemu, podsumowania buduje je
    /// z zebranych wyborów, a instalacji — animację kroków podglądu.
    fn go_to(self: &Rc<Self>, idx: usize) {
        if idx >= PAGES.len() {
            return;
        }
        self.page.set(idx);
        if let Some(stack) = self.stack.borrow().clone() {
            stack.set_visible_child_name(PAGES[idx]);
        }
        if let Some(title) = self.page_title.borrow().clone() {
            title.set_text(t(self.lang.get(), PAGE_TITLE_KEYS[idx]));
            // Ekran powitalny nie ma nagłówka kolumny — logo i WITAJ
            // są w jego treści, wyśrodkowane w górnej połowie ekranu.
            title.set_visible(idx != 0);
        }
        if let Some(fern) = self.title_fern.borrow().clone() {
            // Paproć przy nagłówku tylko na Podsumowaniu i Instalacji.
            fern.set_visible(idx == 6 || idx == 7);
        }
        if let Some(progress) = self.progress.borrow().clone() {
            progress.set_fraction((idx + 1) as f64 / PAGES.len() as f64);
        }
        // Ekran instalacji (7) blokuje nawigację: w trakcie i po instalacji
        // nie wolno wracać w połowie kroków dyskowych ani po błędzie.
        // Spec 1.7: na ekranie instalacji pasek nawigacji jest pusty —
        // Wstecz/Dalej ukryte (Pomoc/Przerwij zostają, Przerwij anuluje).
        let locked = idx == 7;
        if let Some(back) = self.back_button.borrow().clone() {
            back.set_sensitive(idx > 0 && !locked);
            back.set_visible(!locked);
        }
        if let Some(next) = self.next_button.borrow().clone() {
            next.set_visible(!locked);
        }
        for (button, _) in self.sidebar_steps.borrow().iter() {
            button.set_sensitive(!locked);
        }
        self.refresh_sidebar();
        self.refresh_narrow_bar();
        self.refresh_next_sensitivity();
        match PAGES[idx] {
            "welcome" => self.start_probing(),
            "network" => self.refresh_network(),
            "summary" => self.refresh_summary(),
            "install" => {
                // W trybie --self-test nie wolno uruchomić prawdziwej instalacji.
                if !self.self_test.get() {
                    self.start_install();
                }
            }
            _ => {}
        }
    }
}

/// Pierwsze urządzenie Ethernet ze stanem `connected` (nmcli, argv bez powłoki),
/// np. `enp0s3` dla linii `ethernet:enp0s3:connected`. `None`, gdy brak
/// takiego urządzenia albo nmcli niedostępne/zwraca błąd.
fn ethernet_connected_device() -> Option<String> {
    let output = Command::new("nmcli")
        .args(["-t", "-f", "TYPE,DEVICE,STATE", "device", "status"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let fields: Vec<&str> = line.split(':').collect();
        if fields.len() >= 3
            && fields[0] == "ethernet"
            && fields[2] == "connected"
            && !fields[1].is_empty()
        {
            return Some(fields[1].to_string());
        }
    }
    None
}

/// Jedna sieć Wi-Fi z `nmcli dev wifi list`.
struct WifiNetwork {
    /// Czy jesteśmy z tą siecią połączeni (`IN-USE` = `*`).
    in_use: bool,
    /// SSID po odkręceniu escapowanych znaków (`\:` itd.).
    ssid: String,
    /// Siła sygnału 0–100.
    signal: i32,
    /// Zabezpieczenie jak zwraca nmcli (`WPA2`, `WPA1 WPA2`, `--` itd.).
    security: String,
}

/// Podział linii nmcli `-t` po `:` z odkręcaniem escape’ów:
/// `\:` w SSID to dosłowny dwukropek, `\\` to dosłowny backslash;
/// tylko nieescapowany `:` jest separatorem pól.
fn split_escaped_colons(line: &str) -> Vec<String> {
    let mut fields: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some(escaped) => current.push(escaped),
                None => current.push('\\'),
            },
            ':' => fields.push(std::mem::take(&mut current)),
            other => current.push(other),
        }
    }
    fields.push(current);
    fields
}

/// Czy zabezpieczenie sieci oznacza sieć wymagającą hasła
/// (WPA/WEP/802.1X) — otwarte (`--`, puste) zwraca false.
fn is_secured_security(security: &str) -> bool {
    let upper = security.to_ascii_uppercase();
    upper.contains("WPA") || upper.contains("WEP") || upper.contains("802.1X")
}

/// Lista sieci Wi-Fi z `nmcli -t -f IN-USE,SSID,SIGNAL,SECURITY dev wifi list`
/// (argv bez powłoki; puste SSID pomijane). Kolejność nmcli zachowana,
/// połączona sieć przesunięta na górę (stabilnie). `None`, gdy nmcli
/// niedostępne albo zwraca błąd.
fn list_wifi_networks() -> Option<Vec<WifiNetwork>> {
    let (success, stdout, _) = command_output(
        "nmcli",
        &[
            "-t",
            "-f",
            "IN-USE,SSID,SIGNAL,SECURITY",
            "dev",
            "wifi",
            "list",
        ],
    )?;
    if !success {
        return None;
    }
    let mut connected: Vec<WifiNetwork> = Vec::new();
    let mut rest: Vec<WifiNetwork> = Vec::new();
    for line in stdout.lines() {
        let fields = split_escaped_colons(line);
        if fields.len() < 4 {
            continue;
        }
        let ssid = fields[1].trim().to_string();
        if ssid.is_empty() {
            continue;
        }
        let network = WifiNetwork {
            in_use: fields[0].trim() == "*",
            ssid,
            signal: fields[2].trim().parse::<i32>().unwrap_or(0),
            security: fields[3..].join(":").trim().to_string(),
        };
        if network.in_use {
            connected.push(network);
        } else {
            rest.push(network);
        }
    }
    connected.extend(rest);
    Some(connected)
}

/// Pierwsza niepusta (po przycięciu) linia tekstu — „pierwsza sensowna
/// linia” ze stdout/stderr nmcli do logu i etykiety statusu.
fn first_sane_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("")
        .to_string()
}

/// Próba połączenia z siecią Wi-Fi: `nmcli device wifi connect <SSID>
/// [password <hasło>]` (argv bez powłoki). Przy błędzie autoryzacji
/// (stderr zawiera Not authorized/permission/polkit) ponawia przez
/// `sudo -n` (użytkownik live ma NOPASSWD sudo w ISO).
/// Zwraca (sukces, pierwsza sensowna linia wyjścia/błędu, via_sudo).
/// Uwaga: hasło trafia do argv (widoczne w /proc/<pid>/cmdline procesu
/// nmcli dla lokalnych użytkowników) — świadomy kompromis, bo nmcli
/// nie łączy się nieinteraktywnie inaczej; hasła nigdy nie logujemy.
fn wifi_connect(ssid: &str, password: Option<&str>) -> (bool, String, bool) {
    let mut args: Vec<&str> = vec!["device", "wifi", "connect", ssid];
    if let Some(password) = password {
        args.push("password");
        args.push(password);
    }
    let run = |program: &str, argv: &[&str]| -> Option<(bool, String, String)> {
        command_output(program, argv)
    };
    let Some((ok, stdout, stderr)) = run("nmcli", &args) else {
        return (false, "nmcli: brak binarki".to_string(), false);
    };
    if ok {
        let detail = first_sane_line(&stdout);
        return (true, detail, false);
    }
    let combined = if stderr.trim().is_empty() {
        stdout.clone()
    } else {
        stderr.clone()
    };
    let lower = combined.to_ascii_lowercase();
    let auth_error = lower.contains("not authorized")
        || lower.contains("permission")
        || lower.contains("polkit");
    if auth_error {
        let mut sudo_args: Vec<&str> = vec!["-n", "nmcli"];
        sudo_args.extend(args.iter().copied());
        if let Some((sudo_ok, sudo_out, sudo_err)) = run("sudo", &sudo_args) {
            let sudo_combined = if sudo_err.trim().is_empty() {
                sudo_out.clone()
            } else {
                sudo_err.clone()
            };
            let detail = first_sane_line(&sudo_combined);
            let detail = if detail.is_empty() {
                first_sane_line(&combined)
            } else {
                detail
            };
            return (sudo_ok, detail, true);
        }
    }
    (false, first_sane_line(&combined), false)
}

/// Zamiana pierwszego `{}` w szablonie tłumaczenia na wartość runtime.
fn fill1(template: &str, arg: &str) -> String {
    template.replacen("{}", arg, 1)
}

/// Zamiana kolejnych `{}` w szablonie tłumaczenia na wartości runtime.
fn fill_n(template: &str, args: &[String]) -> String {
    let mut text = template.to_string();
    for arg in args {
        text = text.replacen("{}", arg, 1);
    }
    text
}

/// Aktualny czas lokalny `[HH:MM:SS]` do linii logu (glib DateTime);
/// przy błędzie zwraca `--:--:--` (log działa dalej, bez unwrap).
fn log_timestamp() -> String {
    match glib::DateTime::now_local() {
        Ok(dt) => match dt.format("%H:%M:%S") {
            Ok(text) => text.to_string(),
            Err(_) => "--:--:--".to_string(),
        },
        Err(_) => "--:--:--".to_string(),
    }
}

/// Wspólny pomocnik logu: dopisuje linię z czasem do panelu `panel`
/// (0 = sondowanie, 1 = sieć, 2 = instalacja). Cała logika jest w
/// `AppState::write_log`; ta funkcja to wygodna forma dla callbacków
/// timeoutów trzymających `Rc<AppState>`.
fn log_line(state: &Rc<AppState>, panel: usize, text: &str) {
    state.write_log(panel, text);
}

/// Uruchomienie komendy argv bez powłoki: zwraca (sukces, stdout, stderr)
/// jako teksty z utratą — `None` tylko gdy komendy nie da się wykonać
/// (np. brak binarki nmcli/lsblk w systemie).
fn command_output(program: &str, args: &[&str]) -> Option<(bool, String, String)> {
    let output = Command::new(program).args(args).output().ok()?;
    Some((
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    ))
}

/// Aktualny stan połączenia wg `nmcli networking connectivity check`
/// (`full` / `portal` / `limited` / `none` itd.); błąd komendy zwraca
/// opis z detalem (stderr), do pokazania w sondowaniu i logu sieci.
fn connectivity_state() -> Result<String, String> {
    match command_output("nmcli", &["networking", "connectivity", "check"]) {
        Some((true, stdout, _)) => {
            let state = stdout.trim().lines().next().unwrap_or("").trim();
            if state.is_empty() {
                Err("nmcli networking connectivity check: (pusta odpowiedź)".to_string())
            } else {
                Ok(state.to_string())
            }
        }
        Some((false, _, stderr)) => {
            let detail = stderr.trim();
            if detail.is_empty() {
                Err("nmcli networking connectivity check: błąd".to_string())
            } else {
                Err(format!("nmcli networking connectivity check: {detail}"))
            }
        }
        None => Err("nmcli: brak binarki".to_string()),
    }
}

/// Czy stan connectivity z nmcli oznacza działającą sieć. `full` to
/// pełny internet; `portal` i `limited` znaczą, że połączenie JEST, ale
/// check nie potwierdził pełnego dostępu (captive portal, brak serwera
/// kontrolnego) — w QEMU NAT to normalne, więc nie pokazujemy ✗.
fn connectivity_ok(state: &str) -> bool {
    matches!(state, "full" | "portal" | "limited")
}

/// Linie `nmcli -t -f TYPE,DEVICE,STATE device status` (każda linia to
/// jedno urządzenie, np. `ethernet:enp0s3:connected`).
fn device_status_lines() -> Vec<String> {
    match command_output(
        "nmcli",
        &["-t", "-f", "TYPE,DEVICE,STATE", "device", "status"],
    ) {
        Some((true, stdout, _)) => stdout
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

/// Liczba widocznych sieci Wi-Fi wg `nmcli dev wifi list` (linie SSID).
fn wifi_network_count() -> Option<usize> {
    match command_output("nmcli", &["-t", "-f", "SSID,SIGNAL", "dev", "wifi", "list"]) {
        Some((true, stdout, _)) => Some(
            stdout
                .lines()
                .filter(|line| !line.trim().is_empty())
                .count(),
        ),
        _ => None,
    }
}

/// Sieć do podsumowania wg aktualnego nmcli: połączony Ethernet
/// (nazwa urządzenia), inaczej liczba sieci Wi-Fi, inaczej offline.
fn network_summary_text(lang: Lang) -> String {
    if let Some(device) = ethernet_connected_device() {
        return fill1(t(lang, "summary_net_ethernet"), &device);
    }
    match wifi_network_count() {
        Some(count) if count > 0 => fill1(t(lang, "summary_net_wifi"), &count.to_string()),
        _ => t(lang, "summary_net_offline").to_string(),
    }
}

/// Minimalny sensowny rozmiar dysku instalacyjnego (1 MiB): odsiewa
/// floppy bez nośnika (`fd0` potrafi zgłosić 4K) i inne szczątki.
const MIN_DISK_SIZE_BYTES: u64 = 1024 * 1024;

/// Rozmiar z lsblk (`512G`, `4K`, `1.4M`, `0B`) w bajtach. `None`, gdy
/// formatu nie znamy — wtedy nie odsiewamy urządzenia po rozmiarze.
fn parse_lsblk_size(text: &str) -> Option<u64> {
    let text = text.trim();
    let split = text
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(text.len());
    let (number, suffix) = text.split_at(split);
    let value: f64 = number.parse().ok()?;
    let multiplier: f64 = match suffix.trim() {
        "" | "B" => 1.0,
        "K" | "k" => 1024.0,
        "M" | "m" => 1024.0 * 1024.0,
        "G" | "g" => 1024.0 * 1024.0 * 1024.0,
        "T" | "t" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        "P" | "p" => 1024.0 * 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((value * multiplier) as u64)
}

/// Czy urządzenie blokowe jest kandydatem na dysk instalacyjny: nie
/// floppy (`fd*`) i ma sensowny rozmiar (nie zero/kilka KiB).
fn is_installable_disk(name: &str, size: &str) -> bool {
    if name.starts_with("fd") {
        return false;
    }
    match parse_lsblk_size(size) {
        Some(bytes) => bytes >= MIN_DISK_SIZE_BYTES,
        None => true,
    }
}

/// Lista dysków fizycznych z lsblk. Kolejność kolumn celowo
/// NAME,SIZE,TYPE,MODEL (model na końcu — może zawierać spacje, np.
/// „QEMU HARDDISK”, więc reszta linii po trzecim polu to model).
/// Pomijamy urządzenia wirtualne zram/loop/ram i szczątki (floppy,
/// rozmiar poniżej 1 MiB) — nie da się na nich zainstalować systemu.
/// Dysk zawierający `/` lub `/run/archiso/bootmnt` oznaczamy jako
/// niedostępny (heurystyka po mountpointach poniżej).
fn list_disks() -> Vec<DiskInfo> {
    let Some((true, stdout, _)) =
        command_output("lsblk", &["-d", "-n", "-o", "NAME,SIZE,TYPE,MODEL"])
    else {
        return Vec::new();
    };
    let mut disks: Vec<DiskInfo> = Vec::new();
    for line in stdout.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() < 3 || tokens[2] != "disk" {
            continue;
        }
        let name = tokens[0];
        if name.starts_with("zram") || name.starts_with("loop") || name.starts_with("ram") {
            continue;
        }
        if !is_installable_disk(name, tokens[1]) {
            continue;
        }
        disks.push(DiskInfo {
            device: format!("/dev/{name}"),
            name: name.to_string(),
            size: tokens[1].to_string(),
            model: tokens[3..].join(" "),
            unavailable: false,
        });
    }
    mark_unavailable_disks(&mut disks);
    disks
}

/// Oznaczenie dysków niedostępnych wg mountpointów z
/// `lsblk -n -o NAME,TYPE,MOUNTPOINTS`: gdy dysk (lub jego partycja)
/// ma zamontowane `/` albo ścieżkę pod `/run/archiso/bootmnt`
/// (dysk startowy ISO), dysk jest niedostępny do wymazania.
/// Linie kontynuacji (same mountpointy, np. kolejne punkty montowania
/// partycji) przypisujemy do ostatnio widzianego urządzenia.
fn mark_unavailable_disks(disks: &mut [DiskInfo]) {
    let Some((true, stdout, _)) = command_output("lsblk", &["-n", "-o", "NAME,TYPE,MOUNTPOINTS"])
    else {
        return;
    };
    const TYPES: [&str; 4] = ["disk", "part", "lvm", "raid"];
    let mut current = String::new();
    for line in stdout.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.is_empty() {
            continue;
        }
        let mounts: &[&str] = if tokens.len() >= 2 && TYPES.contains(&tokens[1]) {
            // Nazwa może mieć prefiks drzewa (├─/└─) — tnijmy do alfanumeryku.
            current = tokens[0]
                .trim_start_matches(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .to_string();
            &tokens[2..]
        } else if tokens[0].starts_with('/') {
            &tokens
        } else {
            continue;
        };
        if mounts
            .iter()
            .any(|m| *m == "/" || m.starts_with("/run/archiso/bootmnt"))
        {
            if let Some(base) = base_disk_name(&current, disks) {
                for disk in disks.iter_mut() {
                    if disk.name == base {
                        disk.unavailable = true;
                    }
                }
            }
        }
    }
}

/// Bazowy dysk urządzenia `dev` (np. `nvme0n1p2` → `nvme0n1`,
/// `sda1` → `sda`) spośród znanych dysków; `dev` wprost, gdy brak pasującego.
fn base_disk_name(dev: &str, disks: &[DiskInfo]) -> Option<String> {
    let mut best: Option<&DiskInfo> = None;
    for disk in disks {
        if dev == disk.name {
            return Some(disk.name.clone());
        }
        if let Some(suffix) = dev.strip_prefix(&disk.name) {
            let is_partition = suffix
                .chars()
                .next()
                .map(|c| c.is_ascii_digit())
                .unwrap_or(false)
                || (suffix.starts_with('p')
                    && suffix
                        .chars()
                        .nth(1)
                        .map(|c| c.is_ascii_digit())
                        .unwrap_or(false));
            if is_partition && best.map(|b| b.name.len()).unwrap_or(0) < disk.name.len() {
                best = Some(disk);
            }
        }
    }
    best.map(|disk| disk.name.clone()).or_else(|| {
        if dev.is_empty() {
            None
        } else {
            Some(dev.to_string())
        }
    })
}

/// Etykieta opcji dysku: `/dev/sda — 20G — QEMU…` (+ badge gdy niedostępny).
fn disk_label_text(lang: Lang, info: &DiskInfo) -> String {
    let model = if info.model.is_empty() {
        t(lang, "disk_model_unknown")
    } else {
        &info.model
    };
    let mut text = format!("{} — {} — {model}", info.device, info.size);
    if info.unavailable {
        text.push_str(&format!(" [{}]", t(lang, "disk_boot_unavailable")));
    }
    text
}

/// Nazwa środowiska do podsumowania / kroków instalacji.
fn de_display_name(lang: Lang, value: &str) -> &'static str {
    let key = match value {
        "gnome" => "de_name_gnome",
        "kde" => "de_name_kde",
        "xfce" => "de_name_xfce",
        "cinnamon" => "de_name_cinnamon",
        "hyprland" => "de_name_hyprland",
        "niri" => "de_name_niri",
        "terminal" => "de_name_terminal",
        _ => "de_name_labwc",
    };
    t(lang, key)
}

/// Tekst sposobu logowania do podsumowania (terminal nie ma greetera).
fn login_summary_text(lang: Lang, desktop: &str, mode: LoginMode) -> String {
    if desktop == "terminal" {
        return t(lang, "login_mode_terminal").to_string();
    }
    match mode {
        LoginMode::Autologin => t(lang, "login_mode_autologin").to_string(),
        LoginMode::Prompt => t(lang, "login_mode_prompt").to_string(),
        greeter => fill1(t(lang, "login_mode_greeter"), greeter.greeter_name()),
    }
}

/// Klucz krótkiego opisu środowiska pod podglądem (ekran Środowisko).
fn de_desc_key(value: &str) -> &'static str {
    match value {
        "gnome" => "de_desc_gnome",
        "kde" => "de_desc_kde",
        "xfce" => "de_desc_xfce",
        "cinnamon" => "de_desc_cinnamon",
        "hyprland" => "de_desc_hyprland",
        "niri" => "de_desc_niri",
        "terminal" => "de_desc_terminal",
        _ => "de_desc_labwc",
    }
}

/// Teksty kroków instalacji (podgląd) z bieżącymi wyborami środowiska
/// i bootloadera wstawionymi w adekwatne kroki.
fn install_step_texts(lang: Lang, de_value: &str, bootloader: &str) -> Vec<String> {
    vec![
        t(lang, "inst_step_prepare").to_string(),
        t(lang, "inst_step_copy").to_string(),
        t(lang, "inst_step_configure").to_string(),
        fill1(t(lang, "inst_step_de"), de_display_name(lang, de_value)),
        t(lang, "inst_step_initramfs").to_string(),
        fill1(t(lang, "inst_step_bootloader"), bootloader),
        t(lang, "inst_step_save_log").to_string(),
    ]
}

/// Jedno sprawdzenie sondowania (indeks wg `PROBING_KEYS`): prawdziwe
/// dane z systemu (lsblk/nmcli/ścieżki /dev) — zwraca (OK, szczegół).
fn probing_check(idx: usize, lang: Lang) -> (bool, String) {
    match idx {
        0 => {
            let disks = list_disks();
            match disks.first() {
                Some(first) => (
                    true,
                    fill_n(
                        t(lang, "probing_disks_detail"),
                        &[
                            disks.len().to_string(),
                            first.name.clone(),
                            first.size.clone(),
                        ],
                    ),
                ),
                None => (false, t(lang, "probing_no_disks").to_string()),
            }
        }
        1 => {
            if let Some(device) = ethernet_connected_device() {
                (true, fill1(t(lang, "probing_net_ethernet"), &device))
            } else {
                match wifi_network_count() {
                    Some(count) if count > 0 => {
                        (true, fill1(t(lang, "probing_net_wifi"), &count.to_string()))
                    }
                    Some(_) => (false, t(lang, "probing_net_none").to_string()),
                    None => (false, t(lang, "probing_net_error").to_string()),
                }
            }
        }
        2 => {
            if Path::new("/dev/input/by-path").exists() {
                (true, t(lang, "probing_input_detail").to_string())
            } else {
                (
                    false,
                    fill1(t(lang, "probing_missing"), "/dev/input/by-path"),
                )
            }
        }
        3 => {
            if Path::new("/dev/dri/card0").exists() {
                (true, t(lang, "probing_graphics_detail").to_string())
            } else {
                (false, fill1(t(lang, "probing_missing"), "/dev/dri/card0"))
            }
        }
        4 => match connectivity_state() {
            Ok(state) if connectivity_ok(&state) => (true, state),
            Ok(state) => (false, state),
            Err(error) => (false, error),
        },
        5 => {
            if Path::new("/run/archiso/bootmnt").exists() {
                (true, t(lang, "probing_live_detail").to_string())
            } else {
                (false, t(lang, "probing_live_absent").to_string())
            }
        }
        _ => (false, String::new()),
    }
}

/// Style aplikacji z `CssProvider` (szkielet w kodzie, bez plików `.css`):
/// całość JASNA/biała (szkic właściciela): biały pasek boczny i biała
/// kolumna główna, zielone akcenty Fern. Żadnych szarych elementów
/// (wymóg właściciela): przyciski, pola, check/radio, panele logu,
/// scrollbary i pasek postępu mają białe tło i zieloną ramkę #2e7d32
/// (główny „Dalej” pełny zielony); każda reguła ma jawny `border`
/// i `background-image: none`, bo inaczej Adwaita przykrywa nasze
/// kolory swoim gradientem. Animacje: przejścia stron
/// (stack), hover przycisków/kroków i pulsujący pasek postępu (CSS).
fn apply_styles() {
    let provider = CssProvider::new();
    provider.load_from_string(
        "
        window, .background { background-color: #ffffff; }
        .sidebar {
            background-color: #ffffff;
            border-right: 1px solid #2e7d32;
        }
        .sidebar-logo-text { color: #1b5e20; font-size: 22px; font-weight: bold; }
        .sidebar-group { color: #2e7d32; font-size: 13px; font-weight: bold; }
        .sidebar-step {
            background-color: transparent;
            background-image: none;
            border: none;
            box-shadow: none;
            color: #5a6b5d;
            font-size: 15px;
            padding: 6px 8px;
            transition: background-color 250ms ease, color 250ms ease;
        }
        .sidebar-step:hover { background-color: #e8f3e9; }
        .sidebar-step-done { color: #2e7d32; }
        .sidebar-step-current { color: #1b5e20; font-weight: bold; }
        .sidebar-step-future { color: #5a6b5d; }
        .sidebar-separator { background-color: #2e7d32; min-height: 1px; }
        .installer-main { background-color: #ffffff; color: #1d2b1f; }
        .installer-main label { color: #243028; }
        .installer-main .page-title { color: #1b5e20; }
        button,
        .installer-main button {
            background-color: #ffffff;
            background-image: none;
            border: 1px solid #2e7d32;
            border-radius: 6px;
            box-shadow: none;
            color: #1b5e20;
            transition: background-color 200ms ease, color 200ms ease, border-color 200ms ease;
        }
        button:hover,
        .installer-main button:hover {
            background-color: #e8f3e9;
            background-image: none;
            border: 1px solid #2e7d32;
        }
        button.suggested-action,
        .installer-main button.suggested-action {
            background-color: #2e7d32;
            background-image: none;
            border: 1px solid #2e7d32;
            color: #ffffff;
        }
        button.suggested-action:hover,
        .installer-main button.suggested-action:hover {
            background-color: #1b5e20;
            background-image: none;
            border: 1px solid #2e7d32;
        }
        button:disabled,
        .installer-main button:disabled {
            background-color: #ffffff;
            background-image: none;
            border: 1px solid #2e7d32;
            color: #5a6b5d;
        }
        button:focus-visible,
        .installer-main button:focus-visible {
            outline-color: #2e7d32;
            outline-width: 3px;
            outline-offset: 2px;
        }
        entry,
        .installer-main entry {
            background-color: #ffffff;
            background-image: none;
            border: 1px solid #2e7d32;
            border-radius: 6px;
            box-shadow: none;
            color: #1d2b1f;
        }
        entry > text,
        .installer-main entry > text {
            background-color: transparent;
            background-image: none;
            color: #1d2b1f;
        }
        entry:disabled,
        .installer-main entry:disabled {
            background-color: #ffffff;
            background-image: none;
            border: 1px solid #2e7d32;
            color: #5a6b5d;
        }
        entry:focus-visible,
        .installer-main entry:focus-visible {
            outline-color: #2e7d32;
            outline-width: 3px;
            outline-offset: 2px;
        }
        .installer-main checkbutton {
            background-color: transparent;
            background-image: none;
            border: none;
            color: #243028;
        }
        .installer-main checkbutton check {
            background-color: #ffffff;
            background-image: none;
            border: 1px solid #2e7d32;
            box-shadow: none;
            color: #1b5e20;
        }
        .installer-main checkbutton check:checked {
            background-color: #2e7d32;
            background-image: none;
            border: 1px solid #2e7d32;
            color: #ffffff;
        }
        .installer-main checkbutton radio,
        .installer-main radiobutton radio {
            background-color: #ffffff;
            background-image: none;
            border: 1px solid #2e7d32;
            box-shadow: none;
            color: #2e7d32;
        }
        .installer-main checkbutton radio:checked,
        .installer-main radiobutton radio:checked {
            background-color: #2e7d32;
            background-image: none;
            border: 1px solid #2e7d32;
            color: #ffffff;
        }
        .installer-main checkbutton:disabled { color: #5a6b5d; }
        .installer-main checkbutton:disabled check,
        .installer-main checkbutton:disabled radio {
            background-color: #ffffff;
            background-image: none;
            border: 1px solid #2e7d32;
            color: #5a6b5d;
        }
        scrollbar,
        .installer-main scrollbar {
            background-color: #ffffff;
            background-image: none;
            border: none;
        }
        scrollbar trough,
        .installer-main scrollbar trough {
            background-color: #ffffff;
            background-image: none;
            border: none;
        }
        scrollbar slider,
        .installer-main scrollbar slider {
            background-color: #a5d6a7;
            background-image: none;
            border: 1px solid #2e7d32;
            border-radius: 6px;
        }
        scrollbar slider:hover,
        .installer-main scrollbar slider:hover {
            background-color: #2e7d32;
            background-image: none;
            border: 1px solid #2e7d32;
        }
        scrollbar slider:active,
        .installer-main scrollbar slider:active {
            background-color: #1b5e20;
            background-image: none;
            border: 1px solid #2e7d32;
        }
        .installer-main label.error-text { color: #b3261e; font-weight: bold; }
        .installer-main label.connected-label { color: #1b5e20; font-weight: bold; }
        .installer-main label.warn-text { color: #9a6700; font-weight: bold; }
        .installer-main label.note {
            background-color: #fff4cf;
            border: 1px solid #d9a400;
            border-radius: 6px;
            color: #6d4c00;
            padding: 10px;
        }
        .installer-main .panel-title { color: #1b5e20; font-weight: bold; font-size: 16px; }
        .log-panel {
            background-color: #ffffff;
            background-image: none;
            border: 1px solid #2e7d32;
            border-radius: 6px;
        }
        .log-panel label,
        .installer-main .log-label {
            background-color: #ffffff;
            background-image: none;
            color: #243028;
            font-family: monospace;
            font-size: 13px;
            padding: 8px;
        }
        .de-preview-frame {
            background-color: #ffffff;
            background-image: none;
            border: 1px solid #2e7d32;
            border-radius: 6px;
            padding: 6px;
        }
        .page-title { font-size: 28px; font-weight: bold; }
        .welcome-title {
            color: #1b5e20;
            font-size: 44px;
            font-weight: bold;
            letter-spacing: 2px;
        }
        .lang-button { min-width: 96px; min-height: 44px; padding: 6px 10px; }
        /* Typografia wg spec 1.4: tekst podstawowy 15 px, etykiety pól
           14 px, podpowiedzi min. 13 px (nigdy mniej). */
        .installer-main { font-size: 15px; }
        .installer-main entry,
        .installer-main checkbutton,
        .installer-main button { font-size: 15px; }
        .installer-main .field-label { font-size: 14px; }
        .installer-main .hint-text { font-size: 13px; }
        checkbutton:focus-visible,
        .installer-main checkbutton:focus-visible {
            outline-color: #2e7d32;
            outline-width: 3px;
            outline-offset: 2px;
        }
        .install-progress trough {
            background-color: #ffffff;
            background-image: none;
            border: 1px solid #2e7d32;
            border-radius: 6px;
            min-height: 12px;
            min-width: 0;
        }
        .install-progress progress {
            background-color: #2e7d32;
            background-image: none;
            border: none;
            color: #ffffff;
            min-width: 4px;
            animation: fern-progress-pulse 1.8s ease-in-out infinite;
        }
        @keyframes fern-progress-pulse {
            0% { opacity: 1; }
            50% { opacity: 0.55; }
            100% { opacity: 1; }
        }
        ",
    );
    if let Some(display) = gtk4::gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

/// Panel logu: biały `GtkScrolledWindow` z zieloną ramką (CSS) i monospace
/// etykietą (selectable, zawijanie). Rejestrowany w stanie pod
/// kolejnym indeksem LOG_* — linie dokleja `log_line`/`write_log`.
fn make_log_panel(state: &Rc<AppState>, height: i32) -> gtk4::ScrolledWindow {
    let label = Label::builder()
        .label("")
        .halign(gtk4::Align::Start)
        .valign(gtk4::Align::Start)
        .wrap(true)
        .wrap_mode(gtk4::pango::WrapMode::WordChar)
        // Bez limitu naturalna szerokość etykiety = najdłuższa linia
        // logu (np. detal błędu nmcli) i potrafi przekroczyć szerokość
        // kolumny głównej przy 1280×800 — max_width_chars ją ogranicza.
        .max_width_chars(85)
        .build();
    label.set_selectable(true);
    label.add_css_class("log-label");
    let scrolled = gtk4::ScrolledWindow::builder()
        .propagate_natural_height(true)
        .min_content_height(height)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vscrollbar_policy(gtk4::PolicyType::Automatic)
        .build();
    scrolled.add_css_class("log-panel");
    scrolled.set_child(Some(&label));
    state
        .log_panels
        .borrow_mut()
        .push((label, scrolled.clone()));
    scrolled
}

/// Etykieta z kluczem i18n zapisywana do retranslacji (formularz strony
/// użytkownika, tytuły paneli ekranów dysku/podsumowania/instalacji).
fn make_translated_label(state: &Rc<AppState>, key: &'static str) -> Label {
    let label = Label::builder()
        .label(t(state.lang.get(), key))
        .halign(gtk4::Align::Start)
        .build();
    state.labels.borrow_mut().push((label.clone(), key));
    label
}

/// Etykieta pola formularza (14 px wg spec 1.4) zapisywana do retranslacji.
fn make_field_label(state: &Rc<AppState>, key: &'static str) -> Label {
    let label = make_translated_label(state, key);
    label.add_css_class("field-label");
    label
}

/// Nagłówek grupy kroków w pasku bocznym (zapisywany do retranslacji).
fn make_sidebar_header(state: &Rc<AppState>, key: &'static str) -> Label {
    let label = Label::builder()
        .label(t(state.lang.get(), key))
        .halign(gtk4::Align::Start)
        .build();
    label.add_css_class("sidebar-group");
    state.labels.borrow_mut().push((label.clone(), key));
    label
}

/// Ustawienie tekstu checkbuttona/radia zbudowanego z zawijanym dzieckiem
/// (`GtkLabel`) albo z klasyczną etykietą wewnętrzną. Potrzebne, bo
/// `set_label` nadpisałoby całe dziecko ustawione przez `set_child`.
fn set_check_text(check: &CheckButton, text: &str) {
    if let Some(child) = check.child() {
        if let Some(label) = child.downcast_ref::<Label>() {
            label.set_text(text);
            return;
        }
    }
    check.set_label(Some(text));
}

/// Krok paska bocznego: kliknięcie cofa tylko do kroku już ukończonego
/// (indeks mniejszy od bieżącej strony); kroki bieżące/przyszłe ignorujemy.
fn make_step_button(state: &Rc<AppState>, idx: usize) -> Button {
    let button = Button::builder()
        .label(t(state.lang.get(), sidebar_key(idx)))
        .halign(gtk4::Align::Start)
        .build();
    button.add_css_class("sidebar-step");
    {
        let st = Rc::clone(state);
        button.connect_clicked(move |_| {
            if idx < st.page.get() {
                st.go_to(idx);
            }
        });
    }
    state.sidebar_steps.borrow_mut().push((button.clone(), idx));
    button
}

fn build_ui(app: &Application, self_test: bool, hold_seconds: u64) {
    apply_styles();

    let state = Rc::new(AppState {
        lang: Cell::new(Lang::Pl),
        page: Cell::new(0),
        labels: RefCell::new(Vec::new()),
        buttons: RefCell::new(Vec::new()),
        checks: RefCell::new(Vec::new()),
        extra_checks: RefCell::new(Vec::new()),
        lang_buttons: RefCell::new(Vec::new()),
        sidebar_steps: RefCell::new(Vec::new()),
        page_title: RefCell::new(None),
        stack: RefCell::new(None),
        progress: RefCell::new(None),
        back_button: RefCell::new(None),
        next_button: RefCell::new(None),
        net_label: RefCell::new(None),
        main_window: RefCell::new(None),
        wifi_list: RefCell::new(None),
        wifi_scroll: RefCell::new(None),
        net_status: RefCell::new(None),
        radios: RefCell::new(Vec::new()),
        log_panels: RefCell::new(Vec::new()),
        probing_items: RefCell::new(Vec::new()),
        probing_details: RefCell::new(Vec::new()),
        probing_results: RefCell::new(Vec::new()),
        probing_running: Cell::new(false),
        disk_options: RefCell::new(Vec::new()),
        selected_disk: RefCell::new(None),
        partition_mode: RefCell::new("erase".to_string()),
        manual_mode_radio: RefCell::new(None),
        selected_de: RefCell::new("labwc".to_string()),
        selected_bootloader: RefCell::new("GRUB".to_string()),
        login_radios: RefCell::new(Vec::new()),
        de_greeter_radio: RefCell::new(None),
        login_box: RefCell::new(None),
        login_hint: RefCell::new(None),
        selected_login: RefCell::new(LoginMode::Autologin),
        de_preview_image: RefCell::new(None),
        de_preview_pixbuf: Rc::new(RefCell::new(None)),
        de_preview_label: RefCell::new(None),
        title_fern: RefCell::new(None),
        user_password_entry: RefCell::new(None),
        user_password_repeat_entry: RefCell::new(None),
        root_password_entry: RefCell::new(None),
        root_password_label: RefCell::new(None),
        user_validation_label: RefCell::new(None),
        show_password_button: RefCell::new(None),
        password_visible: Cell::new(false),
        separate_root: Cell::new(false),
        user_fullname_val: RefCell::new(String::new()),
        user_login_val: RefCell::new(String::new()),
        user_password_val: RefCell::new(String::new()),
        user_password_repeat_val: RefCell::new(String::new()),
        user_root_password_val: RefCell::new(String::new()),
        summary_label: RefCell::new(None),
        confirm_erase_check: RefCell::new(None),
        summary_warning: RefCell::new(None),
        install_step_labels: RefCell::new(Vec::new()),
        install_progress: RefCell::new(None),
        install_texts: RefCell::new(Vec::new()),
        install_completed: Cell::new(0),
        install_running: Cell::new(false),
        install_status_label: RefCell::new(None),
        install_error_label: RefCell::new(None),
        install_reboot_button: RefCell::new(None),
        install_rx: RefCell::new(None),
        install_cancel: RefCell::new(None),
        install_started: Cell::new(false),
        install_succeeded: Cell::new(false),
        sidebar: RefCell::new(None),
        sidebar_logo: RefCell::new(None),
        main_box: RefCell::new(None),
        nav: RefCell::new(None),
        stack_scroll: RefCell::new(None),
        narrow_bar: RefCell::new(None),
        narrow_label: RefCell::new(None),
        narrow_progress: RefCell::new(None),
        welcome_logo: RefCell::new(None),
        de_box: RefCell::new(None),
        next_hint: RefCell::new(None),
        erase_confirmed: RefCell::new(None),
        self_test: Cell::new(self_test),
    });

    let window = ApplicationWindow::builder()
        .application(app)
        .title("FE Installer")
        .default_width(1280)
        .default_height(800)
        .build();
    // Pod Cage kompozytor i tak maksymalizuje jedynego klienta, ale
    // fullscreen() bez monitora rozciągał okno na WSZYSTKIE wyjścia
    // (w QEMU dwa heads DRM: bochs 1280x800 + vkms 1024x768 dawało
    // ~2304 px i ucinało treść z prawej). Dlatego po pokazaniu okna
    // przypinamy je do PIERWSZEGO monitora (fullscreen_on_monitor).
    // Kluczowe zostaje wyłączenie dekoracji GTK (CSD).
    window.set_decorated(false);
    // Okno główne do transient popupu hasła Wi-Fi (ekran Internet).
    *state.main_window.borrow_mut() = Some(window.clone());

    // --- układ główny: pasek boczny (lewa) + kolumna główna (prawa) ---
    let root = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(0)
        .build();

    // --- pasek boczny (~260 px, BIAŁY wg szkicu) ---
    let sidebar = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(6)
        .width_request(260)
        .margin_top(16)
        .margin_bottom(16)
        .margin_start(16)
        .margin_end(16)
        .build();
    sidebar.add_css_class("sidebar");
    // Startowo ukryty: o widoczności decyduje szerokość okna (apply_layout_for_width).
    // Dzięki temu okno może się zwęzić poniżej 900 px (sidebar nie podnosi
    // minimalnej szerokości), a przy szerokim oknie wraca po pierwszym pomiarze.
    sidebar.set_visible(false);
    *state.sidebar.borrow_mut() = Some(sidebar.clone());

    // Mała paproć (40 px) u góry paska — z wbudowanych bajtów PNG;
    // fallback etykieta „Fern Linux”, gdyby dekodowanie się nie powiodło.
    let logo_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(0)
        .halign(gtk4::Align::Start)
        .build();
    let sidebar_logo = fern_square_image(40);
    match &sidebar_logo {
        Some(logo) => logo_box.append(logo),
        None => {
            let fallback = Label::builder().label("Fern Linux").build();
            fallback.add_css_class("sidebar-logo-text");
            logo_box.append(&fallback);
        }
    }
    *state.sidebar_logo.borrow_mut() = sidebar_logo;
    sidebar.append(&logo_box);

    // Nagłówek „Instalacja”, potem goła lista kroków (bez pudełek):
    // Internet … Dodatkowe Programy, cienki separator, Podsumowanie.
    // Strona Instalacja wpisu w sidebarze nie ma (wybór wg zadania).
    sidebar.append(&make_sidebar_header(&state, "installation"));
    for idx in SIDEBAR_PAGES {
        if idx == 6 {
            // Cienka kreska przed Podsumowaniem (jak w szkicu).
            let separator = gtk4::Separator::builder()
                .orientation(gtk4::Orientation::Horizontal)
                .margin_top(8)
                .margin_bottom(8)
                .build();
            separator.add_css_class("sidebar-separator");
            sidebar.append(&separator);
        }
        sidebar.append(&make_step_button(&state, idx));
    }

    // --- kolumna główna: tytuł strony + stack + pasek postępu + przyciski ---
    let main_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .hexpand(true)
        .spacing(12)
        .margin_top(24)
        .margin_bottom(24)
        .margin_start(32)
        .margin_end(32)
        .build();
    main_box.add_css_class("installer-main");
    *state.main_box.borrow_mut() = Some(main_box.clone());

    // Kompaktowy pasek górny trybu wąskiego (<900 px): zamiast paska
    // bocznego pokazuje numer kroku, tytuł strony i pasek postępu
    // (spec 1.1: sidebar zwija się w górny pasek postępu).
    let narrow_bar = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(4)
        .visible(false)
        .build();
    let narrow_label = Label::builder()
        .halign(gtk4::Align::Start)
        .wrap(true)
        .build();
    narrow_label.add_css_class("sidebar-group");
    let narrow_progress = gtk4::ProgressBar::builder().show_text(false).build();
    narrow_progress.add_css_class("install-progress");
    narrow_bar.append(&narrow_label);
    narrow_bar.append(&narrow_progress);
    *state.narrow_bar.borrow_mut() = Some(narrow_bar.clone());
    *state.narrow_label.borrow_mut() = Some(narrow_label);
    *state.narrow_progress.borrow_mut() = Some(narrow_progress);
    main_box.append(&narrow_bar);

    // Wiersz nagłówka: mała paproć (widoczna na Podsumowaniu i
    // Instalacji) + duży tytuł strony.
    let title_row = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(10)
        .halign(gtk4::Align::Start)
        .build();
    if let Some(fern) = fern_square_image(28) {
        fern.set_visible(false);
        *state.title_fern.borrow_mut() = Some(fern.clone());
        title_row.append(&fern);
    }
    let page_title = Label::builder()
        .label(t(Lang::Pl, PAGE_TITLE_KEYS[0]))
        .halign(gtk4::Align::Start)
        .build();
    page_title.add_css_class("page-title");
    *state.page_title.borrow_mut() = Some(page_title.clone());
    title_row.append(&page_title);
    main_box.append(&title_row);

    let stack = gtk4::Stack::builder()
        .hexpand(true)
        .transition_duration(350)
        .transition_type(gtk4::StackTransitionType::SlideLeftRight)
        .build();
    // W self-teście bez animacji przejść: pomiar ma dotyczyć docelowego układu
    // strony, a nie klatki pośredniej slajdu (bez klienta broadway/clock
    // klatki w ogóle nie płyną i strona zostaje przesunięta poza viewport).
    if self_test {
        stack.set_transition_type(gtk4::StackTransitionType::None);
        stack.set_transition_duration(0);
    }
    stack.set_vexpand(true);
    // W viewport przewijanego okna (niżej) stack ma wypełniać szerokość.
    stack.set_hexpand(true);
    *state.stack.borrow_mut() = Some(stack.clone());

    // --- ekran powitalny (pierwsza strona, zastępuje dawny „język”) ---
    // Logo Calamaresa wyśrodkowane w dostępnym obszarze strony (box
    // wypełnia wysokość stacka; równe expandery góra/dół centrują cały
    // blok pionowo, więc logo nie jest przyklejone do góry ekranu),
    // pod nim duży napis WITAJ (wg języka), poniżej rząd przycisków
    // wyboru języka. Klik przycisku języka tylko ustawia język i
    // retranslację (bez wychodzenia z ekranu — użytkownik widzi efekt);
    // dalej prowadzi wspólny przycisk „Dalej” na dole.
    let welcome_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(16)
        .halign(gtk4::Align::Center)
        .valign(gtk4::Align::Fill)
        .build();
    welcome_box.set_vexpand(true);
    // (Sufit szerokości bloku realizują limity dzieci poniżej —
    // logo 480 px, max_width_chars checklisty/logów; GTK nie ma
    // max-width-request, a CSS max-width odrzuca parser GTK4.)
    // Równe spacery góra/dół: blok treści (logo+WITAJ, języki,
    // sondowanie) ląduje na środku pionowym dostępnego obszaru.
    let top_spacer = gtk4::Box::builder().build();
    top_spacer.set_vexpand(true);
    welcome_box.append(&top_spacer);

    // Kolumna logo+WITAJ owinięta w GtkRevealer: delikatne wejście
    // (slide-up + fade, 500 ms) po pokazaniu okna.
    let welcome_inner = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(16)
        .halign(gtk4::Align::Center)
        .build();
    // Logo powitalne Calamaresa z wbudowanych bajtów PNG (bez ścieżek
    // ISO; obraz ma napis „Fern Linux” w sobie — bez osobnej etykiety).
    // Szerokość 480 px przy proporcji 4:1 źródła (1200×300) daje 120 px
    // wysokości; wyśrodkowane poziomo w kolumnie powitalnej.
    if let Some(logo) = welcome_logo_drawing(480, 120) {
        logo.set_halign(gtk4::Align::Center);
        *state.welcome_logo.borrow_mut() = Some(logo.clone());
        welcome_inner.append(&logo);
    }
    // Zawijanie zamiast sztywnej jednej linii: długie tłumaczenia (RU
    // „ДОБРО ПОЖАЛОВАТЬ”) przy 44 px mogą nie zmieścić się w kolumnie
    // na 1024×600. `max_width_chars` ogranicza naturalną szerokość,
    // a WordChar łamie tylko na granicy słowa (nie „WITA-J”).
    let welcome_label = Label::builder()
        .label(t(Lang::Pl, "welcome"))
        .halign(gtk4::Align::Fill)
        .hexpand(true)
        .justify(gtk4::Justification::Center)
        .wrap(true)
        .wrap_mode(gtk4::pango::WrapMode::WordChar)
        .max_width_chars(20)
        .margin_top(8)
        .build();
    welcome_label.add_css_class("welcome-title");
    state
        .labels
        .borrow_mut()
        .push((welcome_label.clone(), "welcome"));
    welcome_inner.append(&welcome_label);

    let revealer = gtk4::Revealer::builder()
        .transition_type(gtk4::RevealerTransitionType::SlideUp)
        .transition_duration(if self_test { 0 } else { 500 })
        .reveal_child(false)
        .build();
    revealer.set_child(Some(&welcome_inner));
    welcome_box.append(&revealer);
    if self_test {
        // Pomiar od razu w stanie końcowym (bez klatek animacji).
        revealer.set_reveal_child(true);
    } else {
        // Animację odsłaniania odpalamy w idle, po pierwszym pokazaniu
        // okna — inaczej ruszyłaby, zanim widget zdąży się narysować.
        glib::idle_add_local_once({
            let revealer = revealer.clone();
            move || revealer.set_reveal_child(true)
        });
    }

    // Rząd przycisków języka (6 języków); wybrany jest zielony
    // (`suggested-action`, obsłużone w `refresh_language_buttons`).
    // GtkFlowBox zamiast GtkBox: na szerokim ekranie 6 w jednej linii,
    // a na 1024×600 (kolumna ~668 px) zawija się do dwóch linii zamiast
    // rozpychać stack do 758 px (zmierzone w self-teście).
    let lang_row = gtk4::FlowBox::builder()
        .selection_mode(gtk4::SelectionMode::None)
        .max_children_per_line(6)
        .min_children_per_line(1)
        .row_spacing(10)
        .column_spacing(10)
        .halign(gtk4::Align::Center)
        .valign(gtk4::Align::Start)
        .build();
    for lang in Lang::ALL {
        let btn = Button::with_label(lang.label());
        btn.add_css_class("lang-button");
        let st = Rc::clone(&state);
        btn.connect_clicked(move |_| {
            st.lang.set(lang);
            st.retranslate();
        });
        state.lang_buttons.borrow_mut().push((btn.clone(), lang));
        lang_row.insert(&btn, -1);
    }
    state.refresh_language_buttons();
    welcome_box.append(&lang_row);

    // Panel „Sondowanie systemu” (styl YaST): checklista sprawdzana
    // sekwencyjnie po wejściu na ekran (go_to(0) woła start_probing),
    // pod nią log sondowania. Pozycje startują jako „… nazwa”.
    let probing_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(6)
        .halign(gtk4::Align::Center)
        .margin_top(4)
        .build();
    let probing_title = make_translated_label(&state, "probing_title");
    probing_title.add_css_class("panel-title");
    probing_box.append(&probing_title);
    for key in PROBING_KEYS {
        let item = Label::builder()
            .label(format!("… {}", t(Lang::Pl, key)))
            .halign(gtk4::Align::Start)
            // Checklista po sprawdzeniu dokleja szczegół („✓ nazwa —
            // detal”); bez wrap/limitu długa linia (np. błąd nmcli)
            // wypychała naturalną szerokość strony powitalnej
            // poza prawą krawędź przy 1280×800.
            .wrap(true)
            .wrap_mode(gtk4::pango::WrapMode::WordChar)
            .max_width_chars(80)
            .build();
        state.probing_items.borrow_mut().push((item.clone(), key));
        probing_box.append(&item);
    }
    // Pierwszy panel logu w stanie = LOG_PROBING (indeks 0).
    probing_box.append(&make_log_panel(&state, 64));
    welcome_box.append(&probing_box);
    // Dolny spacer równy górnemu — razem centrują blok pionowo.
    let bottom_spacer = gtk4::Box::builder().build();
    bottom_spacer.set_vexpand(true);
    welcome_box.append(&bottom_spacer);
    stack.add_named(&welcome_box, Some("welcome"));

    // --- ekran: sieć (drugi krok — decyzja właściciela) ---
    let net_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(10)
        .build();
    // Nagłówek gałęzi: „Połączono przez Ethernet: …” albo tytuł listy
    // Wi-Fi (ustawiane w refresh_network przy wejściu na stronę).
    let net_label = Label::builder()
        .label(t(Lang::Pl, "wifi_title"))
        .halign(gtk4::Align::Start)
        .wrap(true)
        .build();
    net_label.set_selectable(true);
    *state.net_label.borrow_mut() = Some(net_label.clone());
    net_box.append(&net_label);
    // Lista sieci Wi-Fi w przewijanym obszarze (wiersze z przyciskami
    // „Połącz” budowane od nowa przy każdym refresh_network).
    let wifi_scroll = gtk4::ScrolledWindow::builder()
        .propagate_natural_height(true)
        .min_content_height(150)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vscrollbar_policy(gtk4::PolicyType::Automatic)
        .visible(false)
        .build();
    let wifi_list_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(6)
        .halign(gtk4::Align::Start)
        .build();
    wifi_scroll.set_child(Some(&wifi_list_box));
    *state.wifi_list.borrow_mut() = Some(wifi_list_box);
    *state.wifi_scroll.borrow_mut() = Some(wifi_scroll.clone());
    net_box.append(&wifi_scroll);
    // Etykieta statusu łączenia / komunikatów listy Wi-Fi.
    let net_status = Label::builder()
        .halign(gtk4::Align::Start)
        .wrap(true)
        .max_width_chars(85)
        .visible(false)
        .build();
    *state.net_status.borrow_mut() = Some(net_status.clone());
    net_box.append(&net_status);
    let refresh = Button::with_label(t(Lang::Pl, "refresh"));
    {
        let st = Rc::clone(&state);
        refresh.connect_clicked(move |_| st.refresh_network());
    }
    net_box.append(&refresh);
    state
        .buttons
        .borrow_mut()
        .push((refresh.clone(), "refresh"));
    // Panel logu sieci: linie nmcli dopisywane przy każdym odświeżeniu
    // (refresh_network) — drugi panel logu = LOG_NETWORK (indeks 1).
    let net_log_title = make_translated_label(&state, "log_network_title");
    net_log_title.add_css_class("panel-title");
    net_log_title.set_margin_top(8);
    net_box.append(&net_log_title);
    net_box.append(&make_log_panel(&state, 110));
    stack.add_named(&net_box, Some("network"));

    // --- ekran: Dodatkowe Programy (realne pakiety z oficjalnych repo) ---
    // Zaznaczenia trafiają do InstallPlan (additional_packages) i są
    // instalowane w chroocie po pakietach DE; błąd pobierania nie
    // przerywa instalacji systemu.
    let extras_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(12)
        .build();
    for (key, package, active) in EXTRA_PACKAGES {
        // Zawijana etykieta: „LibreOffice (pakiet biurowy)” itd. nie mogą
        // podnosić minimalnej szerokości stosu powyżej kolumny głównej.
        let text = Label::builder()
            .label(t(Lang::Pl, key))
            .halign(gtk4::Align::Start)
            .wrap(true)
            .wrap_mode(gtk4::pango::WrapMode::WordChar)
            .max_width_chars(60)
            .build();
        let check = CheckButton::builder()
            .child(&text)
            .active(active)
            .halign(gtk4::Align::Start)
            .build();
        state.checks.borrow_mut().push((check.clone(), key));
        state
            .extra_checks
            .borrow_mut()
            .push((check.clone(), package));
        extras_box.append(&check);
    }
    let extras_note = Label::builder()
        .label(t(Lang::Pl, "extras_note"))
        .halign(gtk4::Align::Start)
        .wrap(true)
        .wrap_mode(gtk4::pango::WrapMode::WordChar)
        .max_width_chars(70)
        .build();
    extras_note.add_css_class("note");
    state
        .labels
        .borrow_mut()
        .push((extras_note.clone(), "extras_note"));
    extras_box.append(&extras_note);
    stack.add_named(&extras_box, Some("extras"));

    // --- ekran: Partycjonowanie (dyski z lsblk + tryb wymazywania) ---
    // Duży tytuł strony pokazuje wspólny nagłówek kolumny głównej,
    // więc strony nie mają własnych tytułów. Radiobuttony GTK4 to
    // grupowane GtkCheckButton (pierwszy = lider grupy).
    let disk_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(8)
        .build();
    let disk_select_title = make_translated_label(&state, "disk_select_label");
    disk_select_title.add_css_class("panel-title");
    disk_box.append(&disk_select_title);

    let disks = list_disks();
    if disks.is_empty() {
        let none_label = make_translated_label(&state, "disk_none_found");
        disk_box.append(&none_label);
    } else {
        let first_available = disks.iter().position(|d| !d.unavailable);
        let mut group_leader: Option<CheckButton> = None;
        for (idx, info) in disks.iter().enumerate() {
            // Etykieta jako zawijane dziecko checkbuttona: tekst
            // „/dev/nvme0n1 — 512G — MODEL [dysk startowy ISO…]” bez
            // zawijania wychodził poza kolumnę główną na 1024×600.
            let disk_text = Label::builder()
                .label(disk_label_text(Lang::Pl, info))
                .halign(gtk4::Align::Start)
                .wrap(true)
                .wrap_mode(gtk4::pango::WrapMode::WordChar)
                .max_width_chars(60)
                .build();
            let radio = CheckButton::builder()
                .child(&disk_text)
                .active(Some(idx) == first_available)
                .sensitive(!info.unavailable)
                .halign(gtk4::Align::Start)
                .build();
            match &group_leader {
                Some(leader) => radio.set_group(Some(leader)),
                None => group_leader = Some(radio.clone()),
            }
            {
                let st = Rc::clone(&state);
                let info_clone = info.clone();
                radio.connect_toggled(move |btn| {
                    if btn.is_active() {
                        *st.selected_disk.borrow_mut() = Some(info_clone.device.clone());
                        st.reset_erase_confirmation();
                        st.refresh_confirm_label();
                        st.refresh_next_sensitivity();
                    }
                });
            }
            state
                .disk_options
                .borrow_mut()
                .push((radio.clone(), info.clone()));
            disk_box.append(&radio);
        }
        if let Some(idx) = first_available {
            *state.selected_disk.borrow_mut() = Some(disks[idx].device.clone());
        }
    }

    let disk_mode_title = make_translated_label(&state, "disk_mode_title");
    disk_mode_title.add_css_class("panel-title");
    disk_mode_title.set_margin_top(8);
    disk_box.append(&disk_mode_title);

    let erase_radio = CheckButton::builder()
        .label(t(Lang::Pl, "disk_mode_erase"))
        .active(true)
        .halign(gtk4::Align::Start)
        .build();
    state
        .radios
        .borrow_mut()
        .push((erase_radio.clone(), "disk_mode_erase"));
    {
        let st = Rc::clone(&state);
        erase_radio.connect_toggled(move |btn| {
            if btn.is_active() {
                *st.partition_mode.borrow_mut() = "erase".to_string();
                st.reset_erase_confirmation();
                st.refresh_confirm_label();
                st.refresh_next_sensitivity();
            }
        });
    }
    disk_box.append(&erase_radio);

    // Tryb ręczny na razie niewrażliwy — edytor partycji w kolejnym etapie.
    let manual_radio = CheckButton::builder()
        .label(format!(
            "{} {}",
            t(Lang::Pl, "disk_mode_manual"),
            t(Lang::Pl, "disk_mode_manual_note")
        ))
        .sensitive(false)
        .halign(gtk4::Align::Start)
        .build();
    manual_radio.set_group(Some(&erase_radio));
    {
        let st = Rc::clone(&state);
        manual_radio.connect_toggled(move |btn| {
            if btn.is_active() {
                *st.partition_mode.borrow_mut() = "manual".to_string();
                st.reset_erase_confirmation();
                st.refresh_confirm_label();
                st.refresh_next_sensitivity();
            }
        });
    }
    *state.manual_mode_radio.borrow_mut() = Some(manual_radio.clone());
    disk_box.append(&manual_radio);

    let disk_warning = Label::builder()
        .label(t(Lang::Pl, "disk_erase_warning"))
        .halign(gtk4::Align::Start)
        .wrap(true)
        .max_width_chars(85)
        .build();
    disk_warning.add_css_class("note");
    disk_warning.set_margin_top(8);
    state
        .labels
        .borrow_mut()
        .push((disk_warning.clone(), "disk_erase_warning"));
    disk_box.append(&disk_warning);
    stack.add_named(&disk_box, Some("disk"));

    // --- ekran: Środowisko Graficzne (radiobuttony w grupie + podgląd) ---
    // Po prawej panel z obrazem schematycznego pulpitu wybranego DE
    // (wbudowane PNG 640×400, flat design) i krótkim opisem; obraz
    // aktualizuje się na connect_toggled radia.
    let de_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(24)
        .build();
    *state.de_box.borrow_mut() = Some(de_box.clone());
    let de_radios_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(8)
        .halign(gtk4::Align::Start)
        .build();
    let de_options: [(&str, &str); 8] = [
        ("labwc", "de_opt_labwc"),
        ("gnome", "de_opt_gnome"),
        ("kde", "de_opt_kde"),
        ("xfce", "de_opt_xfce"),
        ("cinnamon", "de_opt_cinnamon"),
        ("hyprland", "de_opt_hyprland"),
        ("niri", "de_opt_niri"),
        ("terminal", "de_opt_terminal"),
    ];
    let mut de_leader: Option<CheckButton> = None;
    for (idx, (value, key)) in de_options.into_iter().enumerate() {
        // Zawijana etykieta (długie opisy DE + większy font hosta nie
        // mogą rozpychać kolumny; limit ~40 znaków mieści się obok
        // podglądu 320 px na 1024×600).
        let de_text = Label::builder()
            .label(t(Lang::Pl, key))
            .halign(gtk4::Align::Start)
            .wrap(true)
            .wrap_mode(gtk4::pango::WrapMode::WordChar)
            .max_width_chars(40)
            .build();
        let radio = CheckButton::builder()
            .child(&de_text)
            .active(idx == 0)
            .halign(gtk4::Align::Start)
            .build();
        match &de_leader {
            Some(leader) => radio.set_group(Some(leader)),
            None => de_leader = Some(radio.clone()),
        }
        {
            let st = Rc::clone(&state);
            radio.connect_toggled(move |btn| {
                if btn.is_active() {
                    *st.selected_de.borrow_mut() = value.to_string();
                    st.refresh_install_labels();
                    st.refresh_de_preview();
                    st.refresh_login_options();
                }
            });
        }
        state.radios.borrow_mut().push((radio.clone(), key));
        de_radios_box.append(&radio);
    }

    // --- wybór sposobu logowania (zależny od wybranego DE) ---
    let login_title = Label::builder()
        .label(t(Lang::Pl, "login_title"))
        .halign(gtk4::Align::Start)
        .margin_top(10)
        .build();
    login_title.add_css_class("panel-title");
    state
        .labels
        .borrow_mut()
        .push((login_title.clone(), "login_title"));
    de_radios_box.append(&login_title);

    let login_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(6)
        .build();
    *state.login_box.borrow_mut() = Some(login_box.clone());
    let mut login_leader: Option<CheckButton> = None;
    for (mode, key) in [
        (LoginMode::Autologin, "login_autologin"),
        (LoginMode::Prompt, "login_prompt"),
    ] {
        let text = Label::builder()
            .label(t(Lang::Pl, key))
            .halign(gtk4::Align::Start)
            .wrap(true)
            .wrap_mode(gtk4::pango::WrapMode::WordChar)
            .max_width_chars(40)
            .build();
        let radio = CheckButton::builder()
            .child(&text)
            .active(mode == LoginMode::Autologin)
            .halign(gtk4::Align::Start)
            .build();
        match &login_leader {
            Some(leader) => radio.set_group(Some(leader)),
            None => login_leader = Some(radio.clone()),
        }
        {
            let st = Rc::clone(&state);
            radio.connect_toggled(move |btn| {
                if btn.is_active() {
                    *st.selected_login.borrow_mut() = mode;
                }
            });
        }
        state.login_radios.borrow_mut().push((radio.clone(), key));
        login_box.append(&radio);
    }
    // Greeter środowiska: etykieta dynamiczna (SDDM/GDM/LightDM wg DE),
    // widoczny tylko dla profili, które go dostarczają.
    let greeter_text = Label::builder()
        .halign(gtk4::Align::Start)
        .wrap(true)
        .wrap_mode(gtk4::pango::WrapMode::WordChar)
        .max_width_chars(40)
        .build();
    let greeter_radio = CheckButton::builder()
        .child(&greeter_text)
        .halign(gtk4::Align::Start)
        .visible(false)
        .build();
    if let Some(leader) = &login_leader {
        greeter_radio.set_group(Some(leader));
    }
    {
        let st = Rc::clone(&state);
        greeter_radio.connect_toggled(move |btn| {
            if !btn.is_active() {
                return;
            }
            let desktop = st.selected_de.borrow().clone();
            if let Some(mode) = de_default_login(&desktop) {
                *st.selected_login.borrow_mut() = mode;
            }
        });
    }
    *state.de_greeter_radio.borrow_mut() = Some(greeter_radio.clone());
    login_box.append(&greeter_radio);
    de_radios_box.append(&login_box);

    let login_hint = Label::builder()
        .halign(gtk4::Align::Start)
        .wrap(true)
        .wrap_mode(gtk4::pango::WrapMode::WordChar)
        .max_width_chars(40)
        .build();
    login_hint.add_css_class("note");
    *state.login_hint.borrow_mut() = Some(login_hint.clone());
    de_radios_box.append(&login_hint);
    de_box.append(&de_radios_box);

    // Panel podglądu: ramka (biała, zielona ramka w CSS) + obrazek DE
    // + krótki opis pod spodem. Domyślnie labwc (pierwsze radio aktywne).
    let preview_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(8)
        .halign(gtk4::Align::Start)
        .valign(gtk4::Align::Start)
        .width_request(320)
        .build();
    let preview_frame = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .halign(gtk4::Align::Start)
        .build();
    preview_frame.add_css_class("de-preview-frame");
    // DrawingArea 300×188 (naturalny rozmiar z content_width/height);
    // Pixbuf labwc do komórki współdzielonej z callbackiem rysowania
    // (refresh_de_preview podmienia ją przy zmianie radia).
    *state.de_preview_pixbuf.borrow_mut() = decode_pixbuf(PREVIEW_LABWC);
    let image = drawing_with_pixbuf_cell(Rc::clone(&state.de_preview_pixbuf), 300, 188);
    image.set_halign(gtk4::Align::Start);
    *state.de_preview_image.borrow_mut() = Some(image.clone());
    preview_frame.append(&image);
    preview_box.append(&preview_frame);
    let de_desc_label = Label::builder()
        .label(t(Lang::Pl, "de_desc_labwc"))
        .halign(gtk4::Align::Start)
        .wrap(true)
        .wrap_mode(gtk4::pango::WrapMode::WordChar)
        // Limit naturalnej szerokości opisu (~42 znaki ≈ szerokość
        // panelu podglądu), inaczej długa linia opisu wypycha układ
        // DE poza kolumnę główną przy 1280×800.
        .max_width_chars(42)
        .build();
    *state.de_preview_label.borrow_mut() = Some(de_desc_label.clone());
    preview_box.append(&de_desc_label);
    de_box.append(&preview_box);
    state.refresh_de_preview();
    state.refresh_login_options();
    stack.add_named(&de_box, Some("de"));

    // --- ekran: Użytkownik (formularz GtkGrid + walidacja na żywo) ---
    // GtkPasswordEntry w GTK4 nie ma set_visibility (widocznością steruje
    // tylko wbudowana ikonka oka), więc pola haseł to GtkEntry z
    // input_purpose Password i visibility=false, a przycisk
    // pokaż/ukryj woła set_visibility jak w specyfikacji zadania.
    let user_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(10)
        .build();
    let grid = gtk4::Grid::builder()
        .column_spacing(12)
        .row_spacing(10)
        .build();

    let fullname_label = make_field_label(&state, "user_fullname");
    grid.attach(&fullname_label, 0, 0, 1, 1);
    let fullname_entry = gtk4::Entry::builder().hexpand(true).build();
    {
        let st = Rc::clone(&state);
        fullname_entry.connect_changed(move |entry| {
            *st.user_fullname_val.borrow_mut() = entry.text().to_string();
            st.validate_user();
        });
    }
    grid.attach(&fullname_entry, 1, 0, 1, 1);

    let login_label = make_field_label(&state, "user_login");
    grid.attach(&login_label, 0, 1, 1, 1);
    let login_entry = gtk4::Entry::builder().hexpand(true).build();
    {
        let st = Rc::clone(&state);
        login_entry.connect_changed(move |entry| {
            *st.user_login_val.borrow_mut() = entry.text().to_string();
            st.validate_user();
        });
    }
    grid.attach(&login_entry, 1, 1, 1, 1);

    let password_label = make_field_label(&state, "user_password");
    grid.attach(&password_label, 0, 2, 1, 1);
    let password_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(6)
        .build();
    let password_entry = gtk4::Entry::builder()
        .visibility(false)
        .input_purpose(gtk4::InputPurpose::Password)
        .hexpand(true)
        .build();
    {
        let st = Rc::clone(&state);
        password_entry.connect_changed(move |entry| {
            *st.user_password_val.borrow_mut() = entry.text().to_string();
            st.validate_user();
        });
    }
    *state.user_password_entry.borrow_mut() = Some(password_entry.clone());
    password_box.append(&password_entry);
    let show_button = Button::with_label(t(Lang::Pl, "user_show_password"));
    {
        let st = Rc::clone(&state);
        show_button.connect_clicked(move |btn| {
            let visible = !st.password_visible.get();
            st.password_visible.set(visible);
            if let Some(entry) = st.user_password_entry.borrow().clone() {
                entry.set_visibility(visible);
            }
            if let Some(entry) = st.user_password_repeat_entry.borrow().clone() {
                entry.set_visibility(visible);
            }
            let key = if visible {
                "user_hide_password"
            } else {
                "user_show_password"
            };
            btn.set_label(t(st.lang.get(), key));
        });
    }
    *state.show_password_button.borrow_mut() = Some(show_button.clone());
    password_box.append(&show_button);
    grid.attach(&password_box, 1, 2, 1, 1);

    let repeat_label = make_field_label(&state, "user_password_repeat");
    grid.attach(&repeat_label, 0, 3, 1, 1);
    let repeat_entry = gtk4::Entry::builder()
        .visibility(false)
        .input_purpose(gtk4::InputPurpose::Password)
        .hexpand(true)
        .build();
    {
        let st = Rc::clone(&state);
        repeat_entry.connect_changed(move |entry| {
            *st.user_password_repeat_val.borrow_mut() = entry.text().to_string();
            st.validate_user();
        });
    }
    *state.user_password_repeat_entry.borrow_mut() = Some(repeat_entry.clone());
    grid.attach(&repeat_entry, 1, 3, 1, 1);

    let separate_check = CheckButton::builder()
        .label(t(Lang::Pl, "user_separate_root"))
        .active(false)
        .halign(gtk4::Align::Start)
        .build();
    state
        .checks
        .borrow_mut()
        .push((separate_check.clone(), "user_separate_root"));
    {
        let st = Rc::clone(&state);
        separate_check.connect_toggled(move |btn| {
            let active = btn.is_active();
            st.separate_root.set(active);
            if let Some(entry) = st.root_password_entry.borrow().clone() {
                entry.set_sensitive(active);
            }
            if let Some(label) = st.root_password_label.borrow().clone() {
                label.set_sensitive(active);
            }
            st.validate_user();
        });
    }
    grid.attach(&separate_check, 0, 4, 2, 1);

    let root_label = make_field_label(&state, "user_root_password");
    root_label.set_sensitive(false);
    grid.attach(&root_label, 0, 5, 1, 1);
    *state.root_password_label.borrow_mut() = Some(root_label);
    let root_entry = gtk4::Entry::builder()
        .visibility(false)
        .input_purpose(gtk4::InputPurpose::Password)
        .hexpand(true)
        .sensitive(false)
        .build();
    {
        let st = Rc::clone(&state);
        root_entry.connect_changed(move |entry| {
            *st.user_root_password_val.borrow_mut() = entry.text().to_string();
            st.validate_user();
        });
    }
    *state.root_password_entry.borrow_mut() = Some(root_entry.clone());
    grid.attach(&root_entry, 1, 5, 1, 1);

    let validation_label = Label::builder()
        .halign(gtk4::Align::Start)
        .wrap(true)
        .max_width_chars(85)
        .build();
    *state.user_validation_label.borrow_mut() = Some(validation_label.clone());
    grid.attach(&validation_label, 0, 6, 2, 1);
    state.validate_user();

    user_box.append(&grid);
    stack.add_named(&user_box, Some("user"));

    // --- ekran: Podsumowanie (zbudowane w go_to z zebranych wyborów) ---
    let summary_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(10)
        .build();
    let summary_label_widget = Label::builder()
        .halign(gtk4::Align::Start)
        .valign(gtk4::Align::Start)
        .wrap(true)
        .max_width_chars(85)
        .build();
    summary_label_widget.set_selectable(true);
    *state.summary_label.borrow_mut() = Some(summary_label_widget.clone());
    summary_box.append(&summary_label_widget);

    let bootloader_title = make_translated_label(&state, "summary_bootloader_title");
    bootloader_title.add_css_class("panel-title");
    bootloader_title.set_margin_top(8);
    summary_box.append(&bootloader_title);
    let bootloader_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(6)
        .build();
    let grub_radio = CheckButton::builder()
        .label(t(Lang::Pl, "bootloader_grub"))
        .active(true)
        .halign(gtk4::Align::Start)
        .build();
    state
        .radios
        .borrow_mut()
        .push((grub_radio.clone(), "bootloader_grub"));
    {
        let st = Rc::clone(&state);
        grub_radio.connect_toggled(move |btn| {
            if btn.is_active() {
                *st.selected_bootloader.borrow_mut() = "GRUB".to_string();
                st.refresh_install_labels();
            }
        });
    }
    bootloader_box.append(&grub_radio);
    let triboot_radio = CheckButton::builder()
        .label(t(Lang::Pl, "bootloader_triboot"))
        .halign(gtk4::Align::Start)
        .build();
    triboot_radio.set_group(Some(&grub_radio));
    state
        .radios
        .borrow_mut()
        .push((triboot_radio.clone(), "bootloader_triboot"));
    {
        let st = Rc::clone(&state);
        triboot_radio.connect_toggled(move |btn| {
            if btn.is_active() {
                *st.selected_bootloader.borrow_mut() = "Triboot".to_string();
                st.refresh_install_labels();
            }
        });
    }
    bootloader_box.append(&triboot_radio);
    summary_box.append(&bootloader_box);

    // Checkbox tylko informacyjny (świadomość wymazania) — Dalej z
    // podsumowania zostaje zawsze aktywny (decyzja zadania).
    let confirm_check = CheckButton::builder()
        .label(t(Lang::Pl, "summary_confirm_none"))
        .active(false)
        .halign(gtk4::Align::Start)
        .build();
    *state.confirm_erase_check.borrow_mut() = Some(confirm_check.clone());
    summary_box.append(&confirm_check);
    let summary_warning = Label::builder()
        .halign(gtk4::Align::Start)
        .wrap(true)
        .max_width_chars(85)
        .visible(false)
        .build();
    summary_warning.add_css_class("warn-text");
    *state.summary_warning.borrow_mut() = Some(summary_warning.clone());
    summary_box.append(&summary_warning);
    stack.add_named(&summary_box, Some("summary"));

    // --- ekran: Instalacja (prawdziwy backend 12b: kroki + pasek + log) ---
    // Zdarzenia backendu (installer_backend::InstallEvent) aktualizują kroki,
    // pasek i log; przy błędzie pokazujemy komunikat + wskazówkę tty2.
    let install_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(8)
        .build();
    for _ in 0..7 {
        let step_label = Label::builder()
            .label("")
            .halign(gtk4::Align::Start)
            .wrap(true)
            .build();
        state
            .install_step_labels
            .borrow_mut()
            .push(step_label.clone());
        install_box.append(&step_label);
    }
    let install_progress = gtk4::ProgressBar::builder().show_text(true).build();
    install_progress.add_css_class("install-progress");
    *state.install_progress.borrow_mut() = Some(install_progress.clone());
    install_box.append(&install_progress);
    let install_status = Label::builder()
        .halign(gtk4::Align::Start)
        .wrap(true)
        .build();
    *state.install_status_label.borrow_mut() = Some(install_status.clone());
    install_box.append(&install_status);
    let install_error = Label::builder()
        .halign(gtk4::Align::Start)
        .wrap(true)
        .max_width_chars(85)
        .visible(false)
        .build();
    install_error.add_css_class("error-text");
    *state.install_error_label.borrow_mut() = Some(install_error.clone());
    install_box.append(&install_error);
    let install_log_title = make_translated_label(&state, "log_install_title");
    install_log_title.add_css_class("panel-title");
    install_log_title.set_margin_top(8);
    install_box.append(&install_log_title);
    // Trzeci panel logu w stanie = LOG_INSTALL (indeks 2).
    install_box.append(&make_log_panel(&state, 130));
    // Przycisk restartu pojawia się dopiero po udanej instalacji (backend
    // odmontował cel; reboot nigdy w połowie kroków).
    let reboot_button = Button::with_label(t(Lang::Pl, "install_reboot"));
    reboot_button.add_css_class("suggested-action");
    reboot_button.set_visible(false);
    {
        let st = Rc::clone(&state);
        reboot_button.connect_clicked(move |_| {
            st.write_log(LOG_INSTALL, "Restart komputera…");
            if let Err(error) = reboot::request_reboot() {
                st.write_log(LOG_INSTALL, &format!("Błąd restartu: {error}"));
            }
        });
    }
    *state.install_reboot_button.borrow_mut() = Some(reboot_button.clone());
    install_box.append(&reboot_button);
    state.refresh_install_labels();
    stack.add_named(&install_box, Some("install"));
    // TWARDY CAP szerokości stosu: GtkScrolledWindow z wyłączonym
    // poziomym scrollbar/policy i propagate_natural_width=false —
    // viewport przycina alokację stacka do szerokości kolumny
    // głównej niezależnie od tego, co strony raportują jako
    // naturalną szerokość (w gościu Cage alokacje rosły do ~2300 px
    // mimo nat stacka ~758 px i prawa część była ucinana).
    // Pionowo: Automatic (długie strony przewijają się w viewport).
    // `state.stack` nadal trzyma stack — go_to działa jak dotychczas.
    let stack_scroll = gtk4::ScrolledWindow::builder()
        .propagate_natural_width(false)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vscrollbar_policy(gtk4::PolicyType::Automatic)
        // Startowo nisko (okno może się zwęzić); apply_layout_for_width
        // podnosi do 680, gdy kolumna główna ma miejsce.
        .min_content_width(420)
        .hexpand(true)
        .build();
    stack_scroll.set_vexpand(true);
    stack_scroll.set_child(Some(&stack));
    *state.stack_scroll.borrow_mut() = Some(stack_scroll.clone());
    main_box.append(&stack_scroll);

    // --- pasek postępu (zielony, ułamek (page+1)/liczba stron) ---
    let progress = gtk4::ProgressBar::builder().build();
    progress.add_css_class("install-progress");
    progress.set_fraction(1.0 / PAGES.len() as f64);
    progress.set_show_text(false);
    *state.progress.borrow_mut() = Some(progress.clone());
    main_box.append(&progress);

    // --- pasek przycisków: Pomoc / Przerwij ... Wstecz / Dalej ---
    let nav = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(12)
        .halign(gtk4::Align::Fill)
        .build();
    *state.nav.borrow_mut() = Some(nav.clone());

    let help = Button::with_label(t(Lang::Pl, "help"));
    {
        let st = Rc::clone(&state);
        let win = window.clone();
        help.connect_clicked(move |_| {
            let lang = st.lang.get();
            let dialog = gtk4::AlertDialog::builder()
                .message(t(lang, "help"))
                .detail(t(lang, "help_text"))
                .buttons(["OK"])
                .default_button(0)
                .build();
            dialog.show(Some(&win));
        });
    }
    nav.append(&help);

    let abort = Button::with_label(t(Lang::Pl, "abort"));
    {
        let st = Rc::clone(&state);
        let app2 = app.clone();
        abort.connect_clicked(move |_| st.request_abort(&app2));
    }
    nav.append(&abort);

    // Rozpychacz: Wstecz/Dalej lądują po prawej stronie paska.
    let spacer = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .hexpand(true)
        .build();
    nav.append(&spacer);

    let back = Button::with_label(t(Lang::Pl, "back"));
    back.set_sensitive(false);
    {
        let st = Rc::clone(&state);
        back.connect_clicked(move |_| {
            let p = st.page.get();
            if p > 0 {
                st.go_to(p - 1);
            }
        });
    }
    nav.append(&back);

    let next = Button::with_label(t(Lang::Pl, "next"));
    next.add_css_class("suggested-action");
    {
        let st = Rc::clone(&state);
        next.connect_clicked(move |_| {
            let p = st.page.get();
            let needs_erase_confirm = p == 2
                && st.selected_disk.borrow().is_some()
                && st.partition_mode.borrow().as_str() == "erase"
                && !st.erase_is_confirmed();
            if needs_erase_confirm {
                // Ekran dysku: modalne potwierdzenie wymazania przed
                // przejściem dalej (spec 5; powtarzane na Podsumowaniu).
                st.confirm_erase_then(3);
            } else if p == 6 {
                // Podsumowanie → potwierdzenie wymazania i start instalacji.
                st.confirm_and_install();
            } else if p + 1 < PAGES.len() {
                st.go_to(p + 1);
            }
        });
    }
    nav.append(&next);

    state.buttons.borrow_mut().push((help.clone(), "help"));
    state.buttons.borrow_mut().push((abort.clone(), "abort"));
    state.buttons.borrow_mut().push((back.clone(), "back"));
    state.buttons.borrow_mut().push((next.clone(), "next"));
    *state.back_button.borrow_mut() = Some(back);
    *state.next_button.borrow_mut() = Some(next);
    main_box.append(&nav);

    // Powód blokady „Dalej” pod przyciskami (pusty = brak blokady).
    let next_hint = Label::builder()
        .halign(gtk4::Align::End)
        .wrap(true)
        .max_width_chars(85)
        .visible(false)
        .build();
    next_hint.add_css_class("warn-text");
    next_hint.add_css_class("hint-text");
    *state.next_hint.borrow_mut() = Some(next_hint.clone());
    main_box.append(&next_hint);

    root.append(&sidebar);
    root.append(&main_box);

    // Responsywność: reagujemy na szerokość okna (GTK4 nie ma sygnału
    // size-allocate, więc lekki poll 4×/s; tylko porównanie progu).
    {
        let st = Rc::clone(&state);
        let root_for_size = root.clone();
        glib::timeout_add_local(Duration::from_millis(250), move || {
            st.apply_layout_for_width(root_for_size.width());
            glib::ControlFlow::Continue
        });
    }

    // Stan początkowy: ekran powitalny (strona 0), wszystko jak po `go_to(0)`
    // — tytuł ukryty, kroki sidebara przygaszone, Wstecz wyłączony.
    state.go_to(0);

    window.set_child(Some(&root));
    window.present();

    // Kiosk na pierwszym monitorze: fullscreen_on_monitor bierze geometrię
    // KONKRETNEGO wyjścia zamiast sumy wszystkich heads (drugi monitor
    // wirtualny w QEMU rozciągał okno i ucinał treść). Bez monitorów
    // (headless/self-test) zostaje zwykłe okno.
    if !self_test {
        if let Some(display) = gtk4::gdk::Display::default() {
            if let Some(monitor) = display
                .monitors()
                .item(0)
                .and_then(|object| object.downcast::<gtk4::gdk::Monitor>().ok())
            {
                window.fullscreen_on_monitor(&monitor);
            }
        }
    }

    // Tryb --self-test: po zmapowaniu okna zmierz alokacje wszystkich
    // ekranów (1280×800, 1024×600, 800×600) i zakończ z kodem błędu,
    // gdy coś przekracza granice okna. Bez interakcji użytkownika.
    if self_test {
        let st = Rc::clone(&state);
        let win = window.clone();
        glib::idle_add_local_once(move || {
            let code = self_test::run(&st, &win, hold_seconds);
            std::process::exit(code);
        });
    }
}

/// Opcje backendu CLI (`fe-installer --install-to …`, bez GUI).
struct CliOptions {
    install_to: PathBuf,
    bootloader: Bootloader,
    login: String,
    password: String,
    root_password: Option<String>,
    hostname: String,
    locale: String,
    keymap: String,
    timezone: String,
    desktop: String,
    login_mode: LoginMode,
    additional_packages: Vec<String>,
    source_squashfs: PathBuf,
    mountpoint: PathBuf,
    log_path: Option<PathBuf>,
    triboot_efi: PathBuf,
    reboot: bool,
    yes: bool,
}

fn print_cli_help() {
    // String + jeden zapis: brak paniki przy zamkniętej rurze (`| head`).
    let text = format!(
        "FE Installer {}\n\
         Użycie: fe-installer --install-to <dysk|obraz> [opcje]\n\
         albo:   fe-installer --self-test [--self-test-hold <sekundy>]\n\
         Bez --install-to startuje GUI (GTK4).\n\
         \n\
         Opcje:\n\
           --self-test              sprawdź układ UI (alokacje ekranów) bez instalacji\n\
           --self-test-hold <sek>   po teście trzymaj okno na ekranie (zrzut)\n\
           --install-to <ścieżka>   dysk (np. /dev/vdb) albo obraz-plik (tryb testowy)\n\
           --bootloader <grub|triboot>  (domyślnie grub)\n\
           --user <login>          (domyślnie fern)\n\
           --password <hasło>      hasło użytkownika (puste dozwolone)\n\
           --root-password <hasło> osobne hasło roota (domyślnie konto zablokowane)\n\
           --hostname <nazwa>      (domyślnie fern-linux)\n\
           --locale <locale>       (domyślnie z LANG albo en_US.UTF-8)\n\
           --keymap <mapa>         (domyślnie us)\n\
           --timezone <strefa>     (domyślnie UTC)\n\
           --desktop <profil>      labwc|terminal|gnome|kde|xfce|cinnamon|hyprland|niri\n\
           --login <tryb>          autologin|prompt|sddm|gdm|lightdm (domyślnie autologin)\n\
           --packages \"a,b\"       dodatkowe programy (np. \"firefox,git\")\n\
           --source-squashfs <plik>  (domyślnie {LIVE_SQUASHFS})\n\
           --mountpoint <katalog>  (domyślnie /mnt/fe)\n\
           --log <plik>            (domyślnie {LIVE_LOG})\n\
           --triboot-efi <plik>    (domyślnie {TRIBOOT_EFI})\n\
           --reboot                zrestartuj po udanej instalacji\n\
           --yes                   potwierdź wymazanie prawdziwego dysku\n\
           -h, --help              ta pomoc",
        env!("CARGO_PKG_VERSION")
    );
    use std::io::Write;
    let _ = write!(std::io::stdout(), "{text}");
}

fn parse_cli(args: &[String]) -> std::result::Result<CliOptions, String> {
    let mut install_to: Option<PathBuf> = None;
    let mut options = CliOptions {
        install_to: PathBuf::new(),
        bootloader: Bootloader::Grub,
        login: "fern".to_string(),
        password: String::new(),
        root_password: None,
        hostname: "fern-linux".to_string(),
        locale: std::env::var("LANG").unwrap_or_else(|_| "en_US.UTF-8".to_string()),
        keymap: "us".to_string(),
        timezone: "UTC".to_string(),
        desktop: "labwc".to_string(),
        login_mode: LoginMode::Autologin,
        additional_packages: Vec::new(),
        source_squashfs: PathBuf::from(LIVE_SQUASHFS),
        mountpoint: PathBuf::from("/mnt/fe"),
        log_path: None,
        triboot_efi: PathBuf::from(TRIBOOT_EFI),
        reboot: false,
        yes: false,
    };
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let mut value = |name: &str| {
            iter.next()
                .cloned()
                .ok_or_else(|| format!("{name}: brak wartości"))
        };
        match arg.as_str() {
            "--install-to" => install_to = Some(PathBuf::from(value("--install-to")?)),
            "--bootloader" => {
                options.bootloader = match value("--bootloader")?.as_str() {
                    "grub" | "GRUB" => Bootloader::Grub,
                    "triboot" | "Triboot" => Bootloader::Triboot,
                    other => return Err(format!("--bootloader: nieznana wartość {other}")),
                }
            }
            "--user" => options.login = value("--user")?,
            "--password" => options.password = value("--password")?,
            "--root-password" => options.root_password = Some(value("--root-password")?),
            "--hostname" => options.hostname = value("--hostname")?,
            "--locale" => options.locale = value("--locale")?,
            "--keymap" => options.keymap = value("--keymap")?,
            "--timezone" => options.timezone = value("--timezone")?,
            "--desktop" => options.desktop = value("--desktop")?,
            "--login" => {
                let raw = value("--login")?;
                options.login_mode = LoginMode::parse(&raw).ok_or_else(|| {
                    format!("--login: nieznana wartość {raw} (autologin|prompt|sddm|gdm|lightdm)")
                })?;
            }
            "--packages" => {
                options.additional_packages =
                    installer_backend::parse_package_list(&value("--packages")?)?;
            }
            "--source-squashfs" => {
                options.source_squashfs = PathBuf::from(value("--source-squashfs")?)
            }
            "--mountpoint" => options.mountpoint = PathBuf::from(value("--mountpoint")?),
            "--log" => options.log_path = Some(PathBuf::from(value("--log")?)),
            "--triboot-efi" => options.triboot_efi = PathBuf::from(value("--triboot-efi")?),
            "--reboot" => options.reboot = true,
            "--yes" => options.yes = true,
            "-h" | "--help" => {
                print_cli_help();
                std::process::exit(0);
            }
            other => return Err(format!("nieznany argument {other} (użyj --help)")),
        }
    }
    options.install_to =
        install_to.ok_or_else(|| "--install-to: brak wartości (użyj --help)".to_string())?;
    Ok(options)
}

/// Uruchomienie backendu w trybie CLI (bez GUI). Zwraca kod wyjścia.
fn run_cli(args: &[String]) -> i32 {
    let options = match parse_cli(args) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("fe-installer: {error}");
            return 2;
        }
    };
    let test_mode = std::fs::symlink_metadata(&options.install_to)
        .map(|meta| meta.is_file())
        .unwrap_or(false);
    if !test_mode && !options.yes {
        eprintln!(
            "fe-installer: {} to prawdziwy dysk — podaj --yes, aby potwierdzić wymazanie",
            options.install_to.display()
        );
        return 2;
    }
    let plan = InstallPlan {
        target_disk: options.install_to,
        bootloader: options.bootloader,
        user: UserPlan {
            login: options.login,
            fullname: String::new(),
            password: options.password,
            root_password: options.root_password,
        },
        hostname: options.hostname,
        locale: options.locale,
        keymap: options.keymap,
        timezone: options.timezone,
        desktop: options.desktop.clone(),
        packages: desktop_packages(&options.desktop),
        login: options.login_mode,
        additional_packages: options.additional_packages,
        source_squashfs: options.source_squashfs,
        mountpoint: options.mountpoint,
        log_path: options.log_path.unwrap_or_else(|| PathBuf::from(LIVE_LOG)),
        triboot_efi_source: options.triboot_efi,
        test_mode,
        reboot_after: options.reboot,
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let ctx =
        installer_backend::Ctx::new(None, cancel, Some(plan.log_path.clone()), true, test_mode);
    match installer_backend::run_install(&plan, &ctx) {
        Ok(()) => 0,
        Err(error) => {
            ctx.log(&format!("BŁĄD: {error}"));
            1
        }
    }
}

fn main() -> glib::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let self_test = args.iter().any(|arg| arg == "--self-test");
    if args.iter().any(|arg| arg == "--install-to") {
        if self_test {
            eprintln!("fe-installer: --install-to i --self-test wykluczają się");
            std::process::exit(2);
        }
        std::process::exit(run_cli(&args));
    }
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        print_cli_help();
        std::process::exit(0);
    }
    let mut hold_seconds = 0u64;
    if self_test {
        // Wymagane środowisko graficzne (GTK4) — czytelny błąd zamiast
        // surowego komunikatu GDK. Jawnie wskazane środowisko (DISPLAY,
        // WAYLAND_DISPLAY, GDK_BACKEND) zostawiamy GTK do sprawdzenia.
        let display_env = std::env::var_os("WAYLAND_DISPLAY").is_some()
            || std::env::var_os("DISPLAY").is_some()
            || std::env::var_os("GDK_BACKEND").is_some();
        if gtk4::gdk::Display::default().is_none() && !display_env {
            eprintln!(
                "fe-installer: --self-test wymaga środowiska graficznego \
                 (Wayland/X11); brak DISPLAY/WAYLAND_DISPLAY"
            );
            std::process::exit(2);
        }
        let mut iter = args.iter();
        while let Some(arg) = iter.next() {
            if arg == "--self-test-hold" {
                hold_seconds = iter
                    .next()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(0);
            }
        }
    }
    let app = Application::builder()
        .application_id("linux.fern.FeInstaller")
        .build();
    app.connect_activate(move |app| build_ui(app, self_test, hold_seconds));
    // GTK odrzuca nieznane opcje, więc do `app.run` przekazujemy argv
    // bez naszych flag --self-test / --self-test-hold.
    let mut gtk_args = vec![std::env::args()
        .next()
        .unwrap_or_else(|| "fe-installer".to_string())];
    let mut skip_value = false;
    for arg in &args {
        if skip_value {
            skip_value = false;
            continue;
        }
        match arg.as_str() {
            "--self-test" => {}
            "--self-test-hold" => skip_value = true,
            _ => gtk_args.push(arg.clone()),
        }
    }
    app.run_with_args(&gtk_args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rozmiar_lsblk_w_bajtach() {
        assert_eq!(parse_lsblk_size("512G"), Some(512 * 1024 * 1024 * 1024));
        assert_eq!(parse_lsblk_size("4K"), Some(4 * 1024));
        assert_eq!(
            parse_lsblk_size("1.4M"),
            Some((1.4 * 1024.0 * 1024.0) as u64)
        );
        assert_eq!(parse_lsblk_size("0B"), Some(0));
        assert_eq!(parse_lsblk_size(""), None);
        assert_eq!(parse_lsblk_size("abc"), None);
    }

    #[test]
    fn floppy_i_pusty_rozmiar_odsiwane() {
        assert!(!is_installable_disk("fd0", "4K"));
        assert!(!is_installable_disk("sda", "0B"));
        assert!(is_installable_disk("sda", "20G"));
        assert!(is_installable_disk("nvme0n1", "512G"));
        // Nieznany format rozmiaru nie ukrywa prawdziwego dysku.
        assert!(is_installable_disk("vdb", "??"));
    }

    #[test]
    fn connectivity_limited_portal_jest_ok() {
        assert!(connectivity_ok("full"));
        assert!(connectivity_ok("portal"));
        assert!(connectivity_ok("limited"));
        assert!(!connectivity_ok("none"));
        assert!(!connectivity_ok(""));
    }

    #[test]
    fn cli_login_and_packages() {
        let args: Vec<String> = [
            "--install-to",
            "/dev/vdb",
            "--desktop",
            "kde",
            "--login",
            "sddm",
            "--packages",
            "firefox, git,firefox",
        ]
        .iter()
        .map(|value| value.to_string())
        .collect();
        let options = parse_cli(&args).unwrap();
        assert_eq!(options.login_mode, LoginMode::Sddm);
        assert_eq!(options.additional_packages, vec!["firefox", "git"]);
    }

    #[test]
    fn cli_rejects_bad_login_and_package() {
        let args: Vec<String> = ["--install-to", "/dev/vdb", "--login", "root"]
            .iter()
            .map(|value| value.to_string())
            .collect();
        assert!(parse_cli(&args).is_err());
        let args: Vec<String> = ["--install-to", "/dev/vdb", "--packages", "zły pakiet"]
            .iter()
            .map(|value| value.to_string())
            .collect();
        assert!(parse_cli(&args).is_err());
    }

    #[test]
    fn login_summary_matches_mode() {
        assert!(login_summary_text(Lang::Pl, "labwc", LoginMode::Autologin).contains("Autologin"));
        assert!(login_summary_text(Lang::Pl, "kde", LoginMode::Sddm).contains("SDDM"));
        assert!(login_summary_text(Lang::Pl, "terminal", LoginMode::Autologin).contains("getty"));
    }
}
