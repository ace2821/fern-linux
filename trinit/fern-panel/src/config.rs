//! Ulubione i ostatnio używane aplikacje DE Fern.
//!
//! Prosty format tekstowy (jedno id `.desktop` na linię) w
//! `~/.config/fern/` - bez dodatkowych zależności i czytelny dla człowieka.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Maksymalna liczba pozycji w liście „ostatnie".
pub const RECENT_LIMIT: usize = 8;

/// Katalog konfiguracji użytkownika: `$XDG_CONFIG_HOME/fern`
/// albo `~/.config/fern`.
pub fn config_dir() -> PathBuf {
    match std::env::var_os("XDG_CONFIG_HOME") {
        Some(base) if !base.is_empty() => PathBuf::from(base).join("fern"),
        _ => match std::env::var_os("HOME") {
            Some(home) => PathBuf::from(home).join(".config/fern"),
            None => PathBuf::from("/etc/fern"),
        },
    }
}

/// Ścieżka pliku ulubionych.
pub fn favorites_path() -> PathBuf {
    config_dir().join("menu-favorites.txt")
}

/// Ścieżka wspólnych ustawień Fern (`~/.config/fern/settings.conf`) —
/// ten sam plik czyta fern-settings (motyw, akcent, tapeta).
pub fn settings_path() -> PathBuf {
    config_dir().join("settings.conf")
}

/// Parsuje prosty format `klucz=wartość` (jak w fern-settings; pomija
/// puste linie i komentarze `#`). Ostatnia wartość klucza wygrywa.
pub fn parse_settings(text: &str) -> BTreeMap<String, String> {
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
pub fn settings_map() -> BTreeMap<String, String> {
    parse_settings(&std::fs::read_to_string(settings_path()).unwrap_or_default())
}

/// Czy motyw jest czarny, na podstawie mapy ustawień.
///
/// Wspólny klucz to `theme=white|black` (domyślnie `white`). Dla
/// zgodności wstecznej, gdy `theme` nie ma, patrzymy na stary klucz
/// `theme_dark` (`1` = czarny).
pub fn theme_black_from(map: &BTreeMap<String, String>) -> bool {
    match map.get("theme").map(String::as_str) {
        Some("black") => true,
        Some("white") => false,
        _ => map.get("theme_dark").map(String::as_str) == Some("1"),
    }
}

/// Normalizuje kolor do `#rrggbb` (albo `None`, gdy format jest zły).
pub fn normalize_hex_color(text: &str) -> Option<String> {
    let clean = text.trim().strip_prefix('#').unwrap_or(text.trim());
    if clean.len() == 6 && clean.chars().all(|ch| ch.is_ascii_hexdigit()) {
        Some(format!("#{clean}").to_lowercase())
    } else {
        None
    }
}

/// Kolor akcentu ze wspólnych ustawień; domyślnie czarny (`#000000`),
/// nigdy zielony — zielony zostaje tylko jako opcja wybrana przez
/// użytkownika w fern-settings.
pub fn accent_from(map: &BTreeMap<String, String>) -> String {
    map.get("accent")
        .and_then(|value| normalize_hex_color(value))
        .unwrap_or_else(|| "#000000".to_string())
}

/// Ścieżka pliku ostatnich.
pub fn recent_path() -> PathBuf {
    config_dir().join("menu-recent.txt")
}

/// Wczytuje listę (pusta przy braku pliku), pomija puste linie i duplikaty.
pub fn load_list(path: &Path) -> Vec<String> {
    let Ok(content) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut result: Vec<String> = Vec::new();
    for line in content.lines() {
        let line = line.trim();
        if !line.is_empty() && !result.iter().any(|item| item == line) {
            result.push(line.to_string());
        }
    }
    result
}

/// Zapisuje listę atomowo (tmp + rename) z trybem 0644.
pub fn save_list(path: &Path, items: &[String]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    let content = items.join("\n") + "\n";
    std::fs::write(&tmp, content)?;
    std::fs::rename(&tmp, path)
}

/// Dodaje/usuwa pozycję z ulubionych. Zwraca `true`, jeśli teraz jest ulubiona.
pub fn toggle_favorite(list: &mut Vec<String>, id: &str) -> bool {
    if let Some(index) = list.iter().position(|item| item == id) {
        list.remove(index);
        false
    } else {
        list.push(id.to_string());
        true
    }
}

/// Dopisuje pozycję do „ostatnie" (na początek, bez duplikatów, z limitem).
pub fn push_recent(list: &mut Vec<String>, id: &str, limit: usize) {
    list.retain(|item| item != id);
    list.insert(0, id.to_string());
    list.truncate(limit);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zapis_i_odczyt_listy() {
        let dir = std::env::temp_dir().join(format!("fern-panel-cfg-{}", std::process::id()));
        let path = dir.join("lista.txt");
        save_list(&path, &["a.desktop".to_string(), "b.desktop".to_string()]).unwrap();
        assert_eq!(load_list(&path), vec!["a.desktop", "b.desktop"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn brak_pliku_to_pusta_lista() {
        assert!(load_list(Path::new("/tmp/nie-ma-takiego-fern-panel.txt")).is_empty());
    }

    #[test]
    fn przelaczanie_ulubionych() {
        let mut list = Vec::new();
        assert!(toggle_favorite(&mut list, "a.desktop"));
        assert_eq!(list, vec!["a.desktop"]);
        assert!(!toggle_favorite(&mut list, "a.desktop"));
        assert!(list.is_empty());
    }

    #[test]
    fn motyw_domyslnie_bialy_i_fallback_theme_dark() {
        assert!(!theme_black_from(&BTreeMap::new()));
        let czarna = parse_settings("theme=black\ntheme_dark=0\n");
        assert!(theme_black_from(&czarna));
        let stara = parse_settings("theme_dark=1\n");
        assert!(theme_black_from(&stara));
        let biala = parse_settings("theme=white\ntheme_dark=1\n");
        assert!(!theme_black_from(&biala));
    }

    #[test]
    fn akcent_domyslnie_czarny_nigdy_zielony_z_niczego() {
        assert_eq!(accent_from(&BTreeMap::new()), "#000000");
        assert_eq!(accent_from(&parse_settings("accent=zielony\n")), "#000000");
        assert_eq!(accent_from(&parse_settings("accent=#56B870\n")), "#56b870");
    }

    #[test]
    fn ostatnie_bez_duplikatow_z_limitem() {
        let mut list = Vec::new();
        for id in ["a", "b", "c", "a", "d"] {
            push_recent(&mut list, id, 3);
        }
        assert_eq!(list, vec!["d", "a", "c"]);
    }
}
