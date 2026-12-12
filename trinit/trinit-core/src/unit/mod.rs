//! Model plików jednostek.
//!
//! - `ini` — parser struktury plików `.service` (format systemd),
//! - `service` — zamiana sekcji na model usługi,
//! - `toml_unit` — nasz własny format TOML dla usług Fern Linux.

pub mod conditions;
pub mod ini;
pub mod service;
pub mod toml_unit;

use std::fmt;
use std::path::{Path, PathBuf};

/// Błąd wczytywania usługi z dowolnego formatu.
///
/// Rozróżniamy trzy źródła, bo użytkownik chce wiedzieć, czy problem jest
/// w pliku (składnia), w dostępie do dysku, czy w naszym formacie TOML.
#[derive(Debug)]
pub enum UnitError {
    /// Nie udało się przeczytać pliku.
    Io(std::io::Error),
    /// Błąd w pliku `.service` (składnia INI) albo w jego odczycie.
    Ini(ini::LoadError),
    /// Błąd w naszym pliku TOML — komunikat po polsku, gotowy do pokazania.
    Toml(String),
}

impl fmt::Display for UnitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UnitError::Io(error) => write!(f, "błąd wejścia/wyjścia: {error}"),
            UnitError::Ini(error) => write!(f, "{error}"),
            UnitError::Toml(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for UnitError {}

impl From<std::io::Error> for UnitError {
    fn from(error: std::io::Error) -> Self {
        UnitError::Io(error)
    }
}

impl From<ini::LoadError> for UnitError {
    fn from(error: ini::LoadError) -> Self {
        UnitError::Ini(error)
    }
}

/// Wczytuje wszystkie usługi z katalogu (rekurencyjnie): `.service` i `.toml`.
///
/// Ścieżki są sortowane, żeby wynik był powtarzalny. Używane przez menedżer
/// i przez narzędzia diagnostyczne.
pub fn load_units_in_dir(dir: &Path) -> Result<Vec<service::Unit>, UnitError> {
    let mut paths = Vec::new();
    collect_unit_paths(dir, &mut paths)?;
    paths.sort();

    let mut units = Vec::with_capacity(paths.len());
    for path in paths {
        units.push(service::Unit::load_any(&path)?);
    }
    Ok(units)
}

/// Rekurencyjnie zbiera ścieżki plików usług.
fn collect_unit_paths(dir: &Path, paths: &mut Vec<PathBuf>) -> Result<(), UnitError> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            collect_unit_paths(&path, paths)?;
        } else if matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("service") | Some("toml")
        ) {
            paths.push(path);
        }
    }
    Ok(())
}

impl From<ini::IniError> for UnitError {
    fn from(error: ini::IniError) -> Self {
        UnitError::Ini(ini::LoadError::Ini(error))
    }
}
