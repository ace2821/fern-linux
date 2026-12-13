//! FE Installer — własny instalator Fern Linux (etap 12).
//!
//! Startuje od razu po boocie ISO, na cały ekran (kompozytor Cage,
//! bez pulpitu). Ekrany: język → sieć → dysk → użytkownik → DE/WM →
//! podsumowanie. Ten plik to szkielet nawigacji i pierwszego ekranu
//! sieci (nmcli); partycje, kopiowanie systemu i instalacja DE
//! dokładane są w kolejnych podetapach (patrz docs/fe-installer-*.
//! md — specyfikacja UI i architektury).

use gtk4::prelude::*;
use gtk4::{glib, Application, ApplicationWindow, Button, Label};
use std::cell::{Cell, RefCell};
use std::process::Command;
use std::rc::Rc;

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
}

///(Tłumaczenia minimalne na potrzeby szkieletu; pełny zestaw tekstów
/// dokładamy ze specyfikacją UI. Klucze: tytuł, przyciski, nagłówki.)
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
        (_, "network_title") => match lang {
            Lang::Pl => "Konfiguracja sieci",
            Lang::En => "Network configuration",
            Lang::De => "Netzwerkkonfiguration",
            Lang::Es => "Configuración de red",
            Lang::Ru => "Настройка сети",
            Lang::Tr => "Ağ yapılandırması",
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
            Lang::Pl => "Wybór dysku",
            Lang::En => "Disk selection",
            Lang::De => "Datenträgerauswahl",
            Lang::Es => "Selección de disco",
            Lang::Ru => "Выбор диска",
            Lang::Tr => "Disk seçimi",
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
            Lang::Pl => "Środowisko graficzne",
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
        _ => "",
    }
}

/// Kolejność ekranów (decyduje właściciel: język, potem SIEĆ).
const PAGES: [&str; 6] = ["language", "network", "disk", "user", "de", "summary"];

/// Stan aplikacji trzymany wspólnie przez callbacki GTK (Rc — jeden wątek GUI).
struct AppState {
    lang: Cell<Lang>,
    page: Cell<usize>,
    labels: RefCell<Vec<(Label, &'static str)>>,
    buttons: RefCell<Vec<(Button, &'static str)>>,
}

impl AppState {
    /// Przerysowanie wszystkich tekstów po zmianie języka.
    fn retranslate(&self) {
        let lang = self.lang.get();
        for (label, key) in self.labels.borrow().iter() {
            label.set_text(t(lang, key));
        }
        for (button, key) in self.buttons.borrow().iter() {
            button.set_label(t(lang, key));
        }
    }
}

/// Lista urządzeń sieciowych z NetworkManagera (nmcli), prosto jako tekst.
/// Sieć nie jest wymagana do przejścia dalej (offline = tylko bez dodatkowych DE).
fn network_report() -> String {
    let mut out = String::new();
    let devices = Command::new("nmcli")
        .args([
            "-t",
            "-f",
            "TYPE,DEVICE,STATE,CONNECTION",
            "device",
            "status",
        ])
        .output();
    match devices {
        Ok(o) if o.status.success() => {
            out.push_str(&String::from_utf8_lossy(&o.stdout));
        }
        _ => out.push_str("nmcli: brak danych\n"),
    }
    let wifi = Command::new("nmcli")
        .args(["-t", "-f", "SSID,SIGNAL", "dev", "wifi", "list"])
        .output();
    if let Ok(o) = wifi {
        if o.status.success() {
            out.push_str("--- WiFi ---\n");
            out.push_str(&String::from_utf8_lossy(&o.stdout));
        }
    }
    out
}

fn build_ui(app: &Application) {
    let state = Rc::new(AppState {
        lang: Cell::new(Lang::Pl),
        page: Cell::new(0),
        labels: RefCell::new(Vec::new()),
        buttons: RefCell::new(Vec::new()),
    });

    let window = ApplicationWindow::builder()
        .application(app)
        .title("FE Installer")
        .default_width(1024)
        .default_height(700)
        .build();
    // Pod Cage kompozytor i tak daje jeden zmaksymalizowany klient;
    // kluczowe jest wyłączenie dekoracji GTK (CSD), fullscreen dla pewności.
    window.set_decorated(false);
    window.fullscreen();

    let root = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(12)
        .margin_top(24)
        .margin_bottom(24)
        .margin_start(24)
        .margin_end(24)
        .build();

    let stack = gtk4::Stack::builder()
        .transition_type(gtk4::StackTransitionType::SlideLeftRight)
        .build();

    // --- ekran: język ---
    let lang_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(10)
        .halign(gtk4::Align::Center)
        .build();
    let lang_title = Label::builder()
        .label(t(Lang::Pl, "language_title"))
        .build();
    lang_title.add_css_class("title-1");
    lang_box.append(&lang_title);
    state
        .labels
        .borrow_mut()
        .push((lang_title, "language_title"));
    for lang in Lang::ALL {
        let btn = Button::with_label(lang.label());
        let st = Rc::clone(&state);
        let stack2 = stack.clone();
        btn.connect_clicked(move |_| {
            st.lang.set(lang);
            st.retranslate();
            st.page.set(1);
            stack2.set_visible_child_name(PAGES[st.page.get()]);
        });
        lang_box.append(&btn);
    }
    stack.add_named(&lang_box, Some("language"));

    // --- ekran: sieć (drugi krok — decyzja właściciela) ---
    let net_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(10)
        .build();
    let net_title = make_title(&state, "network_title");
    net_box.append(&net_title);
    let net_label = Label::builder()
        .label(network_report())
        .halign(gtk4::Align::Start)
        .build();
    net_label.set_selectable(true);
    net_box.append(&net_label);
    let refresh = Button::with_label(t(Lang::Pl, "refresh"));
    {
        let lbl = net_label.clone();
        refresh.connect_clicked(move |_| lbl.set_text(&network_report()));
    }
    net_box.append(&refresh);
    state
        .buttons
        .borrow_mut()
        .push((refresh.clone(), "refresh"));
    stack.add_named(&net_box, Some("network"));

    // --- ekrany szkletowe: dysk / użytkownik / DE / podsumowanie ---
    for (page, key) in [
        ("disk", "disk_title"),
        ("user", "user_title"),
        ("de", "de_title"),
        ("summary", "summary_title"),
    ] {
        let b = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(10)
            .build();
        b.append(&make_title(&state, key));
        stack.add_named(&b, Some(page));
    }

    root.append(&stack);

    // --- pasek nawigacji: Wstecz / Dalej ---
    let nav = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(12)
        .halign(gtk4::Align::End)
        .build();
    let back = Button::with_label(t(Lang::Pl, "back"));
    let next = Button::with_label(t(Lang::Pl, "next"));
    {
        let st = Rc::clone(&state);
        let stack2 = stack.clone();
        back.connect_clicked(move |_| {
            let p = st.page.get();
            if p > 0 {
                st.page.set(p - 1);
                stack2.set_visible_child_name(PAGES[st.page.get()]);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let stack2 = stack.clone();
        next.connect_clicked(move |_| {
            let p = st.page.get();
            if p + 1 < PAGES.len() {
                st.page.set(p + 1);
                stack2.set_visible_child_name(PAGES[st.page.get()]);
            }
        });
    }
    state.buttons.borrow_mut().push((back.clone(), "back"));
    state.buttons.borrow_mut().push((next.clone(), "next"));
    nav.append(&back);
    nav.append(&next);
    root.append(&nav);

    window.set_child(Some(&root));
    window.present();
}

fn make_title(state: &Rc<AppState>, key: &'static str) -> Label {
    let label = Label::builder()
        .label(t(state.lang.get(), key))
        .halign(gtk4::Align::Start)
        .build();
    label.add_css_class("title-2");
    state.labels.borrow_mut().push((label.clone(), key));
    label
}

fn main() -> glib::ExitCode {
    let app = Application::builder()
        .application_id("linux.fern.FeInstaller")
        .build();
    app.connect_activate(build_ui);
    app.run()
}
