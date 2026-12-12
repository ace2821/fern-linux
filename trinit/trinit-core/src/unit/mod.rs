//! Model plików jednostek.
//!
//! Na razie jest tu tylko parser struktury (format INI). W etapie 2 dojdzie
//! `service.rs`, które zamieni sekcje na konkretne pola (`ExecStart`,
//! `Restart`, `After`...), a w etapie 3 — wczytywanie własnego formatu TOML.

pub mod ini;
pub mod service;
