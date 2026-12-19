//! Ulubione i ostatnio używane aplikacje DE Fern.
//!
//! Prosty format tekstowy (jedno id `.desktop` na linię) w
//! `~/.config/fern/` - bez dodatkowych zależności i czytelny dla człowieka.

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
    fn ostatnie_bez_duplikatow_z_limitem() {
        let mut list = Vec::new();
        for id in ["a", "b", "c", "a", "d"] {
            push_recent(&mut list, id, 3);
        }
        assert_eq!(list, vec!["d", "a", "c"]);
    }
}
