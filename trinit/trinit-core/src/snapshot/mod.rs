//! Model migawki systemowej (`@`) — czysta biblioteka, bez wywołań `btrfs`.
//!
//! Ten moduł jest fundamentem (faza 0 z `docs/triboot-rekon-oracle.md`):
//! decyduje **co**, a osobne narzędzia (executor poza `trinit-core`)
//! zdecydują **jak** — wywołają `btrfs`, zapiszą pliki na ESP i tak dalej.
//! Tutaj są tylko: parser `fern.toml`, model i metadane migawki
//! (`info.toml`), polityka retencji oraz generatory tekstów wpisów
//! bootloadera (GRUB i Triboot/systemd-boot).
//!
//! Zasady wspólne z resztą `trinit-core`:
//! - komentarze i błędy po polsku, nazwy po angielsku,
//! - każdy błąd jako `Result`, żadnych panik w kodzie produkcyjnym,
//! - żadnych procesów, żadnego `unsafe` (crate ma `#![forbid(unsafe_code)]`).
//!
//! Podmoduły:
//! - `config` — `fern.toml`: ścisła sekcja `[snapshots]`, reszta ignorowana
//!   z ostrzeżeniami zwracanymi do wywołującego,
//! - `model` — dane jednej migawki i walidacja,
//! - `metadata` — serializacja `info.toml` w obie strony,
//! - `size` — jedyna definicja rozmiaru migawki (`size_gib`): parser wyjścia
//!   `btrfs subvolume show` (pole exclusive; wymaga quoty) oraz parser
//!   całkowitego rozmiaru partycji z `btrfs filesystem usage -b`,
//! - `retention` — czysta funkcja: lista migawki + kontekst → usuń/zostaw,
//! - `entries` — generatory wpisów GRUB i Triboot jako czysty tekst.

pub mod config;
pub mod entries;
pub mod metadata;
pub mod model;
pub mod retention;
pub mod size;

pub use config::{FernConfig, OnError, SnapshotConfig};
pub use entries::{grub_menuentry, triboot_entry};
pub use model::{subvolume_path_for, Bootloader, PackageChange, SnapshotMeta, SnapshotReason};
pub use retention::{
    plan_retention, RetentionAction, RetentionContext, RetentionDecision, RetentionPlan,
    RetentionReason,
};
pub use size::{parse_btrfs_subvolume_show_size_gib, parse_btrfs_usage_total_gib};

use std::fmt;

/// Błąd operacji na migawkach.
///
/// Wzorzec taki jak `UnitError`: rozróżniamy źródło problemu, a komunikaty
/// po polsku mówią, które pole lub argument jest zły.
#[derive(Debug)]
pub enum SnapshotError {
    /// Nie udało się przeczytać pliku.
    Io(std::io::Error),
    /// Błąd w pliku TOML (`fern.toml` albo `info.toml`) — komunikat po polsku.
    Toml(String),
    /// Zła wartość przekazana do modelu, polityki retencji albo generatora.
    Invalid(String),
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SnapshotError::Io(error) => write!(f, "błąd wejścia/wyjścia: {error}"),
            SnapshotError::Toml(message) => write!(f, "{message}"),
            SnapshotError::Invalid(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for SnapshotError {}

impl From<std::io::Error> for SnapshotError {
    fn from(error: std::io::Error) -> Self {
        SnapshotError::Io(error)
    }
}

/// Błąd z czytelnym komunikatem po polsku (nasz format TOML).
pub(crate) fn toml_error(message: String) -> SnapshotError {
    SnapshotError::Toml(message)
}

/// Błąd złej wartości przekazanej przez wywołującego.
pub(crate) fn invalid(message: String) -> SnapshotError {
    SnapshotError::Invalid(message)
}
