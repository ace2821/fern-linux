//! Parser plików `.desktop` i lista aplikacji do menu DE Fern.
//!
//! Świadomie nie używamy GIO do uruchamiania: Exec jest dzielony własnym
//! tokenizerem (testowalnym), a proces startuje bez powłoki. Dzięki temu
//! zachowanie jest przewidywalne i takie samo jak w usługach Trinita.

use std::collections::BTreeMap;
use std::path::PathBuf;

/// Wpis aplikacji z pliku `.desktop`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopEntry {
    /// Nazwa pliku, np. `firefox.desktop` (stabilny identyfikator).
    pub id: String,
    pub name: String,
    pub comment: String,
    pub exec: String,
    pub icon: String,
    pub categories: Vec<String>,
    pub terminal: bool,
}

/// Kategorie menu w kolejności wyświetlania.
pub const CATEGORIES: [&str; 8] = [
    "Wszystkie",
    "Ulubione",
    "Internet",
    "Multimedia",
    "Biuro",
    "Gry",
    "Grafika",
    "System",
];

/// Parsuje zawartość pliku `.desktop`.
///
/// Zwraca `None` dla wpisów, które nie są aplikacjami, są ukryte
/// (`Hidden`/`NoDisplay`) albo nie mają nazwy lub `Exec`.
pub fn parse_desktop(content: &str, id: &str) -> Option<DesktopEntry> {
    let mut in_section = false;
    let mut entry = DesktopEntry {
        id: id.to_string(),
        name: String::new(),
        comment: String::new(),
        exec: String::new(),
        icon: String::new(),
        categories: Vec::new(),
        terminal: false,
    };
    let mut type_ok = false;
    let mut hidden = false;
    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_section = line == "[Desktop Entry]";
            continue;
        }
        if !in_section {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "Type" => type_ok = value == "Application",
            "Name" => entry.name = value.to_string(),
            "Comment" => entry.comment = value.to_string(),
            "Exec" => entry.exec = value.to_string(),
            "Icon" => entry.icon = value.to_string(),
            "Categories" => {
                entry.categories = value
                    .split(';')
                    .filter(|part| !part.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            "Terminal" => entry.terminal = value.eq_ignore_ascii_case("true"),
            "Hidden" | "NoDisplay" => hidden = hidden || value.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }
    if !type_ok || hidden || entry.name.trim().is_empty() || entry.exec.trim().is_empty() {
        return None;
    }
    Some(entry)
}

/// Skanuje katalogi `.desktop` w kolejności XDG (dla tego samego id
/// wygrywa pierwszy katalog). Zwraca listę posortowaną po nazwie.
pub fn scan_applications(dirs: &[PathBuf]) -> Vec<DesktopEntry> {
    let mut by_id: BTreeMap<String, DesktopEntry> = BTreeMap::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for item in entries.flatten() {
            let path = item.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("desktop") {
                continue;
            }
            let Some(id) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if by_id.contains_key(id) {
                continue;
            }
            let Ok(content) = std::fs::read_to_string(&path) else {
                continue;
            };
            if let Some(entry) = parse_desktop(&content, id) {
                by_id.insert(id.to_string(), entry);
            }
        }
    }
    let mut apps: Vec<DesktopEntry> = by_id.into_values().collect();
    apps.sort_by_key(|entry| entry.name.to_lowercase());
    apps
}

/// Domyślne katalogi aplikacji (użytkownik, potem system) wg XDG.
pub fn application_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".local/share/applications"));
    }
    dirs.push(PathBuf::from("/usr/local/share/applications"));
    dirs.push(PathBuf::from("/usr/share/applications"));
    dirs
}

/// Dzieli linię `Exec` na argv: spacje, cudzysłowy `"`/`'`,
/// ucieczka backslashem w cudzysłowie podwójnym.
pub fn parse_exec(exec: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for ch in exec.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        match ch {
            '\\' if quote == Some('"') => escaped = true,
            '"' | '\'' if quote == Some(ch) => quote = None,
            '"' | '\'' if quote.is_none() => quote = Some(ch),
            ch if ch.is_whitespace() && quote.is_none() => {
                if !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                }
            }
            ch => current.push(ch),
        }
    }
    if !current.is_empty() {
        args.push(current);
    }
    args
}

/// Usuwa pola `%f %F %u %U %d %D %n %N %i %c %k %v %m` z argv
/// (także doklejone do argumentu, np. `--file=%f`).
pub fn strip_field_codes(argv: &[String]) -> Vec<String> {
    let mut result = Vec::new();
    for arg in argv {
        let mut cleaned = String::new();
        let mut chars = arg.chars();
        while let Some(ch) = chars.next() {
            if ch == '%' {
                if let Some(next) = chars.next() {
                    if next == '%' {
                        cleaned.push('%');
                    }
                }
            } else {
                cleaned.push(ch);
            }
        }
        if !cleaned.is_empty() {
            result.push(cleaned);
        }
    }
    result
}

/// Główna kategoria aplikacji (jedna z `CATEGORIES` albo „System").
pub fn main_category(entry: &DesktopEntry) -> &'static str {
    let has = |names: &[&str]| {
        entry
            .categories
            .iter()
            .any(|cat| names.contains(&cat.as_str()))
    };
    if has(&["Network", "WebBrowser", "Internet", "Email", "Chat"]) {
        "Internet"
    } else if has(&["AudioVideo", "Audio", "Video", "Player"]) {
        "Multimedia"
    } else if has(&["Office", "Spreadsheet", "WordProcessor"]) {
        "Biuro"
    } else if has(&["Game"]) {
        "Gry"
    } else if has(&["Graphics"]) {
        "Grafika"
    } else {
        "System"
    }
}

/// Czy aplikacja pasuje do wyszukiwania i kategorii (bez stanu „Ulubione",
/// które zależy od konfiguracji użytkownika).
pub fn matches(entry: &DesktopEntry, query: &str, category: &str) -> bool {
    let query = query.trim().to_lowercase();
    if !query.is_empty() {
        let haystack = format!("{} {}", entry.name, entry.comment).to_lowercase();
        if !haystack.contains(&query) {
            return false;
        }
    }
    match category {
        "Wszystkie" | "Ulubione" => true,
        other => main_category(entry) == other,
    }
}

/// Uruchamia aplikację: bez powłoki, pakiety terminalowe przez Alacritty.
pub fn launch(entry: &DesktopEntry) -> std::io::Result<()> {
    let argv = strip_field_codes(&parse_exec(&entry.exec));
    let Some((program, rest)) = argv.split_first() else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "puste Exec",
        ));
    };
    let mut command = if entry.terminal {
        let mut command = std::process::Command::new("alacritty");
        command.arg("-e").arg(program).args(rest);
        command
    } else {
        let mut command = std::process::Command::new(program);
        command.args(rest);
        command
    };
    command.spawn().map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(content: &str) -> Option<DesktopEntry> {
        parse_desktop(content, "test.desktop")
    }

    #[test]
    fn parsuje_podstawowy_wpis() {
        let result = entry(
            "[Desktop Entry]\nType=Application\nName=Test\nExec=test --flag %u\n\
             Comment=Opis\nIcon=test-icon\nCategories=Network;WebBrowser;\nTerminal=false\n",
        )
        .unwrap();
        assert_eq!(result.name, "Test");
        assert_eq!(result.exec, "test --flag %u");
        assert_eq!(result.categories, vec!["Network", "WebBrowser"]);
        assert_eq!(main_category(&result), "Internet");
    }

    #[test]
    fn pomija_ukryte_i_tylko_linki() {
        assert!(entry("[Desktop Entry]\nType=Link\nName=X\nURL=https://x\n").is_none());
        assert!(
            entry("[Desktop Entry]\nType=Application\nName=X\nExec=x\nHidden=true\n").is_none()
        );
        assert!(
            entry("[Desktop Entry]\nType=Application\nName=X\nExec=x\nNoDisplay=true\n").is_none()
        );
        assert!(entry("[Desktop Entry]\nType=Application\nName=X\n").is_none());
        assert!(entry("[Desktop Entry]\nType=Application\nExec=x\n").is_none());
    }

    #[test]
    fn sekcje_inne_niz_desktop_entry_sa_ignorowane() {
        let result = entry(
            "[Desktop Action new-window]\nName=Nowe okno\nExec=zle\n\
             [Desktop Entry]\nType=Application\nName=Dobra\nExec=dobra\n",
        )
        .unwrap();
        assert_eq!(result.name, "Dobra");
        assert_eq!(result.exec, "dobra");
    }

    #[test]
    fn exec_dzieli_argumenty_z_cudzyslowami() {
        assert_eq!(
            parse_exec("app --name \"dwa słowa\" 'jeden arg'"),
            vec!["app", "--name", "dwa słowa", "jeden arg"]
        );
        assert_eq!(parse_exec("app \"a\\\"b\""), vec!["app", "a\"b"]);
        assert_eq!(parse_exec("  app   x  "), vec!["app", "x"]);
    }

    #[test]
    fn pola_procentowe_sa_usuwane() {
        let argv = vec![
            "app".to_string(),
            "%u".to_string(),
            "--file=%f".to_string(),
            "100%%".to_string(),
        ];
        assert_eq!(strip_field_codes(&argv), vec!["app", "--file=", "100%"]);
    }

    #[test]
    fn filtrowanie_po_zapytaniu_i_kategorii() {
        let app = entry(
            "[Desktop Entry]\nType=Application\nName=Przeglądarka\nExec=browser\n\
             Comment=Internet\nCategories=Network;\n",
        )
        .unwrap();
        assert!(matches(&app, "", "Wszystkie"));
        assert!(matches(&app, "przegl", "Wszystkie"));
        assert!(matches(&app, "", "Internet"));
        assert!(!matches(&app, "", "Gry"));
        assert!(!matches(&app, "terminal", "Wszystkie"));
    }

    #[test]
    fn kategorie_maja_stabilna_kolejnosc() {
        assert_eq!(CATEGORIES[0], "Wszystkie");
        assert!(CATEGORIES.contains(&"Ulubione"));
    }
}
