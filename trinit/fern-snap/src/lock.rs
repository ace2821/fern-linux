//! Jedna ekskluzywna blokada wszystkich operacji mutujących (recenzja K-2).
//!
//! Wyścigi, które blokada likwiduje: create/create (TOCTOU przy wyborze id
//! i cleanup przegranego usuwający migawkę zwycięzcy), create/prune
//! (wpis-widmo Triboota), dwie promocje (ostatni zapis fragmentu GRUB
//! wygrywa). Blokada jest trzymana przez cały czas życia `SnapshotLock`
//! (Drop zamyka plik, co zwalnia `flock`).
//!
//! Miejsce: `<top>/.fern-snap.lock`, gdy `--top` jest jawny (testy mają
//! katalog), inaczej `/run/fern-snap/lock`. Tryb **nieblokujący**:
//! druga operacja od razu dostaje czytelny błąd „inna operacja migawki
//! już trwa", zamiast wisieć (hook pacmana nie może czekać w nieskończoność).

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use super::{ExecError, ExecResult, GlobalOpts};

/// Domyślny plik blokady, gdy top-level nie jest wskazany jawnie.
pub const DEFAULT_LOCK_PATH: &str = "/run/fern-snap/lock";

/// Blokada migawki trzymana przez czas operacji.
#[derive(Debug)]
pub struct SnapshotLock {
    file: File,
    path: PathBuf,
}

impl SnapshotLock {
    /// Ścieżka pliku blokady, który trzyma ta blokada.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for SnapshotLock {
    fn drop(&mut self) {
        // Zamknięcie pliku zwalnia flock; jawne unlock nie zaszkodzi,
        // a błąd jest bez znaczenia przy zwalnianiu.
        let _ = self.file.unlock();
    }
}

/// Ścieżka pliku blokady dla danych opcji.
pub fn lock_path(opts: &GlobalOpts) -> PathBuf {
    match &opts.top {
        Some(top) => top.join(".fern-snap.lock"),
        None => PathBuf::from(DEFAULT_LOCK_PATH),
    }
}

/// Zakłada blokadę nieblokująco. Gdy inna operacja migawki ją trzyma,
/// zwraca czytelny błąd (etap `blokada migawki`).
pub fn acquire(opts: &GlobalOpts) -> ExecResult<SnapshotLock> {
    let path = lock_path(opts);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            ExecError::new(
                "blokada migawki",
                format!(
                    "nie udało się utworzyć katalogu {}: {error}",
                    parent.display()
                ),
            )
        })?;
    }
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|error| {
            ExecError::new(
                "blokada migawki",
                format!("nie udało się otworzyć {}: {error}", path.display()),
            )
        })?;
    match file.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            return Err(ExecError::new(
                "blokada migawki",
                format!(
                    "inna operacja migawki już trwa (blokada {} zajęta) — \
                     poczekaj, aż się zakończy",
                    path.display()
                ),
            ));
        }
        Err(std::fs::TryLockError::Error(error)) => {
            return Err(ExecError::new(
                "blokada migawki",
                format!("nie udało się założyć blokady {}: {error}", path.display()),
            ));
        }
    }
    // Ślad diagnostyczny: kto trzyma blokadę (nadpisujemy po zajęciu).
    let _ = file.set_len(0);
    let _ = writeln!(file, "pid={}", std::process::id());
    Ok(SnapshotLock { file, path })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sciezka_blokady_jawny_top() {
        let opts = GlobalOpts {
            top: Some(PathBuf::from("/mnt/top")),
            ..GlobalOpts::default()
        };
        assert_eq!(lock_path(&opts), PathBuf::from("/mnt/top/.fern-snap.lock"));
    }

    #[test]
    fn sciezka_blokady_domyslna() {
        assert_eq!(
            lock_path(&GlobalOpts::default()),
            PathBuf::from(DEFAULT_LOCK_PATH)
        );
    }
}
