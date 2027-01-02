//! GUI setupu pierwszego bootu (GTK4) nad logiką z `main.rs`.
//!
//! Wygląd jak stary instalator: okno na pełny ekran bez dekoracji, na
//! przyciemnionej tapecie wyśrodkowana karta 4:3 (maks. 960×720) z paskiem
//! postępu u góry i kreatorem kroków: Konto → Logowanie → Pakiety →
//! Aktualizacja → Gotowe. Motyw (biały domyślnie / czarny) czytamy ze
//! wspólnego `~/.config/fern/settings.conf` (klucz `theme`), tak jak
//! fern-settings i fern-panel.

use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use crate::{LoginChoice, SetupPlan, MARKER_PATH};

/// Maksymalny rozmiar karty kreatora (format 4:3).
const MAX_CARD_W: i32 = 960;
const MAX_CARD_H: i32 = 720;
/// Nazwy kroków kreatora (nazwy stron `GtkStack`).
const STEP_NAMES: [&str; 5] = ["konto", "logowanie", "pakiety", "aktualizacja", "gotowe"];
/// Tytuły kroków (pasek postępu i podsumowanie).
const STEP_TITLES: [&str; 5] = ["Konto", "Logowanie", "Pakiety", "Aktualizacja", "Gotowe"];
/// Ile wyników wyszukiwania pokazujemy na liście (resztę dopisujemy notą).
const MAX_RESULTS_SHOWN: usize = 50;

/// Uruchamia GUI setupu (albo self-test układu).
pub fn run(self_test: bool) -> gtk::glib::ExitCode {
    let app = gtk::Application::builder()
        .application_id("org.fern.Setup")
        .build();
    app.connect_activate(move |app| build(app, self_test));
    app.run_with_args(&["fern-setup-gui"])
}

/// Buduje okno setupu: tapeta na pełny ekran + karta 4:3 pośrodku.
fn build(app: &gtk::Application, self_test: bool) {
    let mut settings = read_settings_map();
    settings
        .entry("theme".into())
        .or_insert_with(|| "black".into());
    settings
        .entry("accent".into())
        .or_insert_with(|| "#60a5fa".into());
    let desktop =
        std::fs::read_to_string("/var/lib/fern/desktop").unwrap_or_else(|_| "labwc".into());
    let desktop = desktop.trim().to_owned();
    let terminal = desktop == "terminal";
    let black = theme_black_from(&settings);
    let accent = accent_from(&settings);
    apply_styles(black, &accent);

    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("Witaj w Fern Linux")
        .decorated(false)
        .default_width(1280)
        .default_height(800)
        .build();

    // --- Tapeta na pełnym ekranie (przyciemniona warstwa na wierzchu) ---
    let overlay = gtk::Overlay::new();
    let fallback = gtk::Box::new(gtk::Orientation::Vertical, 0);
    fallback.add_css_class("wallpaper-bg");
    overlay.set_child(Some(&fallback));
    if let Some(path) = resolve_wallpaper(&settings) {
        if let Some(texture) = load_wallpaper_texture(&path) {
            let picture = gtk::Picture::new();
            picture.set_content_fit(gtk::ContentFit::Cover);
            picture.set_can_shrink(true);
            picture.set_hexpand(true);
            picture.set_valign(gtk::Align::Fill);
            picture.set_paintable(Some(&texture));
            overlay.add_overlay(&picture);
        }
    }
    let dim = gtk::Box::new(gtk::Orientation::Vertical, 0);
    dim.add_css_class("wallpaper-dim");
    dim.set_hexpand(true);
    dim.set_valign(gtk::Align::Fill);
    overlay.add_overlay(&dim);

    // --- Karta 4:3 maksymalnie 960×720, wyśrodkowana na tapecie ---
    let aspect = gtk::AspectFrame::new(0.5, 0.5, 4.0 / 3.0, false);
    aspect.set_halign(gtk::Align::Center);
    aspect.set_valign(gtk::Align::Center);
    let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
    card.add_css_class("setup-card");
    aspect.set_child(Some(&card));
    overlay.add_overlay(&aspect);
    window.set_child(Some(&overlay));

    // --- Nagłówek karty: tytuł, podtytuł i pasek postępu ---
    let title = gtk::Label::new(Some("Witaj w Fern Linux"));
    title.add_css_class("setup-title");
    title.set_halign(gtk::Align::Start);
    title.set_margin_top(18);
    title.set_margin_start(24);
    title.set_margin_end(24);
    card.append(&title);
    let subtitle = gtk::Label::new(Some(
        "Dokończ konfigurację systemu: utwórz konto, wybierz sposób logowania, \
         zainstaluj pakiety i zaktualizuj system.",
    ));
    subtitle.set_wrap(true);
    subtitle.set_xalign(0.0);
    subtitle.add_css_class("setup-sub");
    subtitle.set_margin_start(24);
    subtitle.set_margin_end(24);
    subtitle.set_margin_bottom(10);
    card.append(&subtitle);

    let progress = gtk::ProgressBar::new();
    progress.add_css_class("setup-progress");
    progress.set_show_text(true);
    progress.set_margin_start(24);
    progress.set_margin_end(24);
    progress.set_margin_bottom(6);
    card.append(&progress);

    // --- Kroki kreatora (GtkStack) ---
    let stack = gtk::Stack::new();
    stack.set_hexpand(true);
    stack.set_vexpand(true);
    stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    stack.set_transition_duration(150);
    card.append(&stack);

    // Krok 1: konto.
    let (account_page, login_entry, password_entry, repeat_entry, root_entry) = page_account();
    stack.add_named(&account_page, Some(STEP_NAMES[0]));

    // Krok 2: logowanie.
    let (login_page, sddm_btn, greetd_btn, autologin_btn) = page_login(terminal);
    if terminal {
        autologin_btn.set_sensitive(false);
        greetd_btn.set_label(Some("Konsola tekstowa"));
    }
    stack.add_named(&login_page, Some(STEP_NAMES[1]));

    // Krok 3: pakiety (wyszukiwarka pacman/paru + lista wybranych).
    let packages = page_packages();
    stack.add_named(&packages.page, Some(STEP_NAMES[2]));

    // Krok 4: aktualizacja.
    let (update_page, update_btn) = page_update();
    stack.add_named(&update_page, Some(STEP_NAMES[3]));

    // Krok 5: gotowe (podsumowanie).
    let (done_page, summary_label) = page_done();
    stack.add_named(&done_page, Some(STEP_NAMES[4]));

    // --- Status, stopka z przyciskami Wstecz / Dalej / Zakończ ---
    let status = gtk::Label::new(None);
    status.set_wrap(true);
    status.set_xalign(0.0);
    status.add_css_class("feedback");
    status.set_margin_start(24);
    status.set_margin_end(24);
    status.set_margin_bottom(4);
    status.set_size_request(-1, 36);
    card.append(&status);

    let footer = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    footer.set_margin_start(16);
    footer.set_margin_end(16);
    footer.set_margin_bottom(14);
    let back_button = gtk::Button::with_label("Wstecz");
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    let next_button = gtk::Button::with_label("Dalej");
    next_button.add_css_class("suggested-action");
    let finish_button = gtk::Button::with_label("Zakończ konfigurację");
    finish_button.add_css_class("suggested-action");
    finish_button.set_visible(false);
    let desktop_button = gtk::Button::with_label("Rozpocznij sesję");
    desktop_button.add_css_class("suggested-action");
    desktop_button.set_visible(false);
    footer.append(&back_button);
    footer.append(&spacer);
    footer.append(&next_button);
    footer.append(&finish_button);
    footer.append(&desktop_button);
    card.append(&footer);

    window.present();
    // Fullscreen dopiero po present (pełny ekran bez dekoracji).
    window.fullscreen();

    // Rozmiar karty 4:3 dopasowany do okna (poll, bo GTK4 nie zgłasza
    // niezawodnie zmiany alokacji okna — ten sam trik co we fe-installer).
    {
        let last_size: Rc<Cell<(i32, i32)>> = Rc::new(Cell::new((0, 0)));
        let win = window.clone();
        let asp = aspect.clone();
        let last = Rc::clone(&last_size);
        gtk::glib::idle_add_local_once(move || fit_card(&win, &asp, &last));
        let win = window.clone();
        let asp = aspect.clone();
        gtk::glib::timeout_add_local(Duration::from_millis(250), move || {
            fit_card(&win, &asp, &last_size);
            gtk::glib::ControlFlow::Continue
        });
    }

    if self_test {
        run_self_test(&window, &aspect, &stack);
    }

    // --- Stan kreatora ---
    let step: Rc<Cell<usize>> = Rc::new(Cell::new(0));

    // Podsumowanie kroku „Gotowe" (odświeżane przy wejściu na krok).
    let refresh_summary: Rc<dyn Fn()> = {
        let summary = summary_label.clone();
        let login_entry = login_entry.clone();
        let sddm = sddm_btn.clone();
        let greetd = greetd_btn.clone();
        let autologin = autologin_btn.clone();
        let update = update_btn.clone();
        let repo = Rc::clone(&packages.selected_repo);
        let aur = Rc::clone(&packages.selected_aur);
        Rc::new(move || {
            let user = login_entry.text();
            let user_text = if user.is_empty() {
                "(nie podano)".to_string()
            } else {
                user.to_string()
            };
            let list_text = |set: &BTreeSet<String>| -> String {
                if set.is_empty() {
                    "brak".to_string()
                } else {
                    set.iter().cloned().collect::<Vec<_>>().join(", ")
                }
            };
            let text = format!(
                "Konto: {user_text}\n\
                 Logowanie: {}\n\
                 Pakiety z repozytoriów: {}\n\
                 Aktualizacja systemu: {}\n\n\
                 Kliknij „Zakończ konfigurację”, aby zapisać ustawienia.",
                if terminal {
                    "Konsola tekstowa"
                } else {
                    login_label(&sddm, &greetd, &autologin)
                },
                list_text(&repo.borrow()),
                if update.is_active() { "tak" } else { "nie" },
            );
            let text = if paru_available() {
                format!("{text}\nAUR: {}", list_text(&aur.borrow()))
            } else {
                text
            };
            summary.set_text(&text);
        })
    };

    // Przełącza widoczny krok, pasek postępu i przyciski stopki.
    let apply_step: Rc<dyn Fn(usize)> = {
        let stack = stack.clone();
        let progress = progress.clone();
        let back = back_button.clone();
        let next = next_button.clone();
        let finish = finish_button.clone();
        let step = Rc::clone(&step);
        let refresh_summary = Rc::clone(&refresh_summary);
        Rc::new(move |index: usize| {
            step.set(index);
            stack.set_visible_child_name(STEP_NAMES[index]);
            progress.set_fraction(index as f64 / (STEP_NAMES.len() - 1) as f64);
            progress.set_text(Some(&format!(
                "Krok {} z {}: {}",
                index + 1,
                STEP_NAMES.len(),
                STEP_TITLES[index]
            )));
            back.set_sensitive(index > 0);
            next.set_visible(index + 1 < STEP_NAMES.len());
            finish.set_visible(index + 1 == STEP_NAMES.len());
            if index + 1 == STEP_NAMES.len() {
                refresh_summary();
            }
        })
    };
    apply_step(0);

    // Wstecz / Dalej (z walidacją konta przy przejściu z kroku 0).
    {
        let apply_step = Rc::clone(&apply_step);
        let step = Rc::clone(&step);
        back_button.connect_clicked(move |_| {
            let current = step.get();
            if current > 0 {
                apply_step(current - 1);
            }
        });
    }
    {
        let apply_step = Rc::clone(&apply_step);
        let step = Rc::clone(&step);
        let status = status.clone();
        let login_entry = login_entry.clone();
        let password_entry = password_entry.clone();
        let repeat_entry = repeat_entry.clone();
        next_button.connect_clicked(move |_| {
            if step.get() == 0 {
                if let Some(error) = account_error(&login_entry, &password_entry, &repeat_entry) {
                    status.set_text(&error);
                    return;
                }
            }
            status.set_text("");
            apply_step(step.get() + 1);
        });
    }

    // Zakończ konfigurację: zbiera plan i wykonuje setup w osobnym wątku.
    {
        let status = status.clone();
        let finish_button = finish_button.clone();
        let back_button = back_button.clone();
        let desktop_button = desktop_button.clone();
        let window = window.clone();
        let login_entry = login_entry.clone();
        let password_entry = password_entry.clone();
        let repeat_entry = repeat_entry.clone();
        let root_entry = root_entry.clone();
        let sddm = sddm_btn.clone();
        let greetd = greetd_btn.clone();
        let autologin = autologin_btn.clone();
        let update = update_btn.clone();
        let repo = Rc::clone(&packages.selected_repo);
        let aur = Rc::clone(&packages.selected_aur);
        finish_button.connect_clicked(move |button| {
            if let Some(error) = account_error(&login_entry, &password_entry, &repeat_entry) {
                status.set_text(&error);
                return;
            }
            let root_password = root_entry.text();
            let plan = SetupPlan {
                user: login_entry.text().to_string(),
                password: password_entry.text().to_string(),
                root_password: (!root_password.is_empty()).then(|| root_password.to_string()),
                login: login_choice(&sddm, &greetd, &autologin),
                desktop: desktop.clone(),
                packages: repo.borrow().iter().cloned().collect(),
                aur_packages: aur.borrow().iter().cloned().collect(),
                update: update.is_active(),
                start_session: false,
                marker: PathBuf::from(MARKER_PATH),
                dry_run: false,
            };
            if let Err(error) = plan.validate() {
                status.set_text(&error);
                return;
            }
            button.set_sensitive(false);
            back_button.set_sensitive(false);
            status.set_text("Trwa konfiguracja. Nie wyłączaj komputera.");
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let result = crate::run_setup(&plan);
                let _ = tx.send(result);
            });
            let status = status.clone();
            let button = button.clone();
            let back_button = back_button.clone();
            let desktop_button = desktop_button.clone();
            let window = window.clone();
            gtk::glib::timeout_add_local(Duration::from_millis(300), move || match rx.try_recv() {
                Ok(Ok(_)) => {
                    status.set_text("Konfiguracja zakończona. Możesz rozpocząć sesję.");
                    button.set_visible(false);
                    back_button.set_sensitive(false);
                    desktop_button.set_visible(true);
                    gtk::glib::ControlFlow::Break
                }
                Ok(Err(error)) => {
                    status.set_text(&format!("Błąd: {error}"));
                    button.set_sensitive(true);
                    back_button.set_sensitive(true);
                    gtk::glib::ControlFlow::Break
                }
                Err(mpsc::TryRecvError::Empty) => gtk::glib::ControlFlow::Continue,
                Err(mpsc::TryRecvError::Disconnected) => {
                    status.set_text("Konfiguracja przerwana.");
                    button.set_sensitive(true);
                    back_button.set_sensitive(true);
                    window.set_title(Some("Konfiguracja przerwana"));
                    gtk::glib::ControlFlow::Break
                }
            });
        });
    }
    {
        let window = window.clone();
        desktop_button.connect_clicked(move |_| {
            window.close();
        });
    }
}

/// Dopasowuje rozmiar karty (4:3, maks. 960×720) do bieżącego rozmiaru okna.
fn fit_card(window: &gtk::ApplicationWindow, aspect: &gtk::AspectFrame, last: &Cell<(i32, i32)>) {
    let width = if window.width() > 0 {
        window.width()
    } else {
        1280
    };
    let height = if window.height() > 0 {
        window.height()
    } else {
        800
    };
    let target = card_target_size(width, height);
    if target != last.get() {
        aspect.set_size_request(target.0, target.1);
        last.set(target);
    }
}

/// Rozmiar karty 4:3 dla okna `win_w`×`win_h`: maks. 960×720, z marginesem
/// 32 px z każdej strony okna (czysta funkcja, testowana bez GTK).
fn card_target_size(win_w: i32, win_h: i32) -> (i32, i32) {
    let avail_w = (win_w - 64).max(320);
    let avail_h = (win_h - 64).max(240);
    let mut w = avail_w.min(MAX_CARD_W);
    let mut h = avail_h.min(MAX_CARD_H);
    if w * 3 > h * 4 {
        w = h * 4 / 3;
    } else {
        h = w * 3 / 4;
    }
    (w, h)
}

/// Strona kreatora: pudełko z nagłówkiem w przewijanym oknie.
fn wizard_page(title: &str) -> (gtk::ScrolledWindow, gtk::Box) {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 10);
    content.set_margin_top(16);
    content.set_margin_bottom(16);
    content.set_margin_start(24);
    content.set_margin_end(24);
    let heading = gtk::Label::new(Some(title));
    heading.add_css_class("setup-page-title");
    heading.set_halign(gtk::Align::Start);
    content.append(&heading);
    let scroll = gtk::ScrolledWindow::builder()
        .hexpand(true)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .child(&content)
        .build();
    (scroll, content)
}

/// Krok „Konto": pola użytkownika i haseł.
fn page_account() -> (
    gtk::ScrolledWindow,
    gtk::Entry,
    gtk::PasswordEntry,
    gtk::PasswordEntry,
    gtk::PasswordEntry,
) {
    let (page, content) = wizard_page("Konto użytkownika");
    let login = gtk::Entry::new();
    if let Ok(name) = std::fs::read_to_string("/var/lib/fern/setup.pending") {
        login.set_text(&name);
        login.set_editable(false);
    }
    login.set_placeholder_text(Some("Nazwa użytkownika (małe litery)"));
    append_field(&content, "Nazwa użytkownika", &login.clone().upcast());
    let password = gtk::PasswordEntry::new();
    password.set_show_peek_icon(true);
    password.set_placeholder_text(Some("Hasło"));
    append_field(&content, "Hasło", &password.clone().upcast());
    let repeat = gtk::PasswordEntry::new();
    repeat.set_show_peek_icon(true);
    repeat.set_placeholder_text(Some("Powtórz hasło"));
    append_field(&content, "Powtórz hasło", &repeat.clone().upcast());
    let root_password = gtk::PasswordEntry::new();
    root_password.set_show_peek_icon(true);
    root_password.set_placeholder_text(Some("Hasło roota (opcjonalnie)"));
    append_field(
        &content,
        "Hasło roota (opcjonalnie)",
        &root_password.clone().upcast(),
    );
    let note = gtk::Label::new(Some(
        "Pozostaw puste, by zablokować hasło roota. Do administracji użyjesz swojego hasła i sudo.",
    ));
    note.set_wrap(true);
    note.set_xalign(0.0);
    note.add_css_class("note");
    content.append(&note);
    (page, login, password, repeat, root_password)
}

/// Krok „Logowanie": sposób logowania (radio).
fn page_login(
    terminal: bool,
) -> (
    gtk::ScrolledWindow,
    gtk::CheckButton,
    gtk::CheckButton,
    gtk::CheckButton,
) {
    let (page, content) = wizard_page("Sposób logowania");
    let sddm = gtk::CheckButton::with_label("SDDM (graficzny ekran logowania)");
    let greetd = gtk::CheckButton::with_label("greetd (logowanie tekstowe)");
    let autologin = gtk::CheckButton::with_label("Logowanie automatyczne");
    greetd.set_group(Some(&sddm));
    autologin.set_group(Some(&sddm));
    let graphical = use_sddm(terminal, Path::new("/usr/bin/sddm").is_file());
    sddm.set_visible(graphical);
    sddm.set_active(graphical);
    greetd.set_active(!graphical);
    content.append(&sddm);
    content.append(&greetd);
    content.append(&autologin);
    let note = gtk::Label::new(Some(
        "Przy logowaniu automatycznym każdy, kto włączy komputer, uzyska dostęp do Twoich plików.",
    ));
    note.set_wrap(true);
    note.set_xalign(0.0);
    note.add_css_class("note");
    content.append(&note);
    (page, sddm, greetd, autologin)
}

/// Krok „Aktualizacja": checkbox aktualizacji systemu.
fn page_update() -> (gtk::ScrolledWindow, gtk::CheckButton) {
    let (page, content) = wizard_page("Aktualizacja systemu");
    let update =
        gtk::CheckButton::with_label("Zaktualizuj system (migawka Triboot przed aktualizacją)");
    update.set_active(false);
    content.append(&update);
    let note = gtk::Label::new(Some(
        "Aktualizacja wymaga internetu. Możesz pominąć ją teraz i wykonać później poleceniem sudo fpkg -Syu.",
    ));
    note.set_wrap(true);
    note.set_xalign(0.0);
    note.add_css_class("note");
    content.append(&note);
    (page, update)
}

/// Krok „Gotowe": podsumowanie wyboru (aktualizowane przed pokazaniem).
fn page_done() -> (gtk::ScrolledWindow, gtk::Label) {
    let (page, content) = wizard_page("Gotowe");
    let summary = gtk::Label::new(Some("(podsumowanie pojawi się tutaj)"));
    summary.set_wrap(true);
    summary.set_xalign(0.0);
    summary.set_valign(gtk::Align::Start);
    content.append(&summary);
    (page, summary)
}

/// Etykieta pola formularza nad widgetem.
fn append_field(content: &gtk::Box, label_text: &str, widget: &gtk::Widget) {
    let label = gtk::Label::new(Some(label_text));
    label.add_css_class("setup-field-label");
    label.set_halign(gtk::Align::Start);
    content.append(&label);
    content.append(widget);
}

/// Uchwyty kroku „Pakiety" potrzebne poza tym krokiem (podsumowanie, plan).
struct PackagesWidgets {
    page: gtk::ScrolledWindow,
    selected_repo: Rc<RefCell<BTreeSet<String>>>,
    selected_aur: Rc<RefCell<BTreeSet<String>>>,
}

/// Krok „Pakiety": wyszukiwarka (`pacman -Ss`, osobno AUR przez `paru -Ss`),
/// lista wyników z checkboxem po lewej stronie tytułu pakietu, ręczne
/// dodawanie po nazwie oraz widoczna lista wybranych (z odznaczaniem).
fn page_packages() -> PackagesWidgets {
    let (page, content) = wizard_page("Pakiety");
    let note = gtk::Label::new(Some(
        "Wyszukaj aplikacje i zaznacz je na liście. Pobieranie wymaga internetu. Bez sieci pozostaw listę pustą.",
    ));
    note.set_wrap(true);
    note.set_xalign(0.0);
    note.add_css_class("note");
    content.append(&note);

    // Wyszukiwarka: pole frazy + przycisk.
    let search_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let search_entry = gtk::Entry::new();
    search_entry.set_hexpand(true);
    search_entry.set_placeholder_text(Some("Szukaj w pacmanie, np. vlc, gimp, htop"));
    let search_button = gtk::Button::with_label("Szukaj");
    search_button.add_css_class("suggested-action");
    search_row.append(&search_entry);
    search_row.append(&search_button);
    content.append(&search_row);

    // Wyniki z repozytoriów.
    let repo_heading = gtk::Label::new(Some("Wyniki z repozytoriów Arch"));
    repo_heading.add_css_class("setup-section");
    repo_heading.set_halign(gtk::Align::Start);
    content.append(&repo_heading);
    let repo_results = gtk::ListBox::new();
    repo_results.add_css_class("package-list");
    repo_results.set_selection_mode(gtk::SelectionMode::None);
    let repo_scroll = gtk::ScrolledWindow::builder()
        .min_content_height(110)
        .max_content_height(160)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&repo_results)
        .build();
    content.append(&repo_scroll);

    // Wyniki AUR (osobna sekcja) albo notka o dostępności po setupie.
    let paru_ok = paru_available();
    let aur_heading = gtk::Label::new(Some("AUR"));
    aur_heading.add_css_class("setup-section");
    aur_heading.set_halign(gtk::Align::Start);
    content.append(&aur_heading);
    let aur_results = gtk::ListBox::new();
    aur_results.add_css_class("package-list");
    aur_results.set_selection_mode(gtk::SelectionMode::None);
    let aur_scroll = gtk::ScrolledWindow::builder()
        .min_content_height(70)
        .max_content_height(110)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&aur_results)
        .build();
    content.append(&aur_scroll);
    let aur_placeholder = if paru_ok {
        "Wpisz frazę powyżej i kliknij Szukaj — wyniki AUR pojawią się tutaj."
    } else {
        "AUR dostępne po setupie (brak paru albo paru nie działa jako root)."
    };
    set_list_placeholder(&aur_results, aur_placeholder);
    set_list_placeholder(
        &repo_results,
        "Wpisz frazę powyżej i kliknij Szukaj — wyniki pojawią się tutaj.",
    );

    // Ręczne dodawanie po nazwie (też bez sieci / gdy pacman -Ss zawiedzie).
    let manual_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let manual_entry = gtk::Entry::new();
    manual_entry.set_hexpand(true);
    manual_entry.set_placeholder_text(Some("…albo wpisz ręcznie po nazwie, np. git,htop"));
    let manual_button = gtk::Button::with_label("Dodaj");
    manual_row.append(&manual_entry);
    manual_row.append(&manual_button);
    content.append(&manual_row);
    let manual_feedback = gtk::Label::new(None);
    manual_feedback.set_wrap(true);
    manual_feedback.set_xalign(0.0);
    manual_feedback.add_css_class("feedback");
    content.append(&manual_feedback);

    // Wybrane pakiety (widoczna lista; każdy da się odznaczyć/usunąć).
    let selected_repo: Rc<RefCell<BTreeSet<String>>> = Rc::new(RefCell::new(BTreeSet::new()));
    let selected_aur: Rc<RefCell<BTreeSet<String>>> = Rc::new(RefCell::new(BTreeSet::new()));
    let repo_checks: Rc<RefCell<HashMap<String, (gtk::CheckButton, gtk::glib::SignalHandlerId)>>> =
        Rc::new(RefCell::new(HashMap::new()));
    let aur_checks: Rc<RefCell<HashMap<String, (gtk::CheckButton, gtk::glib::SignalHandlerId)>>> =
        Rc::new(RefCell::new(HashMap::new()));

    let repo_selected_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let repo_selected_heading = gtk::Label::new(Some("Wybrane pakiety z repozytoriów:"));
    repo_selected_heading.add_css_class("setup-section");
    repo_selected_heading.set_halign(gtk::Align::Start);
    content.append(&repo_selected_heading);
    content.append(&repo_selected_box);

    let aur_selected_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let aur_selected_heading = gtk::Label::new(Some("Wybrane pakiety AUR:"));
    aur_selected_heading.add_css_class("setup-section");
    aur_selected_heading.set_halign(gtk::Align::Start);
    content.append(&aur_selected_heading);
    content.append(&aur_selected_box);
    aur_heading.set_visible(paru_ok);
    aur_scroll.set_visible(paru_ok);
    aur_selected_box.set_visible(paru_ok);
    aur_selected_heading.set_visible(paru_ok);

    // Odtwarza obie listy wybranych po każdej zmianie zaznaczenia.
    let rebuild_selected: Rc<dyn Fn()> = {
        let repo_box = repo_selected_box.clone();
        let aur_box = aur_selected_box.clone();
        let repo_set = Rc::clone(&selected_repo);
        let aur_set = Rc::clone(&selected_aur);
        let repo_checks = Rc::clone(&repo_checks);
        let aur_checks = Rc::clone(&aur_checks);
        Rc::new(move || {
            rebuild_selected_list(&repo_box, &repo_set, &repo_checks);
            rebuild_selected_list(&aur_box, &aur_set, &aur_checks);
        })
    };
    rebuild_selected();

    // Ręczne dodawanie pakietów po nazwach (po przecinku).
    {
        let rebuild_selected = Rc::clone(&rebuild_selected);
        let selected_repo = Rc::clone(&selected_repo);
        let manual_feedback = manual_feedback.clone();
        let manual_entry_add = manual_entry.clone();
        manual_button.connect_clicked(move |_| {
            let (added, invalid) =
                add_manual_packages(&manual_entry_add.text(), &mut selected_repo.borrow_mut());
            let mut message = String::new();
            if !added.is_empty() {
                message.push_str(&format!("Dodano: {}.", added.join(", ")));
            }
            if !invalid.is_empty() {
                if !message.is_empty() {
                    message.push(' ');
                }
                message.push_str(&format!(
                    "Odrzucono nieprawidłowe nazwy: {}.",
                    invalid.join(", ")
                ));
            }
            if message.is_empty() {
                message = "Podaj nazwy pakietów po przecinku.".to_string();
            }
            manual_feedback.set_text(&message);
            rebuild_selected();
        });
    }

    // Szukaj: pacman -Ss (+ paru -Ss, gdy działa) w osobnym wątku.
    {
        let start_search = {
            let search_entry = search_entry.clone();
            let search_button = search_button.clone();
            let repo_results = repo_results.clone();
            let aur_results = aur_results.clone();
            let selected_repo = Rc::clone(&selected_repo);
            let selected_aur = Rc::clone(&selected_aur);
            let repo_checks = Rc::clone(&repo_checks);
            let aur_checks = Rc::clone(&aur_checks);
            let rebuild_selected = Rc::clone(&rebuild_selected);
            Rc::new(move || {
                let query = match validate_search_query(&search_entry.text()) {
                    Ok(query) => query,
                    Err(error) => {
                        set_list_placeholder(&repo_results, &error);
                        return;
                    }
                };
                search_button.set_sensitive(false);
                set_list_placeholder(&repo_results, "Szukam pakietów…");
                if paru_ok {
                    set_list_placeholder(&aur_results, "Szukam w AUR…");
                }
                let (tx, rx) = mpsc::channel();
                let search_term = query.to_lowercase();
                std::thread::spawn(move || {
                    let repo = run_capture("pacman", &["-Ss", "--", &query]);
                    let aur = if paru_ok {
                        Some(run_capture("paru", &["-Ss", &query]))
                    } else {
                        None
                    };
                    let _ = tx.send((repo, aur));
                });
                let search_button = search_button.clone();
                let repo_results = repo_results.clone();
                let aur_results = aur_results.clone();
                let selected_repo = Rc::clone(&selected_repo);
                let selected_aur = Rc::clone(&selected_aur);
                let repo_checks = Rc::clone(&repo_checks);
                let aur_checks = Rc::clone(&aur_checks);
                let rebuild_selected = Rc::clone(&rebuild_selected);
                gtk::glib::timeout_add_local(Duration::from_millis(200), move || {
                    match rx.try_recv() {
                        Ok((repo_result, aur_result)) => {
                            search_button.set_sensitive(true);
                            match repo_result {
                                Ok(text) => {
                                    let mut hits = parse_pacman_ss(&text);
                                    let query = search_term.clone();
                                    hits.sort_by_key(|h| {
                                        (h.name != query, !h.name.starts_with(&query))
                                    });
                                    let note = "Brak wyników dla frazy w repozytoriach Arch.";
                                    fill_package_results(
                                        &repo_results,
                                        &hits,
                                        &selected_repo,
                                        &repo_checks,
                                        &rebuild_selected,
                                        note,
                                    );
                                }
                                Err(error) => {
                                    set_list_placeholder(
                                        &repo_results,
                                        &format!("pacman -Ss nie powiódł się: {error}"),
                                    );
                                }
                            }
                            match aur_result {
                                Some(Ok(text)) => {
                                    let hits: Vec<PackageHit> = parse_pacman_ss(&text)
                                        .into_iter()
                                        .filter(|hit| hit.repo == "aur")
                                        .collect();
                                    fill_package_results(
                                        &aur_results,
                                        &hits,
                                        &selected_aur,
                                        &aur_checks,
                                        &rebuild_selected,
                                        "Brak wyników AUR dla tej frazy.",
                                    );
                                }
                                Some(Err(error)) => {
                                    set_list_placeholder(
                                        &aur_results,
                                        &format!("paru -Ss nie powiódł się: {error}"),
                                    );
                                }
                                None => {
                                    set_list_placeholder(
                                        &aur_results,
                                        "AUR dostępne po setupie (brak paru albo paru nie działa jako root).",
                                    );
                                }
                            }
                            gtk::glib::ControlFlow::Break
                        }
                        Err(mpsc::TryRecvError::Empty) => gtk::glib::ControlFlow::Continue,
                        Err(mpsc::TryRecvError::Disconnected) => {
                            search_button.set_sensitive(true);
                            set_list_placeholder(&repo_results, "Szukanie przerwane.");
                            gtk::glib::ControlFlow::Break
                        }
                    }
                });
            })
        };
        let by_button = Rc::clone(&start_search);
        search_button.connect_clicked(move |_| by_button());
        let by_enter = Rc::clone(&start_search);
        search_entry.connect_activate(move |_| by_enter());
    }

    PackagesWidgets {
        page,
        selected_repo,
        selected_aur,
    }
}

/// Czyści listę wyników i wstawia jeden wiersz z tekstem-podpowiedzią.
fn set_list_placeholder(list: &gtk::ListBox, text: &str) {
    clear_list(list);
    let row = gtk::ListBoxRow::new();
    row.set_selectable(false);
    row.set_activatable(false);
    let label = gtk::Label::new(Some(text));
    label.add_css_class("note");
    label.set_wrap(true);
    label.set_xalign(0.0);
    label.set_margin_top(6);
    label.set_margin_bottom(6);
    label.set_margin_start(8);
    label.set_margin_end(8);
    row.set_child(Some(&label));
    list.append(&row);
}

/// Usuwa wszystkie dzieci listy.
fn clear_list(list: &gtk::ListBox) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
}

/// Wypełnia listę wynikami: checkbox po lewej stronie tytułu pakietu
/// (`repo/nazwa wersja` + opis pod spodem). Zaznaczenie trafia do zbioru
/// wybranych i odświeża listy wybranych (przez `rebuild`).
fn fill_package_results(
    list: &gtk::ListBox,
    hits: &[PackageHit],
    selected: &Rc<RefCell<BTreeSet<String>>>,
    checks: &Rc<RefCell<HashMap<String, (gtk::CheckButton, gtk::glib::SignalHandlerId)>>>,
    rebuild: &Rc<dyn Fn()>,
    empty_text: &str,
) {
    clear_list(list);
    checks.borrow_mut().clear();
    if hits.is_empty() {
        set_list_placeholder(list, empty_text);
        return;
    }
    let shown = hits.len().min(MAX_RESULTS_SHOWN);
    for hit in &hits[..shown] {
        let row = gtk::ListBoxRow::new();
        row.set_selectable(false);
        row.set_activatable(false);

        let content = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        content.set_margin_top(6);
        content.set_margin_bottom(6);
        content.set_margin_start(8);
        content.set_margin_end(8);

        // Checkbox po lewej, przy tytule pakietu.
        let check = gtk::CheckButton::new();
        check.set_valign(gtk::Align::Start);
        check.set_active(selected.borrow().contains(&hit.name));
        {
            let name = hit.name.clone();
            let selected = Rc::clone(selected);
            let rebuild = Rc::clone(rebuild);
            let handler_id = check.connect_toggled(move |button| {
                if button.is_active() {
                    selected.borrow_mut().insert(name.clone());
                } else {
                    selected.borrow_mut().remove(&name);
                }
                rebuild();
            });
            checks
                .borrow_mut()
                .insert(hit.name.clone(), (check.clone(), handler_id));
        }
        content.append(&check);

        let texts = gtk::Box::new(gtk::Orientation::Vertical, 2);
        texts.set_hexpand(true);
        let title_text = if hit.version.is_empty() {
            hit.full_name()
        } else {
            format!("{}  {}", hit.full_name(), hit.version)
        };
        let title = gtk::Label::new(Some(&title_text));
        title.add_css_class("package-title");
        title.set_halign(gtk::Align::Start);
        title.set_xalign(0.0);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        title.set_max_width_chars(64);
        texts.append(&title);
        if !hit.description.is_empty() {
            let desc = gtk::Label::new(Some(&hit.description));
            desc.add_css_class("package-desc");
            desc.set_wrap(true);
            desc.set_xalign(0.0);
            desc.set_halign(gtk::Align::Start);
            texts.append(&desc);
        }
        content.append(&texts);

        row.set_child(Some(&content));
        list.append(&row);
    }
    if hits.len() > shown {
        set_list_placeholder_tail(list, hits.len() - shown);
    }
}

/// Dopisuje notę o ukrytych wynikach ponad limitem wyświetlania.
fn set_list_placeholder_tail(list: &gtk::ListBox, hidden: usize) {
    let row = gtk::ListBoxRow::new();
    row.set_selectable(false);
    row.set_activatable(false);
    let label = gtk::Label::new(Some(&format!(
        "…i jeszcze {hidden} wyników — zawęź frazę wyszukiwania."
    )));
    label.add_css_class("note");
    label.set_margin_top(6);
    label.set_margin_bottom(6);
    label.set_margin_start(8);
    row.set_child(Some(&label));
    list.append(&row);
}

/// Odtwarza listę wybranych pakietów: nazwa + przycisk „Usuń" (odznaczenie
/// usuwa też checkbox w wynikach, bez zapętlania sygnałów).
fn rebuild_selected_list(
    box_widget: &gtk::Box,
    selected: &Rc<RefCell<BTreeSet<String>>>,
    checks: &Rc<RefCell<HashMap<String, (gtk::CheckButton, gtk::glib::SignalHandlerId)>>>,
) {
    while let Some(child) = box_widget.first_child() {
        box_widget.remove(&child);
    }
    let names: Vec<String> = selected.borrow().iter().cloned().collect();
    if names.is_empty() {
        let label = gtk::Label::new(Some("(brak)"));
        label.add_css_class("note");
        label.set_halign(gtk::Align::Start);
        box_widget.append(&label);
        return;
    }
    for name in names {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let label = gtk::Label::new(Some(&name));
        label.add_css_class("selected-package");
        label.set_hexpand(true);
        label.set_halign(gtk::Align::Start);
        label.set_xalign(0.0);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_max_width_chars(48);
        row.append(&label);
        let remove = gtk::Button::with_label("Usuń");
        {
            let name = name.clone();
            let box_widget = box_widget.clone();
            let selected = Rc::clone(selected);
            let checks = Rc::clone(checks);
            remove.connect_clicked(move |_| {
                selected.borrow_mut().remove(&name);
                uncheck_package(&checks, &name);
                rebuild_selected_list(&box_widget, &selected, &checks);
            });
        }
        row.append(&remove);
        box_widget.append(&row);
    }
}

/// Odznacza checkbox pakietu w wynikach, blokując sygnał (żeby usunięcie
/// z listy wybranych nie wywołało kolejnego odtworzenia list).
fn uncheck_package(
    checks: &Rc<RefCell<HashMap<String, (gtk::CheckButton, gtk::glib::SignalHandlerId)>>>,
    name: &str,
) {
    if let Some((check, handler_id)) = checks.borrow().get(name) {
        check.block_signal(handler_id);
        check.set_active(false);
        check.unblock_signal(handler_id);
    }
}

/// Jeden wynik wyszukiwania pakietu (`pacman -Ss` / `paru -Ss`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageHit {
    pub repo: String,
    pub name: String,
    pub version: String,
    pub description: String,
}

impl PackageHit {
    /// Pełna nazwa `repo/nazwa` (albo sama nazwa, gdy repo nieznane).
    fn full_name(&self) -> String {
        if self.repo.is_empty() {
            self.name.clone()
        } else {
            format!("{}/{}", self.repo, self.name)
        }
    }
}

/// Parsuje wyjście `pacman -Ss <fraza>` (i `paru -Ss`, ten sam format):
/// linia nagłówka `repo/nazwa wersja [flagi]`, pod nią wcięty opis
/// (może być wielolinijkowy). Linie spoza bloków są ignorowane.
fn parse_pacman_ss(text: &str) -> Vec<PackageHit> {
    let mut hits: Vec<PackageHit> = Vec::new();
    for line in text.lines() {
        if line.starts_with(|ch: char| ch.is_whitespace()) {
            if let Some(hit) = hits.last_mut() {
                let desc = line.trim();
                if !desc.is_empty() {
                    if !hit.description.is_empty() {
                        hit.description.push(' ');
                    }
                    hit.description.push_str(desc);
                }
            }
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(first) = parts.next() else {
            continue;
        };
        let Some((repo, name)) = first.split_once('/') else {
            continue;
        };
        if repo.is_empty() || name.is_empty() {
            continue;
        }
        hits.push(PackageHit {
            repo: repo.to_string(),
            name: name.to_string(),
            version: parts.next().unwrap_or("").to_string(),
            description: String::new(),
        });
    }
    hits
}

/// Waliduje frazę wyszukiwania: niepusta, bez wiodącego `-` (żeby nie
/// stała się flagą pacmana), bez znaków kontrolnych, rozsądnej długości.
/// Komendę i tak uruchamiamy bez powłoki, argumentem osobnym.
fn validate_search_query(raw: &str) -> Result<String, String> {
    let query = raw.trim();
    if query.is_empty() {
        return Err("Wpisz frazę do wyszukania.".to_string());
    }
    if query.starts_with('-') {
        return Err("Fraza nie może zaczynać się od „-”.".to_string());
    }
    if query.chars().any(|ch| ch.is_control()) {
        return Err("Fraza zawiera niedozwolone znaki.".to_string());
    }
    if query.len() > 100 {
        return Err("Fraza jest za długa (maks. 100 znaków).".to_string());
    }
    Ok(query.to_string())
}

/// Normalizuje nazwę wpisaną ręcznie: `extra/git` → `git`.
fn normalize_package_name(token: &str) -> String {
    token.rsplit('/').next().unwrap_or(token).trim().to_string()
}

/// Ręczne dodawanie pakietów: dzieli po przecinku, normalizuje nazwy,
/// odrzuca nazwy ze złymi znakami (ta sama reguła co `SetupPlan::validate`).
/// Zwraca (dodane, odrzucone tokeny).
fn add_manual_packages(raw: &str, selected: &mut BTreeSet<String>) -> (Vec<String>, Vec<String>) {
    let mut added = Vec::new();
    let mut invalid = Vec::new();
    for token in crate::split_list(raw) {
        let name = normalize_package_name(&token);
        let valid = !name.is_empty()
            && name
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '+' | '@'));
        if valid {
            if selected.insert(name.clone()) {
                added.push(name);
            }
        } else {
            invalid.push(token);
        }
    }
    (added, invalid)
}

/// Szuka programu w `PATH` (albo sprawdza podaną ścieżkę z `/`).
fn find_program_in_path(name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        let path = PathBuf::from(name);
        return path.is_file().then_some(path);
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Czy AUR można przeszukać już w setupie: `paru` obecne i nie jesteśmy
/// rootem (paru jako root odmawia / nie działa bez roota).
fn paru_available() -> bool {
    crate::libc_geteuid() != 0
        && (Path::new("/usr/bin/paru").is_file() || find_program_in_path("paru").is_some())
}

/// Uruchamia program i zwraca jego stdout (błąd zawiera pierwszą linię
/// stderr). Bez powłoki; używane tylko do `pacman -Ss` / `paru -Ss`.
fn run_capture(program: &str, args: &[&str]) -> Result<String, String> {
    let output = std::process::Command::new(program)
        .args(args)
        .output()
        .map_err(|error| format!("nie udało się uruchomić {program}: {error}"))?;
    if output.status.code() == Some(1) && output.stderr.is_empty() {
        return Ok(String::new());
    }
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let first = stderr.lines().next().unwrap_or("").trim();
        return Err(if first.is_empty() {
            format!("{program} zakończyło się kodem {:?}", output.status.code())
        } else {
            first.to_string()
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

/// Błąd konta użytkownika (login + hasła) albo `None`, gdy wszystko gra.
fn account_error(
    login: &gtk::Entry,
    password: &gtk::PasswordEntry,
    repeat: &gtk::PasswordEntry,
) -> Option<String> {
    if login.text().is_empty() {
        return Some("Podaj nazwę użytkownika.".to_string());
    }
    if let Err(error) = crate::validate_login(&login.text()) {
        return Some(error);
    }
    if password.text().is_empty() {
        return Some("Podaj hasło użytkownika.".to_string());
    }
    if password.text() != repeat.text() {
        return Some("Hasła się różnią.".to_string());
    }
    None
}

fn use_sddm(terminal: bool, installed: bool) -> bool {
    !terminal && installed
}

#[test]
fn sddm_only_for_graphical_profiles_with_sddm_installed() {
    assert!(use_sddm(false, true));
    assert!(!use_sddm(false, false));
    assert!(!use_sddm(true, true));
    assert!(!use_sddm(true, false));
}

/// Wybrany sposób logowania z przycisków radio.
fn login_choice(
    _sddm: &gtk::CheckButton,
    greetd: &gtk::CheckButton,
    autologin: &gtk::CheckButton,
) -> LoginChoice {
    if autologin.is_active() {
        LoginChoice::Autologin
    } else if greetd.is_active() {
        LoginChoice::Greetd
    } else {
        LoginChoice::Sddm
    }
}

/// Słowna nazwa sposobu logowania do podsumowania.
fn login_label(
    sddm: &gtk::CheckButton,
    greetd: &gtk::CheckButton,
    autologin: &gtk::CheckButton,
) -> &'static str {
    match login_choice(sddm, greetd, autologin) {
        // (sddm jest tu tylko dla symetrii z login_choice)
        LoginChoice::Sddm => "SDDM",
        LoginChoice::Greetd => "greetd",
        LoginChoice::Autologin => "autologin",
    }
}

// ---------------------------------------------------------------------------
// Wspólne ustawienia Fern (~/.config/fern/settings.conf): motyw i tapeta.
// Duplikacja wobec fern-settings/fern-panel jest celowa: każdy program to
// osobny binarny crate bez wspólnej biblioteki (jak config_dir w panelu).
// ---------------------------------------------------------------------------

/// Katalog konfiguracji użytkownika: `$XDG_CONFIG_HOME/fern` albo
/// `~/.config/fern`.
fn config_dir() -> PathBuf {
    match std::env::var_os("XDG_CONFIG_HOME") {
        Some(base) if !base.is_empty() => PathBuf::from(base).join("fern"),
        _ => match std::env::var_os("HOME") {
            Some(home) => PathBuf::from(home).join(".config/fern"),
            None => PathBuf::from("/etc/fern"),
        },
    }
}

/// Ścieżka wspólnych ustawień Fern.
fn settings_conf_path() -> PathBuf {
    config_dir().join("settings.conf")
}

/// Parsuje `klucz=wartość` (pomija puste linie i komentarze `#`).
fn parse_settings_conf(text: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            if !key.is_empty() {
                map.insert(key.to_string(), value.trim().to_string());
            }
        }
    }
    map
}

/// Wczytuje wspólne ustawienia Fern (pusta mapa, gdy pliku nie ma).
fn read_settings_map() -> BTreeMap<String, String> {
    parse_settings_conf(&std::fs::read_to_string(settings_conf_path()).unwrap_or_default())
}

/// Czy motyw jest czarny. Wspólny klucz to `theme=white|black` (domyślnie
/// biały); dla zgodności wstecznej fallback do starego `theme_dark=1`.
fn theme_black_from(map: &BTreeMap<String, String>) -> bool {
    match map.get("theme").map(String::as_str) {
        Some("black") => true,
        Some("white") => false,
        _ => map.get("theme_dark").map(String::as_str) == Some("1"),
    }
}

/// Normalizuje kolor do `#rrggbb` (albo `None`, gdy format jest zły).
fn normalize_hex_color(text: &str) -> Option<String> {
    let clean = text.trim().strip_prefix('#').unwrap_or(text.trim());
    if clean.len() == 6 && clean.chars().all(|ch| ch.is_ascii_hexdigit()) {
        Some(format!("#{clean}").to_lowercase())
    } else {
        None
    }
}

/// Kolor akcentu ze wspólnych ustawień; domyślnie czarny (`#000000`),
/// nigdy zielony — zielony tylko jako opcja wybrana w fern-settings.
fn accent_from(map: &BTreeMap<String, String>) -> String {
    map.get("accent")
        .and_then(|value| normalize_hex_color(value))
        .unwrap_or_else(|| "#000000".to_string())
}

/// Jasność koloru `#rrggbb` (0 = czarny, 1 = biały); 0.5 przy złym formacie.
fn luminance(hex: &str) -> f64 {
    let Some(clean) = hex.strip_prefix('#') else {
        return 0.5;
    };
    if clean.len() != 6 {
        return 0.5;
    }
    let channel = |start: usize| -> f64 {
        clean
            .get(start..start + 2)
            .and_then(|part| u8::from_str_radix(part, 16).ok())
            .map_or(0.0, |value| f64::from(value) / 255.0)
    };
    0.2126 * channel(0) + 0.7152 * channel(2) + 0.0722 * channel(4)
}

/// Akcent widoczny na danym motywie: czarny akcent na czarnym tle
/// zamieniamy na biały (inaczej przycisk znikałby w tle).
fn effective_accent(black: bool, accent: &str) -> String {
    if black && luminance(accent) < 0.2 {
        "#ffffff".to_string()
    } else {
        accent.to_string()
    }
}

/// Kolor tekstu na akcencie: ciemny tekst na jasnym akcencie i odwrotnie.
fn on_accent(accent: &str) -> &'static str {
    if luminance(accent) > 0.55 {
        "#111111"
    } else {
        "#ffffff"
    }
}

/// CSS karty setupu dla motywu białego (`black == false`, domyślny) albo
/// czarnego. Tapeta za kartą jest zawsze przyciemniona (`.wallpaper-dim`).
fn setup_css(black: bool, accent: &str) -> String {
    let accent = effective_accent(black, accent);
    let on_accent = on_accent(&accent);
    // Obramowania kontrolek są ciemniejsze niż obramowanie karty, żeby pola
    // formularza nie znikały na białym tle (widać na zrzucie z QEMU/host).
    let (
        bg,
        fg,
        border,
        muted,
        entry_bg,
        entry_border,
        button_bg,
        button_hover,
        button_border,
        trough,
    ) = if black {
        (
            "#17181b", "#f4f4f5", "#38393d", "#a3a3ab", "#111113", "#4a4a52", "#161618", "#262628",
            "#404045", "#262628",
        )
    } else {
        (
            "#ffffff", "#111111", "#d8d8de", "#66666e", "#ffffff", "#9d9da8", "#ffffff", "#eeeef0",
            "#b8b8c0", "#e6e6ea",
        )
    };
    format!(
        "
        window {{ font-family: Inter, sans-serif; background-color: #000000; }}
        .wallpaper-bg {{ background-color: #141416; }}
        .wallpaper-dim {{ background-color: rgba(0, 0, 0, 0.50); }}
        .setup-card {{ background-color: {bg}; color: {fg};
                       border: 1px solid {border}; border-radius: 16px; }}
        .setup-title {{ color: {fg}; font-size: 26px; font-weight: 800; }}
        .setup-sub {{ color: {muted}; font-size: 13px; }}
        .setup-page-title {{ color: {fg}; font-size: 20px; font-weight: 700; }}
        .setup-field-label {{ color: {fg}; font-weight: 600; }}
        .setup-section {{ color: {fg}; font-weight: 700; margin-top: 4px; }}
        .note {{ color: {muted}; font-size: 12px; }}
        .feedback {{ color: {accent}; font-size: 13px; }}
        .package-title {{ color: {fg}; font-weight: 700; }}
        .package-desc {{ color: {muted}; font-size: 12px; }}
        .selected-package {{ color: {fg}; font-weight: 600; }}
        button {{ background-image: none; background-color: {button_bg}; color: {fg};
                 border: 1px solid {button_border}; border-radius: 8px; padding: 8px 14px; }}
        button:hover {{ background-color: {button_hover}; }}
        button.suggested-action {{ background-color: {accent}; color: {on_accent};
                                   border-color: {accent}; }}
        entry, passwordentry {{ background-color: {entry_bg}; color: {fg};
                                border: 1px solid {entry_border}; border-radius: 8px; padding: 6px 8px; }}
        entry:focus-within, passwordentry:focus-within {{ border-color: {accent}; }}
        checkbutton {{ color: {fg}; }}
        .package-list {{ background-color: transparent; }}
        .setup-progress {{ color: {muted}; font-size: 11px; }}
        .setup-progress trough {{ background-color: {trough}; min-height: 5px; border-radius: 5px; }}
        .setup-progress progress {{ background-color: {accent}; border-radius: 5px; }}
        separator {{ background-color: {border}; }}
        "
    )
}

/// Style GUI setupu według wspólnego motywu. Ustawiamy też preferencję
/// jasnego/ciemnego motywu GTK dla tego procesu (scrollbary, popupy).
fn apply_styles(black: bool, accent: &str) {
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_application_prefer_dark_theme(black);
    }
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&setup_css(black, accent));
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

/// Pierwsza istniejąca tapeta z listy kandydatów: ustawienie `wallpaper`
/// ze wspólnego settings.conf, potem `wallpaper.jpg` obok konfiguracji,
/// branding z obrazu (`/usr/share/fern/...`), na końcu branding z repo.
fn resolve_wallpaper(map: &BTreeMap<String, String>) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(wallpaper) = map.get("wallpaper") {
        if !wallpaper.trim().is_empty() {
            candidates.push(PathBuf::from(wallpaper.trim()));
        }
    }
    candidates.push(config_dir().join("wallpaper.jpg"));
    candidates.push(PathBuf::from("/usr/share/backgrounds/wallhaven-oglrv9.jpg"));
    candidates.push(PathBuf::from("/usr/share/fern/branding/wallpaper.jpg"));
    candidates.push(PathBuf::from("branding/tapety/wallhaven-oglrv9.jpg"));
    candidates.push(PathBuf::from("../branding/tapety/wallhaven-oglrv9.jpg"));
    candidates.push(PathBuf::from("../../branding/tapety/wallhaven-oglrv9.jpg"));
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for ancestor in dir.ancestors().take(5) {
                candidates.push(ancestor.join("branding/tapety/wallhaven-oglrv9.jpg"));
                candidates.push(ancestor.join("../branding/tapety/wallhaven-oglrv9.jpg"));
            }
        }
    }
    candidates.into_iter().find(|path| path.is_file())
}

/// Tło jest przyciemniane osobną warstwą nad teksturą tapety.
fn load_wallpaper_texture(path: &Path) -> Option<gtk::gdk::Texture> {
    let pixbuf = gtk::gdk_pixbuf::Pixbuf::from_file_at_scale(path, 1920, 1080, true)
        .or_else(|_| gtk::gdk_pixbuf::Pixbuf::from_file(path))
        .ok()?;
    Some(gtk::gdk::Texture::for_pixbuf(&pixbuf))
}

// ---------------------------------------------------------------------------
// `--self-test`: karta mierzona przy pełnym ekranie; strony mogą się
// przewijać (pionowo wewnątrz ScrolledWindow to nie przekroczenie),
// ale nic nie może wystawać poza okno ani poza kartę 960×720 / 4:3.
// ---------------------------------------------------------------------------

fn run_self_test(
    window: &gtk::ApplicationWindow,
    aspect: &gtk::AspectFrame,
    stack: &gtk::Stack,
) -> ! {
    window.present();
    window.fullscreen();
    let context = gtk::glib::MainContext::default();
    // Czekamy, aż zadziała dopasowanie rozmiaru karty (idle + poll 250 ms).
    for _ in 0..300 {
        while context.pending() {
            context.iteration(false);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let win_w = window.width().max(1);
    let win_h = window.height().max(1);
    let mut failures: Vec<String> = Vec::new();

    let card_w;
    let card_h;
    match aspect.compute_bounds(window) {
        Some(bounds) => {
            card_w = bounds.width().round() as i32;
            card_h = bounds.height().round() as i32;
            let ratio = if card_h > 0 {
                card_w as f64 / card_h as f64
            } else {
                0.0
            };
            println!("setup: okno={win_w}x{win_h} karta={card_w}x{card_h} ratio={ratio:.3}");
            if card_w > MAX_CARD_W + 2 || card_h > MAX_CARD_H + 2 {
                failures.push(format!(
                    "karta większa niż {MAX_CARD_W}x{MAX_CARD_H}: {card_w}x{card_h}"
                ));
            }
            if card_w > win_w + 2 || card_h > win_h + 2 {
                failures.push(format!(
                    "karta wystaje za okno: {card_w}x{card_h} > {win_w}x{win_h}"
                ));
            }
            if (ratio - 4.0 / 3.0).abs() > 0.02 {
                failures.push(format!("karta nie ma proporcji 4:3: {card_w}x{card_h}"));
            }
        }
        None => {
            eprintln!("SELF-TEST FAIL: karta bez alokacji");
            std::process::exit(1);
        }
    }

    // Minimalna szerokość każdej strony nie może przekraczać karty
    // (wysokość strony może — przewija się w ScrolledWindow).
    for name in STEP_NAMES {
        let Some(page) = stack.child_by_name(name) else {
            failures.push(format!("brak strony {name}"));
            continue;
        };
        let (min_w, nat_w, _, _) = page.measure(gtk::Orientation::Horizontal, -1);
        println!("setup: strona {name}: min_w={min_w} natural_w={nat_w} (karta {card_w})");
        if min_w > card_w {
            failures.push(format!(
                "strona {name} szersza niż karta: min_w={min_w} > {card_w}"
            ));
        }
    }

    // Widoczne drzewo karty/okna musi mieścić się w oknie (pionowo poza
    // przewijanymi obszarami).
    if let Some(root) = window.child() {
        check_visible_bounds(&root, window, win_w, win_h, false, &mut failures);
    }

    if failures.is_empty() {
        println!("SELF-TEST OK");
        std::process::exit(0);
    }
    for failure in &failures {
        eprintln!("SELF-TEST FAIL: {failure}");
    }
    std::process::exit(1);
}

/// Rekurencyjnie sprawdza widoczne widgety względem granic okna.
fn check_visible_bounds(
    widget: &gtk::Widget,
    window: &gtk::ApplicationWindow,
    win_w: i32,
    win_h: i32,
    inside_scrolled: bool,
    failures: &mut Vec<String>,
) {
    if !widget.is_mapped() {
        return;
    }
    if let Some(bounds) = widget.compute_bounds(window) {
        let (x, y) = (bounds.x(), bounds.y());
        let (w, h) = (bounds.width(), bounds.height());
        if w > 0.0 && h > 0.0 {
            let over_x = x < -2.0 || x + w > win_w as f32 + 2.0;
            let over_y = !inside_scrolled && (y < -2.0 || y + h > win_h as f32 + 2.0);
            if over_x || over_y {
                failures.push(format!(
                    "widget poza oknem: x={x:.0} y={y:.0} w={w:.0} h={h:.0} (okno {win_w}x{win_h})"
                ));
            }
        }
    }
    let child_inside = inside_scrolled || widget.is::<gtk::ScrolledWindow>();
    let mut child = widget.first_child();
    while let Some(current) = child {
        check_visible_bounds(&current, window, win_w, win_h, child_inside, failures);
        child = current.next_sibling();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsuje_pacman_ss_z_opisem_i_flagami() {
        // Uwaga: bez kontynuacji `\` na końcu linii — zjadała wcięcia opisu.
        let text = concat!(
            "extra/git 2.56.1-1 [zainstalowano]\n",
            "    the fast distributed version control system\n",
            "core/linux 6.9.3.arch1-1\n",
            "    The Linux kernel and modules\n",
            "    (druga linia opisu)\n",
        );
        let hits = parse_pacman_ss(text);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].repo, "extra");
        assert_eq!(hits[0].name, "git");
        assert_eq!(hits[0].version, "2.56.1-1");
        assert_eq!(
            hits[0].description,
            "the fast distributed version control system"
        );
        assert_eq!(hits[1].full_name(), "core/linux");
        assert_eq!(
            hits[1].description,
            "The Linux kernel and modules (druga linia opisu)"
        );
    }

    #[test]
    fn parsuje_paru_ss_format_aur() {
        let text = concat!(
            "extra/git 2.56.1-1 [0 B 33.54 MiB] [zainstalowano]\n",
            "    the fast distributed version control system\n",
            "aur/paru-bin 2.0.0-1 (+5 0.10)\n",
            "    Paru AUR helper\n",
        );
        let hits = parse_pacman_ss(text);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[1].repo, "aur");
        assert_eq!(hits[1].name, "paru-bin");
        assert_eq!(hits[1].version, "2.0.0-1");
    }

    #[test]
    fn parser_ignoruuje_smieci_i_puste() {
        assert!(parse_pacman_ss("").is_empty());
        assert!(parse_pacman_ss("bez slasha\n    opis bez naglowka\n").is_empty());
        assert!(parse_pacman_ss("\n\n   \n").is_empty());
    }

    #[test]
    fn waliduje_fraze_wyszukiwania() {
        assert_eq!(validate_search_query(" git ").unwrap(), "git");
        assert!(validate_search_query("").is_err());
        assert!(validate_search_query("-Syu").is_err());
        assert!(validate_search_query("git\u{1}").is_err());
        assert!(validate_search_query(&"a".repeat(101)).is_err());
    }

    #[test]
    fn reczne_dodawanie_normalizuje_i_odrzuca() {
        let mut selected = BTreeSet::new();
        let (added, invalid) =
            add_manual_packages("extra/git, htop, zle znaki!, extra/git", &mut selected);
        assert_eq!(added, vec!["git".to_string(), "htop".to_string()]);
        assert_eq!(invalid, vec!["zle znaki!".to_string()]);
        assert!(selected.contains("git") && selected.contains("htop"));
    }

    #[test]
    fn motyw_domyslnie_bialy_z_fallbackiem() {
        assert!(!theme_black_from(&BTreeMap::new()));
        assert!(theme_black_from(&parse_settings_conf("theme=black\n")));
        assert!(!theme_black_from(&parse_settings_conf(
            "theme=white\ntheme_dark=1\n"
        )));
        assert!(theme_black_from(&parse_settings_conf("theme_dark=1\n")));
    }

    #[test]
    fn karta_4_3_maks_960x720() {
        assert_eq!(card_target_size(1920, 1080), (960, 720));
        assert_eq!(card_target_size(1280, 800), (960, 720));
        assert_eq!(card_target_size(800, 600), (714, 536));
        assert_eq!(card_target_size(1024, 600), (714, 536));
        for (w, h) in [card_target_size(1920, 1080), card_target_size(800, 600)] {
            assert!((w as f64 / h as f64 - 4.0 / 3.0).abs() < 0.01);
        }
    }

    #[test]
    fn akcent_domyslnie_czarny_css_bialy_czarny() {
        assert_eq!(accent_from(&BTreeMap::new()), "#000000");
        let white = setup_css(false, "#000000");
        assert!(white.contains("background-color: #ffffff"));
        assert!(white.contains("color: #111111"));
        assert!(!white.contains("#56b870"));
        let black = setup_css(true, "#000000");
        assert!(black.contains("background-color: #000000"));
        assert!(black.contains("color: #ffffff"));
        // Zielony akcent tylko, gdy użytkownik go wybrał.
        assert!(setup_css(false, "#56b870").contains("#56b870"));
        assert_eq!(effective_accent(true, "#000000"), "#ffffff");
        assert_eq!(on_accent("#56b870"), "#111111");
    }
}
