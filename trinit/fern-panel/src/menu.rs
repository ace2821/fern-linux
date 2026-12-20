//! Menu aplikacji w stylu Whisker Menu (popover GTK4).
//!
//! Zawiera wyszukiwanie, kategorie, ulubione, ostatnie, listę aplikacji
//! i akcje sesji. Logika filtrowania jest w `desktop::matches` (testowana
//! bez GTK), a tutaj tylko składanie widgetów.

use gtk::pango;
use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::RefCell;
use std::rc::Rc;

use crate::config;
use crate::desktop::{self, DesktopEntry};

/// Docelowa szerokość menu (spec: docs/de-ui-spec.md).
pub const MENU_WIDTH: i32 = 420;
/// Docelowa wysokość menu.
pub const MENU_HEIGHT: i32 = 560;

/// Uchwyty do widgetów menu (dla testów i panelu).
pub struct Menu {
    pub popover: gtk::Popover,
    pub search: gtk::SearchEntry,
    pub list: gtk::ListBox,
    pub category_row: gtk::Box,
}

struct State {
    apps: Vec<DesktopEntry>,
    favorites: Vec<String>,
    recent: Vec<String>,
    category: String,
}

/// Buduje menu dla podanej listy aplikacji.
pub fn build(apps: Vec<DesktopEntry>) -> Menu {
    let state = Rc::new(RefCell::new(State {
        apps,
        favorites: config::load_list(&config::favorites_path()),
        recent: config::load_list(&config::recent_path()),
        category: "Wszystkie".to_string(),
    }));

    let popover = gtk::Popover::new();
    popover.add_css_class("fern-menu");
    popover.set_size_request(MENU_WIDTH, MENU_HEIGHT);
    popover.set_has_arrow(false);

    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.add_css_class("fern-menu-content");
    popover.set_child(Some(&content));

    let title = gtk::Label::new(Some("BlinkWC"));
    title.add_css_class("fern-menu-title");
    title.set_halign(gtk::Align::Start);
    content.append(&title);

    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some("Szukaj aplikacji…"));
    search.add_css_class("fern-menu-search");
    content.append(&search);

    // Kategorie jako grupa przełączników.
    let category_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    category_row.add_css_class("fern-menu-categories");
    let category_scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Automatic)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .child(&category_row)
        .build();
    content.append(&category_scroll);

    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::Single);
    list.add_css_class("fern-menu-list");
    let list_scroll = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .child(&list)
        .build();
    content.append(&list_scroll);

    // Stopka: ustawienia i akcje sesji.
    let footer = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    footer.add_css_class("fern-menu-footer");
    let settings = gtk::Button::from_icon_name("preferences-system-symbolic");
    settings.set_tooltip_text(Some("Ustawienia Fern"));
    settings.connect_clicked(|_| {
        let _ = std::process::Command::new("fern-settings").spawn();
    });
    footer.append(&settings);
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    footer.append(&spacer);
    for (icon, tooltip, command) in [
        ("system-reboot-symbolic", "Restart", "reboot"),
        ("system-shutdown-symbolic", "Wyłącz", "poweroff"),
    ] {
        let button = gtk::Button::from_icon_name(icon);
        button.set_tooltip_text(Some(tooltip));
        button.connect_clicked(move |_| {
            let _ = std::process::Command::new("trictl").arg(command).spawn();
        });
        footer.append(&button);
    }
    content.append(&footer);

    // Wypełnianie listy: wspólna funkcja dla wyszukiwania i kategorii.
    let refill: Rc<dyn Fn()> = {
        let state = Rc::clone(&state);
        let list = list.clone();
        let search = search.clone();
        Rc::new(move || {
            while let Some(child) = list.first_child() {
                list.remove(&child);
            }
            let query = search.text().to_string();
            let state = state.borrow();
            let visible: Vec<&DesktopEntry> = match state.category.as_str() {
                "Ulubione" => state
                    .apps
                    .iter()
                    .filter(|app| state.favorites.iter().any(|id| id == &app.id))
                    .filter(|app| desktop::matches(app, &query, "Wszystkie"))
                    .collect(),
                "Ostatnie" => state
                    .recent
                    .iter()
                    .filter_map(|id| state.apps.iter().find(|app| &app.id == id))
                    .filter(|app| desktop::matches(app, &query, "Wszystkie"))
                    .collect(),
                category => state
                    .apps
                    .iter()
                    .filter(|app| desktop::matches(app, &query, category))
                    .collect(),
            };
            for app in visible {
                list.append(&row(app));
            }
            if list.first_child().is_none() {
                let empty = gtk::ListBoxRow::new();
                empty.set_activatable(false);
                let label = gtk::Label::new(Some("Brak wyników"));
                label.add_css_class("fern-menu-empty");
                empty.set_child(Some(&label));
                list.append(&empty);
            }
        })
    };

    // Ulubione / ostatnie w kategoriach.
    let categories = ["Wszystkie", "Ulubione", "Ostatnie"]
        .into_iter()
        .chain(desktop::CATEGORIES.iter().copied().skip(1));
    let mut group: Option<gtk::ToggleButton> = None;
    for category in categories {
        let button = gtk::ToggleButton::with_label(category);
        button.add_css_class("fern-menu-category");
        if let Some(first) = &group {
            button.set_group(Some(first));
        } else {
            group = Some(button.clone());
            button.set_active(true);
        }
        let state = Rc::clone(&state);
        let refill = Rc::clone(&refill);
        button.connect_toggled(move |button| {
            if button.is_active() {
                state.borrow_mut().category = category.to_string();
                refill();
            }
        });
        category_row.append(&button);
    }

    let refill_search = Rc::clone(&refill);
    search.connect_search_changed(move |_| refill_search());

    // Podwójne kliknięcie/Enter na wierszu: uruchom aplikację.
    {
        let state = Rc::clone(&state);
        let popover = popover.clone();
        list.connect_row_activated(move |_, row| {
            let id = row.widget_name().to_string();
            let entry = state.borrow().apps.iter().find(|app| app.id == id).cloned();
            if let Some(entry) = entry {
                let _ = desktop::launch(&entry);
                let mut state = state.borrow_mut();
                config::push_recent(&mut state.recent, &entry.id, config::RECENT_LIMIT);
                let _ = config::save_list(&config::recent_path(), &state.recent);
                popover.popdown();
            }
        });
    }

    refill();

    Menu {
        popover,
        search,
        list,
        category_row,
    }
}

/// Wiersz listy: ikona, nazwa, opis i gwiazdka ulubionych.
fn row(entry: &DesktopEntry) -> gtk::ListBoxRow {
    let row = gtk::ListBoxRow::new();
    row.set_widget_name(&entry.id);
    row.add_css_class("fern-menu-row");

    let content = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    content.set_margin_top(4);
    content.set_margin_bottom(4);
    content.set_margin_start(6);
    content.set_margin_end(6);

    let icon = if entry.icon.is_empty() {
        gtk::Image::from_icon_name("application-x-executable")
    } else {
        gtk::Image::from_icon_name(&entry.icon)
    };
    icon.set_pixel_size(24);
    content.append(&icon);

    let texts = gtk::Box::new(gtk::Orientation::Vertical, 0);
    texts.set_hexpand(true);
    let name = gtk::Label::new(Some(&entry.name));
    name.set_halign(gtk::Align::Start);
    name.set_ellipsize(pango::EllipsizeMode::End);
    name.set_max_width_chars(28);
    name.add_css_class("fern-menu-app-name");
    texts.append(&name);
    if !entry.comment.is_empty() {
        let comment = gtk::Label::new(Some(&entry.comment));
        comment.set_halign(gtk::Align::Start);
        comment.set_ellipsize(pango::EllipsizeMode::End);
        comment.set_max_width_chars(34);
        comment.add_css_class("fern-menu-app-comment");
        texts.append(&comment);
    }
    content.append(&texts);

    let favorites = config::load_list(&config::favorites_path());
    let is_favorite = favorites.iter().any(|id| id == &entry.id);
    let star = gtk::Button::from_icon_name(if is_favorite {
        "starred-symbolic"
    } else {
        "non-starred-symbolic"
    });
    star.add_css_class("flat");
    star.set_tooltip_text(Some("Ulubione"));
    {
        let id = entry.id.clone();
        star.connect_clicked(move |button| {
            let mut favorites = config::load_list(&config::favorites_path());
            let now = config::toggle_favorite(&mut favorites, &id);
            let _ = config::save_list(&config::favorites_path(), &favorites);
            button.set_icon_name(if now {
                "starred-symbolic"
            } else {
                "non-starred-symbolic"
            });
        });
    }
    content.append(&star);

    row.set_child(Some(&content));
    row
}
