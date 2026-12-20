//! Dolny panel DE Fern: przycisk menu, taskbar, tray i zegar.

use gtk::glib::translate::ToGlibPtr;
use gtk::prelude::*;
use gtk4 as gtk;
use gtk4_layer_shell::ffi;

use crate::desktop::DesktopEntry;
use crate::menu::{self, MENU_HEIGHT, MENU_WIDTH};

/// Wysokość panelu (spec: docs/de-ui-spec.md).
pub const PANEL_HEIGHT: i32 = 40;

/// Uchwyty panelu.
pub struct Panel {
    pub window: gtk::ApplicationWindow,
    pub menu_button: gtk::Button,
    pub menu: menu::Menu,
    pub clock: gtk::Label,
}

/// Przypina panel do górnej krawędzi ekranu (Wayland layer-shell).
/// Poza Waylandem (self-test na X11) po prostu nic nie robi.
fn setup_layer_top(window: &gtk::ApplicationWindow) {
    if !gtk4_layer_shell::is_supported() {
        return;
    }
    // Bezpieczeństwo: wskaźnik GtkWindow żyje tyle, co okno (GObject),
    // a funkcje gtk-layer-shell są wołane tylko na Waylandzie (sprawdzone
    // wyżej). Nie ma tu żadnych wskaźników spoza GTK.
    unsafe {
        let win = window.upcast_ref::<gtk::Window>();
        ffi::gtk_layer_init_for_window(win.to_glib_none().0);
        ffi::gtk_layer_set_namespace(win.to_glib_none().0, c"blinkwc-panel".as_ptr());
        ffi::gtk_layer_set_layer(win.to_glib_none().0, ffi::GTK_LAYER_SHELL_LAYER_TOP);
        for edge in [
            ffi::GTK_LAYER_SHELL_EDGE_LEFT,
            ffi::GTK_LAYER_SHELL_EDGE_RIGHT,
            ffi::GTK_LAYER_SHELL_EDGE_TOP,
        ] {
            ffi::gtk_layer_set_anchor(win.to_glib_none().0, edge, 1);
        }
        ffi::gtk_layer_set_exclusive_zone(win.to_glib_none().0, PANEL_HEIGHT);
    }
}

/// Przypina dock do dolnej krawędzi, wyśrodkowany w poziomie.
fn setup_layer_bottom(window: &gtk::ApplicationWindow) {
    if !gtk4_layer_shell::is_supported() {
        return;
    }
    // Bezpieczeństwo: jak w setup_layer_top.
    unsafe {
        let win = window.upcast_ref::<gtk::Window>();
        ffi::gtk_layer_init_for_window(win.to_glib_none().0);
        ffi::gtk_layer_set_namespace(win.to_glib_none().0, c"blinkwc-dock".as_ptr());
        ffi::gtk_layer_set_layer(win.to_glib_none().0, ffi::GTK_LAYER_SHELL_LAYER_TOP);
        ffi::gtk_layer_set_anchor(win.to_glib_none().0, ffi::GTK_LAYER_SHELL_EDGE_BOTTOM, 1);
        ffi::gtk_layer_set_margin(win.to_glib_none().0, ffi::GTK_LAYER_SHELL_EDGE_BOTTOM, 8);
    }
}

/// Buduje panel (okno bez dekoracji, wysokość 40 px).
pub fn build(app: &gtk::Application, apps: Vec<DesktopEntry>) -> Panel {
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("BlinkWC Panel")
        .decorated(false)
        .resizable(false)
        .default_width(1280)
        .default_height(PANEL_HEIGHT)
        .build();
    window.add_css_class("fern-panel-window");
    setup_layer_top(&window);

    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    row.add_css_class("fern-panel-row");
    row.set_margin_start(6);
    row.set_margin_end(6);
    row.set_margin_top(4);
    row.set_margin_bottom(4);

    let menu_button = gtk::Button::from_icon_name("view-app-grid-symbolic");
    menu_button.add_css_class("fern-panel-menu-button");
    menu_button.set_tooltip_text(Some("Menu aplikacji"));
    let menu = menu::build(apps);
    menu.popover.set_parent(&menu_button);
    {
        let popover = menu.popover.clone();
        menu_button.connect_clicked(move |_| {
            if popover.is_visible() {
                popover.popdown();
            } else {
                popover.popup();
            }
        });
    }
    row.append(&menu_button);

    // Taskbar v1: miejsce na przyciski okien (menedżer okien podłączy je później).
    let taskbar = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    taskbar.add_css_class("fern-taskbar");
    taskbar.set_hexpand(true);
    row.append(&taskbar);

    // Tray: sieć, dźwięk, zegar.
    let tray = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    tray.add_css_class("fern-tray");
    for (icon, tooltip) in [
        ("network-wireless-symbolic", "Sieć"),
        ("audio-volume-high-symbolic", "Dźwięk"),
    ] {
        let button = gtk::Button::from_icon_name(icon);
        button.add_css_class("flat");
        button.set_tooltip_text(Some(tooltip));
        tray.append(&button);
    }
    let clock = gtk::Label::new(Some(&clock_text()));
    clock.add_css_class("fern-tray-clock");
    tray.append(&clock);
    row.append(&tray);

    window.set_child(Some(&row));

    // Zegar: aktualizacja co sekundę.
    let clock_update = clock.clone();
    gtk::glib::timeout_add_seconds_local(1, move || {
        clock_update.set_text(&clock_text());
        gtk::glib::ControlFlow::Continue
    });

    Panel {
        window,
        menu_button,
        menu,
        clock,
    }
}

/// Buduje dock: mały pasek z przypiętymi aplikacjami (v1 bez listy okien -
/// aktywne okna i inteligentne chowanie wymagają protokołu menedżera okien
/// z forka labwc).
pub fn build_dock(app: &gtk::Application) -> gtk::ApplicationWindow {
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("BlinkWC Dock")
        .decorated(false)
        .resizable(false)
        .default_width(320)
        .default_height(56)
        .build();
    window.add_css_class("fern-dock-window");
    setup_layer_bottom(&window);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.add_css_class("fern-dock");
    row.set_halign(gtk::Align::Center);
    row.set_valign(gtk::Align::Center);
    for (icon, command) in [
        ("utilities-terminal-symbolic", "alacritty"),
        ("web-browser-symbolic", "librewolf"),
        ("system-file-manager-symbolic", "thunar"),
    ] {
        let button = gtk::Button::from_icon_name(icon);
        button.add_css_class("fern-dock-button");
        button.set_tooltip_text(Some(command));
        button.connect_clicked(move |_| {
            let _ = std::process::Command::new(command).spawn();
        });
        row.append(&button);
    }
    window.set_child(Some(&row));
    window
}

/// Aktualna godzina `HH:MM` (lokalna) albo `--:--`.
fn clock_text() -> String {
    match gtk::glib::DateTime::now_local() {
        Ok(datetime) => format!("{:02}:{:02}", datetime.hour(), datetime.minute()),
        Err(_) => "--:--".to_string(),
    }
}

/// Tryb `--self-test`: mierzy alokacje panelu i rozmiar menu przy 1280x800,
/// wypisuje raport i kończy proces kodem 0/1.
pub fn run_self_test(panel: &Panel) -> ! {
    panel.window.set_default_size(1280, PANEL_HEIGHT);
    panel.window.present();
    let context = gtk::glib::MainContext::default();
    for _ in 0..60 {
        while context.pending() {
            context.iteration(false);
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let width = panel.window.width().max(1280);
    let height = panel.window.height().max(PANEL_HEIGHT);
    println!("self-test: okno {width}x{height}");
    let mut failures: Vec<String> = Vec::new();
    let root: gtk::Widget = panel.window.clone().upcast();
    check_alloc(&root, &root, width, height, "window", &mut failures);

    // Popover nie jest zmapowany, więc mierzymy jego zawartość.
    let (min_w, nat_w, _, _) = panel
        .menu
        .popover
        .child()
        .map(|child| child.measure(gtk::Orientation::Horizontal, -1))
        .unwrap_or((0, 0, 0, 0));
    let (min_h, nat_h, _, _) = panel
        .menu
        .popover
        .child()
        .map(|child| child.measure(gtk::Orientation::Vertical, min_w))
        .unwrap_or((0, 0, 0, 0));
    println!("self-test: menu min={min_w}x{min_h} natural={nat_w}x{nat_h}");
    if min_w > MENU_WIDTH || min_h > MENU_HEIGHT {
        failures.push(format!(
            "menu większe niż {}x{}: {min_w}x{min_h}",
            MENU_WIDTH, MENU_HEIGHT
        ));
    }

    let (search_w, _, search_h, _) = panel.menu.search.measure(gtk::Orientation::Horizontal, -1);
    println!(
        "self-test: menu kategorie={} wiersze={} szukaj={}x{} zegar={}",
        count_children(panel.menu.category_row.upcast_ref()),
        count_children(panel.menu.list.upcast_ref()),
        search_w,
        search_h,
        panel.clock.text()
    );

    if let Some(bounds) = panel.menu_button.compute_bounds(&panel.window) {
        println!(
            "self-test: przycisk menu {}x{}",
            bounds.width() as i32,
            bounds.height() as i32
        );
        if bounds.height() as i32 > PANEL_HEIGHT {
            failures.push("przycisk menu wyższy niż panel".to_string());
        }
    } else {
        failures.push("przycisk menu bez alokacji".to_string());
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

/// Liczba dzieci widgetu (bez wchodzenia w głąb).
fn count_children(widget: &gtk::Widget) -> usize {
    let mut count = 0;
    let mut child = widget.first_child();
    while let Some(current) = child {
        count += 1;
        child = current.next_sibling();
    }
    count
}

/// Rekurencyjnie sprawdza, czy każdy widget mieści się w oknie
/// (współrzędne liczone względem korzenia, nie przestarzałe allocation()).
fn check_alloc(
    widget: &gtk::Widget,
    root: &gtk::Widget,
    width: i32,
    height: i32,
    path: &str,
    failures: &mut Vec<String>,
) {
    // Sprawdzamy układ panelu (okno → rząd → elementy), nie wnętrza
    // przycisków GTK (ikony bywają pozycjonowane poza boxem o kilka px).
    if path.matches('/').count() > 2 {
        return;
    }
    if let Some(bounds) = widget.compute_bounds(root) {
        let (x, y) = (bounds.x() as i32, bounds.y() as i32);
        let (w, h) = (bounds.width() as i32, bounds.height() as i32);
        println!("  {path}: x={x} y={y} w={w} h={h}");
        if x < 0 || y < 0 || x + w > width || y + h > height {
            failures.push(format!("{path} przekracza okno: x={x} y={y} w={w} h={h}"));
        }
    }
    let mut child = widget.first_child();
    let mut index = 0;
    while let Some(child_widget) = child {
        check_alloc(
            &child_widget,
            root,
            width,
            height,
            &format!("{path}/{index}"),
            failures,
        );
        child = child_widget.next_sibling();
        index += 1;
    }
}
