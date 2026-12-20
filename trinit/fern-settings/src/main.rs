//! fern-settings: centrum ustawień BlinkWC (GTK4).
//!
//! Strony: Wygląd, Tapeta, Panel i dock, Konta, Sieć i dźwięk, Informacje.
//! Ustawienia trzymamy w `~/.config/fern/settings.conf` (patrz `config.rs`),
//! a te, które dotyczą GTK, zapisujemy też do `~/.config/gtk-4.0/`.

mod config;

use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::RefCell;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;

const APP_ID: &str = "org.fern.Settings";
const SIDEBAR_WIDTH: i32 = 220;
const WINDOW_WIDTH: i32 = 900;
const WINDOW_HEIGHT: i32 = 620;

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

/// Buduje okno z sidebarem i sześcioma stronami.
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
    let sidebar = gtk::ListBox::new();
    sidebar.add_css_class("fern-settings-sidebar");
    sidebar.set_width_request(SIDEBAR_WIDTH);

    let stack = gtk::Stack::new();
    stack.set_hexpand(true);
    stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    stack.set_transition_duration(130);

    let pages: [(&str, gtk::Widget); 6] = [
        ("Wygląd", page_appearance()),
        ("Tapeta", page_wallpaper()),
        ("Panel i dock", page_panel()),
        ("Konta", page_accounts()),
        ("Sieć i dźwięk", page_network_audio()),
        ("Informacje", page_about()),
    ];
    for (index, (name, page)) in pages.iter().enumerate() {
        let row = gtk::ListBoxRow::new();
        row.set_widget_name(name);
        let label = gtk::Label::new(Some(name));
        label.set_halign(gtk::Align::Start);
        label.set_margin_top(6);
        label.set_margin_bottom(6);
        row.set_child(Some(&label));
        sidebar.append(&row);
        stack.add_named(page, Some(name));
        let _ = index;
    }
    {
        let stack = stack.clone();
        sidebar.connect_row_selected(move |_, row| {
            if let Some(row) = row {
                stack.set_visible_child_name(&row.widget_name());
            }
        });
    }
    if let Some(first) = sidebar.row_at_index(0) {
        sidebar.select_row(Some(&first));
    }

    root.append(&sidebar);
    let separator = gtk::Separator::new(gtk::Orientation::Vertical);
    root.append(&separator);
    root.append(&stack);
    window.set_child(Some(&root));
    window.present();
    if self_test {
        run_self_test(&window, &stack);
    }
}

// ---------------------------------------------------------------------------
// Strony
// ---------------------------------------------------------------------------

/// Strona „Wygląd": motyw ciemny/jasny i kolor akcentu.
fn page_appearance() -> gtk::Widget {
    let page = page("Wygląd");

    let dark = gtk::Switch::new();
    dark.set_active(config::get("theme_dark").unwrap_or_else(|| "1".to_string()) == "1");
    dark.connect_active_notify(|switch| {
        let active = switch.is_active();
        config::set("theme_dark", if active { "1" } else { "0" });
        apply_theme(active);
    });
    page.append(&row("Ciemny motyw", &dark));

    let colors = [
        ("#2e7d32", "Leśna zieleń"),
        ("#56b870", "Mięta"),
        ("#0d6efd", "Niebieski"),
        ("#c62828", "Czerwony"),
        ("#6a1b9a", "Fiolet"),
        ("#e0a93b", "Bursztyn"),
    ];
    let color_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let current_accent = config::get("accent").unwrap_or_else(|| "#56b870".to_string());
    // Jeden provider z klasami kolorów (GTK 4.10+ nie ma per-widget providerów).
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
        button.set_tooltip_text(Some(name));
        if hex == current_accent {
            button.add_css_class("accent-selected");
        }
        button.connect_clicked(move |_| {
            config::set("accent", hex);
            apply_accent(hex);
        });
        color_row.append(&button);
    }
    page.append(&row("Kolor akcentu", &color_row));

    let note = gtk::Label::new(Some(
        "Motyw i akcent zapisują się w ~/.config/gtk-4.0 i działają po nowym uruchomieniu aplikacji GTK.",
    ));
    note.set_wrap(true);
    note.set_xalign(0.0);
    note.add_css_class("note");
    page.append(&note);
    wrap(page)
}

/// Strona „Tapeta": wybór obrazu i zastosowanie.
fn page_wallpaper() -> gtk::Widget {
    let page = page("Tapeta");
    let selected: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));
    let preview = gtk::Image::new();
    preview.set_pixel_size(160);
    page.append(&preview);

    let list = gtk::ListBox::new();
    list.add_css_class("setting-list");
    for path in wallpaper_files() {
        let row = gtk::ListBoxRow::new();
        let label = gtk::Label::new(Some(
            &path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default(),
        ));
        label.set_halign(gtk::Align::Start);
        row.set_child(Some(&label));
        row.set_widget_name(&path.to_string_lossy());
        list.append(&row);
    }
    {
        let selected = Rc::clone(&selected);
        let preview = preview.clone();
        list.connect_row_activated(move |_, row| {
            let path = PathBuf::from(row.widget_name().to_string());
            preview.set_from_file(Some(&path));
            *selected.borrow_mut() = Some(path);
        });
    }
    let scroll = gtk::ScrolledWindow::builder()
        .min_content_height(220)
        .child(&list)
        .build();
    page.append(&scroll);

    let apply = gtk::Button::with_label("Zastosuj tapetę");
    {
        let selected = Rc::clone(&selected);
        apply.connect_clicked(move |_| {
            let Some(path) = selected.borrow().clone() else {
                return;
            };
            config::set("wallpaper", &path.to_string_lossy());
            let _ = Command::new("pkill").args(["-x", "swaybg"]).status();
            let _ = Command::new("swaybg")
                .args(["-i", &path.to_string_lossy(), "-m", "fill"])
                .spawn();
        });
    }
    page.append(&apply);
    wrap(page)
}

/// Strona „Panel i dock": wysokość panelu i chowanie docka.
fn page_panel() -> gtk::Widget {
    let page = page("Panel i dock");
    let height = gtk::SpinButton::with_range(24.0, 64.0, 4.0);
    height.set_value(
        config::get("panel_height")
            .and_then(|value| value.parse().ok())
            .unwrap_or(40.0),
    );
    height.connect_value_changed(|spin| {
        config::set("panel_height", &format!("{}", spin.value() as i32));
    });
    page.append(&row("Wysokość panelu (px)", &height));

    let dock_hide = gtk::Switch::new();
    dock_hide.set_active(config::get("dock_autohide").as_deref() == Some("1"));
    dock_hide.connect_active_notify(|switch| {
        config::set("dock_autohide", if switch.is_active() { "1" } else { "0" });
    });
    page.append(&row("Chowaj dock automatycznie", &dock_hide));

    let note = gtk::Label::new(Some(
        "Pozycje: panel na górze, dock na dole. Zmiany wysokości działają po restarcie panelu/sesji.",
    ));
    note.set_wrap(true);
    note.set_xalign(0.0);
    note.add_css_class("note");
    page.append(&note);
    wrap(page)
}

/// Strona „Konta": informacje i zmiana hasła w terminalu.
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

/// Strona „Sieć i dźwięk": lista interfejsów i głośność.
fn page_network_audio() -> gtk::Widget {
    let page = page("Sieć i dźwięk");

    page.append(&section("Sieć"));
    let network = gtk::Label::new(Some(&nm_status()));
    network.set_xalign(0.0);
    network.set_wrap(true);
    page.append(&network);
    let refresh_network = gtk::Button::with_label("Odśwież");
    {
        let network = network.clone();
        refresh_network.connect_clicked(move |_| network.set_text(&nm_status()));
    }
    page.append(&refresh_network);

    page.append(&section("Dźwięk"));
    let volume = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 5.0);
    volume.set_hexpand(true);
    volume.set_value(volume_percent() as f64);
    volume.connect_value_changed(|scale| {
        let percent = scale.value() as i32;
        let _ = Command::new("wpctl")
            .args(["set-volume", "@DEFAULT_AUDIO_SINK@", &format!("{percent}%")])
            .status();
    });
    page.append(&row("Głośność", &volume));
    let mute = gtk::Button::with_label("Wycisz / odcisz");
    mute.connect_clicked(|_| {
        let _ = Command::new("wpctl")
            .args(["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"])
            .status();
    });
    page.append(&mute);
    wrap(page)
}

/// Strona „Informacje": wersja, kernel, sprzęt.
fn page_about() -> gtk::Widget {
    let page = page("Informacje");
    let logo_path = "/home/oliwier/FernLinux/branding/FernLinux-logo.png";
    let logo = if std::path::Path::new(logo_path).exists() {
        let image = gtk::Image::from_file(logo_path);
        image.set_pixel_size(120);
        image
    } else {
        gtk::Image::from_icon_name("fern")
    };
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
// Pomocnicze
// ---------------------------------------------------------------------------

/// Nagłówek strony + pionowy kontener.
fn page(title: &str) -> gtk::Box {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.set_margin_top(18);
    content.set_margin_bottom(18);
    content.set_margin_start(18);
    content.set_margin_end(18);
    let heading = gtk::Label::new(Some(title));
    heading.add_css_class("page-title");
    heading.set_halign(gtk::Align::Start);
    content.append(&heading);
    content
}

/// Owija stronę w przewijanie (każda strona niezależnie).
fn wrap(page: gtk::Box) -> gtk::Widget {
    gtk::ScrolledWindow::builder()
        .vexpand(true)
        .hexpand(true)
        .child(&page)
        .build()
        .upcast()
}

/// Wiersz „etykieta + kontrolka".
fn row(label: &str, widget: &impl IsA<gtk::Widget>) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.add_css_class("setting-row");
    let text = gtk::Label::new(Some(label));
    text.set_halign(gtk::Align::Start);
    text.set_hexpand(true);
    row.append(&text);
    row.append(widget);
    row
}

/// Wiersz informacyjny „etykieta: wartość".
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
    row.append(&key);
    row.append(&val);
    row
}

/// Nagłówek sekcji.
fn section(title: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(title));
    label.add_css_class("section-title");
    label.set_halign(gtk::Align::Start);
    label
}

/// Wyjście polecenia (stdout), puste przy błędzie.
fn run_output(program: &str, args: &[&str]) -> String {
    Command::new(program)
        .args(args)
        .output()
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .unwrap_or_default()
}

/// Stan interfejsów sieciowych z NetworkManagera.
fn nm_status() -> String {
    let text = run_output("nmcli", &["-t", "device", "status"]);
    if text.is_empty() {
        "NetworkManager niedostępny".to_string()
    } else {
        text
    }
}

/// Głośność domyślnego wyjścia audio w procentach.
fn volume_percent() -> i32 {
    let text = run_output("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"]);
    text.split_whitespace()
        .nth(1)
        .and_then(|value| value.parse::<f64>().ok())
        .map(|value| (value * 100.0).round() as i32)
        .unwrap_or(50)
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

/// Pliki tapet: repo branding + obrazy użytkownika.
fn wallpaper_files() -> Vec<PathBuf> {
    let mut dirs = vec![PathBuf::from("/home/oliwier/FernLinux/branding/tapety")];
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(&home).join("Obrazy/Tapety"));
        dirs.push(PathBuf::from(&home).join("Pictures"));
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
    files
}

/// Katalog konfiguracji GTK4 użytkownika.
fn gtk4_config_dir() -> PathBuf {
    match std::env::var_os("XDG_CONFIG_HOME") {
        Some(base) if !base.is_empty() => PathBuf::from(base).join("gtk-4.0"),
        _ => match std::env::var_os("HOME") {
            Some(home) => PathBuf::from(home).join(".config/gtk-4.0"),
            None => PathBuf::from("/tmp/gtk-4.0"),
        },
    }
}

/// Zapisuje preferencję ciemnego motywu dla GTK i stosuje ją od razu.
fn apply_theme(dark: bool) {
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_application_prefer_dark_theme(dark);
    }
    let dir = gtk4_config_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(
        dir.join("settings.ini"),
        format!(
            "[Settings]\ngtk-application-prefer-dark-theme={}\n",
            if dark { 1 } else { 0 }
        ),
    );
}

/// Zapisuje akcent do gtk.css i stosuje go w bieżącej aplikacji.
fn apply_accent(hex: &str) {
    let dir = gtk4_config_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(
        dir.join("gtk.css"),
        format!("@define-color accent_bg_color {hex};\n@define-color accent_color {hex};\n"),
    );
    if let Some(display) = gtk::gdk::Display::default() {
        let provider = gtk::CssProvider::new();
        provider.load_from_string(&format!(
            "@define-color accent_bg_color {hex};\n@define-color accent_color {hex};\n"
        ));
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

/// Style aplikacji (ciemny motyw BlinkWC, akcent Fern).
fn apply_styles() {
    let accent = config::get("accent").unwrap_or_else(|| "#56b870".to_string());
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&format!(
        "
        window.fern-settings {{ background-color: #0f1f18; color: #e8f2ea; }}
        .fern-settings-sidebar {{ background-color: #000000; }}
        .fern-settings-sidebar row {{ color: #9fb8a6; padding: 2px 14px; border-radius: 8px; }}
        .fern-settings-sidebar row:selected {{ background-color: #1e3527; color: #e8f2ea; }}
        .page-title {{ color: #e8f2ea; font-size: 24px; font-weight: 700; }}
        .section-title {{ color: {accent}; font-weight: 700; margin-top: 10px; }}
        .setting-row {{ padding: 8px 0; }}
        .setting-row label {{ color: #e8f2ea; }}
        .info-key {{ color: #9fb8a6; }}
        .note {{ color: #9fb8a6; font-size: 12px; }}
        .accent-button {{ min-width: 36px; min-height: 24px; border-radius: 8px; border: 1px solid #2a4433; }}
        .accent-selected {{ border: 2px solid #e8f2ea; }}
        button {{ background-image: none; background-color: #1e3527; color: #e8f2ea;
                  border: 1px solid #2a4433; border-radius: 8px; padding: 6px 12px; }}
        button:hover {{ background-color: #2a4433; }}
        scale trough {{ background-color: #1e3527; }}
        scale highlight {{ background-color: {accent}; }}
        list.setting-list row {{ padding: 6px; color: #e8f2ea; }}
        "
    ));
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

/// `--self-test`: mierzy minimalne rozmiary wszystkich stron i kończy 0/1.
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
    for name in [
        "Wygląd",
        "Tapeta",
        "Panel i dock",
        "Konta",
        "Sieć i dźwięk",
        "Informacje",
    ] {
        let Some(page) = stack.child_by_name(name) else {
            failures.push(format!("brak strony {name}"));
            continue;
        };
        let (min_w, nat_w, _, _) = page.measure(gtk::Orientation::Horizontal, -1);
        let (min_h, nat_h, _, _) = page.measure(gtk::Orientation::Vertical, min_w);
        println!("{name}: min={min_w}x{min_h} natural={nat_w}x{nat_h}");
        if min_w > content_width || min_h > WINDOW_HEIGHT {
            failures.push(format!(
                "{name} przekracza zawartość: {min_w}x{min_h} > {content_width}x{WINDOW_HEIGHT}"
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
