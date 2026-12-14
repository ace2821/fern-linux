//! Wspólna biblioteka Trinita.
//!
//! Zawiera wszystko, co nie jest związane z byciem PID 1 ani z uruchamianiem
//! procesów: model usług, parser plików `.service` (format systemd),
//! parser TOML, graf zależności oraz model migawki (`snapshot` — parser
//! `fern.toml`, metadane migawki, polityka retencji i generatory wpisów
//! bootloadera jako czysty tekst; bez wywołań `btrfs`).
//!
//! Zasada: ten crate **nie może** używać `unsafe` ani uruchamiać procesów.
//! Dzięki temu da się go testować na zwykłym komputerze, bez wirtualki.

#![forbid(unsafe_code)]

pub mod compat;
pub mod graph;
pub mod snapshot;
pub mod unit;
