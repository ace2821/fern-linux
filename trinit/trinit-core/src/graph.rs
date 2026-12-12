//! Graf zależności i plan startu.
//!
//! Menedżer nie uruchamia usług „po kolei z pliku”. Najpierw buduje graf,
//! a potem startuje **falami**: wszystko w jednej fali leci równolegle.
//! Dzięki temu czas startu to najdłuższa ścieżka zależności, a nie suma
//! czasów wszystkich usług (tak robi dinit, systemd i każdy sensowny init).
//!
//! ## Co tworzy kolejność, a co nie
//!
//! To najczęstsze miejsce pomyłek, więc wprost:
//!
//! - `After=` / `Before=` → **kolejność**. `After=x` znaczy „x musi
//!   wystartować wcześniej”.
//! - `Requires=` → **twarda zależność**, ale **nie kolejność**. Usługa
//!   może startować równolegle; jeśli tamta padnie, ta też jest zatrzymana.
//! - `Wants=` → miękka zależność, też bez kolejności.
//! - `WantedBy=` → nie tworzy kolejności. Mówi tylko, który target
//!   „włącza” usługę (używane przy wyborze usług do startu).
//!
//! Takie same zasady ma systemd. Plik `NetworkManager.service` ma
//! `After=dbus.service`, więc kolejność i tak jest — ale to zasługa
//! `After`, nie `Requires`.
//!
//! ## Brakujące nazwy
//!
//! W 0.1 czytamy tylko `.service`. Pliki odwołują się też do `.socket`,
//! `.target`, `.mount`, których nie ma w grafie. Takie nazwy trafiają do
//! `missing` — nie blokują startu i nie są błędem.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::unit::service::Unit;

/// Gotowy plan startu: fale usług do uruchomienia po kolei.
///
/// W obrębie jednej fali kolejność nie ma znaczenia — można startować
/// równolegle. Fale są posortowane alfabetycznie, żeby boot był powtarzalny.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Plan {
    /// Fala 0, 1, 2... — każda to lista nazw usług.
    pub waves: Vec<Vec<String>>,
    /// Nazwy, do których odwołują się pliki, ale których nie mamy.
    /// Posortowane i bez duplikatów.
    pub missing: Vec<String>,
    /// Problemy, które nie blokują startu (np. zduplikowana nazwa usługi).
    pub warnings: Vec<String>,
}

impl Plan {
    /// Liczba usług w planie (bez brakujących).
    pub fn unit_count(&self) -> usize {
        self.waves.iter().map(Vec::len).sum()
    }

    /// Wszystkie nazwy w kolejności startu (fala po fali).
    pub fn flat(&self) -> Vec<&str> {
        self.waves
            .iter()
            .flat_map(|wave| wave.iter().map(String::as_str))
            .collect()
    }
}

/// Błąd budowy planu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    /// Nie ma żadnej usługi — nie ma czego planować.
    NoUnits,
    /// Zależności tworzą zamknięty krąg; wypisujemy usługi w cyklu.
    Cycle(Vec<String>),
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlanError::NoUnits => write!(f, "brak usług do zaplanowania"),
            PlanError::Cycle(units) => {
                write!(
                    f,
                    "cykl w zależnościach — te usługi czekają na siebie nawzajem: {}",
                    units.join(", ")
                )
            }
        }
    }
}

impl std::error::Error for PlanError {}

/// Buduje plan startu z listy usług.
pub fn build_plan(units: &[Unit]) -> Result<Plan, PlanError> {
    if units.is_empty() {
        return Err(PlanError::NoUnits);
    }

    let mut warnings = Vec::new();

    // Nazwy usług. BTreeSet = posortowane i bez duplikatów, czyli
    // powtarzalny wynik niezależnie od kolejności plików na dysku.
    let mut nodes: BTreeSet<String> = BTreeSet::new();
    let mut duplicates: BTreeSet<String> = BTreeSet::new();
    for unit in units {
        if !nodes.insert(unit.name.clone()) {
            duplicates.insert(unit.name.clone());
        }
    }
    for name in duplicates {
        warnings.push(format!(
            "usługa `{name}` występuje więcej niż raz — używamy pierwszej"
        ));
    }

    // Krawędzie: `successors[a]` = usługi, które startują po `a`.
    let mut successors: BTreeMap<String, BTreeSet<String>> = nodes
        .iter()
        .map(|name| (name.clone(), BTreeSet::new()))
        .collect();
    let mut missing: BTreeSet<String> = BTreeSet::new();

    for unit in units {
        // After=x: x przed nami.
        for dependency in &unit.after {
            if nodes.contains(dependency) {
                if dependency != &unit.name {
                    successors
                        .entry(dependency.clone())
                        .or_default()
                        .insert(unit.name.clone());
                } else {
                    warnings.push(format!(
                        "`{}` ma `After=` samo na siebie — pomijam",
                        unit.name
                    ));
                }
            } else {
                missing.insert(dependency.clone());
            }
        }

        // Before=x: my przed x.
        for dependency in &unit.before {
            if nodes.contains(dependency) {
                if dependency != &unit.name {
                    successors
                        .entry(unit.name.clone())
                        .or_default()
                        .insert(dependency.clone());
                } else {
                    warnings.push(format!(
                        "`{}` ma `Before=` samo na siebie — pomijam",
                        unit.name
                    ));
                }
            } else {
                missing.insert(dependency.clone());
            }
        }

        // Requires/Wants nie zmieniają kolejności — tylko zbieramy braki.
        for dependency in unit.requires.iter().chain(unit.wants.iter()) {
            if !nodes.contains(dependency) && dependency != &unit.name {
                missing.insert(dependency.clone());
            }
        }
    }

    // --- Sortowanie topologiczne z poziomami (falami) ---
    let mut indegree: BTreeMap<String, usize> =
        nodes.iter().map(|name| (name.clone(), 0)).collect();
    for targets in successors.values() {
        for target in targets {
            if let Some(count) = indegree.get_mut(target) {
                *count += 1;
            }
        }
    }

    let mut level: BTreeMap<String, usize> = nodes.iter().map(|n| (n.clone(), 0)).collect();
    let mut ready: BTreeSet<String> = indegree
        .iter()
        .filter(|(_, count)| **count == 0)
        .map(|(name, _)| name.clone())
        .collect();

    let mut visited = 0usize;
    while let Some(name) = ready.pop_first() {
        visited += 1;
        let current_level = level[&name];

        // Klonujemy, żeby nie trzymać pożyczki na `successors` przy
        // modyfikacji `indegree` i `ready`.
        let targets: Vec<String> = successors
            .get(&name)
            .map(|set| set.iter().cloned().collect())
            .unwrap_or_default();

        for target in targets {
            if let Some(target_level) = level.get_mut(&target) {
                *target_level = (*target_level).max(current_level + 1);
            }
            if let Some(count) = indegree.get_mut(&target) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    ready.insert(target);
                }
            }
        }
    }

    if visited != nodes.len() {
        let stuck: Vec<String> = indegree
            .iter()
            .filter(|(_, count)| **count > 0)
            .map(|(name, _)| name.clone())
            .collect();
        return Err(PlanError::Cycle(stuck));
    }

    let wave_count = level.values().max().copied().unwrap_or(0) + 1;
    let mut waves: Vec<Vec<String>> = vec![Vec::new(); wave_count];
    for (name, wave) in &level {
        waves[*wave].push(name.clone());
    }

    Ok(Plan {
        waves,
        missing: missing.into_iter().collect(),
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit::ini;

    /// Buduje usługę z tekstu `.service` — wygodne do testów grafu.
    fn unit(name: &str, text: &str) -> Unit {
        let ini = ini::parse(text).unwrap();
        Unit::from_ini(name, &ini)
    }

    #[test]
    fn lancuch_daje_trzy_fale() {
        let units = vec![
            unit(
                "c.service",
                "[Service]\nExecStart=/bin/true\n[Unit]\nAfter=b.service\n",
            ),
            unit(
                "b.service",
                "[Service]\nExecStart=/bin/true\n[Unit]\nAfter=a.service\n",
            ),
            unit("a.service", "[Service]\nExecStart=/bin/true\n"),
        ];

        let plan = build_plan(&units).unwrap();
        assert_eq!(
            plan.waves,
            vec![vec!["a.service"], vec!["b.service"], vec!["c.service"]]
        );
        assert!(plan.missing.is_empty(), "{:?}", plan.missing);
    }

    #[test]
    fn diament_daje_dwie_fale_srodkowe() {
        // a -> b, a -> c, (b, c) -> d
        let units = vec![
            unit("a.service", "[Service]\nExecStart=/bin/true\n"),
            unit(
                "b.service",
                "[Unit]\nAfter=a.service\n[Service]\nExecStart=/bin/true\n",
            ),
            unit(
                "c.service",
                "[Unit]\nAfter=a.service\n[Service]\nExecStart=/bin/true\n",
            ),
            unit(
                "d.service",
                "[Unit]\nAfter=b.service c.service\n[Service]\nExecStart=/bin/true\n",
            ),
        ];

        let plan = build_plan(&units).unwrap();
        assert_eq!(plan.waves.len(), 3);
        assert_eq!(plan.waves[0], vec!["a.service"]);
        assert_eq!(plan.waves[1], vec!["b.service", "c.service"]);
        assert_eq!(plan.waves[2], vec!["d.service"]);
    }

    #[test]
    fn before_dziala_jak_odwrotne_after() {
        let units = vec![
            unit(
                "a.service",
                "[Unit]\nBefore=b.service\n[Service]\nExecStart=/bin/true\n",
            ),
            unit("b.service", "[Service]\nExecStart=/bin/true\n"),
        ];

        let plan = build_plan(&units).unwrap();
        assert_eq!(plan.waves, vec![vec!["a.service"], vec!["b.service"]]);
    }

    #[test]
    fn requires_i_wants_nie_wymuszaja_kolejnosci() {
        let units = vec![
            unit(
                "a.service",
                "[Unit]\nRequires=b.service\nWants=c.service\n[Service]\nExecStart=/bin/true\n",
            ),
            unit("b.service", "[Service]\nExecStart=/bin/true\n"),
            unit("c.service", "[Service]\nExecStart=/bin/true\n"),
        ];

        let plan = build_plan(&units).unwrap();
        assert_eq!(plan.waves.len(), 1, "wszystko powinno iść równolegle");
        assert_eq!(plan.waves[0], vec!["a.service", "b.service", "c.service"]);
    }

    #[test]
    fn brakujaca_zaleznosc_nie_blokuje_planu() {
        let units = vec![unit(
            "a.service",
            "[Unit]\nAfter=nie-ma.service\nRequires=tez-nie-ma.service\n[Service]\nExecStart=/bin/true\n",
        )];

        let plan = build_plan(&units).unwrap();
        assert_eq!(plan.waves, vec![vec!["a.service"]]);
        assert_eq!(plan.missing, vec!["nie-ma.service", "tez-nie-ma.service"]);
    }

    #[test]
    fn cykl_jest_bledem_z_lista_uslug() {
        let units = vec![
            unit(
                "a.service",
                "[Unit]\nAfter=b.service\n[Service]\nExecStart=/bin/true\n",
            ),
            unit(
                "b.service",
                "[Unit]\nAfter=a.service\n[Service]\nExecStart=/bin/true\n",
            ),
        ];

        let error = build_plan(&units).unwrap_err();
        match error {
            PlanError::Cycle(names) => {
                assert_eq!(names, vec!["a.service", "b.service"]);
            }
            other => panic!("oczekiwano cyklu, jest: {other:?}"),
        }
    }

    #[test]
    fn usluga_after_sama_siebie_to_ostrzezenie() {
        let units = vec![unit(
            "a.service",
            "[Unit]\nAfter=a.service\n[Service]\nExecStart=/bin/true\n",
        )];

        let plan = build_plan(&units).unwrap();
        assert_eq!(plan.waves, vec![vec!["a.service"]]);
        assert!(plan
            .warnings
            .iter()
            .any(|warning| warning.contains("samo na siebie")));
    }

    #[test]
    fn pusty_plan_to_blad() {
        assert_eq!(build_plan(&[]).unwrap_err(), PlanError::NoUnits);
    }

    #[test]
    fn kolejnosc_w_fali_jest_alfabetyczna() {
        let units = vec![
            unit("z.service", "[Service]\nExecStart=/bin/true\n"),
            unit("a.service", "[Service]\nExecStart=/bin/true\n"),
            unit("m.service", "[Service]\nExecStart=/bin/true\n"),
        ];

        let plan = build_plan(&units).unwrap();
        assert_eq!(plan.waves[0], vec!["a.service", "m.service", "z.service"]);
    }

    #[test]
    fn duplikat_nazwy_daje_ostrzezenie() {
        let units = vec![
            unit("a.service", "[Service]\nExecStart=/bin/true\n"),
            unit("a.service", "[Service]\nExecStart=/bin/false\n"),
        ];

        let plan = build_plan(&units).unwrap();
        assert!(plan
            .warnings
            .iter()
            .any(|warning| warning.contains("więcej niż raz")));
    }
}
