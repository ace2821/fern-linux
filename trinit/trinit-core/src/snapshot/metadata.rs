//! Serializacja metadanych migawki (`info.toml`) w obie strony.
//!
//! Plik `info.toml` leży **poza migawką**, w `@snapshots/.meta/<id>.toml`,
//! i nie podlega migawkowaniu ani rollbackowi — lista migawki da się
//! przeczytać bez montowania każdej migawki. Zapis fizyczny na dysk
//! (atomowo: tmp + rename + fsync) robi executor; biblioteka daje tylko
//! czysty tekst TOML i jego odczyt.
//!
//! Format jest nasz własny, więc parser jest ścisły: nieznane pole to błąd
//! po polsku z nazwą pola (jak w `toml_unit.rs` dla usług Fern).

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{toml_error, Bootloader, PackageChange, SnapshotError, SnapshotMeta, SnapshotReason};

/// Pola dozwolone na najwyższym poziomie `info.toml`.
const META_KEYS: &[&str] = &[
    "id",
    "created_at",
    "reason",
    "bootloader",
    "kernel",
    "size_gib",
    "subvolume_path",
    "package_changes",
];

/// Pola dozwolone w jednym wpisie `package_changes`.
const PACKAGE_CHANGE_KEYS: &[&str] = &["name", "old_version", "new_version"];

/// Pośrednia struktura serde — dokładnie pola zapisywane w `info.toml`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSnapshotMeta {
    id: String,
    created_at: String,
    reason: SnapshotReason,
    bootloader: Bootloader,
    kernel: String,
    size_gib: f64,
    subvolume_path: String,
    #[serde(default)]
    package_changes: Vec<RawPackageChange>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPackageChange {
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    old_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    new_version: Option<String>,
}

impl From<&SnapshotMeta> for RawSnapshotMeta {
    fn from(meta: &SnapshotMeta) -> Self {
        RawSnapshotMeta {
            id: meta.id.clone(),
            created_at: meta.created_at.clone(),
            reason: meta.reason,
            bootloader: meta.bootloader,
            kernel: meta.kernel.clone(),
            size_gib: meta.size_gib,
            subvolume_path: meta.subvolume_path.clone(),
            package_changes: meta
                .package_changes
                .iter()
                .map(|change| RawPackageChange {
                    name: change.name.clone(),
                    old_version: change.old_version.clone(),
                    new_version: change.new_version.clone(),
                })
                .collect(),
        }
    }
}

impl From<RawSnapshotMeta> for SnapshotMeta {
    fn from(raw: RawSnapshotMeta) -> Self {
        SnapshotMeta {
            id: raw.id,
            created_at: raw.created_at,
            reason: raw.reason,
            bootloader: raw.bootloader,
            kernel: raw.kernel,
            size_gib: raw.size_gib,
            subvolume_path: raw.subvolume_path,
            package_changes: raw
                .package_changes
                .into_iter()
                .map(|change| PackageChange {
                    name: change.name,
                    old_version: change.old_version,
                    new_version: change.new_version,
                })
                .collect(),
        }
    }
}

impl SnapshotMeta {
    /// Buduje metadane z tekstu `info.toml` i waliduje każde pole.
    pub fn from_toml_str(text: &str) -> Result<Self, SnapshotError> {
        // Najpierw nazwy pól sami — dzięki temu literówka dostaje komunikat
        // po polsku z nazwą pola, a nie angielskie „unknown field” z serde.
        validate_meta_keys(text)?;

        let raw: RawSnapshotMeta = toml::from_str(text).map_err(|error| {
            toml_error(format!("błąd składni TOML w metadanych migawki: {error}"))
        })?;
        let meta = SnapshotMeta::from(raw);
        meta.validate().map_err(|error| match error {
            SnapshotError::Invalid(message) => {
                toml_error(format!("nieprawidłowe metadane migawki: {message}"))
            }
            other => other,
        })?;
        Ok(meta)
    }

    /// Zapisuje metadane jako tekst TOML (plik `info.toml`).
    /// Najpierw waliduje — niepisanego zepsutego `info.toml` nie wypuścimy.
    pub fn to_toml_string(&self) -> Result<String, SnapshotError> {
        self.validate()?;
        let raw = RawSnapshotMeta::from(self);
        toml::to_string(&raw).map_err(|error| {
            toml_error(format!(
                "nie udało się zapisać metadanych migawki `{}` jako TOML: {error}",
                self.id
            ))
        })
    }

    /// Wczytuje metadane z pliku `info.toml` (np. `@snapshots/.meta/<id>.toml`).
    pub fn load(path: impl AsRef<Path>) -> Result<Self, SnapshotError> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path).map_err(|error| {
            SnapshotError::Io(std::io::Error::new(
                error.kind(),
                format!("nie udało się wczytać {}: {error}", path.display()),
            ))
        })?;
        SnapshotMeta::from_toml_str(&text)
    }
}

/// Sprawdza nazwy pól `info.toml` z komunikatami po polsku:
/// nieznane pole na górze oraz w `[[package_changes]]`.
fn validate_meta_keys(text: &str) -> Result<(), SnapshotError> {
    let value: toml::Value = toml::from_str(text)
        .map_err(|error| toml_error(format!("błąd składni TOML w metadanych migawki: {error}")))?;
    let table = match value.as_table() {
        Some(table) => table,
        None => {
            return Err(toml_error(
                "metadane migawki muszą być tabelą TOML z polami id, created_at, reason..."
                    .to_string(),
            ));
        }
    };

    for key in table.keys() {
        if !META_KEYS.contains(&key.as_str()) {
            return Err(toml_error(format!(
                "nieznane pole `{key}` w metadanych migawki; dozwolone pola: {}",
                META_KEYS.join(", ")
            )));
        }
    }

    if let Some(changes) = table.get("package_changes") {
        let items = match changes.as_array() {
            Some(items) => items,
            None => {
                return Err(toml_error(
                    "pole `package_changes` w metadanych migawki musi być listą \
                     ([[package_changes]]), np. jedna zmiana pod drugą"
                        .to_string(),
                ));
            }
        };
        for item in items {
            let item_table = match item.as_table() {
                Some(table) => table,
                None => {
                    return Err(toml_error(
                        "każdy wpis `package_changes` musi być tabelą \
                         (name, old_version, new_version)"
                            .to_string(),
                    ));
                }
            };
            for key in item_table.keys() {
                if !PACKAGE_CHANGE_KEYS.contains(&key.as_str()) {
                    return Err(toml_error(format!(
                        "nieznane pole `{key}` we wpisie package_changes; \
                         dozwolone pola: {}",
                        PACKAGE_CHANGE_KEYS.join(", ")
                    )));
                }
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::model::subvolume_path_for;

    fn przykladowa() -> SnapshotMeta {
        let id = "20261214-183000".to_string();
        SnapshotMeta {
            subvolume_path: subvolume_path_for(&id),
            id,
            created_at: "2026-12-14T18:30:00+01:00".to_string(),
            reason: SnapshotReason::PreUpdate,
            bootloader: Bootloader::Triboot,
            kernel: "6.12.4-1-zen".to_string(),
            size_gib: 1.5,
            package_changes: vec![
                PackageChange {
                    name: "linux-zen".to_string(),
                    old_version: Some("6.12.3-1".to_string()),
                    new_version: Some("6.12.4-1".to_string()),
                },
                PackageChange {
                    name: "nowy-pakiet".to_string(),
                    old_version: None,
                    new_version: Some("1.0-1".to_string()),
                },
                PackageChange {
                    name: "stary-pakiet".to_string(),
                    old_version: Some("2.0-1".to_string()),
                    new_version: None,
                },
            ],
        }
    }

    fn round_trip(meta: &SnapshotMeta) -> SnapshotMeta {
        let text = match meta.to_toml_string() {
            Ok(text) => text,
            Err(error) => panic!("metadane powinny się zapisać: {error}"),
        };
        match SnapshotMeta::from_toml_str(&text) {
            Ok(parsed) => parsed,
            Err(error) => panic!("zapisane metadane powinny się wczytać: {error}\n{text}"),
        }
    }

    #[test]
    fn round_trip_metadanych() {
        let meta = przykladowa();
        let parsed = round_trip(&meta);
        assert_eq!(parsed, meta);
    }

    #[test]
    fn round_trip_beztabeli_pakietow() {
        let mut meta = przykladowa();
        meta.package_changes = Vec::new();
        assert_eq!(round_trip(&meta), meta);
    }

    #[test]
    fn tekst_toml_ma_wszystkie_pola() {
        let text = match przykladowa().to_toml_string() {
            Ok(text) => text,
            Err(error) => panic!("metadane powinny się zapisać: {error}"),
        };
        for fragment in [
            "20261214-183000",
            "2026-12-14T18:30:00+01:00",
            "pre-update",
            "triboot",
            "6.12.4-1-zen",
            "@snapshots/20261214-183000",
            "linux-zen",
            "6.12.3-1",
            "6.12.4-1",
        ] {
            assert!(text.contains(fragment), "brak `{fragment}` w:\n{text}");
        }
    }

    #[test]
    fn nieznane_pole_to_blad_z_nazwa() {
        let text = "id = \"20261214-183000\"\n\
                    created_at = \"2026-12-14T18:30:00+01:00\"\n\
                    reason = \"manual\"\n\
                    bootloader = \"grub\"\n\
                    kernel = \"6.12.4-1-zen\"\n\
                    size_gib = 1.5\n\
                    subvolume_path = \"@snapshots/20261214-183000\"\n\
                    rozmiar = 12\n";
        let message = match SnapshotMeta::from_toml_str(text) {
            Ok(meta) => panic!("oczekiwano błędu, a jest: {meta:?}"),
            Err(error) => error.to_string(),
        };
        assert!(message.contains("rozmiar"), "komunikat: {message}");
    }

    #[test]
    fn zly_powod_to_blad() {
        let text = "id = \"20261214-183000\"\n\
                    created_at = \"2026-12-14T18:30:00+01:00\"\n\
                    reason = \"bo-tak\"\n\
                    bootloader = \"grub\"\n\
                    kernel = \"6.12.4-1-zen\"\n\
                    size_gib = 1.5\n\
                    subvolume_path = \"@snapshots/20261214-183000\"\n";
        assert!(SnapshotMeta::from_toml_str(text).is_err());
    }
}
