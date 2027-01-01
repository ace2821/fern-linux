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
//! ## Cele pośrednie (`.target`)
//!
//! Nie mamy plików `.target` z pakietów, ale usługi odwołują się do nich
//! (`After=basic.target`). Tworzymy więc **węzły wirtualne**: porządkują
//! start, ale same się nie uruchamiają.
//!
//! ## Cykle
//!
//! W komplecie zainstalowanych jednostek z Archa istnieje cykl, którego
//! systemd nigdy nie widzi, bo nie uruchamia tych jednostek naraz (np.
//! `breakpoint-pre-mount.service` z initrd i `auditd.service`). Przy
//! starcie systemu **nie można** się na tym wywrócić: systemd w takiej
//! sytuacji loguje „ordering cycle” i pomija jedną zależność, a boot leci
//! dalej. Robimy tak samo, tylko deterministycznie: przerywamy
//! alfabetycznie pierwszą krawędź w cyklu i zapisujemy ostrzeżenie.
//!
//! ## Brakujące nazwy
//!
//! W 0.1 czytamy tylko `.service` i nasze `.toml`. Pliki odwołują się też
//! do `.socket`, `.mount`, których nie ma w grafie. Takie nazwy trafiają do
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
    /// Krawędzie kolejności po rozcięciu cykli, także dla celów pośrednich.
    pub predecessors: BTreeMap<String, BTreeSet<String>>,
    /// Cele pośrednie (`basic.target` itd.), które tylko porządkują start.
    /// Nie są uruchamiane — menedżer ich nie dotyka.
    pub anchors: Vec<String>,
    /// Nazwy, do których odwołują się pliki, ale których nie mamy.
    /// Posortowane i bez duplikatów.
    pub missing: Vec<String>,
    /// Problemy, które nie blokują startu (np. zduplikowana nazwa usługi
    /// albo przerwany cykl zależności).
    pub warnings: Vec<String>,
}

impl Plan {
    /// Liczba usług w planie (bez brakujących i bez celów pośrednich).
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
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlanError::NoUnits => write!(f, "no services to schedule"),
        }
    }
}

impl std::error::Error for PlanError {}

/// Wybiera usługi należące do transakcji bootu dla danego targetu.
///
/// Reguły (uproszczenie systemd):
///
/// - start: usługi z `WantedBy=<target>` w `[Install]`,
/// - domknięcie: ich `Requires=` i `Wants=` (rekurencyjnie, tylko
///   istniejące usługi),
/// - `After=`/`Before=` **nie** domykają transakcji (to tylko kolejność).
///
/// Zwraca klony wybranych usług w pierwotnej kolejności listy.
pub fn units_for_target(units: &[Unit], target: &str) -> Vec<Unit> {
    use std::collections::VecDeque;

    let mut by_name: BTreeMap<&str, &Unit> = BTreeMap::new();
    for unit in units {
        by_name.entry(unit.name.as_str()).or_insert(unit);
    }

    // Szablonów `foo@.service` nie da się uruchomić bez instancji
    // (`foo@bar.service`) — systemd też ich wprost nie startuje.
    // Pomijamy je w transakcji (instancje `foo@bar.service` zostają).
    let is_template = |name: &str| name.ends_with("@.service");

    let mut selected: BTreeSet<String> = BTreeSet::new();
    let mut queue: VecDeque<String> = VecDeque::new();
    for unit in units {
        if !is_template(&unit.name)
            && unit.install.wanted_by.iter().any(|w| w == target)
            && selected.insert(unit.name.clone())
        {
            queue.push_back(unit.name.clone());
        }
    }
    while let Some(name) = queue.pop_front() {
        let Some(unit) = by_name.get(name.as_str()) else {
            continue;
        };
        for dependency in unit.requires.iter().chain(unit.wants.iter()) {
            if !is_template(dependency)
                && by_name.contains_key(dependency.as_str())
                && selected.insert(dependency.clone())
            {
                queue.push_back(dependency.clone());
            }
        }
    }

    units
        .iter()
        .filter(|unit| selected.contains(&unit.name))
        .cloned()
        .collect()
}

/// Buduje plan startu wyłącznie dla transakcji danego targetu.
pub fn build_plan_for_target(units: &[Unit], target: &str) -> Result<Plan, PlanError> {
    let selected = units_for_target(units, target);
    build_plan(&selected)
}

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
            "duplicate service `{name}`, using the first definition"
        ));
    }

    // Cele pośrednie (`.target`) są tylko punktami porządkowymi. Nie mamy
    // plików `.target` z pakietów, ale bez nich `After=basic.target` nie
    // działa. Dodajemy je jako „węzły wirtualne”: porządkują, ale się nie
    // startują.
    let mut anchors: BTreeSet<String> = BTreeSet::new();
    for unit in units {
        for dependency in unit
            .after
            .iter()
            .chain(unit.before.iter())
            .chain(unit.requires.iter())
            .chain(unit.wants.iter())
        {
            if dependency.ends_with(".target") {
                anchors.insert(dependency.clone());
            }
        }
    }
    for anchor in &anchors {
        nodes.insert(anchor.clone());
    }

    // Krawędzie: `successors[a]` = usługi, które startują po `a`.
    // `reasons` pamięta, z której dyrektywy powstała krawędź — dzięki temu
    // ostrzeżenie o cyklu mówi konkretnie, co zostało pominięte.
    let mut successors: BTreeMap<String, BTreeSet<String>> = nodes
        .iter()
        .map(|name| (name.clone(), BTreeSet::new()))
        .collect();
    let mut predecessors: BTreeMap<String, BTreeSet<String>> = nodes
        .iter()
        .map(|name| (name.clone(), BTreeSet::new()))
        .collect();
    let mut reasons: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut missing: BTreeSet<String> = BTreeSet::new();

    // Dodaje krawędź `from` -> `to` i zapamiętuje powód (pierwszy wygrywa).
    let mut add_edge = |from: String, to: String, reason: String| {
        if from == to {
            return;
        }
        if successors
            .entry(from.clone())
            .or_default()
            .insert(to.clone())
        {
            predecessors
                .entry(to.clone())
                .or_default()
                .insert(from.clone());
            reasons.entry((from, to)).or_insert(reason);
        }
    };

    for unit in units {
        // After=x: x przed nami.
        for dependency in &unit.after {
            if nodes.contains(dependency) {
                if dependency == &unit.name {
                    warnings.push(format!(
                        "ignoring self-reference in `After=` for `{}`",
                        unit.name
                    ));
                } else {
                    add_edge(
                        dependency.clone(),
                        unit.name.clone(),
                        format!("`{}` has `After={dependency}`", unit.name),
                    );
                }
            } else if !dependency.ends_with(".target") {
                missing.insert(dependency.clone());
            }
        }

        // Before=x: my przed x.
        for dependency in &unit.before {
            if nodes.contains(dependency) {
                if dependency == &unit.name {
                    warnings.push(format!(
                        "ignoring self-reference in `Before=` for `{}`",
                        unit.name
                    ));
                } else {
                    add_edge(
                        unit.name.clone(),
                        dependency.clone(),
                        format!("`{}` has `Before={dependency}`", unit.name),
                    );
                }
            } else if !dependency.ends_with(".target") {
                missing.insert(dependency.clone());
            }
        }

        // Requires/Wants nie zmieniają kolejności — tylko zbieramy braki.
        for dependency in unit.requires.iter().chain(unit.wants.iter()) {
            if !nodes.contains(dependency)
                && dependency != &unit.name
                && !dependency.ends_with(".target")
            {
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
    while visited < nodes.len() {
        // Cykl: żadna usługa nie jest gotowa. Przerywamy jedną krawędź
        // (deterministycznie: najmniejsza nazwa usługi i jej najmniejszy
        // poprzednik), tak jak systemd pomija jedną zależność w cyklu.
        if ready.is_empty() {
            let stuck = indegree
                .iter()
                .filter(|(_, count)| **count > 0)
                .map(|(name, _)| name.clone())
                .min();
            let Some(stuck) = stuck else {
                break;
            };
            let predecessor = predecessors
                .get(&stuck)
                .and_then(|set| set.iter().find(|name| indegree[*name] > 0).cloned());

            match predecessor {
                Some(predecessor) => {
                    if let Some(targets) = successors.get_mut(&predecessor) {
                        targets.remove(&stuck);
                    }
                    if let Some(sources) = predecessors.get_mut(&stuck) {
                        sources.remove(&predecessor);
                    }
                    if let Some(count) = indegree.get_mut(&stuck) {
                        *count = count.saturating_sub(1);
                    }

                    let reason = reasons
                        .get(&(predecessor.clone(), stuck.clone()))
                        .cloned()
                        .unwrap_or_else(|| format!("dependency `{predecessor}` -> `{stuck}`"));
                    warnings.push(format!(
                        "dependency cycle: ignoring {reason} to allow startup"
                    ));

                    if indegree.get(&stuck).copied().unwrap_or(0) == 0 {
                        ready.insert(stuck);
                    }
                }
                None => {
                    // Nie powinno się zdarzyć, ale nie pozwalamy pętli wisieć.
                    if let Some(count) = indegree.get_mut(&stuck) {
                        *count = 0;
                    }
                    ready.insert(stuck);
                }
            }
            continue;
        }

        let Some(name) = ready.pop_first() else {
            break;
        };
        visited += 1;
        let current_level = level[&name];

        // Wyjmujemy zbiór następców (węzeł przetwarzany jest raz), zamiast
        // klonować nazwy — mniej alokacji przy planowaniu setek usług.
        let targets: Vec<String> = successors
            .get_mut(&name)
            .map(|set| std::mem::take(set).into_iter().collect())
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

    // Do fal trafiają tylko prawdziwe usługi — cele pośrednie pomijamy.
    let runnable: BTreeSet<&String> = units.iter().map(|unit| &unit.name).collect();
    let wave_count = level.values().max().copied().unwrap_or(0) + 1;
    let mut waves: Vec<Vec<String>> = vec![Vec::new(); wave_count];
    for (name, wave) in &level {
        if runnable.contains(name) {
            waves[*wave].push(name.clone());
        }
    }
    // Puste fale (same cele) nie mają sensu — usuwamy je.
    waves.retain(|wave| !wave.is_empty());

    Ok(Plan {
        waves,
        predecessors,
        anchors: anchors.into_iter().collect(),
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
    fn cykl_nie_usuniety_kosztem_wykonanego_poprzednika() {
        let units = vec![
            unit("a.service", "[Service]\nExecStart=/bin/true\n"),
            unit(
                "b.service",
                "[Unit]\nAfter=a.service c.service\n[Service]\nExecStart=/bin/true\n",
            ),
            unit(
                "c.service",
                "[Unit]\nAfter=b.service\n[Service]\nExecStart=/bin/true\n",
            ),
        ];
        let plan = build_plan(&units).unwrap();
        assert_eq!(
            plan.predecessors["b.service"],
            BTreeSet::from(["a.service".into()])
        );
        assert_eq!(plan.flat(), ["a.service", "b.service", "c.service"]);
    }

    #[test]
    fn cykl_jest_przerywany_z_ostrzezeniem() {
        // systemd w takiej sytuacji nie pada — loguje cykl i pomija jedną
        // zależność. My robimy tak samo, deterministycznie.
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

        let plan = build_plan(&units).expect("cykl nie może wywalić planu");
        assert_eq!(plan.unit_count(), 2);
        assert!(plan
            .warnings
            .iter()
            .any(|warning| warning.contains("dependency cycle")));
        assert_eq!(plan.waves, vec![vec!["a.service"], vec!["b.service"]]);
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
            .any(|warning| warning.contains("self-reference")));
    }

    #[test]
    fn cel_posredni_porzadkuje_ale_nie_jest_usluga() {
        let units = vec![
            unit(
                "a.service",
                "[Unit]\nBefore=basic.target\n[Service]\nExecStart=/bin/true\n",
            ),
            unit(
                "b.service",
                "[Unit]\nAfter=basic.target\n[Service]\nExecStart=/bin/true\n",
            ),
        ];

        let plan = build_plan(&units).unwrap();
        assert_eq!(plan.anchors, vec!["basic.target"]);
        assert_eq!(plan.waves, vec![vec!["a.service"], vec!["b.service"]]);
        assert!(
            plan.missing.is_empty(),
            "cel nie może być w brakujących: {:?}",
            plan.missing
        );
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
            .any(|warning| warning.contains("duplicate service")));
    }
}
