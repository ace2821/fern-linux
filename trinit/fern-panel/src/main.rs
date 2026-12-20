//! fern-panel: dolny panel DE Fern (GTK4).
//!
//! Tryb normalny uruchamia panel; `--self-test` mierzy układ i kończy
//! proces kodem 0/1 (używane w testach bez patrzenia na ekran).

mod config;
mod desktop;
mod menu;
mod panel;

use gtk::prelude::*;
use gtk4 as gtk;

/// Style panelu i menu (ciemny motyw, akcent zielony Fern).
fn apply_styles() {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(
        "
        window.fern-panel-window { background-color: #000000; }
        .fern-panel-row {
            background-color: #000000;
            border-bottom: 1px solid #222222;
            color: #e8f2ea;
        }
        .fern-panel-row button {
            background-image: none;
            background-color: transparent;
            border: none;
            box-shadow: none;
            color: #e8f2ea;
            min-height: 28px;
            min-width: 28px;
            padding: 2px 6px;
        }
        .fern-panel-row button:hover { background-color: #1e3527; border-radius: 8px; }
        .fern-tray-clock { color: #e8f2ea; font-weight: 600; padding: 0 6px; }
        .fern-menu {
            background-color: #16291f;
            border: 1px solid #2a4433;
            border-radius: 16px;
            padding: 10px;
        }
        .fern-menu-title { color: #e8f2ea; font-size: 18px; font-weight: 700; }
        .fern-menu-search {
            background-color: #1e3527;
            color: #e8f2ea;
            border-radius: 8px;
            border: 1px solid #2a4433;
        }
        .fern-menu-category {
            background-image: none;
            background-color: transparent;
            border: 1px solid #2a4433;
            border-radius: 8px;
            color: #9fb8a6;
            padding: 3px 8px;
        }
        .fern-menu-category:checked {
            background-color: #56b870;
            color: #0b1710;
            border-color: #56b870;
        }
        .fern-menu-list { background-color: transparent; }
        .fern-menu-row:hover { background-color: #1e3527; border-radius: 8px; }
        .fern-menu-app-name { color: #e8f2ea; font-weight: 600; }
        .fern-menu-app-comment { color: #9fb8a6; font-size: 12px; }
        .fern-menu-empty { color: #9fb8a6; padding: 12px; }
        .fern-menu-footer button { color: #9fb8a6; }
        .fern-menu-footer button:hover { color: #e8f2ea; background-color: #1e3527; border-radius: 8px; }
        .fern-menu-row, .fern-menu-category, .fern-panel-row button,
        .fern-dock-button {
            transition: background-color 130ms ease, color 130ms ease;
        }
        .fern-dock-window { background-color: transparent; }
        .fern-dock {
            background-color: rgba(0, 0, 0, 0.92);
            border: 1px solid #222222;
            border-radius: 14px;
            padding: 6px 12px;
        }
        .fern-dock-button {
            background-image: none;
            background-color: transparent;
            border: none;
            box-shadow: none;
            color: #e8f2ea;
            min-width: 40px;
            min-height: 40px;
            border-radius: 10px;
        }
        .fern-dock-button:hover { background-color: #1e3527; }
        ",
    );
    gtk::style_context_add_provider_for_display(
        &gtk::gdk::Display::default().expect("brak wyświetlacza GTK"),
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

fn main() -> gtk::glib::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let self_test = args.iter().any(|arg| arg == "--self-test");
    let dock_mode = args.iter().any(|arg| arg == "--dock");
    let mut hold_seconds = 0u32;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--hold" {
            hold_seconds = iter
                .next()
                .and_then(|value| value.parse().ok())
                .unwrap_or(0);
        }
    }
    // Dock to osobna instancja (GTK Application jest single-instance per id).
    let app_id = if dock_mode {
        "org.fern.Dock"
    } else {
        "org.fern.Panel"
    };
    let app = gtk::Application::builder().application_id(app_id).build();
    app.connect_activate(move |app| {
        apply_styles();
        if dock_mode {
            let dock = panel::build_dock(app);
            dock.present();
            return;
        }
        let apps = desktop::scan_applications(&desktop::application_dirs());
        println!("fern-panel: {} aplikacji w menu", apps.len());
        let panel = panel::build(app, apps);
        if self_test {
            panel::run_self_test(&panel);
        }
        panel.window.present();
        if hold_seconds > 0 {
            let app = app.clone();
            gtk::glib::timeout_add_seconds_local_once(hold_seconds, move || app.quit());
        }
    });
    // GTK odrzuca nieznane opcje - przekazujemy argv bez naszych flag.
    let mut gtk_args = vec![std::env::args()
        .next()
        .unwrap_or_else(|| "fern-panel".to_string())];
    let mut skip_value = false;
    for arg in &args {
        if skip_value {
            skip_value = false;
            continue;
        }
        match arg.as_str() {
            "--self-test" | "--dock" => {}
            "--hold" => skip_value = true,
            _ => gtk_args.push(arg.clone()),
        }
    }
    app.run_with_args(&gtk_args)
}
