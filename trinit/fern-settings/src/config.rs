//! Konfiguracja użytkownika BlinkWC: prosty plik `klucz=wartość`.
//!
//! Ścieżka: `$XDG_CONFIG_HOME/fern/settings.conf` albo
//! `~/.config/fern/settings.conf`. Format czytelny dla człowieka, bez
//! dodatkowych zależności.

use std::collections::BTreeMap;
use std::path::PathBuf;

/// Katalog konfiguracji użytkownika.
pub fn config_dir() -> PathBuf {
    match std::env::var_os("XDG_CONFIG_HOME") {
        Some(base) if !base.is_empty() => PathBuf::from(base).join("fern"),
        _ => match std::env::var_os("HOME") {
            Some(home) => PathBuf::from(home).join(".config/fern"),
            None => PathBuf::from("/etc/fern"),
        },
    }
}

/// Ścieżka pliku ustawień.
pub fn path() -> PathBuf {
    config_dir().join("settings.conf")
}

/// Parsuje `klucz=wartość` (pomija puste linie i komentarze `#`).
pub fn parse(text: &str) -> BTreeMap<String, String> {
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

/// Serializuje mapę do stabilnego, posortowanego tekstu.
pub fn serialize(map: &BTreeMap<String, String>) -> String {
    let mut text = String::from("# Ustawienia BlinkWC (fern-settings)\n");
    for (key, value) in map {
        text.push_str(&format!("{key}={value}\n"));
    }
    text
}

/// Wczytuje całą konfigurację (pusta, gdy pliku nie ma).
pub fn load() -> BTreeMap<String, String> {
    parse(&std::fs::read_to_string(path()).unwrap_or_default())
}

/// Zapisuje całą konfigurację atomowo.
pub fn save(map: &BTreeMap<String, String>) -> std::io::Result<()> {
    let path = path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    std::fs::write(&tmp, serialize(map))?;
    std::fs::rename(&tmp, &path)
}

/// Wartość klucza albo `None`.
pub fn get(key: &str) -> Option<String> {
    load().remove(key)
}

/// Ustawia jeden klucz (zapisuje od razu).
pub fn set(key: &str, value: &str) {
    let mut map = load();
    map.insert(key.to_string(), value.to_string());
    let _ = save(&map);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsuje_klucze_i_pomija_komentarze() {
        let map = parse("# komentarz\naccent=#56b870\n\npanel_height = 40\nzle\n");
        assert_eq!(map.get("accent").unwrap(), "#56b870");
        assert_eq!(map.get("panel_height").unwrap(), "40");
        assert_eq!(map.len(), 2);
    }

    #[test]
    fn serializacja_posortowana_i_odwracalna() {
        let mut map = BTreeMap::new();
        map.insert("z".to_string(), "1".to_string());
        map.insert("a".to_string(), "2".to_string());
        let text = serialize(&map);
        assert!(text.starts_with("# Ustawienia"));
        assert!(text.find("a=2").unwrap() < text.find("z=1").unwrap());
        assert_eq!(parse(&text), map);
    }

    #[test]
    fn ostatnia_wartosc_wygrywa() {
        let map = parse("a=1\na=2\n");
        assert_eq!(map.get("a").unwrap(), "2");
    }
}
