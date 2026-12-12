//! Wspólna biblioteka Trinita.
//!
//! Zawiera wszystko, co nie jest związane z byciem PID 1 ani z uruchamianiem
//! procesów: model usług, parser plików `.service` (format systemd),
//! parser TOML i graf zależności.
//!
//! Zasada: ten crate **nie może** używać `unsafe` ani uruchamiać procesów.
//! Dzięki temu da się go testować na zwykłym komputerze, bez wirtualki.

#![forbid(unsafe_code)]

pub mod compat;
pub mod graph;
pub mod unit;
