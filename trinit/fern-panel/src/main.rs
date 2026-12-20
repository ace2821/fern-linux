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

/// Jasność koloru `#rrggbb` (0 = czarny, 1 = biały); 0.5 przy złym formacie.
fn luminance(hex: &str) -> f64 {
    let Some(clean) = hex.strip_prefix('#') else {
        return 0.5;
    };
    let channel = |start: usize| -> f64 {
        clean
            .get(start..start + 2)
            .and_then(|part| u8::from_str_radix(part, 16).ok())
            .map_or(0.0, |value| f64::from(value) / 255.0)
    };
    if clean.len() != 6 {
        return 0.5;
    }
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

/// CSS panelu/menu/docka dla motywu białego (`black == false`, domyślny)
/// albo czarnego. Akcent (domyślnie czarny, zielony tylko jako opcja
/// użytkownika) trafia tylko w zaznaczoną kategorię menu.
fn panel_css(black: bool, accent: &str) -> String {
    let accent = effective_accent(black, accent);
    let on_accent = on_accent(&accent);
    let (bg, fg, border, hover, menu_bg, search_bg, muted, dock_bg) = if black {
        (
            "#000000",
            "#ffffff",
            "#2b2b2b",
            "#222222",
            "#000000",
            "#1c1c1e",
            "#a0a0a5",
            "rgba(0, 0, 0, 0.92)",
        )
    } else {
        (
            "#ffffff",
            "#111111",
            "#c9c9d1",
            "#eeeeee",
            "#ffffff",
            "#f2f2f4",
            "#666666",
            "rgba(255, 255, 255, 0.95)",
        )
    };
    format!(
        "
        window.fern-panel-window {{ background-color: {bg}; }}
        .fern-panel-row {{
            background-color: {bg};
            border-bottom: 1px solid {border};
            color: {fg};
        }}
        .fern-panel-row button {{
            background-image: none;
            background-color: transparent;
            border: none;
            box-shadow: none;
            color: {fg};
            min-height: 28px;
            min-width: 28px;
            padding: 2px 6px;
        }}
        .fern-panel-row button:hover {{ background-color: {hover}; border-radius: 8px; }}
        .fern-tray-clock {{ color: {fg}; font-weight: 600; padding: 0 6px; }}
        .fern-menu {{
            background-color: {menu_bg};
            border: 1px solid {border};
            border-radius: 16px;
            padding: 10px;
        }}
        .fern-menu-title {{ color: {fg}; font-size: 18px; font-weight: 700; }}
        .fern-menu-search {{
            background-color: {search_bg};
            color: {fg};
            border-radius: 8px;
            border: 1px solid {border};
        }}
        .fern-menu-category {{
            background-image: none;
            background-color: transparent;
            border: 1px solid {border};
            border-radius: 8px;
            color: {muted};
            padding: 3px 8px;
        }}
        .fern-menu-category:checked {{
            background-color: {accent};
            color: {on_accent};
            border-color: {accent};
        }}
        .fern-menu-list {{ background-color: transparent; }}
        .fern-menu-row:hover {{ background-color: {hover}; border-radius: 8px; }}
        .fern-menu-app-name {{ color: {fg}; font-weight: 600; }}
        .fern-menu-app-comment {{ color: {muted}; font-size: 12px; }}
        .fern-menu-empty {{ color: {muted}; padding: 12px; }}
        .fern-menu-footer button {{ color: {muted}; }}
        .fern-menu-footer button:hover {{ color: {fg}; background-color: {hover}; border-radius: 8px; }}
        .fern-menu-row, .fern-menu-category, .fern-panel-row button,
        .fern-dock-button {{
            transition: background-color 130ms ease, color 130ms ease;
        }}
        .fern-dock-window {{ background-color: transparent; }}
        .fern-dock {{
            background-color: {dock_bg};
            border: 1px solid {border};
            border-radius: 14px;
            padding: 6px 12px;
        }}
        .fern-dock-button {{
            background-image: none;
            background-color: transparent;
            border: none;
            box-shadow: none;
            color: {fg};
            min-width: 40px;
            min-height: 40px;
            border-radius: 10px;
        }}
        .fern-dock-button:hover {{ background-color: {hover}; }}
        "
    )
}

/// Style panelu i menu według wspólnego motywu (`theme` w
/// `~/.config/fern/settings.conf`, domyślnie biały; akcent domyślnie czarny).
fn apply_styles() {
    let map = config::settings_map();
    let black = config::theme_black_from(&map);
    let accent = config::accent_from(&map);
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&panel_css(black, &accent));
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bialy_motyw_ma_biale_tlo_i_ciemny_tekst() {
        let css = panel_css(false, "#000000");
        assert!(css.contains("background-color: #ffffff"));
        assert!(css.contains("color: #111111"));
        assert!(!css.contains("#56b870"));
    }

    #[test]
    fn czarny_motyw_ma_czarne_tlo_i_bialy_tekst() {
        let css = panel_css(true, "#000000");
        assert!(css.contains("background-color: #000000"));
        assert!(css.contains("color: #ffffff"));
        // Czarny akcent na czarnym: zaznaczenie musi być widoczne (białe).
        assert!(css.contains("background-color: #ffffff"));
    }

    #[test]
    fn zielony_akcent_tylko_gdy_uzytkownik_wybral() {
        let css = panel_css(false, "#56b870");
        assert!(css.contains("background-color: #56b870"));
        assert_eq!(on_accent("#56b870"), "#111111");
        assert_eq!(effective_accent(true, "#000000"), "#ffffff");
        assert_eq!(effective_accent(false, "#000000"), "#000000");
    }
}
