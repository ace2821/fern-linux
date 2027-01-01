//! fern-settings: centrum ustawień BlinkWC (GTK4).
//!
//! Strony pogrupowane jak w macOS: Personalizacja (Wygląd, Tapeta,
//! Panel i dock), Sprzęt (Monitory, Jasność, Dźwięk, Bateria, Bluetooth),
//! Sieć (WiFi), System (Klawiatura i język, Data i godzina, Aplikacje
//! i skróty, Aktualizacje i migawki, Informacje) oraz Konto (Konta).
//! Ustawienia trzymamy w `~/.config/fern/settings.conf` (patrz `config.rs`),
//! a te dotyczące GTK także w `~/.config/gtk-4.0/`. Parsery wyjścia
//! zewnętrznych narzędzi są w `parsers.rs` (czyste, z testami).

mod config;
mod parsers;

use gtk::prelude::*;
use gtk4 as gtk;
use parsers::{AudioDevice, BatteryInfo, Monitor};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;

const APP_ID: &str = "org.fern.Settings";
const SIDEBAR_WIDTH: i32 = 220;
const WINDOW_WIDTH: i32 = 900;
const WINDOW_HEIGHT: i32 = 620;

/// Wszystkie strony w kolejności sidebara: (grupa, nazwa, ikona).
const PAGE_DEFS: &[(&str, &str, &str)] = &[
    (
        "Personalizacja",
        "Wygląd",
        "preferences-desktop-theme-symbolic",
    ),
    (
        "Personalizacja",
        "Tapeta",
        "preferences-desktop-wallpaper-symbolic",
    ),
    (
        "Personalizacja",
        "Panel i dock",
        "preferences-desktop-display-symbolic",
    ),
    ("Sprzęt", "Monitory", "video-display-symbolic"),
    ("Sprzęt", "Jasność", "display-brightness-symbolic"),
    ("Sprzęt", "Dźwięk", "audio-volume-high-symbolic"),
    ("Sprzęt", "Bateria", "battery-full-symbolic"),
    ("Sprzęt", "Bluetooth", "bluetooth-symbolic"),
    ("Sieć", "WiFi", "network-wireless-symbolic"),
    ("System", "Klawiatura i język", "input-keyboard-symbolic"),
    (
        "System",
        "Data i godzina",
        "preferences-system-time-symbolic",
    ),
    (
        "System",
        "Aplikacje i skróty",
        "preferences-desktop-applications-symbolic",
    ),
    (
        "System",
        "Aktualizacje i migawki",
        "system-software-update-symbolic",
    ),
    ("System", "Informacje", "help-about-symbolic"),
    ("Konto", "Konta", "avatar-default-symbolic"),
];

fn main() -> gtk::glib::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let self_test = args.iter().any(|arg| arg == "--self-test");
    let app = gtk::Application::builder().application_id(APP_ID).build();
    app.connect_activate(move |app| build_ui(app, self_test));
    let mut gtk_args = vec!["fern-settings".to_string()];
    for arg in &args {
        if arg != "--self-test" {
            gtk_args.push(arg.clone());
        }
    }
    app.run_with_args(&gtk_args)
}

/// Buduje okno z sidebarem i stronami z [`PAGE_DEFS`].
fn build_ui(app: &gtk::Application, self_test: bool) {
    apply_styles();
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("Ustawienia BlinkWC")
        .default_width(WINDOW_WIDTH)
        .default_height(WINDOW_HEIGHT)
        .build();
    window.add_css_class("fern-settings");

    let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);

    // Sidebar w stylu macOS: wyszukiwanie + pogrupowana lista.
    let sidebar = gtk::Box::new(gtk::Orientation::Vertical, 0);
    sidebar.add_css_class("settings-sidebar");
    sidebar.set_width_request(SIDEBAR_WIDTH);

    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some("Szukaj ustawień"));
    search.set_margin_top(12);
    search.set_margin_bottom(8);
    search.set_margin_start(12);
    search.set_margin_end(12);
    sidebar.append(&search);

    let nav = gtk::ListBox::new();
    nav.add_css_class("settings-nav");
    nav.set_selection_mode(gtk::SelectionMode::Single);
    let stack = gtk::Stack::new();
    stack.set_hexpand(true);
    stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    stack.set_transition_duration(130);

    let pages: Vec<gtk::Widget> = vec![
        page_appearance(),
        page_wallpaper(),
        page_panel(),
        page_monitors(),
        page_brightness(),
        page_audio(),
        page_battery(),
        page_bluetooth(),
        page_wifi(),
        page_keyboard_language(),
        page_datetime(),
        page_apps_shortcuts(),
        page_updates(),
        page_about(),
        page_accounts(),
    ];
    debug_assert_eq!(pages.len(), PAGE_DEFS.len());
    let mut last_group = "";
    for ((group, name, icon), page) in PAGE_DEFS.iter().zip(pages) {
        if *group != last_group {
            let header = gtk::ListBoxRow::new();
            header.set_selectable(false);
            header.set_activatable(false);
            let label = gtk::Label::new(Some(group));
            label.add_css_class("nav-group");
            label.set_halign(gtk::Align::Start);
            header.set_child(Some(&label));
            nav.append(&header);
            last_group = group;
        }
        let row = gtk::ListBoxRow::new();
        row.set_widget_name(name);
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        content.set_margin_top(6);
        content.set_margin_bottom(6);
        let image = gtk::Image::from_icon_name(icon);
        image.set_pixel_size(18);
        let label = gtk::Label::new(Some(name));
        label.set_halign(gtk::Align::Start);
        content.append(&image);
        content.append(&label);
        row.set_child(Some(&content));
        nav.append(&row);
        stack.add_named(&page, Some(name));
    }
    {
        let stack = stack.clone();
        nav.connect_row_selected(move |_, row| {
            if let Some(row) = row {
                let name = row.widget_name();
                if !name.is_empty() {
                    stack.set_visible_child_name(&name);
                }
            }
        });
    }
    {
        // Filtr wyszukiwania: ukrywa wiersze bez dopasowania (nagłówki zostają).
        let nav = nav.clone();
        search.connect_search_changed(move |entry| {
            let query = entry.text().to_lowercase();
            let mut child = nav.first_child();
            while let Some(widget) = child {
                if let Some(row) = widget.downcast_ref::<gtk::ListBoxRow>() {
                    if row.is_selectable() {
                        let name = row.widget_name().to_lowercase();
                        row.set_visible(query.is_empty() || name.contains(&query));
                    }
                }
                child = widget.next_sibling();
            }
        });
    }
    if let Some(first) = nav.row_at_index(1) {
        nav.select_row(Some(&first));
    }
    sidebar.append(&nav);

    root.append(&sidebar);
    root.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    root.append(&stack);
    window.set_child(Some(&root));
    window.present();
    if self_test {
        run_self_test(&window, &stack);
    }
}

// ---------------------------------------------------------------------------
// Strona „Wygląd": motyw, akcent, czcionki, motywy GTK, ikony, kursory,
// dekoracje okien (tylko zapis do settings.conf, bez nadpisywania rc.xml).
// ---------------------------------------------------------------------------

fn page_appearance() -> gtk::Widget {
    let page = page("Wygląd");
    let feedback = feedback();

    // Motyw wspólny dla Fern Setupu, Ustawień i Panelu: klucz `theme`
    // w settings.conf. Domyślnie biały; czarny zamienia wszystko, co
    // białe, na czarne (tła czarne, tekst biały).
    let theme_row = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    let white_btn = gtk::CheckButton::with_label("Biały (domyślny)");
    let black_btn = gtk::CheckButton::with_label("Czarny");
    black_btn.set_group(Some(&white_btn));
    if config::theme_black() {
        black_btn.set_active(true);
    } else {
        white_btn.set_active(true);
    }
    {
        let feedback = feedback.clone();
        black_btn.connect_toggled(move |button| {
            if button.is_active() {
                config::set_theme(true);
                apply_theme(true);
                set_feedback(
                    &feedback,
                    "Zapisano czarny motyw (Setup i Panel zastosują go po uruchomieniu)",
                );
            }
        });
    }
    {
        let feedback = feedback.clone();
        white_btn.connect_toggled(move |button| {
            if button.is_active() {
                config::set_theme(false);
                apply_theme(false);
                set_feedback(
                    &feedback,
                    "Zapisano biały motyw (Setup i Panel zastosują go po uruchomieniu)",
                );
            }
        });
    }
    theme_row.append(&white_btn);
    theme_row.append(&black_btn);
    page.append(&row("Motyw", &theme_row));

    let colors = [
        ("#000000", "Czarny"),
        ("#2e7d32", "Leśna zieleń"),
        ("#56b870", "Mięta"),
        ("#0d6efd", "Niebieski"),
        ("#c62828", "Czerwony"),
        ("#6a1b9a", "Fiolet"),
        ("#e0a93b", "Bursztyn"),
    ];
    let color_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let current_accent = config::get("accent").unwrap_or_else(|| "#000000".to_string());
    let mut swatches = String::new();
    for (index, (hex, _)) in colors.iter().enumerate() {
        swatches.push_str(&format!(".accent-{index} {{ background-color: {hex}; }}\n"));
    }
    let swatch_provider = gtk::CssProvider::new();
    swatch_provider.load_from_string(&swatches);
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &swatch_provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
    for (index, (hex, name)) in colors.into_iter().enumerate() {
        let button = gtk::Button::new();
        button.add_css_class("accent-button");
        button.add_css_class(&format!("accent-{index}"));
        button.set_tooltip_text(Some(&format!("{name} ({hex})")));
        if hex == current_accent {
            button.add_css_class("accent-selected");
        }
        {
            let feedback = feedback.clone();
            button.connect_clicked(move |button| {
                config::set("accent", hex);
                apply_accent(hex);
                if let Some(parent) = button.parent() {
                    let mut sibling = parent.first_child();
                    while let Some(widget) = sibling {
                        widget.remove_css_class("accent-selected");
                        sibling = widget.next_sibling();
                    }
                }
                button.add_css_class("accent-selected");
                set_feedback(&feedback, &format!("Zapisano akcent {hex}"));
            });
        }
        color_row.append(&button);
    }
    page.append(&row("Kolor akcentu", &color_row));

    // Czcionka UI + rozmiar → gtk-4.0/settings.ini (gtk-font-name) i gtk.css.
    page.append(&section("Czcionka"));
    let (ini_font, ini_size) = gtk_font_from_ini();
    let font_entry = gtk::Entry::new();
    font_entry.set_hexpand(true);
    font_entry.set_text(
        &config::get("font_ui")
            .or(ini_font)
            .unwrap_or_else(|| "Sans".to_string()),
    );
    let font_size = gtk::SpinButton::with_range(8.0, 24.0, 1.0);
    font_size.set_value(
        config::get("font_size")
            .and_then(|value| value.parse().ok())
            .or(ini_size.map(f64::from))
            .unwrap_or(11.0),
    );
    let font_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    font_row.append(&font_entry);
    font_row.append(&font_size);
    page.append(&row("Czcionka interfejsu (nazwa i rozmiar)", &font_row));
    {
        let feedback = feedback.clone();
        let entry = font_entry.clone();
        let size = font_size.clone();
        let btn = gtk::Button::with_label("Zapisz czcionkę");
        let feedback_btn = feedback.clone();
        btn.connect_clicked(move |_| save_font_settings(&entry, size.value(), &feedback_btn));
        let feedback_entry = feedback;
        let entry_for_enter = font_entry.clone();
        let size_for_enter = font_size.clone();
        font_entry.connect_activate(move |_| {
            save_font_settings(&entry_for_enter, size_for_enter.value(), &feedback_entry)
        });
        page.append(&btn);
    }

    // Motyw GTK / ikony / kursory: listy katalogów + zapis do settings.ini.
    page.append(&section("Motywy GTK, ikony i kursory"));
    let mut themes = dir_names(Path::new("/usr/share/themes"));
    ensure_contains(
        &mut themes,
        config::get("gtk_theme").or_else(|| gtk_ini_value("gtk-theme-name")),
    );
    append_theme_dropdown(&page, &feedback, "Motyw GTK", themes, "gtk_theme");

    let mut icons = dir_names(Path::new("/usr/share/icons"));
    ensure_contains(
        &mut icons,
        config::get("icon_theme").or_else(|| gtk_ini_value("gtk-icon-theme-name")),
    );
    append_theme_dropdown(&page, &feedback, "Motyw ikon", icons, "icon_theme");

    let mut cursors = dir_names_where(Path::new("/usr/share/icons"), |path| {
        path.join("cursors").is_dir()
    });
    ensure_contains(
        &mut cursors,
        config::get("cursor_theme").or_else(|| gtk_ini_value("gtk-cursor-theme-name")),
    );
    append_theme_dropdown(&page, &feedback, "Motyw kursora", cursors, "cursor_theme");

    // Dekoracje okien: TYLKO settings.conf (nie nadpisujemy aktywnego
    // ~/.config/labwc/rc.xml) — zadziała po restarcie sesji.
    page.append(&section("Dekoracje okien"));
    let radius = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 16.0, 1.0);
    radius.set_hexpand(true);
    radius.set_value(
        config::get("window_corner_radius")
            .and_then(|value| value.parse().ok())
            .unwrap_or(8.0),
    );
    {
        let feedback = feedback.clone();
        radius.connect_value_changed(move |scale| {
            config::set("window_corner_radius", &format!("{}", scale.value() as i32));
            set_feedback(&feedback, "Zapisano zaokrąglenie (po restarcie sesji)");
        });
    }
    page.append(&row("Zaokrąglenie rogów okna (px)", &radius));

    let border_hex = config::get("window_border_color").unwrap_or_else(|| "#3a3a3c".to_string());
    let border_entry = gtk::Entry::new();
    border_entry.set_text(&border_hex);
    border_entry.set_width_chars(10);
    let border_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let border_save = gtk::Button::with_label("Zapisz kolor");
    border_row.append(&border_entry);
    border_row.append(&border_save);
    {
        let feedback = feedback.clone();
        let entry = border_entry.clone();
        let feedback_btn = feedback.clone();
        border_save.connect_clicked(move |_| save_border_color(&entry, &feedback_btn));
        let feedback2 = feedback;
        border_entry.connect_activate(move |entry| save_border_color(entry, &feedback2));
    }
    page.append(&row("Kolor obramowania okna", &border_row));

    page.append(&feedback);
    let note = gtk::Label::new(Some(
        "Zmiany GTK zapisują się w ~/.config/gtk-4.0 i działają w nowych aplikacjach. \
         Zaokrąglenie i kolor obramowania zapisujemy tylko w ~/.config/fern/settings.conf \
         (nie zmieniamy aktywnego rc.xml labwc) — zadziałają po restarcie sesji.",
    ));
    note.set_wrap(true);
    note.set_xalign(0.0);
    note.add_css_class("note");
    page.append(&note);
    wrap(page)
}

fn save_font_settings(entry: &gtk::Entry, size: f64, feedback: &gtk::Label) {
    let family = entry.text().trim().to_string();
    if family.is_empty() {
        set_feedback(feedback, "Podaj nazwę czcionki");
    } else {
        config::set("font_ui", &family);
        config::set("font_size", &format!("{}", size as i32));
        write_gtk_settings_ini();
        refresh_gtk_css();
        set_feedback(feedback, "Zapisano czcionkę");
    }
}

/// Dodaje wiersz z listą (motyw/ikony/kursory) zapisującą wybrany klucz.
fn append_theme_dropdown(
    page: &gtk::Box,
    feedback: &gtk::Label,
    label: &str,
    items: Vec<String>,
    key: &'static str,
) {
    if items.is_empty() {
        page.append(&info_row(label, "niedostępne (brak w /usr/share)"));
        return;
    }
    let current = config::get(key);
    let dropdown = dropdown_from(&items, current.as_deref());
    let items_rc = Rc::new(items);
    let feedback = feedback.clone();
    dropdown.connect_selected_notify(move |dd| {
        if let Some(value) = items_rc.get(dd.selected() as usize) {
            config::set(key, value);
            write_gtk_settings_ini();
            set_feedback(&feedback, &format!("Zapisano: {value}"));
        }
    });
    page.append(&row(label, &dropdown));
}

// ---------------------------------------------------------------------------
// Strona „Tapeta": siatka miniaturek (FlowBox) + duży podgląd.
// ---------------------------------------------------------------------------

fn page_wallpaper() -> gtk::Widget {
    let page = page("Tapeta");
    let feedback = feedback();
    let selected: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));

    let preview = scaled_picture(Path::new(""), 320, 180);
    preview.set_halign(gtk::Align::Center);
    let current = config::get("wallpaper").unwrap_or_default();
    if !current.is_empty() && Path::new(&current).exists() {
        set_preview_image(&preview, Path::new(&current));
    }
    page.append(&preview);
    let current_text = if current.is_empty() {
        "Aktualna tapeta: (brak)".to_string()
    } else {
        format!(
            "Aktualna: {}",
            Path::new(&current)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| current.clone())
        )
    };
    let current_label = gtk::Label::new(Some(&current_text));
    current_label.add_css_class("note");
    current_label.set_halign(gtk::Align::Center);
    page.append(&current_label);

    let apply = gtk::Button::with_label("Zastosuj tapetę");
    apply.set_sensitive(false);
    apply.set_halign(gtk::Align::Start);

    let files = wallpaper_files();
    if files.is_empty() {
        let label = gtk::Label::new(Some(
            "Brak tapet. Wrzuć pliki .jpg/.png/.webp do ~/Obrazy/Tapety albo /usr/share/backgrounds.",
        ));
        label.set_wrap(true);
        label.set_xalign(0.0);
        label.add_css_class("note");
        page.append(&label);
    } else {
        let flow = gtk::FlowBox::new();
        flow.set_selection_mode(gtk::SelectionMode::None);
        flow.set_homogeneous(true);
        flow.set_max_children_per_line(3);
        flow.set_min_children_per_line(1);
        flow.set_column_spacing(12);
        flow.set_row_spacing(12);

        for path in &files {
            let is_current = path.to_string_lossy() == current;
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default();
            let tile_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
            let image = scaled_picture(path, 160, 90);
            image.set_halign(gtk::Align::Center);
            tile_box.append(&image);
            let label = gtk::Label::new(Some(&format!(
                "{}{name}",
                if is_current { "● " } else { "" }
            )));
            if is_current {
                label.add_css_class("wallpaper-current-name");
            }
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            label.set_max_width_chars(24);
            label.set_halign(gtk::Align::Center);
            tile_box.append(&label);

            let tile = gtk::Button::new();
            tile.add_css_class("wallpaper-tile");
            if is_current {
                tile.add_css_class("wallpaper-current");
                tile.add_css_class("wallpaper-selected");
                *selected.borrow_mut() = Some(path.clone());
                apply.set_sensitive(true);
            }
            tile.set_child(Some(&tile_box));
            tile.set_tooltip_text(Some(&path.to_string_lossy()));

            {
                let flow = flow.clone();
                let tile = tile.clone();
                let selected = Rc::clone(&selected);
                let preview = preview.clone();
                let apply = apply.clone();
                let path = path.clone();
                tile.connect_clicked(move |clicked| {
                    select_wallpaper_tile(
                        &flow,
                        clicked,
                        &selected,
                        &preview,
                        &apply,
                        path.clone(),
                    );
                });
            }
            {
                // Podwójne kliknięcie = zastosuj od razu.
                let gesture = gtk::GestureClick::new();
                gesture.set_button(1);
                let flow = flow.clone();
                let tile_gesture = tile.clone();
                let selected = Rc::clone(&selected);
                let preview = preview.clone();
                let apply = apply.clone();
                let feedback = feedback.clone();
                let path = path.clone();
                gesture.connect_pressed(move |_, n_press, _, _| {
                    if n_press == 2 {
                        select_wallpaper_tile(
                            &flow,
                            &tile_gesture,
                            &selected,
                            &preview,
                            &apply,
                            path.clone(),
                        );
                        apply_wallpaper(&path, &feedback);
                    }
                });
                tile.add_controller(gesture);
            }

            let child = gtk::FlowBoxChild::new();
            child.set_widget_name(&path.to_string_lossy());
            child.set_child(Some(&tile));
            flow.append(&child);
        }

        let scroll = gtk::ScrolledWindow::builder()
            .min_content_height(190)
            .max_content_height(250)
            .child(&flow)
            .build();
        page.append(&scroll);
        let hint = gtk::Label::new(Some(
            "Kliknięcie wybiera, podwójne kliknięcie od razu stosuje tapetę.",
        ));
        hint.add_css_class("note");
        hint.set_xalign(0.0);
        page.append(&hint);
    }

    {
        let selected = Rc::clone(&selected);
        let feedback = feedback.clone();
        apply.connect_clicked(move |_| {
            if let Some(path) = selected.borrow().clone() {
                apply_wallpaper(&path, &feedback);
            }
        });
    }
    page.append(&apply);
    page.append(&feedback);
    wrap(page)
}

/// Zaznacza kafelek tapety, aktualizuje podgląd i odblokowuje „Zastosuj".
fn select_wallpaper_tile(
    flow: &gtk::FlowBox,
    clicked: &gtk::Button,
    selected: &Rc<RefCell<Option<PathBuf>>>,
    preview: &gtk::Picture,
    apply: &gtk::Button,
    path: PathBuf,
) {
    let mut child = flow.first_child();
    while let Some(widget) = child {
        if let Some(tile) = widget.downcast_ref::<gtk::FlowBoxChild>() {
            if let Some(inner) = tile.first_child() {
                inner.remove_css_class("wallpaper-selected");
            }
        }
        child = widget.next_sibling();
    }
    clicked.add_css_class("wallpaper-selected");
    set_preview_image(preview, &path);
    *selected.borrow_mut() = Some(path);
    apply.set_sensitive(true);
}

/// Zapisuje tapetę do konfiguracji i (jeśli jest) uruchamia swaybg.
fn apply_wallpaper(path: &Path, feedback: &gtk::Label) {
    config::set("wallpaper", &path.to_string_lossy());
    let _ = Command::new("pkill").args(["-x", "swaybg"]).status();
    match Command::new("swaybg")
        .args(["-i", &path.to_string_lossy(), "-m", "fill"])
        .spawn()
    {
        Ok(_) => set_feedback(feedback, "Tapeta zastosowana"),
        Err(error) => set_feedback(
            feedback,
            &format!("Zapisano tapetę, ale swaybg niedostępny ({error})"),
        ),
    }
}

/// Miniatura pixbuf z zachowaniem proporcji (albo `None` przy błędzie).
fn scaled_pixbuf(path: &Path, width: i32, height: i32) -> Option<gtk::gdk_pixbuf::Pixbuf> {
    gtk::gdk_pixbuf::Pixbuf::from_file_at_scale(path, width, height, true).ok()
}

/// Obrazek dopasowany do ramki w×h z zachowaniem proporcji (`GtkPicture`).
fn scaled_picture(path: &Path, width: i32, height: i32) -> gtk::Picture {
    let picture = gtk::Picture::new();
    picture.set_content_fit(gtk::ContentFit::Contain);
    picture.set_can_shrink(true);
    picture.set_size_request(width, height);
    if let Some(pixbuf) = scaled_pixbuf(path, width, height) {
        let texture = gtk::gdk::Texture::for_pixbuf(&pixbuf);
        picture.set_paintable(Some(&texture));
    }
    picture
}

/// Ustawia obraz podglądu (miniatura w proporcjach).
fn set_preview_image(preview: &gtk::Picture, path: &Path) {
    match scaled_pixbuf(path, 320, 180) {
        Some(pixbuf) => {
            let texture = gtk::gdk::Texture::for_pixbuf(&pixbuf);
            preview.set_paintable(Some(&texture));
        }
        None => preview.set_paintable(None::<&gtk::gdk::Texture>),
    }
}

// ---------------------------------------------------------------------------
// Strona „Panel i dock" (bez zmian względem 0.1.0)
// ---------------------------------------------------------------------------

fn page_panel() -> gtk::Widget {
    let page = page("Panel i dock");
    let feedback = feedback();
    let height = gtk::SpinButton::with_range(24.0, 64.0, 4.0);
    height.set_value(
        config::get("panel_height")
            .and_then(|value| value.parse().ok())
            .unwrap_or(40.0),
    );
    {
        let feedback = feedback.clone();
        height.connect_value_changed(move |spin| {
            config::set("panel_height", &format!("{}", spin.value() as i32));
            set_feedback(
                &feedback,
                "Zapisano wysokość (zadziała po restarcie panelu)",
            );
        });
    }
    page.append(&row("Wysokość panelu (px)", &height));

    let dock_hide = gtk::Switch::new();
    dock_hide.set_active(config::get("dock_autohide").as_deref() == Some("1"));
    {
        let feedback = feedback.clone();
        dock_hide.connect_active_notify(move |switch| {
            config::set("dock_autohide", if switch.is_active() { "1" } else { "0" });
            set_feedback(&feedback, "Zapisano ustawienie docka");
        });
    }
    page.append(&row("Chowaj dock automatycznie", &dock_hide));
    page.append(&feedback);

    let note = gtk::Label::new(Some(
        "Pozycje: panel na górze, dock na dole. Zmiany działają po restarcie panelu/sesji.",
    ));
    note.set_wrap(true);
    note.set_xalign(0.0);
    note.add_css_class("note");
    page.append(&note);
    wrap(page)
}

// ---------------------------------------------------------------------------
// Strona „Monitory" (wlr-randr) + nocne światło + HDR (placeholder)
// ---------------------------------------------------------------------------

fn page_monitors() -> gtk::Widget {
    let page = page("Monitory");
    let feedback = feedback();
    let container = gtk::Box::new(gtk::Orientation::Vertical, 10);
    append_monitor_controls(&container);
    page.append(&container);

    let refresh = gtk::Button::with_label("Odśwież listę monitorów");
    refresh.set_halign(gtk::Align::Start);
    {
        let container = container.clone();
        refresh.connect_clicked(move |_| {
            clear_box(&container);
            append_monitor_controls(&container);
        });
    }
    page.append(&refresh);

    page.append(&section("Główny monitor"));
    let monitors = current_monitors();
    if monitors.is_empty() {
        page.append(&info_row("Główny monitor", "niedostępne (brak wlr-randr)"));
    } else {
        let names: Vec<String> = monitors.iter().map(|m| m.name.clone()).collect();
        let names_rc = Rc::new(names);
        let dropdown = dropdown_from(&names_rc, config::get("primary_monitor").as_deref());
        let set_primary = gtk::Button::with_label("Ustaw jako główny");
        {
            let names_rc = Rc::clone(&names_rc);
            let feedback = feedback.clone();
            let dropdown = dropdown.clone();
            set_primary.connect_clicked(move |_| {
                if let Some(name) = names_rc.get(dropdown.selected() as usize) {
                    config::set("primary_monitor", name);
                    set_feedback(
                        &feedback,
                        "Zapisano preferencję głównego monitora (wlr-randr nie obsługuje primary; działa po restarcie sesji/skryptach)",
                    );
                }
            });
        }
        let primary_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        primary_row.append(&dropdown);
        primary_row.append(&set_primary);
        page.append(&row("Preferowany główny monitor", &primary_row));
    }

    page.append(&section("Nocne światło"));
    let night_tool: Option<&'static str> = if program_available("gammastep") {
        Some("gammastep")
    } else if program_available("wlsunset") {
        Some("wlsunset")
    } else {
        None
    };
    let night_switch = gtk::Switch::new();
    let temperature = gtk::Scale::with_range(gtk::Orientation::Horizontal, 1000.0, 8000.0, 100.0);
    temperature.set_hexpand(true);
    temperature.set_value(
        config::get("night_temperature")
            .and_then(|value| value.parse().ok())
            .unwrap_or(4500.0),
    );
    let temp_label = gtk::Label::new(Some(&format!("{} K", temperature.value() as i32)));
    temp_label.add_css_class("info-key");
    match night_tool {
        Some(tool) => {
            night_switch.set_active(config::get("night_light").as_deref() == Some("1"));
            page.append(&row(&format!("Nocne światło ({tool})"), &night_switch));
            page.append(&row("Temperatura barwowa", &temperature));
            page.append(&temp_label);
            {
                let feedback = feedback.clone();
                let temperature = temperature.clone();
                let temp_label = temp_label.clone();
                night_switch.connect_active_notify(move |switch| {
                    let temp = temperature.value() as i32;
                    apply_night_light(switch.is_active(), temp, &feedback);
                    temp_label.set_text(&format!("{temp} K"));
                });
            }
            {
                let feedback = feedback.clone();
                let temp_label = temp_label.clone();
                let night_switch = night_switch.clone();
                temperature.connect_value_changed(move |scale| {
                    let temp = scale.value() as i32;
                    temp_label.set_text(&format!("{temp} K"));
                    config::set("night_temperature", &temp.to_string());
                    if night_switch.is_active() {
                        apply_night_light(true, temp, &feedback);
                    }
                });
            }
        }
        None => {
            night_switch.set_sensitive(false);
            temperature.set_sensitive(false);
            page.append(&row("Nocne światło", &night_switch));
            page.append(&temperature);
            let label = gtk::Label::new(Some("Niedostępne: brak gammastep i wlsunset w systemie."));
            label.add_css_class("note");
            label.set_xalign(0.0);
            label.set_wrap(true);
            page.append(&label);
        }
    }

    page.append(&section("HDR"));
    let hdr = gtk::Switch::new();
    hdr.set_sensitive(false);
    page.append(&row("HDR — niedostępne w wlroots", &hdr));

    page.append(&feedback);
    wrap(page)
}

fn current_monitors() -> Vec<Monitor> {
    if !program_available("wlr-randr") {
        return Vec::new();
    }
    parsers::parse_wlr_randr(&run_output("wlr-randr", &[]))
}

/// Buduje kontrolki monitorów w kontenerze (do użycia też przy odświeżaniu).
fn append_monitor_controls(container: &gtk::Box) {
    if !program_available("wlr-randr") {
        let label = gtk::Label::new(Some("Niedostępne: brak narzędzia wlr-randr w systemie."));
        label.add_css_class("note");
        label.set_wrap(true);
        label.set_xalign(0.0);
        container.append(&label);
        return;
    }
    let monitors = current_monitors();
    if monitors.is_empty() {
        let label = gtk::Label::new(Some(
            "wlr-randr nie zwraca żadnego wyjścia (brak sesji Wayland?).",
        ));
        label.add_css_class("note");
        label.set_wrap(true);
        label.set_xalign(0.0);
        container.append(&label);
        return;
    }
    // Komunikaty błędów trafiają do osobnej etykiety w kontenerze strony,
    // dokładanej na końcu (patrz niżej: feedback jest ostatnim dzieckiem
    // strony, więc tutaj zbieramy status w etykiecie kontenera).
    let status = gtk::Label::new(None);
    status.add_css_class("feedback");
    status.set_xalign(0.0);
    status.set_wrap(true);
    for monitor in &monitors {
        container.append(&section(&monitor.name));
        let state = if monitor.enabled {
            "włączony"
        } else {
            "wyłączony"
        };
        let current_text = monitor
            .current_mode()
            .map(|mode| mode.label())
            .unwrap_or_else(|| "—".to_string());
        let mut details = format!("Stan: {state}");
        if !monitor.position.is_empty() {
            details.push_str(&format!("  •  Pozycja: {}", monitor.position));
        }
        details.push_str(&format!("  •  Bieżący tryb: {current_text}"));
        if !monitor.description.is_empty() {
            details.push_str(&format!("  •  {}", monitor.description));
        }
        let details_label = gtk::Label::new(Some(&details));
        details_label.set_wrap(true);
        details_label.set_xalign(0.0);
        container.append(&details_label);

        if !monitor.modes.is_empty() {
            let labels: Vec<String> = monitor
                .modes
                .iter()
                .map(parsers::MonitorMode::label)
                .collect();
            let current_index = monitor.modes.iter().position(|mode| mode.current);
            let dropdown = dropdown_from(&labels, current_index.map(|idx| labels[idx].as_str()));
            let modes = Rc::new(monitor.modes.clone());
            let name = monitor.name.clone();
            let status = status.clone();
            dropdown.connect_selected_notify(move |dd| {
                if let Some(mode) = modes.get(dd.selected() as usize) {
                    let (ok, out) = run_command(
                        "wlr-randr",
                        &["--output", &name, "--mode", &mode.mode_arg()],
                    );
                    let message = if ok {
                        format!("Ustawiono tryb {}: {}", name, mode.mode_arg())
                    } else {
                        format!("Nie udało się zmienić trybu: {}", first_line(&out))
                    };
                    set_feedback(&status, &message);
                }
            });
            container.append(&row("Rozdzielczość / odświeżanie", &dropdown));
        }

        let power = gtk::Button::with_label(if monitor.enabled {
            "Wyłącz monitor"
        } else {
            "Włącz monitor"
        });
        power.set_halign(gtk::Align::Start);
        let name = monitor.name.clone();
        let was_enabled = monitor.enabled;
        let status = status.clone();
        power.connect_clicked(move |_| {
            let (ok, out) = set_output_enabled(&name, !was_enabled);
            let message = if ok {
                format!(
                    "{}: {}",
                    name,
                    if was_enabled {
                        "wyłączony"
                    } else {
                        "włączony"
                    }
                )
            } else {
                format!("Nie udało się przełączyć wyjścia: {}", first_line(&out))
            };
            set_feedback(&status, &message);
        });
        container.append(&power);
    }
    container.append(&status);
}

/// Włącza/wyłącza wyjście: `wlopm`, jeśli jest, inaczej `wlr-randr --on/--off`.
fn set_output_enabled(name: &str, enabled: bool) -> (bool, String) {
    if program_available("wlopm") {
        let flag = if enabled { "--on" } else { "--off" };
        run_command("wlopm", &[flag, name])
    } else {
        let flag = if enabled { "--on" } else { "--off" };
        run_command("wlr-randr", &["--output", name, flag])
    }
}

/// Stosuje nocne światło przez gammastep (`-O`/`-x`) albo wlsunset.
fn apply_night_light(enabled: bool, temperature: i32, feedback: &gtk::Label) {
    config::set("night_light", if enabled { "1" } else { "0" });
    config::set("night_temperature", &temperature.to_string());
    if program_available("gammastep") {
        let (ok, out) = if enabled {
            run_command("gammastep", &["-O", &temperature.to_string()])
        } else {
            let (ok, _) = run_command("gammastep", &["-x"]);
            if ok {
                (true, String::new())
            } else {
                run_command("gammastep", &["-O", "6500"])
            }
        };
        set_feedback(
            feedback,
            &if ok {
                if enabled {
                    format!("Nocne światło: {temperature} K")
                } else {
                    "Nocne światło wyłączone".to_string()
                }
            } else {
                format!("gammastep nie zadziałał: {}", first_line(&out))
            },
        );
    } else if program_available("wlsunset") {
        if enabled {
            let _ = Command::new("pkill").args(["-x", "wlsunset"]).status();
            match Command::new("wlsunset")
                .args(["-t", &temperature.to_string()])
                .spawn()
            {
                Ok(_) => set_feedback(feedback, &format!("Nocne światło: {temperature} K")),
                Err(error) => set_feedback(feedback, &format!("wlsunset niedostępny ({error})")),
            }
        } else {
            let _ = Command::new("pkill").args(["-x", "wlsunset"]).status();
            set_feedback(feedback, "Nocne światło wyłączone");
        }
    } else {
        set_feedback(
            feedback,
            "Nocne światło niedostępne (brak gammastep/wlsunset)",
        );
    }
}

// ---------------------------------------------------------------------------
// Strona „Jasność" (brightnessctl)
// ---------------------------------------------------------------------------

fn page_brightness() -> gtk::Widget {
    let page = page("Jasność");
    let feedback = feedback();
    let (current, max) = brightness_values();
    let percent = match (current, max) {
        (Some(cur), Some(cap)) => parsers::brightness_percent(cur, cap),
        _ => None,
    };
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 1.0);
    scale.set_hexpand(true);
    let value_label = gtk::Label::new(Some("—"));
    value_label.add_css_class("info-key");
    match percent {
        Some(pct) => {
            scale.set_value(f64::from(pct));
            value_label.set_text(&format!("{pct}%"));
            {
                let feedback = feedback.clone();
                let value_label = value_label.clone();
                scale.connect_value_changed(move |scale| {
                    let percent = scale.value() as i32;
                    value_label.set_text(&format!("{percent}%"));
                    let (ok, out) = run_command("brightnessctl", &["set", &format!("{percent}%")]);
                    if !ok {
                        set_feedback(&feedback, &format!("brightnessctl: {}", first_line(&out)));
                    }
                });
            }
        }
        None => {
            scale.set_sensitive(false);
            scale.set_value(50.0);
            let label = gtk::Label::new(Some(
                "Niedostępne: brak brightnessctl albo brak urządzenia jasności.",
            ));
            label.add_css_class("note");
            label.set_xalign(0.0);
            label.set_wrap(true);
            page.append(&label);
        }
    }
    page.append(&row("Jasność ekranu", &scale));
    page.append(&value_label);
    let refresh = gtk::Button::with_label("Odśwież");
    refresh.set_halign(gtk::Align::Start);
    {
        let scale = scale.clone();
        let value_label = value_label.clone();
        let feedback = feedback.clone();
        refresh.connect_clicked(move |_| match brightness_percent_now() {
            Some(pct) => {
                scale.set_value(f64::from(pct));
                value_label.set_text(&format!("{pct}%"));
            }
            None => set_feedback(&feedback, "Niedostępne: brak brightnessctl"),
        });
    }
    page.append(&refresh);
    page.append(&feedback);
    wrap(page)
}

fn brightness_values() -> (Option<i64>, Option<i64>) {
    let current = run_output("brightnessctl", &["get"]).parse().ok();
    let max = run_output("brightnessctl", &["max"]).parse().ok();
    (current, max)
}

fn brightness_percent_now() -> Option<i32> {
    let (current, max) = brightness_values();
    match (current, max) {
        (Some(cur), Some(cap)) => parsers::brightness_percent(cur, cap),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Strona „Dźwięk" (wpctl status): wyjścia, wejścia, domyślne, głośność, mute
// ---------------------------------------------------------------------------

fn page_audio() -> gtk::Widget {
    let page = page("Dźwięk");
    let feedback = feedback();
    let selected: Rc<RefCell<Option<(String, u32)>>> = Rc::new(RefCell::new(None));

    page.append(&section("Wyjścia (głośniki / słuchawki)"));
    let sinks_list = gtk::ListBox::new();
    sinks_list.add_css_class("setting-list");
    let sinks_scroll = gtk::ScrolledWindow::builder()
        .min_content_height(90)
        .max_content_height(140)
        .child(&sinks_list)
        .build();
    page.append(&sinks_scroll);

    page.append(&section("Wejścia (mikrofony)"));
    let sources_list = gtk::ListBox::new();
    sources_list.add_css_class("setting-list");
    let sources_scroll = gtk::ScrolledWindow::builder()
        .min_content_height(70)
        .max_content_height(110)
        .child(&sources_list)
        .build();
    page.append(&sources_scroll);

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let set_default = gtk::Button::with_label("Ustaw jako domyślne");
    let refresh = gtk::Button::with_label("Odśwież");
    buttons.append(&set_default);
    buttons.append(&refresh);
    page.append(&buttons);

    let (pct, is_muted) = audio_volume_state();
    let volume_label = gtk::Label::new(Some(&format!(
        "{}%{}",
        pct,
        if is_muted { " (wyciszone)" } else { "" }
    )));
    volume_label.add_css_class("info-key");
    let volume = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 5.0);
    volume.set_hexpand(true);
    volume.set_value(f64::from(pct));
    if !program_available("wpctl") {
        volume.set_sensitive(false);
    }
    {
        let volume_label = volume_label.clone();
        let feedback = feedback.clone();
        volume.connect_value_changed(move |scale| {
            let percent = scale.value() as i32;
            let (ok, out) = run_command(
                "wpctl",
                &["set-volume", "@DEFAULT_AUDIO_SINK@", &format!("{percent}%")],
            );
            if ok {
                volume_label.set_text(&format!("{percent}%"));
            } else {
                set_feedback(&feedback, &format!("wpctl: {}", first_line(&out)));
            }
        });
    }
    page.append(&row("Głośność (domyślne wyjście)", &volume));
    page.append(&volume_label);

    let mute = gtk::Button::with_label("Wycisz / odcisz");
    mute.set_halign(gtk::Align::Start);
    {
        let volume_label = volume_label.clone();
        let feedback = feedback.clone();
        mute.connect_clicked(move |_| {
            let (ok, out) = run_command("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]);
            if ok {
                let (pct, is_muted) = audio_volume_state();
                volume_label.set_text(&format!(
                    "{}%{}",
                    pct,
                    if is_muted { " (wyciszone)" } else { "" }
                ));
            } else {
                set_feedback(&feedback, &format!("wpctl: {}", first_line(&out)));
            }
        });
    }
    page.append(&mute);

    for list in [&sinks_list, &sources_list] {
        let selected = Rc::clone(&selected);
        list.connect_row_selected(move |_, row| {
            if let Some(row) = row {
                *selected.borrow_mut() = parse_audio_row_name(&row.widget_name());
            }
        });
    }
    {
        let selected = Rc::clone(&selected);
        let feedback = feedback.clone();
        let sinks_list = sinks_list.clone();
        let sources_list = sources_list.clone();
        set_default.connect_clicked(move |_| match selected.borrow().clone() {
            Some((_, id)) => {
                let (ok, out) = run_command("wpctl", &["set-default", &id.to_string()]);
                if ok {
                    set_feedback(&feedback, &format!("Ustawiono domyślne urządzenie {id}"));
                } else {
                    set_feedback(&feedback, &format!("wpctl: {}", first_line(&out)));
                }
                refresh_audio_lists(&sinks_list, &sources_list);
            }
            None => set_feedback(&feedback, "Najpierw wybierz urządzenie z listy"),
        });
    }
    {
        let sinks_list = sinks_list.clone();
        let sources_list = sources_list.clone();
        let feedback = feedback.clone();
        refresh.connect_clicked(move |_| {
            refresh_audio_lists(&sinks_list, &sources_list);
            set_feedback(&feedback, "Odświeżono listę urządzeń audio");
        });
    }
    refresh_audio_lists(&sinks_list, &sources_list);

    page.append(&feedback);
    let note = gtk::Label::new(Some("Gwiazdka przy urządzeniu oznacza bieżące domyślne."));
    note.add_css_class("note");
    note.set_xalign(0.0);
    note.set_wrap(true);
    page.append(&note);
    wrap(page)
}

fn parse_audio_row_name(name: &str) -> Option<(String, u32)> {
    let (kind, id_text) = name.split_once(':')?;
    let id: u32 = id_text.parse().ok()?;
    Some((kind.to_string(), id))
}

fn refresh_audio_lists(sinks_list: &gtk::ListBox, sources_list: &gtk::ListBox) {
    clear_listbox(sinks_list);
    clear_listbox(sources_list);
    if !program_available("wpctl") {
        append_list_placeholder(sinks_list, "Niedostępne: brak wpctl");
        append_list_placeholder(sources_list, "Niedostępne: brak wpctl");
        return;
    }
    let text = run_output("wpctl", &["status"]);
    if text.is_empty() {
        append_list_placeholder(sinks_list, "Niedostępne: brak PipeWire/wpctl");
        append_list_placeholder(sources_list, "Niedostępne: brak PipeWire/wpctl");
        return;
    }
    let (sinks, sources) = parsers::parse_wpctl_status(&text);
    fill_audio_list(sinks_list, &sinks, "sink");
    fill_audio_list(sources_list, &sources, "source");
}

fn fill_audio_list(list: &gtk::ListBox, devices: &[AudioDevice], kind: &str) {
    if devices.is_empty() {
        append_list_placeholder(list, "(brak urządzeń)");
        return;
    }
    for device in devices {
        let row = gtk::ListBoxRow::new();
        row.set_widget_name(&format!("{kind}:{}", device.id));
        let marker = if device.active { "★ " } else { "  " };
        let suffix = if device.active { " (domyślne)" } else { "" };
        let label = gtk::Label::new(Some(&format!(
            "{marker}{} [{id}]{suffix}",
            device.name,
            id = device.id
        )));
        label.set_halign(gtk::Align::Start);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        row.set_child(Some(&label));
        list.append(&row);
    }
}

fn audio_volume_state() -> (i32, bool) {
    parsers::parse_wpctl_volume(&run_output(
        "wpctl",
        &["get-volume", "@DEFAULT_AUDIO_SINK@"],
    ))
}

// ---------------------------------------------------------------------------
// Strona „Bateria" (/sys/class/power_supply/BAT*)
// ---------------------------------------------------------------------------

fn page_battery() -> gtk::Widget {
    let page = page("Bateria");
    let container = gtk::Box::new(gtk::Orientation::Vertical, 10);
    append_batteries(&container);
    page.append(&container);
    let refresh = gtk::Button::with_label("Odśwież");
    refresh.set_halign(gtk::Align::Start);
    {
        let container = container.clone();
        refresh.connect_clicked(move |_| {
            clear_box(&container);
            append_batteries(&container);
        });
    }
    page.append(&refresh);
    wrap(page)
}

fn append_batteries(container: &gtk::Box) {
    let mut batteries: Vec<PathBuf> = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/sys/class/power_supply") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("BAT") && entry.path().is_dir() {
                batteries.push(entry.path());
            }
        }
    }
    batteries.sort();
    if batteries.is_empty() {
        let label = gtk::Label::new(Some(
            "Nie wykryto baterii (brak /sys/class/power_supply/BAT* — prawdopodobnie komputer stacjonarny).",
        ));
        label.add_css_class("note");
        label.set_wrap(true);
        label.set_xalign(0.0);
        container.append(&label);
        return;
    }
    for path in batteries {
        let mut files = BTreeMap::new();
        for key in [
            "capacity",
            "status",
            "energy_now",
            "energy_full",
            "power_now",
        ] {
            if let Ok(content) = std::fs::read_to_string(path.join(key)) {
                files.insert(key.to_string(), content);
            }
        }
        let battery: BatteryInfo = parsers::battery_from_map(&files);
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        container.append(&section(&name));
        let bar = gtk::ProgressBar::new();
        bar.set_show_text(true);
        match battery.capacity {
            Some(capacity) => {
                bar.set_fraction(f64::from(capacity.clamp(0, 100)) / 100.0);
                bar.set_text(Some(&format!("{capacity}%")));
                container.append(&bar);
                container.append(&info_row("Poziom", &format!("{capacity}%")));
            }
            None => {
                bar.set_fraction(0.0);
                bar.set_text(Some("—"));
                container.append(&bar);
                container.append(&info_row("Poziom", "nieznany"));
            }
        }
        let status = if battery.status.is_empty() {
            "—".to_string()
        } else {
            battery.status.clone()
        };
        container.append(&info_row("Status", &status));
        container.append(&info_row("Szacowany czas", &battery.time_label()));
    }
}

// ---------------------------------------------------------------------------
// Strona „Bluetooth" (bluetoothctl)
// ---------------------------------------------------------------------------

fn page_bluetooth() -> gtk::Widget {
    let page = page("Bluetooth");
    let feedback = feedback();
    let selected: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));

    let status_label = gtk::Label::new(Some("…"));
    status_label.set_xalign(0.0);
    status_label.set_wrap(true);
    page.append(&status_label);

    let power = gtk::Switch::new();
    let power_row_devices = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let list = gtk::ListBox::new();
    list.add_css_class("setting-list");
    let scroll = gtk::ScrolledWindow::builder()
        .min_content_height(110)
        .max_content_height(180)
        .child(&list)
        .build();
    power_row_devices.append(&scroll);
    page.append(&row("Bluetooth włączony", &power));
    page.append(&section("Sparowane urządzenia"));
    page.append(&power_row_devices);

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let refresh = gtk::Button::with_label("Odśwież");
    let connect = gtk::Button::with_label("Połącz");
    let disconnect = gtk::Button::with_label("Rozłącz");
    buttons.append(&refresh);
    buttons.append(&connect);
    buttons.append(&disconnect);
    page.append(&buttons);

    if !program_available("bluetoothctl") {
        power.set_sensitive(false);
        refresh.set_sensitive(false);
        disconnect.set_sensitive(false);
        status_label.set_text("Niedostępne: brak narzędzia bluetoothctl w systemie.");
        append_list_placeholder(&list, "Niedostępne: brak bluetoothctl");
        page.append(&feedback);
        return wrap(page);
    }

    // Stan początkowy przełącznika (bez wyzwalania handlera).
    let info = parsers::parse_bluetooth_show(&run_output("bluetoothctl", &["show"]));
    power.set_active(info.powered.unwrap_or(false));

    {
        let feedback = feedback.clone();
        let status_label = status_label.clone();
        let list = list.clone();
        let selected = Rc::clone(&selected);
        power.connect_active_notify(move |switch| {
            let arg = if switch.is_active() { "on" } else { "off" };
            let (ok, out) = run_command("bluetoothctl", &["power", arg]);
            if ok {
                set_feedback(
                    &feedback,
                    &format!(
                        "Bluetooth {}",
                        if arg == "on" {
                            "włączony"
                        } else {
                            "wyłączony"
                        }
                    ),
                );
            } else {
                set_feedback(&feedback, &format!("bluetoothctl: {}", first_line(&out)));
            }
            refresh_bluetooth(&status_label, &list, &selected);
        });
    }
    {
        let selected = Rc::clone(&selected);
        list.connect_row_selected(move |_, row| {
            if let Some(row) = row {
                let name = row.widget_name().to_string();
                if !name.is_empty() {
                    *selected.borrow_mut() = Some(name);
                }
            }
        });
    }
    {
        let selected = Rc::clone(&selected);
        let feedback = feedback.clone();
        let list = list.clone();
        let status_label = status_label.clone();
        refresh.connect_clicked(move |_| {
            refresh_bluetooth(&status_label, &list, &selected);
            set_feedback(&feedback, "Odświeżono Bluetooth");
        });
    }
    for (button, action) in [(&connect, "connect"), (&disconnect, "disconnect")] {
        let selected = Rc::clone(&selected);
        let feedback = feedback.clone();
        let list = list.clone();
        let status_label = status_label.clone();
        let action = action.to_string();
        button.connect_clicked(move |_| match selected.borrow().clone() {
            Some(mac) => {
                let (ok, out) = run_command("bluetoothctl", &[&action, &mac]);
                if ok {
                    set_feedback(&feedback, &format!("{mac}: {action}"));
                } else {
                    set_feedback(&feedback, &format!("bluetoothctl: {}", first_line(&out)));
                }
                refresh_bluetooth(&status_label, &list, &selected);
            }
            None => set_feedback(&feedback, "Najpierw wybierz urządzenie z listy"),
        });
    }
    refresh_bluetooth(&status_label, &list, &selected);
    page.append(&feedback);
    wrap(page)
}

fn refresh_bluetooth(
    status_label: &gtk::Label,
    list: &gtk::ListBox,
    selected: &Rc<RefCell<Option<String>>>,
) {
    clear_listbox(list);
    *selected.borrow_mut() = None;
    if !program_available("bluetoothctl") {
        status_label.set_text("Niedostępne: brak narzędzia bluetoothctl w systemie.");
        append_list_placeholder(list, "Niedostępne: brak bluetoothctl");
        return;
    }
    let show = run_output("bluetoothctl", &["show"]);
    if show.is_empty() {
        status_label.set_text(
            "Niedostępne: bluetoothctl nie zwraca danych (usługa Bluetooth nies uruchomiona?).",
        );
        append_list_placeholder(list, "(brak danych)");
        return;
    }
    let info = parsers::parse_bluetooth_show(&show);
    let state = match info.powered {
        Some(true) => "włączony",
        Some(false) => "wyłączony",
        None => "nieznany",
    };
    let address = info.address.as_deref().unwrap_or("—");
    status_label.set_text(&format!("Stan: {state}  •  Adres: {address}"));
    let devices =
        parsers::parse_bluetooth_devices(&run_output("bluetoothctl", &["devices", "Paired"]));
    if devices.is_empty() {
        append_list_placeholder(list, "(brak sparowanych urządzeń)");
        return;
    }
    for (mac, name) in devices {
        let row = gtk::ListBoxRow::new();
        row.set_widget_name(&mac);
        let label = gtk::Label::new(Some(&format!("{name}  ({mac})")));
        label.set_halign(gtk::Align::Start);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        row.set_child(Some(&label));
        list.append(&row);
    }
}

// ---------------------------------------------------------------------------
// Strona „WiFi" (nmcli)
// ---------------------------------------------------------------------------

fn page_wifi() -> gtk::Widget {
    let page = page("WiFi");
    let feedback = feedback();
    let selected: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let current_ssid: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));

    let radio = gtk::Switch::new();
    let radio_state = run_output("nmcli", &["radio", "wifi"]).to_lowercase();
    radio.set_active(!radio_state.contains("disabled"));
    radio.set_sensitive(program_available("nmcli"));
    radio.connect_active_notify(|switch| {
        let _ = run_command(
            "nmcli",
            &[
                "radio",
                "wifi",
                if switch.is_active() { "on" } else { "off" },
            ],
        );
    });
    page.append(&row("Wi-Fi włączone", &radio));

    let current_label = gtk::Label::new(Some("…"));
    current_label.set_xalign(0.0);
    current_label.set_wrap(true);
    page.append(&current_label);

    let list = gtk::ListBox::new();
    list.add_css_class("setting-list");
    let scroll = gtk::ScrolledWindow::builder()
        .min_content_height(150)
        .max_content_height(220)
        .child(&list)
        .build();
    page.append(&scroll);

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let refresh = gtk::Button::with_label("Odśwież");
    let disconnect = gtk::Button::with_label("Rozłącz");
    buttons.append(&refresh);
    buttons.append(&disconnect);
    page.append(&buttons);

    if !program_available("nmcli") {
        refresh.set_sensitive(false);
        disconnect.set_sensitive(false);
        current_label.set_text("Niedostępne: brak narzędzia nmcli (NetworkManager) w systemie.");
        append_list_placeholder(&list, "Niedostępne: brak nmcli");
        page.append(&feedback);
        return wrap(page);
    }

    {
        let selected = Rc::clone(&selected);
        list.connect_row_selected(move |_, row| {
            if let Some(row) = row {
                let name = row.widget_name().to_string();
                if !name.is_empty() {
                    *selected.borrow_mut() = Some(name);
                }
            }
        });
    }
    {
        let list = list.clone();
        let current_label = current_label.clone();
        let selected = Rc::clone(&selected);
        let current_ssid = Rc::clone(&current_ssid);
        let feedback = feedback.clone();
        refresh.connect_clicked(move |_| {
            refresh_wifi(&list, &current_label, &selected, &current_ssid);
            set_feedback(&feedback, "Odświeżono listę sieci WiFi");
        });
    }
    {
        let feedback = feedback.clone();
        let list_for_connect = list.clone();
        let current_label = current_label.clone();
        let selected = Rc::clone(&selected);
        let current_ssid = Rc::clone(&current_ssid);
        list.connect_row_activated(move |_, row| {
            let name = row.widget_name().to_string();
            let mut parts = name.split('\u{1f}');
            let ssid = parts.next().unwrap_or("").to_string();
            let secured = parts.next().unwrap_or("secured") == "secured";
            if ssid.is_empty() {
                return;
            }
            if secured {
                open_wifi_connect_dialog(
                    ssid,
                    feedback.clone(),
                    list_for_connect.clone(),
                    current_label.clone(),
                    Rc::clone(&selected),
                    Rc::clone(&current_ssid),
                );
            } else {
                let (ok, out) = run_command("nmcli", &["device", "wifi", "connect", &ssid]);
                if ok {
                    set_feedback(&feedback, &format!("Połączono z {ssid}"));
                } else {
                    set_feedback(&feedback, &format!("Błąd: {}", first_line(&out)));
                }
                refresh_wifi(&list_for_connect, &current_label, &selected, &current_ssid);
            }
        });
    }
    {
        let feedback = feedback.clone();
        let list = list.clone();
        let current_label = current_label.clone();
        let selected = Rc::clone(&selected);
        let current_ssid = Rc::clone(&current_ssid);
        disconnect.connect_clicked(move |_| {
            let (ok, out) = disconnect_wifi(&current_ssid.borrow().clone());
            if ok {
                set_feedback(&feedback, "Rozłączono WiFi");
            } else {
                set_feedback(
                    &feedback,
                    &format!("Rozłączanie nieudane: {}", first_line(&out)),
                );
            }
            refresh_wifi(&list, &current_label, &selected, &current_ssid);
        });
    }
    refresh_wifi(&list, &current_label, &selected, &current_ssid);
    page.append(&feedback);
    wrap(page)
}

fn refresh_wifi(
    list: &gtk::ListBox,
    current_label: &gtk::Label,
    selected: &Rc<RefCell<Option<String>>>,
    current_ssid: &Rc<RefCell<Option<String>>>,
) {
    clear_listbox(list);
    *selected.borrow_mut() = None;
    *current_ssid.borrow_mut() = None;
    if !program_available("nmcli") {
        current_label.set_text("Niedostępne: brak narzędzia nmcli (NetworkManager) w systemie.");
        append_list_placeholder(list, "Niedostępne: brak nmcli");
        return;
    }
    let (ok, out) = run_command(
        "nmcli",
        &[
            "-t",
            "-f",
            "IN-USE,SSID,SIGNAL,SECURITY",
            "device",
            "wifi",
            "list",
        ],
    );
    if !ok {
        current_label.set_text(&format!("nmcli niedostępny: {}", first_line(&out)));
        append_list_placeholder(list, "(błąd nmcli)");
        return;
    }
    let mut networks = parsers::parse_nmcli_wifi(&out);
    // Puste SSID pomijamy, sortujemy po sile sygnału i deduplikujemy.
    networks.retain(|network| !network.ssid.is_empty());
    networks.sort_by_key(|network| std::cmp::Reverse(network.signal));
    let mut seen = std::collections::HashSet::new();
    networks.retain(|network| seen.insert(network.ssid.clone()));
    if networks.is_empty() {
        current_label.set_text("Brak widocznych sieci WiFi.");
        append_list_placeholder(list, "(brak sieci)");
        return;
    }
    for network in &networks {
        if network.in_use {
            *current_ssid.borrow_mut() = Some(network.ssid.clone());
        }
        let row = gtk::ListBoxRow::new();
        row.set_widget_name(&format!(
            "{}\u{1f}{}",
            network.ssid,
            if network.is_open() { "open" } else { "secured" }
        ));
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        content.set_margin_top(6);
        content.set_margin_bottom(6);
        let icon = gtk::Image::from_icon_name(wifi_icon(network.signal));
        icon.set_pixel_size(18);
        content.append(&icon);
        let texts = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let name = gtk::Label::new(Some(&network.ssid));
        name.set_halign(gtk::Align::Start);
        name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        name.set_max_width_chars(28);
        name.add_css_class("wifi-ssid");
        texts.append(&name);
        let security = if network.is_open() {
            "Otwarta".to_string()
        } else {
            network.security.clone()
        };
        let subtitle = gtk::Label::new(Some(&format!("{security} · {}%", network.signal)));
        subtitle.set_halign(gtk::Align::Start);
        subtitle.add_css_class("wifi-sub");
        texts.append(&subtitle);
        content.append(&texts);
        let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        content.append(&spacer);
        if network.in_use {
            let badge = gtk::Label::new(Some("Połączone"));
            badge.add_css_class("wifi-badge");
            content.append(&badge);
        } else if !network.is_open() {
            let lock = gtk::Image::from_icon_name("channel-secure-symbolic");
            lock.set_pixel_size(16);
            content.append(&lock);
        }
        row.set_child(Some(&content));
        list.append(&row);
    }
    match current_ssid.borrow().clone() {
        Some(ssid) => {
            let iface = wifi_iface().unwrap_or_default();
            let ip = if iface.is_empty() {
                String::new()
            } else {
                run_output("nmcli", &["-g", "IP4.ADDRESS", "device", "show", &iface])
            };
            if ip.is_empty() {
                current_label.set_text(&format!("Połączone: {ssid}"));
            } else {
                current_label.set_text(&format!("Połączone: {ssid} ({ip})"));
            }
        }
        None => current_label.set_text("Brak połączenia WiFi"),
    }
}

/// Ikona siły sygnału WiFi.
fn wifi_icon(signal: i32) -> &'static str {
    match signal {
        80..=100 => "network-wireless-signal-excellent-symbolic",
        60..=79 => "network-wireless-signal-good-symbolic",
        40..=59 => "network-wireless-signal-ok-symbolic",
        20..=39 => "network-wireless-signal-weak-symbolic",
        _ => "network-wireless-signal-none-symbolic",
    }
}

/// Interfejs WiFi z `nmcli device status` (np. `wlan0`), o ile połączony.
fn wifi_iface() -> Option<String> {
    let text = run_output(
        "nmcli",
        &["-t", "-f", "DEVICE,TYPE,STATE", "device", "status"],
    );
    for line in text.lines() {
        let fields: Vec<&str> = line.split(':').collect();
        if fields.len() >= 3 && fields[1] == "wifi" {
            let state = fields[2].to_lowercase();
            if state.contains("połącz") || state.contains("connected") {
                return Some(fields[0].to_string());
            }
        }
    }
    None
}

fn disconnect_wifi(current_ssid: &Option<String>) -> (bool, String) {
    if let Some(iface) = wifi_iface() {
        run_command("nmcli", &["device", "disconnect", &iface])
    } else if let Some(ssid) = current_ssid {
        run_command("nmcli", &["connection", "down", ssid])
    } else {
        (false, "brak aktywnego połączenia WiFi".to_string())
    }
}

/// Okienko połączenia: SSID + opcjonalne hasło → `nmcli device wifi connect`.
fn open_wifi_connect_dialog(
    ssid: String,
    feedback: gtk::Label,
    list: gtk::ListBox,
    current_label: gtk::Label,
    selected: Rc<RefCell<Option<String>>>,
    current_ssid: Rc<RefCell<Option<String>>>,
) {
    let dialog = gtk::Window::builder()
        .title("Połączenie WiFi")
        .modal(true)
        .default_width(380)
        .default_height(200)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.set_margin_top(18);
    content.set_margin_bottom(18);
    content.set_margin_start(18);
    content.set_margin_end(18);
    let title = gtk::Label::new(Some(&ssid));
    title.set_halign(gtk::Align::Start);
    title.add_css_class("page-title");
    content.append(&title);
    let subtitle = gtk::Label::new(Some("Wpisz hasło, aby połączyć się z siecią"));
    subtitle.set_halign(gtk::Align::Start);
    subtitle.add_css_class("page-subtitle");
    content.append(&subtitle);

    let password = gtk::PasswordEntry::new();
    password.set_show_peek_icon(true);
    password.set_placeholder_text(Some("Hasło"));
    content.append(&password);

    let dialog_feedback = gtk::Label::new(None);
    dialog_feedback.add_css_class("feedback");
    dialog_feedback.set_xalign(0.0);
    dialog_feedback.set_wrap(true);
    content.append(&dialog_feedback);

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let cancel = gtk::Button::with_label("Anuluj");
    let connect = gtk::Button::with_label("Połącz");
    connect.set_sensitive(false);
    connect.add_css_class("suggested-action");
    buttons.append(&cancel);
    buttons.append(&connect);
    content.append(&buttons);
    dialog.set_child(Some(&content));

    {
        let dialog = dialog.clone();
        cancel.connect_clicked(move |_| dialog.close());
    }
    {
        let connect = connect.clone();
        password.connect_changed(move |entry| {
            connect.set_sensitive(!entry.text().is_empty());
        });
    }
    {
        let connect = connect.clone();
        password.connect_activate(move |_| connect.emit_clicked());
    }
    {
        let dialog = dialog.clone();
        let password = password.clone();
        let dialog_feedback = dialog_feedback.clone();
        let ssid = ssid.clone();
        let feedback = feedback.clone();
        let list = list.clone();
        let current_label = current_label.clone();
        let selected = Rc::clone(&selected);
        let current_ssid = Rc::clone(&current_ssid);
        connect.connect_clicked(move |_| {
            let pwd = password.text().to_string();
            let mut args: Vec<String> = vec![
                "device".to_string(),
                "wifi".to_string(),
                "connect".to_string(),
                ssid.clone(),
            ];
            if !pwd.is_empty() {
                args.push("password".to_string());
                args.push(pwd);
            }
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            let (ok, out) = run_command("nmcli", &refs);
            if ok {
                set_feedback(&feedback, &format!("Połączono z siecią {ssid}"));
                refresh_wifi(&list, &current_label, &selected, &current_ssid);
                dialog.close();
            } else {
                dialog_feedback.set_text(&format!("Nie udało się połączyć: {}", first_line(&out)));
            }
        });
    }
    dialog.present();
}

// ---------------------------------------------------------------------------
// Strona „Klawiatura i język"
// ---------------------------------------------------------------------------

fn page_keyboard_language() -> gtk::Widget {
    let page = page("Klawiatura i język");
    let feedback = feedback();
    let vconsole =
        parsers::parse_kv(&std::fs::read_to_string("/etc/vconsole.conf").unwrap_or_default());
    let locale =
        parsers::parse_kv(&std::fs::read_to_string("/etc/locale.conf").unwrap_or_default());
    page.append(&info_row(
        "Układ konsoli (KEYMAP)",
        vconsole.get("KEYMAP").map(String::as_str).unwrap_or("—"),
    ));
    page.append(&info_row(
        "Układ X (XKBLAYOUT)",
        vconsole.get("XKBLAYOUT").map(String::as_str).unwrap_or("—"),
    ));
    page.append(&info_row(
        "Model (XKBMODEL)",
        vconsole.get("XKBMODEL").map(String::as_str).unwrap_or("—"),
    ));
    page.append(&info_row(
        "Locale (LANG)",
        locale.get("LANG").map(String::as_str).unwrap_or("—"),
    ));

    page.append(&section("Dostępne układy konsoli"));
    let keymaps = keyboard_keymaps();
    if keymaps.is_empty() {
        page.append(&info_row(
            "Układy",
            "niedostępne (brak /usr/share/kbd/keymaps)",
        ));
        page.append(&feedback);
        return wrap(page);
    }
    let keymaps_rc = Rc::new(keymaps);
    let dropdown = dropdown_from(&keymaps_rc, vconsole.get("KEYMAP").map(String::as_str));
    let change = gtk::Button::with_label("Zmień w terminalu");
    {
        let keymaps_rc = Rc::clone(&keymaps_rc);
        let feedback = feedback.clone();
        let dropdown = dropdown.clone();
        change.connect_clicked(move |_| {
            let Some(keymap) = keymaps_rc.get(dropdown.selected() as usize) else {
                return;
            };
            // Zmiana układu wymaga roota → terminal z sudo localectl.
            let args: Vec<String> = vec![
                "sudo".to_string(),
                "localectl".to_string(),
                "set-keymap".to_string(),
                keymap.clone(),
            ];
            spawn_terminal(
                &args,
                &feedback,
                &format!("Otwarto terminal: localectl set-keymap {keymap}"),
            );
        });
    }
    let change_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    change_row.append(&dropdown);
    change_row.append(&change);
    page.append(&row("Układ klawiatury", &change_row));

    page.append(&feedback);
    let note = gtk::Label::new(Some(
        "Bieżąca konfiguracja z /etc/vconsole.conf i /etc/locale.conf (tylko odczyt). \
         Zmiana wymaga uprawnień administratora, dlatego odbywa się w terminalu.",
    ));
    note.set_wrap(true);
    note.set_xalign(0.0);
    note.add_css_class("note");
    page.append(&note);
    wrap(page)
}

/// Nazwy układów z `/usr/share/kbd/keymaps` (bez końcówek `.map.gz` itd.).
fn keyboard_keymaps() -> Vec<String> {
    let mut names: Vec<String> = relative_files(Path::new("/usr/share/kbd/keymaps"))
        .iter()
        .filter(|rel| !rel.starts_with("include/"))
        .filter_map(|rel| {
            let base = rel.rsplit('/').next()?;
            let mut name = base.to_string();
            for suffix in [".map.gz", ".map.bin", ".map"] {
                if let Some(stripped) = name.strip_suffix(suffix) {
                    name = stripped.to_string();
                }
            }
            if name.is_empty() {
                None
            } else {
                Some(name)
            }
        })
        .collect();
    names.sort();
    names.dedup();
    names
}

// ---------------------------------------------------------------------------
// Strona „Data i godzina"
// ---------------------------------------------------------------------------

fn page_datetime() -> gtk::Widget {
    let page = page("Data i godzina");
    let feedback = feedback();
    let now_label = gtk::Label::new(Some("…"));
    now_label.set_xalign(0.0);
    now_label.set_selectable(true);
    let tz_label = gtk::Label::new(Some("…"));
    tz_label.set_xalign(0.0);
    tz_label.set_selectable(true);
    // Etykiety z prefiksem budujemy ręcznie, żeby móc je odświeżać.
    page.append(&now_label);
    page.append(&tz_label);

    let zones = zoneinfo_names();
    page.append(&section("Strefa czasowa"));
    let (dropdown, zones_rc) = if zones.is_empty() {
        let label = gtk::Label::new(Some(
            "Niedostępne: brak danych stref w /usr/share/zoneinfo.",
        ));
        label.add_css_class("note");
        label.set_xalign(0.0);
        label.set_wrap(true);
        page.append(&label);
        (
            gtk::DropDown::from_strings(&[]),
            Rc::new(Vec::<String>::new()),
        )
    } else {
        let current_zone = current_timezone();
        let zones_rc = Rc::new(zones);
        let dropdown = dropdown_from(&zones_rc, current_zone.as_deref());
        (dropdown, zones_rc)
    };
    let apply_zone = gtk::Button::with_label("Zmień strefę w terminalu");
    apply_zone.set_halign(gtk::Align::Start);
    if zones_rc.is_empty() {
        apply_zone.set_sensitive(false);
    }
    {
        let zones_rc = Rc::clone(&zones_rc);
        let dropdown = dropdown.clone();
        let feedback = feedback.clone();
        apply_zone.connect_clicked(move |_| {
            if let Some(zone) = zones_rc.get(dropdown.selected() as usize) {
                let target = format!("/usr/share/zoneinfo/{zone}");
                let args = vec![
                    "sudo".to_string(),
                    "ln".to_string(),
                    "-sf".to_string(),
                    target,
                    "/etc/localtime".to_string(),
                ];
                spawn_terminal(
                    &args,
                    &feedback,
                    &format!("Otwarto terminal: ustawiono strefę czasu {zone}"),
                );
            }
        });
    }
    page.append(&row("Strefa czasowa", &dropdown));
    page.append(&apply_zone);

    page.append(&section("Ustawienie daty i czasu"));
    let datetime_entry = gtk::Entry::new();
    datetime_entry.set_hexpand(true);
    datetime_entry.set_text(&date_now_text());
    page.append(&row(
        "Nowa data i czas (RRRR-MM-DD GG:MM:SS)",
        &datetime_entry,
    ));
    let open_terminal = gtk::Button::with_label("Otwórz terminal (sudo date)");
    open_terminal.set_halign(gtk::Align::Start);
    {
        let feedback = feedback.clone();
        let entry = datetime_entry.clone();
        open_terminal.connect_clicked(move |_| {
            let value = entry.text().to_string();
            match Command::new("alacritty").spawn() {
                Ok(_) => set_feedback(
                    &feedback,
                    &format!("Otwarto terminal — wpisz: sudo date -s \"{value}\""),
                ),
                Err(error) => set_feedback(&feedback, &format!("Terminal niedostępny ({error})")),
            }
        });
    }
    page.append(&open_terminal);

    let refresh = gtk::Button::with_label("Odśwież");
    refresh.set_halign(gtk::Align::Start);
    {
        let now_label = now_label.clone();
        let tz_label = tz_label.clone();
        let entry = datetime_entry.clone();
        let feedback = feedback.clone();
        refresh.connect_clicked(move |_| {
            update_datetime_labels(&now_label, &tz_label);
            entry.set_text(&date_now_text());
            set_feedback(&feedback, "Odświeżono datę i strefę");
        });
    }
    page.append(&refresh);
    page.append(&feedback);

    let note = gtk::Label::new(Some(
        "Narzędzie timedatectl nie działa pod Trinitem, więc strefę ustawiamy przez \
         /etc/localtime (ln -sf do /usr/share/zoneinfo), a czas poleceniem date z sudo w terminalu.",
    ));
    note.set_wrap(true);
    note.set_xalign(0.0);
    note.add_css_class("note");
    page.append(&note);

    update_datetime_labels(&now_label, &tz_label);
    wrap(page)
}

fn date_now_text() -> String {
    let text = run_output("date", &["+%Y-%m-%d %H:%M:%S"]);
    if text.is_empty() {
        run_output("date", &[])
    } else {
        text
    }
}

fn date_now_long_text() -> String {
    let text = run_output("date", &["+%Y-%m-%d %H:%M:%S %Z"]);
    if text.is_empty() {
        date_now_text()
    } else {
        text
    }
}

fn current_timezone() -> Option<String> {
    let target = std::fs::read_link("/etc/localtime").ok()?;
    parsers::timezone_from_localtime_target(&target.to_string_lossy())
}

fn update_datetime_labels(now_label: &gtk::Label, tz_label: &gtk::Label) {
    now_label.set_text(&format!("Bieżąca data i czas: {}", date_now_long_text()));
    tz_label.set_text(&format!(
        "Strefa czasowa: {}",
        current_timezone().as_deref().unwrap_or("nieznana")
    ));
}

/// Nazwy stref z `/usr/share/zoneinfo` (względne ścieżki plików).
fn zoneinfo_names() -> Vec<String> {
    let excluded_top = [
        "zone.tab",
        "zone1979.tab",
        "leapseconds",
        "tzdata.zi",
        "localtime",
        "posixrules",
        "iso3166.tab",
    ];
    let mut zones: Vec<String> = relative_files(Path::new("/usr/share/zoneinfo"))
        .into_iter()
        .filter(|rel| {
            let first = rel.split('/').next().unwrap_or("");
            first != "posix" && first != "right" && !excluded_top.contains(&first)
        })
        .collect();
    zones.sort();
    zones
}

// ---------------------------------------------------------------------------
// Strona „Aplikacje i skróty" (tylko odczyt)
// ---------------------------------------------------------------------------

fn page_apps_shortcuts() -> gtk::Widget {
    let page = page("Aplikacje i skróty");
    let container = gtk::Box::new(gtk::Orientation::Vertical, 10);
    append_apps_shortcuts(&container);
    page.append(&container);
    let refresh = gtk::Button::with_label("Odśwież");
    refresh.set_halign(gtk::Align::Start);
    {
        let container = container.clone();
        refresh.connect_clicked(move |_| {
            clear_box(&container);
            append_apps_shortcuts(&container);
        });
    }
    page.append(&refresh);
    let note = gtk::Label::new(Some(
        "Wszystkie informacje na tej stronie są tylko do odczytu.",
    ));
    note.add_css_class("note");
    note.set_xalign(0.0);
    note.set_wrap(true);
    page.append(&note);
    wrap(page)
}

fn append_apps_shortcuts(container: &gtk::Box) {
    container.append(&section("Domyślne aplikacje"));
    for mime in [
        "text/html",
        "image/png",
        "audio/mpeg",
        "video/mp4",
        "application/pdf",
        "x-scheme-handler/http",
    ] {
        let value = if program_available("xdg-mime") {
            let text = run_output("xdg-mime", &["query", "default", mime]);
            if text.is_empty() {
                "(brak)".to_string()
            } else {
                text
            }
        } else {
            "niedostępne (brak xdg-mime)".to_string()
        };
        container.append(&info_row(mime, &value));
    }

    container.append(&section("Autostart"));
    let mut autostart: Vec<String> = Vec::new();
    if let Some(home) = home_dir() {
        autostart.extend(file_names_sorted(
            &home.join(".config/autostart"),
            "desktop",
        ));
        autostart.extend(file_names_sorted(
            &home.join(".config/fern/services"),
            "toml",
        ));
    }
    if autostart.is_empty() {
        let label = gtk::Label::new(Some("(brak wpisów autostartu)"));
        label.add_css_class("note");
        label.set_xalign(0.0);
        container.append(&label);
    } else {
        for name in autostart {
            let label = gtk::Label::new(Some(&name));
            label.set_xalign(0.0);
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            container.append(&label);
        }
    }

    container.append(&section("Skróty klawiszowe labwc (z rc.xml)"));
    match labwc_rc_path() {
        Some(path) => {
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            let binds = parsers::parse_labwc_keybinds(&text);
            if binds.is_empty() {
                let label = gtk::Label::new(Some("(brak skrótów w rc.xml)"));
                label.add_css_class("note");
                label.set_xalign(0.0);
                container.append(&label);
            } else {
                for bind in binds {
                    container.append(&info_row(&bind.key, &bind.description));
                }
            }
            let origin = gtk::Label::new(Some(&format!("Źródło: {}", path.to_string_lossy())));
            origin.add_css_class("note");
            origin.set_xalign(0.0);
            origin.set_wrap(true);
            container.append(&origin);
        }
        None => {
            let label = gtk::Label::new(Some("Niedostępne: nie znaleziono pliku rc.xml labwc."));
            label.add_css_class("note");
            label.set_xalign(0.0);
            label.set_wrap(true);
            container.append(&label);
        }
    }
}

fn labwc_rc_path() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(home) = home_dir() {
        candidates.push(home.join(".config/labwc/rc.xml"));
    }
    candidates.push(PathBuf::from("/etc/labwc/rc.xml"));
    candidates.push(PathBuf::from("desktop/labwc/rc.xml"));
    candidates.into_iter().find(|path| path.exists())
}

fn file_names_sorted(dir: &Path, extension: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) == Some(extension) {
                if let Some(name) = path.file_name() {
                    names.push(name.to_string_lossy().to_string());
                }
            }
        }
    }
    names.sort();
    names
}

// ---------------------------------------------------------------------------
// Strona „Aktualizacje i migawki"
// ---------------------------------------------------------------------------

fn page_updates() -> gtk::Widget {
    let page = page("Aktualizacje i migawki");
    let feedback = feedback();

    page.append(&section("Aktualizacje systemu"));
    let updates_label = gtk::Label::new(Some("…"));
    updates_label.set_xalign(0.0);
    updates_label.set_wrap(true);
    updates_label.set_selectable(true);
    page.append(&updates_label);

    page.append(&section("Migawki"));
    let snaps_label = gtk::Label::new(Some("…"));
    snaps_label.set_xalign(0.0);
    snaps_label.set_wrap(true);
    snaps_label.set_selectable(true);
    page.append(&snaps_label);

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let check = gtk::Button::with_label("Sprawdź aktualizacje");
    let snaps_button = gtk::Button::with_label("Lista migawek");
    let terminal = gtk::Button::with_label("Otwórz terminal aktualizacji");
    buttons.append(&check);
    buttons.append(&snaps_button);
    buttons.append(&terminal);
    page.append(&buttons);

    {
        let updates_label = updates_label.clone();
        let snaps_label = snaps_label.clone();
        let feedback = feedback.clone();
        check.connect_clicked(move |_| {
            refresh_updates(&updates_label, &snaps_label);
            set_feedback(&feedback, "Sprawdzono aktualizacje i migawki");
        });
    }
    {
        let updates_label = updates_label.clone();
        let snaps_label = snaps_label.clone();
        let feedback = feedback.clone();
        snaps_button.connect_clicked(move |_| {
            refresh_updates(&updates_label, &snaps_label);
            set_feedback(&feedback, "Wczytano listę migawek");
        });
    }
    {
        let feedback = feedback.clone();
        terminal.connect_clicked(move |_| {
            let args = vec!["sudo".to_string(), "pacman".to_string(), "-Syu".to_string()];
            spawn_terminal(
                &args,
                &feedback,
                "Otwarto terminal aktualizacji (pacman -Syu)",
            );
        });
    }

    page.append(&feedback);
    let note = gtk::Label::new(Some(
        "Migawki tworzy fern-snap (jeśli zainstalowany). Przywracanie systemu: fpkg rollback \
         (jeśli pakiet fpkg jest zainstalowany) — w terminalu.",
    ));
    note.set_wrap(true);
    note.set_xalign(0.0);
    note.add_css_class("note");
    page.append(&note);

    refresh_updates(&updates_label, &snaps_label);
    wrap(page)
}

fn refresh_updates(updates_label: &gtk::Label, snaps_label: &gtk::Label) {
    if program_available("pacman") {
        // `pacman -Qu` kończy się kodem 1, gdy nie ma aktualizacji, więc
        // o wyniku decyduje treść wyjścia, a nie sam kod wyjścia.
        let (_, out) = run_command("pacman", &["-Qu"]);
        let package_lines: Vec<&str> = out.lines().filter(|line| line.contains(" -> ")).collect();
        if !package_lines.is_empty() {
            let count = parsers::pacman_updates_count(&out);
            let shown: Vec<&str> = package_lines.iter().take(20).copied().collect();
            let mut text = format!("Dostępne aktualizacje ({count}):\n{}", shown.join("\n"));
            if count > 20 {
                text.push_str("\n… (pełna lista: pacman -Qu w terminalu)");
            }
            updates_label.set_text(&text);
        } else if out.trim().is_empty() {
            updates_label.set_text("System jest aktualny — brak dostępnych aktualizacji.");
        } else {
            updates_label.set_text(&format!("pacman -Qu niedostępny: {}", first_line(&out)));
        }
    } else {
        updates_label.set_text("Niedostępne: brak narzędzia pacman w systemie.");
    }

    if program_available("fern-snap") {
        let (ok, out) = run_command("fern-snap", &["list"]);
        if ok {
            if out.trim().is_empty() {
                snaps_label.set_text("Brak migawek.");
            } else {
                snaps_label.set_text(out.trim());
            }
        } else {
            snaps_label.set_text(&format!("fern-snap list niedostępny: {}", first_line(&out)));
        }
    } else {
        snaps_label.set_text("Niedostępne: brak narzędzia fern-snap w systemie.");
    }
}

// ---------------------------------------------------------------------------
// Strona „Konta" (bez zmian względem 0.1.0)
// ---------------------------------------------------------------------------

fn page_accounts() -> gtk::Widget {
    let page = page("Konta");
    let user = std::env::var("USER").unwrap_or_else(|_| "?".to_string());
    let home = std::env::var("HOME").unwrap_or_else(|_| "?".to_string());
    let groups = run_output("id", &["-nG"]);
    page.append(&info_row("Użytkownik", &user));
    page.append(&info_row("Katalog domowy", &home));
    page.append(&info_row("Grupy", &groups));

    let change = gtk::Button::with_label("Zmień hasło");
    change.connect_clicked(|_| {
        let _ = Command::new("alacritty").args(["-e", "passwd"]).spawn();
    });
    page.append(&change);

    let note = gtk::Label::new(Some(
        "Hasło roota zmienia się w terminalu poleceniem `su -c passwd`.",
    ));
    note.set_wrap(true);
    note.set_xalign(0.0);
    note.add_css_class("note");
    page.append(&note);
    wrap(page)
}

// ---------------------------------------------------------------------------
// Strona „Informacje" (bez zmian względem 0.1.0)
// ---------------------------------------------------------------------------

fn page_about() -> gtk::Widget {
    let page = page("Informacje");
    let logo = match branding_dir().map(|dir| dir.join("FernLinux-logo.png")) {
        Some(file) if file.is_file() => gtk::Image::from_file(file),
        _ => gtk::Image::from_icon_name("fern-linux"),
    };
    logo.set_pixel_size(120);
    logo.set_halign(gtk::Align::Start);
    page.append(&logo);
    page.append(&info_row("DE", "BlinkWC 0.1.0"));
    page.append(&info_row("Wersja pakietu", env!("CARGO_PKG_VERSION")));
    page.append(&info_row("Kernel", &run_output("uname", &["-r"])));
    page.append(&info_row("Host", &run_output("hostname", &[])));
    page.append(&info_row("CPU", &cpu_model()));
    page.append(&info_row("RAM", &ram_total()));
    page.append(&info_row("Dysk /", &run_output("df", &["-h", "/"])));
    let link = gtk::LinkButton::with_label(
        "https://ace2821.github.io/fern-linux-site/",
        "Strona Fern Linux",
    );
    link.set_halign(gtk::Align::Start);
    page.append(&link);
    wrap(page)
}

// ---------------------------------------------------------------------------
// Pomocnicze: wygląd stron
// ---------------------------------------------------------------------------

fn feedback() -> gtk::Label {
    let label = gtk::Label::new(None);
    label.add_css_class("feedback");
    label.set_halign(gtk::Align::Start);
    label
}

fn set_feedback(label: &gtk::Label, text: &str) {
    label.set_text(text);
    let label = label.clone();
    gtk::glib::timeout_add_seconds_local_once(3, move || label.set_text(""));
}

fn page(title: &str) -> gtk::Box {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.add_css_class("card");
    content.set_margin_top(18);
    content.set_margin_bottom(18);
    content.set_margin_start(18);
    content.set_margin_end(18);
    let heading = gtk::Label::new(Some(title));
    heading.add_css_class("page-title");
    heading.set_halign(gtk::Align::Start);
    content.append(&heading);
    let subtitle_text = match title {
        "Wygląd" => "Motyw, akcent, czcionki i dekoracje okien",
        "Tapeta" => "Wybierz tapetę pulpitu z miniaturek",
        "Panel i dock" => "Wysokość panelu i zachowanie docka",
        "Monitory" => "Rozdzielczość, włączanie wyjść i nocne światło",
        "Jasność" => "Jasność ekranu (brightnessctl)",
        "Dźwięk" => "Wyjścia i wejścia audio (PipeWire)",
        "Bateria" => "Poziom i stan baterii",
        "Bluetooth" => "Włączanie, parowanie i łączenie urządzeń",
        "WiFi" => "Sieci bezprzewodowe (NetworkManager)",
        "Klawiatura i język" => "Układ klawiatury i locale",
        "Data i godzina" => "Data, czas i strefa czasowa",
        "Aplikacje i skróty" => "Domyślne aplikacje, autostart i skróty labwc",
        "Aktualizacje i migawki" => "Aktualizacje pakietów i migawki systemu",
        "Konta" => "Twoje konto i hasło",
        "Informacje" => "Wersja BlinkWC i sprzęt",
        _ => "",
    };
    if !subtitle_text.is_empty() {
        let subtitle = gtk::Label::new(Some(subtitle_text));
        subtitle.add_css_class("page-subtitle");
        subtitle.set_halign(gtk::Align::Start);
        content.append(&subtitle);
    }
    content
}

fn wrap(page: gtk::Box) -> gtk::Widget {
    gtk::ScrolledWindow::builder()
        .vexpand(true)
        .hexpand(true)
        .child(&page)
        .build()
        .upcast()
}

fn row(label: &str, widget: &impl IsA<gtk::Widget>) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.add_css_class("setting-row");
    let text = gtk::Label::new(Some(label));
    text.set_halign(gtk::Align::Start);
    text.set_hexpand(true);
    text.set_wrap(true);
    row.append(&text);
    row.append(widget);
    row
}

fn info_row(label: &str, value: &str) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let key = gtk::Label::new(Some(label));
    key.set_halign(gtk::Align::Start);
    key.add_css_class("info-key");
    key.set_width_chars(16);
    let val = gtk::Label::new(Some(value));
    val.set_halign(gtk::Align::Start);
    val.set_selectable(true);
    val.set_wrap(true);
    val.set_hexpand(true);
    row.append(&key);
    row.append(&val);
    row
}

fn section(title: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(title));
    label.add_css_class("section-title");
    label.set_halign(gtk::Align::Start);
    label
}

fn clear_box(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

fn clear_listbox(list: &gtk::ListBox) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
}

fn append_list_placeholder(list: &gtk::ListBox, text: &str) {
    let row = gtk::ListBoxRow::new();
    row.set_selectable(false);
    row.set_activatable(false);
    let label = gtk::Label::new(Some(text));
    label.set_halign(gtk::Align::Start);
    label.add_css_class("note");
    row.set_child(Some(&label));
    list.append(&row);
}

/// Lista rozwijana z tekstów; podświetla `current`, jeśli jest na liście.
fn dropdown_from(items: &[String], current: Option<&str>) -> gtk::DropDown {
    let refs: Vec<&str> = items.iter().map(String::as_str).collect();
    let dropdown = gtk::DropDown::from_strings(&refs);
    if let Some(current) = current {
        if let Some(position) = items.iter().position(|item| item == current) {
            dropdown.set_selected(position as u32);
        }
    }
    dropdown
}

/// Dokłada `value` do posortowanej listy, jeśli jeszcze jej nie ma.
fn ensure_contains(list: &mut Vec<String>, value: Option<String>) {
    if let Some(value) = value {
        if !value.is_empty() && !list.contains(&value) {
            list.push(value);
            list.sort();
        }
    }
}

// ---------------------------------------------------------------------------
// Pomocnicze: polecenia zewnętrzne (bez powłoki, argumenty wprost)
// ---------------------------------------------------------------------------

/// Wyjście polecenia (stdout), puste przy błędzie.
fn run_output(program: &str, args: &[&str]) -> String {
    Command::new(program)
        .args(args)
        .output()
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .unwrap_or_default()
}

/// Uruchamia polecenie i zwraca (sukces, stdout+stderr). Bez powłoki.
fn run_command(program: &str, args: &[&str]) -> (bool, String) {
    match Command::new(program).args(args).output() {
        Ok(output) => {
            let mut text = String::from_utf8_lossy(&output.stdout).to_string();
            let stderr = String::from_utf8_lossy(&output.stderr).to_string();
            if !stderr.trim().is_empty() {
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                text.push_str(&stderr);
            }
            (output.status.success(), text.trim().to_string())
        }
        Err(error) => (false, format!("{program} niedostępny: {error}")),
    }
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or("").trim()
}

/// Czy program istnieje w `PATH` (bez uruchamiania).
fn program_available(program: &str) -> bool {
    find_program(program).is_some()
}

fn find_program(program: &str) -> Option<PathBuf> {
    if program.contains('/') {
        let path = PathBuf::from(program);
        return path.is_file().then_some(path);
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(program);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

/// Otwiera terminal z poleceniem (np. sudo ...); komunikat zwrotny.
fn spawn_terminal(args: &[String], feedback: &gtk::Label, success_message: &str) {
    match Command::new("alacritty").arg("-e").args(args).spawn() {
        Ok(_) => set_feedback(feedback, success_message),
        Err(error) => set_feedback(
            feedback,
            &format!("Terminal (alacritty) niedostępny ({error})"),
        ),
    }
}

// ---------------------------------------------------------------------------
// Pomocnicze: katalogi i listy plików
// ---------------------------------------------------------------------------

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// Nazwy podkatalogów w katalogu (posortowane).
fn dir_names(dir: &Path) -> Vec<String> {
    dir_names_where(dir, |_| true)
}

fn dir_names_where(dir: &Path, keep: impl Fn(&Path) -> bool) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && keep(&path) {
                names.push(entry.file_name().to_string_lossy().to_string());
            }
        }
    }
    names.sort();
    names
}

/// Wszystkie pliki pod katalogiem jako ścieżki względne (rekurencyjnie).
fn relative_files(base: &Path) -> Vec<String> {
    fn walk(dir: &Path, prefix: &str, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            let rel = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            if path.is_dir() {
                walk(&path, &rel, out);
            } else if path.is_file() {
                out.push(rel);
            }
        }
    }
    let mut out = Vec::new();
    walk(base, "", &mut out);
    out.sort();
    out
}

/// Podgląd w lokalnej kompilacji bez zaszywania ścieżki autora.
fn branding_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let repo = exe.parent()?.ancestors().nth(3)?;
    if !repo.join("trinit/Cargo.toml").is_file() {
        return None;
    }
    Some(repo.join("branding"))
}

/// Pliki tapet: repo branding + obrazy użytkownika + katalog systemowy.
fn wallpaper_files() -> Vec<PathBuf> {
    let mut dirs = vec![PathBuf::from("/usr/share/backgrounds")];
    if let Some(dir) = branding_dir() {
        dirs.push(dir.join("tapety"));
    }
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(&home).join(".config/fern"));
        dirs.push(PathBuf::from(&home).join("Obrazy/Tapety"));
        dirs.push(PathBuf::from(&home).join("Pictures"));
        dirs.push(PathBuf::from(&home).join(".local/share/backgrounds"));
    }
    let mut files = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let ok = path
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| matches!(ext.to_lowercase().as_str(), "png" | "jpg" | "jpeg" | "webp"))
                .unwrap_or(false);
            if ok {
                files.push(path);
            }
        }
    }
    files.sort();
    files.dedup();
    files
}

/// Model CPU z /proc/cpuinfo.
fn cpu_model() -> String {
    std::fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|text| {
            text.lines()
                .find(|line| line.starts_with("model name"))
                .and_then(|line| line.split_once(':'))
                .map(|(_, value)| value.trim().to_string())
        })
        .unwrap_or_else(|| "?".to_string())
}

/// Łączna pamięć RAM z /proc/meminfo.
fn ram_total() -> String {
    std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|text| {
            text.lines()
                .find(|line| line.starts_with("MemTotal"))
                .and_then(|line| line.split_whitespace().nth(1))
                .and_then(|kb| kb.parse::<u64>().ok())
                .map(|kb| format!("{:.1} GiB", kb as f64 / 1024.0 / 1024.0))
        })
        .unwrap_or_else(|| "?".to_string())
}

// ---------------------------------------------------------------------------
// Pomocnicze: konfiguracja GTK4 (settings.ini + gtk.css)
// ---------------------------------------------------------------------------

fn gtk4_config_dir() -> PathBuf {
    match std::env::var_os("XDG_CONFIG_HOME") {
        Some(base) if !base.is_empty() => PathBuf::from(base).join("gtk-4.0"),
        _ => match std::env::var_os("HOME") {
            Some(home) => PathBuf::from(home).join(".config/gtk-4.0"),
            None => PathBuf::from("/tmp/gtk-4.0"),
        },
    }
}

fn gtk_ini_value(key: &str) -> Option<String> {
    let text = std::fs::read_to_string(gtk4_config_dir().join("settings.ini")).ok()?;
    parsers::parse_kv(&text).remove(key)
}

/// Czcionka i rozmiar z istniejącego `gtk-font-name=...` w settings.ini.
fn gtk_font_from_ini() -> (Option<String>, Option<i32>) {
    let Some(value) = gtk_ini_value("gtk-font-name") else {
        return (None, None);
    };
    let mut parts: Vec<&str> = value.split_whitespace().collect();
    let size = if parts.len() > 1 {
        parts.last().and_then(|last| last.parse::<i32>().ok())
    } else {
        None
    };
    if size.is_some() {
        parts.pop();
    }
    let family = parts.join(" ");
    (
        if family.is_empty() {
            None
        } else {
            Some(family)
        },
        size,
    )
}

/// Zapisuje `settings.ini` na podstawie `settings.conf`.
fn write_gtk_settings_ini() {
    // Czarny motyw Fern = ciemny motyw GTK; biały = jasny.
    let dark = config::theme_black();
    let mut text = String::from("[Settings]\n");
    text.push_str(&format!(
        "gtk-application-prefer-dark-theme={}\n",
        if dark { 1 } else { 0 }
    ));
    if let Some(theme) = config::get("gtk_theme") {
        if !theme.is_empty() {
            text.push_str(&format!("gtk-theme-name={theme}\n"));
        }
    }
    if let Some(icon) = config::get("icon_theme") {
        if !icon.is_empty() {
            text.push_str(&format!("gtk-icon-theme-name={icon}\n"));
        }
    }
    if let Some(cursor) = config::get("cursor_theme") {
        if !cursor.is_empty() {
            text.push_str(&format!("gtk-cursor-theme-name={cursor}\n"));
        }
    }
    let (ini_font, ini_size) = gtk_font_from_ini();
    let family = config::get("font_ui")
        .or(ini_font)
        .unwrap_or_else(|| "Sans".to_string());
    let size = config::get("font_size")
        .and_then(|value| value.parse::<i32>().ok())
        .or(ini_size)
        .unwrap_or(11);
    text.push_str(&format!("gtk-font-name={family} {size}\n"));

    let dir = gtk4_config_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("settings.ini"), text);
}

/// Treść `gtk.css`: kolory akcentu + czcionka UI.
fn gtk_css_text() -> String {
    // Akcent domyślnie czarny; na czarnym motywie czarny akcent byłby
    // niewidoczny, więc pokazujemy go jako biały (patrz effective_accent).
    let accent_raw = config::get("accent")
        .and_then(|value| normalize_hex_color(&value))
        .unwrap_or_else(|| "#000000".to_string());
    let accent = effective_accent(config::theme_black(), &accent_raw);
    let family = config::get("font_ui")
        .unwrap_or_else(|| "Sans".to_string())
        .replace(['"', '\\'], " ");
    let size = config::get("font_size")
        .and_then(|value| value.parse::<i32>().ok())
        .unwrap_or(11)
        .clamp(8, 24);
    format!(
        "@define-color accent_bg_color {accent};\n\
         @define-color accent_color {accent};\n\
         window {{ font-family: \"{family}\"; font-size: {size}pt; }}\n"
    )
}

fn write_gtk_css() -> String {
    let css = gtk_css_text();
    let dir = gtk4_config_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("gtk.css"), &css);
    css
}

fn refresh_gtk_css() {
    let css = write_gtk_css();
    if let Some(display) = gtk::gdk::Display::default() {
        let provider = gtk::CssProvider::new();
        provider.load_from_string(&css);
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

/// Zapisuje preferencję motywu dla GTK i stosuje ją od razu.
/// `dark == true` to wspólny motyw czarny (`theme=black`), `false` biały.
fn apply_theme(dark: bool) {
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_application_prefer_dark_theme(dark);
    }
    write_gtk_settings_ini();
    refresh_gtk_css();
    // Przeładowanie głównego arkusza styli tej aplikacji (biały/czarny).
    apply_styles();
}

/// Zapisuje akcent do gtk.css i stosuje go w bieżącej aplikacji.
fn apply_accent(hex: &str) {
    let _ = hex;
    refresh_gtk_css();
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

fn save_border_color(entry: &gtk::Entry, feedback: &gtk::Label) {
    match normalize_hex_color(&entry.text()) {
        Some(hex) => {
            config::set("window_border_color", &hex);
            set_feedback(feedback, "Zapisano kolor obramowania (po restarcie sesji)");
        }
        None => set_feedback(feedback, "Podaj kolor w formacie #rrggbb"),
    }
}

// ---------------------------------------------------------------------------
// Style aplikacji: motyw biały (domyślny: białe tła, ciemne teksty) albo
// czarny (wszystko, co białe, staje się czarne) w układzie macOS (karty,
// pogrupowany sidebar). Wybór trzymamy we wspólnym `theme` w settings.conf;
// akcent jest domyślnie czarny (zielony tylko jako opcja użytkownika).
// ---------------------------------------------------------------------------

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
/// zamieniamy na biały (inaczej byłby niewidoczny).
fn effective_accent(black: bool, accent: &str) -> String {
    if black && luminance(accent) < 0.2 {
        "#ffffff".to_string()
    } else {
        accent.to_string()
    }
}

/// CSS ustawień dla motywu białego (`black == false`) albo czarnego.
/// `accent` to już zwalidowany kolor użytkownika (domyślnie `#000000`).
fn settings_css(black: bool, accent: &str) -> String {
    let accent = effective_accent(black, accent);
    let (
        bg,
        fg,
        sidebar_bg,
        sidebar_border,
        nav_selected,
        nav_hover,
        muted,
        card_bg,
        card_border,
        row_border,
        button_bg,
        button_hover,
        button_border,
        entry_bg,
        trough,
        tile_bg,
        tile_hover,
    ) = if black {
        (
            "#000000", "#ffffff", "#0d0d0f", "#262628", "#262628", "#1e1e20", "#9a9aa0", "#161618",
            "#262628", "#262628", "#1e1e20", "#2c2c2e", "#333336", "#161618", "#262628", "#161618",
            "#262628",
        )
    } else {
        (
            "#ffffff", "#111111", "#f2f2f4", "#e0e0e4", "#e6e6ea", "#eeeef0", "#66666e", "#ffffff",
            "#e0e0e5", "#e6e6ea", "#ffffff", "#eeeef0", "#a8a8b2", "#ffffff", "#e6e6ea", "#f7f7f9",
            "#eeeef0",
        )
    };
    format!(
        "
        window.fern-settings {{ background-color: {bg}; color: {fg}; }}
        .settings-sidebar {{ background-color: {sidebar_bg}; border-right: 1px solid {sidebar_border}; }}
        .settings-nav {{ background-color: transparent; }}
        .settings-nav row {{ margin: 1px 8px; border-radius: 8px; padding: 2px 10px; color: {fg}; }}
        .settings-nav row:selected {{ background-color: {nav_selected}; }}
        .settings-nav row:hover {{ background-color: {nav_hover}; }}
        .nav-group {{ color: {muted}; font-size: 12px; font-weight: 700; margin: 12px 14px 2px; }}
        .page-title {{ color: {fg}; font-size: 26px; font-weight: 800; margin-bottom: 8px; }}
        .section-title {{ color: {muted}; font-weight: 700; margin-top: 12px; }}
        .card {{ background-color: {card_bg}; border: 1px solid {card_border}; border-radius: 12px; padding: 8px 14px; }}
        .setting-row {{ padding: 10px 0; border-bottom: 1px solid {row_border}; }}
        .setting-row label {{ color: {fg}; }}
        .info-key {{ color: {muted}; }}
        .note {{ color: {muted}; font-size: 12px; }}
        .page-subtitle {{ color: {muted}; font-size: 13px; margin-bottom: 6px; }}
        .feedback {{ color: {accent}; font-size: 12px; }}
        .wifi-ssid {{ font-weight: 600; }}
        .wifi-sub {{ color: {muted}; font-size: 12px; }}
        .wifi-badge {{ color: {accent}; font-size: 12px; font-weight: 700; }}
        .accent-button {{ min-width: 36px; min-height: 24px; border-radius: 8px; border: 1px solid {button_border}; }}
        .accent-selected {{ border: 2px solid {fg}; }}
        button {{ background-image: none; background-color: {button_bg}; color: {fg};
                 border: 1px solid {button_border}; border-radius: 8px; padding: 6px 12px; }}
        button:hover {{ background-color: {button_hover}; }}
        entry, searchentry {{ background-color: {entry_bg}; color: {fg};
                             border-radius: 8px; border: 1px solid {button_border}; }}
        dropdown {{ background-color: {button_bg}; color: {fg};
                   border-radius: 8px; border: 1px solid {button_border}; }}
        scale trough {{ background-color: {trough}; }}
        scale highlight {{ background-color: {muted}; }}
        list.setting-list row {{ padding: 6px; color: {fg}; }}
        progressbar trough {{ background-color: {trough}; min-height: 14px; border-radius: 7px; }}
        progressbar progress {{ background-color: {accent}; border-radius: 7px; }}
        .wallpaper-tile {{ background-color: {tile_bg}; border: 1px solid {button_border};
                          border-radius: 10px; padding: 8px; }}
        .wallpaper-tile:hover {{ background-color: {tile_hover}; }}
        .wallpaper-selected {{ border: 2px solid {fg}; }}
        .wallpaper-current {{ border-color: {accent}; }}
        .wallpaper-current-name {{ color: {accent}; }}
        "
    )
}

thread_local! {
    /// Jeden współdzielony provider styli tej aplikacji (GTK działa
    /// w jednym wątku, więc thread_local wystarcza): przełączenie motywu
    /// przeładowuje jego treść (`load_from_string`) zamiast dokładać
    /// kolejny provider.
    static MAIN_PROVIDER: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
}

fn apply_styles() {
    let black = config::theme_black();
    let accent = config::get("accent")
        .and_then(|value| normalize_hex_color(&value))
        .unwrap_or_else(|| "#000000".to_string());
    let css = settings_css(black, &accent);
    MAIN_PROVIDER.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            let provider = gtk::CssProvider::new();
            if let Some(display) = gtk::gdk::Display::default() {
                gtk::style_context_add_provider_for_display(
                    &display,
                    &provider,
                    gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
                );
            }
            *slot = Some(provider);
        }
        if let Some(provider) = slot.as_ref() {
            provider.load_from_string(&css);
        }
    });
}

// ---------------------------------------------------------------------------
// `--self-test`: mierzy minimalne rozmiary WSZYSTKICH stron i kończy 0/1.
// ---------------------------------------------------------------------------

fn run_self_test(window: &gtk::ApplicationWindow, stack: &gtk::Stack) -> ! {
    window.set_default_size(WINDOW_WIDTH, WINDOW_HEIGHT);
    window.present();
    let context = gtk::glib::MainContext::default();
    for _ in 0..50 {
        while context.pending() {
            context.iteration(false);
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let content_width = WINDOW_WIDTH - SIDEBAR_WIDTH;
    let mut failures = Vec::new();
    for (_, name, _) in PAGE_DEFS {
        let Some(page) = stack.child_by_name(name) else {
            failures.push(format!("brak strony {name}"));
            continue;
        };
        let (min_w, nat_w, _, _) = page.measure(gtk::Orientation::Horizontal, -1);
        let (min_h, nat_h, _, _) = page.measure(gtk::Orientation::Vertical, min_w);
        // Dodatkowo: minimalna szerokość wewnętrznej zawartości strony
        // (dziecko ScrolledWindow) musi zmieścić się w szerokości treści.
        // Wysokość wewnętrzna może przekraczać okno — strona się przewija.
        let (inner_min_w, inner_nat_h) = match page.first_child() {
            Some(inner) => {
                let (iw, _, _, _) = inner.measure(gtk::Orientation::Horizontal, -1);
                let (_, ih, _, _) = inner.measure(gtk::Orientation::Vertical, content_width);
                (iw, ih)
            }
            None => (min_w, nat_h),
        };
        println!(
            "{name}: min={min_w}x{min_h} natural={nat_w}x{nat_h} inner_min_w={inner_min_w} inner_nat_h={inner_nat_h}"
        );
        if min_w > content_width || min_h > WINDOW_HEIGHT || inner_min_w > content_width {
            failures.push(format!(
                "{name} przekracza zawartość: min={min_w}x{min_h} inner_min_w={inner_min_w} > {content_width}x{WINDOW_HEIGHT}"
            ));
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bialy_motyw_ma_biale_tlo_i_ciemny_tekst() {
        let css = settings_css(false, "#000000");
        assert!(css.contains("background-color: #ffffff"));
        assert!(css.contains("color: #111111"));
        assert!(!css.contains("#30d158"));
    }

    #[test]
    fn czarny_motyw_ma_czarne_tlo_i_bialy_tekst() {
        let css = settings_css(true, "#000000");
        assert!(css.contains("background-color: #000000"));
        assert!(css.contains("color: #ffffff"));
        // Czarny akcent na czarnym byłby niewidoczny — effective daje biały.
        assert_eq!(effective_accent(true, "#000000"), "#ffffff");
        assert_eq!(effective_accent(false, "#000000"), "#000000");
    }

    #[test]
    fn zielony_akcent_tylko_jako_opcja_uzytkownika() {
        let css = settings_css(false, "#56b870");
        assert!(css.contains("#56b870"));
    }
}
