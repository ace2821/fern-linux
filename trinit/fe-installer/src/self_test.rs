//! Tryb `--self-test` instalatora FE.
//!
//! Po zbudowaniu okna przechodzi każdy ekran kreatora, przepuszcza pętlę
//! GTK (żeby animacje się skończyły), mierzy alokacje kluczowych widgetów
//! (logo, sidebar, stack, pasek nawigacji) i sprawdza całe drzewo widgetów
//! pod kątem wyjścia poza granice okna. Rozmiary docelowe: 1280×800
//! i 1024×600 (wymagane wg specyfikacji) oraz 800×600 (tryb wąski,
//! sidebar zwinięty). Gdy kompozytor wymusza inny rozmiar okna (Cage
//! działa pełnoekranowo), brakujący rozmiar jest SYMULOWANY przez ręczną
//! alokację korzenia (`GtkWidget::allocate`) i raport mówi to wprost.
//!
//! Kod wyjścia: 0 = brak przekroczeń, 1 = przepełnienie, 2 = brak
//! zmapowanego okna (brak środowiska graficznego/kompozytora).

use gtk4::prelude::*;
use gtk4::{glib, ApplicationWindow, Label, Widget};
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::{AppState, PAGES};

/// Rozmiary testowane na każdym ekranie: (szerokość, wysokość, opis).
const SIZES: [(i32, i32, &str); 3] = [
    (1280, 800, "wymagany"),
    (1024, 600, "wymagany"),
    (800, 600, "dodatkowy (sidebar zwinięty)"),
];

/// Tolerancja zaokrągleń alokacji (px).
const TOLERANCE: f32 = 1.0;

/// Maks. liczba raportowanych przekroczeń na jeden ekran/rozmiar.
const MAX_FAILURES: usize = 10;

/// Uruchamia self-test w już zbudowanym oknie i zwraca kod wyjścia.
/// Wywoływane z callbacku pętli GTK, więc samodzielnie iteruje kontekst
/// główny (bez interakcji użytkownika).
pub fn run(state: &Rc<AppState>, window: &ApplicationWindow, hold_seconds: u64) -> i32 {
    let ctx = glib::MainContext::default();
    println!(
        "=== FE Installer self-test (wersja {}) ===",
        env!("CARGO_PKG_VERSION")
    );

    // Czekamy na zmapowanie okna i pierwszą alokację.
    pump(&ctx, Duration::from_millis(900));
    let real_w = window.width();
    let real_h = window.height();
    println!("[self-test] okno rzeczywiste: {real_w}x{real_h}");
    let (wmin, wnat, _, _) = window.measure(gtk4::Orientation::Horizontal, -1);
    let (hmin, hnat, _, _) = window.measure(gtk4::Orientation::Vertical, -1);
    println!("[self-test] okno measure: min={wmin}x{hmin} natural={wnat}x{hnat}");
    if let Some(root) = window.child() {
        let (rmin, rnat, _, _) = root.measure(gtk4::Orientation::Horizontal, -1);
        println!("[self-test] korzeń measure: min={rmin} natural={rnat}");
    }
    if let Some(display) = gtk4::gdk::Display::default() {
        use gtk4::gdk::prelude::*;
        let monitors = display.monitors();
        let count = monitors.n_items();
        println!("[self-test] monitory: {count}");
        for index in 0..count {
            if let Some(monitor) = monitors
                .item(index)
                .and_then(|object| object.downcast::<gtk4::gdk::Monitor>().ok())
            {
                let geometry = monitor.geometry();
                println!(
                    "[self-test]   monitor {index}: {}x{}@({},{}) skala {}",
                    geometry.width(),
                    geometry.height(),
                    geometry.x(),
                    geometry.y(),
                    monitor.scale_factor()
                );
            }
        }
    }
    if real_w <= 0 || real_h <= 0 {
        println!("[self-test] BŁĄD: okno nie zostało zmapowane/alokowane");
        return 2;
    }

    let mut failures = 0usize;
    let mut measurements = 0usize;

    for (target_w, target_h, kind) in SIZES {
        let exact = real_w == target_w && real_h == target_h;
        println!(
            "\n[self-test] === rozmiar {target_w}x{target_h} ({kind}; {}) ===",
            if exact {
                "rzeczywisty rozmiar okna"
            } else {
                "symulowany alokacją korzenia"
            }
        );
        let mut size_failures = 0usize;
        for (page, page_name) in PAGES.iter().enumerate() {
            state.go_to(page);
            // Animacje: stack 350 ms, revealer 500 ms, timeouty sondowania.
            pump(&ctx, Duration::from_millis(650));
            // Wymuszamy układ dla DOCELOWEJ szerokości (poll i tak ustawia
            // układ dla rzeczywistej szerokości okna, więc robimy to tuż
            // przed pomiarem).
            state.apply_layout_for_width(target_w);
            let simulated = if exact {
                false
            } else {
                match window.child() {
                    Some(root) => {
                        root.allocate(target_w, target_h, -1, None);
                        true
                    }
                    None => false,
                }
            };
            let report = measure(state, window, target_w, target_h);
            measurements += 1;
            let status = if report.failures.is_empty() {
                "OK"
            } else {
                "BŁĄD"
            };
            println!(
                "[self-test] page={page_name:<8} {target_w}x{target_h} {status:<5}{}",
                if simulated { " (symulowany)" } else { "" }
            );
            for line in &report.keys {
                println!("             {line}");
            }
            for line in report.failures.iter().take(MAX_FAILURES) {
                println!("             PRZEKRACZA: {line}");
            }
            if report.failures.len() > MAX_FAILURES {
                println!(
                    "             … i {} więcej przekroczeń",
                    report.failures.len() - MAX_FAILURES
                );
            }
            size_failures += report.failures.len();
            if simulated {
                // Przywróć rzeczywisty układ okna przed następną stroną.
                pump(&ctx, Duration::from_millis(80));
            }
        }
        failures += size_failures;
        println!(
            "[self-test] --- rozmiar {target_w}x{target_h}: {} przekroczeń ---",
            size_failures
        );
    }

    println!(
        "\n[self-test] WYNIK: {measurements} pomiarów ekranów, {failures} przekroczeń granic okna"
    );

    if hold_seconds > 0 {
        // Ekran powitalny na rzeczywistym rozmiarze okna: miejsce na zrzut
        // ekranu przez monitor QEMU (screendump).
        state.go_to(0);
        pump(&ctx, Duration::from_millis(650));
        state.apply_layout_for_width(real_w);
        println!("[self-test] HOLD: okno zostaje na ekranie {hold_seconds}s (zrzut)");
        pump(&ctx, Duration::from_secs(hold_seconds));
    }

    if failures == 0 {
        0
    } else {
        1
    }
}

/// Przepuszcza pętlę GTK przez podany czas (iteracje kontekstu głównego).
fn pump(ctx: &glib::MainContext, duration: Duration) {
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
        while ctx.pending() {
            ctx.iteration(false);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Wynik pomiaru jednego ekranu: linie kluczowych widgetów i przekroczenia.
struct MeasureReport {
    keys: Vec<String>,
    failures: Vec<String>,
}

/// Mierzy kluczowe widgety i całe widoczne drzewo względem docelowego
/// prostokąta `target_w`×`target_h` (współrzędne okna).
fn measure(
    state: &Rc<AppState>,
    window: &ApplicationWindow,
    target_w: i32,
    target_h: i32,
) -> MeasureReport {
    let mut keys = Vec::new();
    let mut failures = Vec::new();

    let key_widgets: [(&str, Option<Widget>); 8] = [
        (
            "logo powitalne",
            state
                .welcome_logo
                .borrow()
                .clone()
                .map(|widget| widget.upcast::<Widget>()),
        ),
        (
            "logo sidebar",
            state
                .sidebar_logo
                .borrow()
                .clone()
                .map(|widget| widget.upcast::<Widget>()),
        ),
        (
            "sidebar",
            state
                .sidebar
                .borrow()
                .clone()
                .map(|widget| widget.upcast::<Widget>()),
        ),
        (
            "stack_scroll",
            state
                .stack_scroll
                .borrow()
                .clone()
                .map(|widget| widget.upcast::<Widget>()),
        ),
        (
            "stack",
            state
                .stack
                .borrow()
                .clone()
                .map(|widget| widget.upcast::<Widget>()),
        ),
        (
            "pasek nawigacji",
            state
                .nav
                .borrow()
                .clone()
                .map(|widget| widget.upcast::<Widget>()),
        ),
        (
            "pasek postępu",
            state
                .progress
                .borrow()
                .clone()
                .map(|widget| widget.upcast::<Widget>()),
        ),
        (
            "kolumna główna",
            state
                .main_box
                .borrow()
                .clone()
                .map(|widget| widget.upcast::<Widget>()),
        ),
    ];

    for (name, widget) in key_widgets {
        let Some(widget) = widget else {
            keys.push(format!("{name}: brak w stanie"));
            continue;
        };
        if !widget.is_mapped() {
            keys.push(format!("{name}: ukryty/niezmapowany"));
            continue;
        }
        match widget.compute_bounds(window) {
            Some(rect) => {
                keys.push(format!(
                    "{name}: {}x{}@({}, {})",
                    rect.width().round(),
                    rect.height().round(),
                    rect.x().round(),
                    rect.y().round()
                ));
                // Treść wewnątrz GtkScrolledWindow może być wyższa niż
                // viewport (to jest przewijanie, nie przepełnienie).
                let ignore_vertical = has_scrolled_ancestor(&widget);
                if let Some(line) = overflow_line(
                    &widget,
                    &rect,
                    target_w as f32,
                    target_h as f32,
                    ignore_vertical,
                ) {
                    failures.push(line);
                }
            }
            None => keys.push(format!("{name}: brak alokacji")),
        }
    }

    // Diagnostyka: minimalna szerokość stosu (to ona wypycha treść poza
    // viewport, gdy strony raportują więcej niż szerokość kolumny).
    if let Some(stack) = state.stack.borrow().clone() {
        let (min_w, nat_w, _, _) = stack.measure(gtk4::Orientation::Horizontal, -1);
        let page = stack.visible_child_name().unwrap_or_default();
        keys.push(format!(
            "stack min width: {min_w} (naturalna {nat_w}, strona {page})"
        ));
    }

    // Spójność trybu wąskiego: <900 px chowa sidebar i pokazuje górny pasek.
    let narrow = target_w < 900;
    let sidebar_visible = state
        .sidebar
        .borrow()
        .as_ref()
        .map(WidgetExt::is_mapped)
        .unwrap_or(false);
    let narrow_bar_visible = state
        .narrow_bar
        .borrow()
        .as_ref()
        .map(WidgetExt::is_mapped)
        .unwrap_or(false);
    if narrow && sidebar_visible {
        failures.push(format!(
            "sidebar widoczny przy szerokości {target_w} px (tryb wąski wymaga schowania)"
        ));
    }
    if !narrow && !sidebar_visible {
        failures.push(format!(
            "sidebar ukryty przy szerokości {target_w} px (powinien być widoczny)"
        ));
    }
    if narrow != narrow_bar_visible {
        failures.push(format!(
            "górny pasek trybu wąskiego: widoczny={narrow_bar_visible}, oczekiwane={narrow}"
        ));
    }

    // Całe widoczne drzewo treści (korzeń okna; samo okno to kontener
    // zewnętrzny, więc w symulacji mniejszego rozmiaru nie liczy się jako
    // przekroczenie): poziomo zawsze, pionowo poza przewijanymi obszarami
    // (treść wyższa niż viewport ma się przewijać, nie „wystawać”).
    if let Some(root) = window.child() {
        walk(
            &root,
            window,
            target_w as f32,
            target_h as f32,
            false,
            &mut failures,
        );
    }

    MeasureReport { keys, failures }
}

/// Rekurencyjne sprawdzenie widocznego drzewa widgetów.
fn walk(
    widget: &Widget,
    window: &ApplicationWindow,
    target_w: f32,
    target_h: f32,
    inside_scrolled: bool,
    failures: &mut Vec<String>,
) {
    // Tylko zmapowane widgety: GtkStack trzyma strony niewidoczne jako
    // „visible”, ale niezmapowane (inaczej mierzylibyśmy nieaktywne
    // ekrany z nieaktualną alokacją).
    if !widget.is_mapped() {
        return;
    }
    if let Some(rect) = widget.compute_bounds(window) {
        if let Some(line) = overflow_line(widget, &rect, target_w, target_h, inside_scrolled) {
            failures.push(line);
        }
    }
    // Dzieci GtkScrolledWindow mogą być wyższe niż viewport (przewijanie),
    // więc dla nich pomijamy kontrolę pionową (poziomą dalej sprawdzamy).
    let child_inside = inside_scrolled || widget.is::<gtk4::ScrolledWindow>();
    let mut child = widget.first_child();
    while let Some(current) = child {
        walk(&current, window, target_w, target_h, child_inside, failures);
        child = current.next_sibling();
    }
}

/// Czy widget jest (w dowolnej głębokości) dzieckiem GtkScrolledWindow.
fn has_scrolled_ancestor(widget: &Widget) -> bool {
    let mut parent = widget.parent();
    while let Some(current) = parent {
        if current.is::<gtk4::ScrolledWindow>() {
            return true;
        }
        parent = current.parent();
    }
    false
}

/// Opis przekroczenia granic okna przez widget albo `None`, gdy mieści się
/// w prostokącie `target_w`×`target_h` (z tolerancją zaokrągleń).
fn overflow_line(
    widget: &Widget,
    rect: &gtk4::graphene::Rect,
    target_w: f32,
    target_h: f32,
    ignore_vertical: bool,
) -> Option<String> {
    let (x, y, w, h) = (rect.x(), rect.y(), rect.width(), rect.height());
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let over_x = x < -TOLERANCE || x + w > target_w + TOLERANCE;
    let over_y = !ignore_vertical && (y < -TOLERANCE || y + h > target_h + TOLERANCE);
    if !over_x && !over_y {
        return None;
    }
    Some(format!(
        "{} [{:.0},{:.0} {:.0}x{:.0}] poza {:.0}x{:.0}",
        widget_name(widget),
        x,
        y,
        w,
        h,
        target_w,
        target_h
    ))
}

/// Czytelna nazwa widgetu do raportu: typ CSS + początek tekstu etykiety.
fn widget_name(widget: &Widget) -> String {
    let css = widget.css_name();
    if let Some(label) = widget.downcast_ref::<Label>() {
        let text = label.text();
        let text: String = text.chars().take(28).collect();
        let text = text.replace('\n', " ");
        if !text.is_empty() {
            return format!("{css} „{text}”");
        }
    }
    format!("{css} ({})", widget.type_().name())
}
