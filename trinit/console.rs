//! Kolory tylko dla konsoli. Pliki, potoki i narzędzia pomiarowe dostają zwykły tekst.
use std::borrow::Cow;
use std::io::IsTerminal;

pub fn status<'a>(text: &'a str, output: &impl IsTerminal) -> Cow<'a, str> {
    if !output.is_terminal()
        || std::env::var_os("NO_COLOR").is_some()
        || std::env::var("TERM").as_deref() == Ok("dumb")
    {
        return Cow::Borrowed(text);
    }
    paint(text)
}

fn paint(text: &str) -> Cow<'_, str> {
    let Some((tag, body)) = text.strip_prefix('[').and_then(|s| s.split_once(']')) else {
        return Cow::Borrowed(text);
    };
    let color = match tag.trim() {
        "OK" | "READY" | "DONE" => 32,
        "FAIL" => 31,
        "WARN" | "RESTART" => 33,
        "START" | "RELOAD" => 36,
        "STOP" | "STOPPED" => 35,
        "SKIP" | "REAP" => 90,
        _ => return Cow::Borrowed(text),
    };
    Cow::Owned(format!("[\x1b[1;{color}m{tag}\x1b[0m]{body}"))
}

#[test]
fn status_resetuje_kolor_przed_trescia() {
    assert_eq!(paint("[  OK  ] test"), "[\x1b[1;32m  OK  \x1b[0m] test");
    assert!(paint("[ FAIL ] usługa").as_bytes().contains(&27));
    assert_eq!(paint("bez etykiety"), "bez etykiety");
}
