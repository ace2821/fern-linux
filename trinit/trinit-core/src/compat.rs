//! Pomiar zgodności z pakietami systemd.
//!
//! **To jest miara, nie obietnica.** Dla każdego pliku `.service`
//! sprawdzamy, czy Trinit 0.1 potrafi go uruchomić i ile semantyki gubi.
//! Wynik dzielimy na trzy poziomy i liczymy ocenę:
//!
//! - **Pełna** (1 punkt): wszystko, co robi usługa, obsługujemy.
//! - **Częściowa** (0,5 punktu): usługa się uruchomi, ale część zachowania
//!   systemd gubimy (np. `Type=dbus` bez czekania na bus, `Condition*`,
//!   kolejność do `.socket`).
//! - **Niezgodna** (0 punktów): nie ma jak jej uruchomić (szablon `@`,
//!   wymaga przekazanego gniazda, brak polecenia).
//!
//! Punkty: `(pełna + 0,5 × częściowa) / wszystkie`. To liczba, którą można
//! porównywać między wersjami Trinita.
//!
//! Dyrektywy piaskownicy (`Protect*`, `Private*`, `Limit*`...) **nie liczą
//! się** do zgodności — usługa działa, tylko z mniejszym lub większym
//! bezpieczeństwem. Liczymy je osobno jako informację.

use std::collections::BTreeMap;

use crate::graph;
use crate::unit::conditions;
use crate::unit::ini::IniFile;
use crate::unit::service::{ServiceType, Unit};

/// Poziom zgodności jednej usługi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Full,
    Partial,
    Unsupported,
}

impl Level {
    /// Waga do oceny końcowej.
    pub fn score(self) -> f64 {
        match self {
            Level::Full => 1.0,
            Level::Partial => 0.5,
            Level::Unsupported => 0.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Level::Full => "pełna",
            Level::Partial => "częściowa",
            Level::Unsupported => "niezgodna",
        }
    }
}

/// Konkretna luka między systemd a Trinitem.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Gap {
    /// Szablon `foo@.service` — potrzebna instancja.
    Template,
    /// Ani `ExecStart`, ani `ExecStop`.
    NoCommand,
    /// `Type=` spoza naszej listy.
    UnknownType(String),
    /// `Requires=`/`Wants=`/`After=` wskazuje `.socket` (aktywacja gniazdem).
    SocketDependency,
    /// `Sockets=` — usługa dostaje gniazdo od systemd; bez tego nie wstanie.
    SocketsDirective,
    /// `Type=dbus` — nie czekamy wiernie na nazwę w busie.
    BusActivation,
    /// `Type=notify-reload` — brak przeładowania.
    NotifyReload,
    /// Więcej niż jedno `ExecStart=`.
    MultipleExecStart,
    /// `BindsTo=`, `PartOf=`, `OnFailure=` — zależności o bogatszej semantyce.
    Binding,
    /// `Condition*`/`Assert*` — w 0.1 pomijamy warunki.
    Conditions,
    /// Zależność do `.mount`/`.automount` albo `RequiresMountsFor=`.
    MountDependency,
    /// Target, którego nie znamy (`bluetooth.target`, `graphical.target`...).
    UncommonTarget(String),
    /// Klucz, który zmienia zachowanie, a go pomijamy
    /// (np. `ExecStartPre=`, `WatchdogSec=`).
    UnsupportedKey(String),
}

impl Gap {
    /// Czy ta luka oznacza, że usługa w ogóle nie wstanie.
    pub fn is_blocking(&self) -> bool {
        matches!(
            self,
            Gap::Template | Gap::NoCommand | Gap::UnknownType(_) | Gap::SocketsDirective
        )
    }

    /// Krótki opis do raportu.
    pub fn label(&self) -> String {
        match self {
            Gap::Template => "szablon @.service".to_string(),
            Gap::NoCommand => "brak ExecStart/ExecStop".to_string(),
            Gap::UnknownType(name) => format!("nieznany Type={name}"),
            Gap::SocketDependency => "zależność od .socket".to_string(),
            Gap::SocketsDirective => "Sockets= (aktywacja gniazdem)".to_string(),
            Gap::BusActivation => "Type=dbus bez czekania na bus".to_string(),
            Gap::NotifyReload => "Type=notify-reload".to_string(),
            Gap::MultipleExecStart => "wiele ExecStart".to_string(),
            Gap::Binding => "BindsTo/PartOf/OnFailure".to_string(),
            Gap::Conditions => "Condition*/Assert*".to_string(),
            Gap::MountDependency => "zależność od .mount".to_string(),
            Gap::UncommonTarget(name) => format!("target {name}"),
            Gap::UnsupportedKey(key) => format!("pomijany {key}"),
        }
    }
}

/// Wynik dla jednej usługi.
#[derive(Debug, Clone)]
pub struct UnitCompat {
    pub name: String,
    pub level: Level,
    pub gaps: Vec<Gap>,
}

/// Wynik dla całego katalogu.
#[derive(Debug, Clone, Default)]
pub struct CompatReport {
    pub total: usize,
    pub full: usize,
    pub partial: usize,
    pub unsupported: usize,
    /// Ocena 0.0–1.0.
    pub score: f64,
    /// Ile razy wystąpił dany powód (tylko usługi częściowe/niezgodne).
    pub reasons: BTreeMap<String, usize>,
    /// Ile usług używa piaskownicy systemd (ignorowanej, nie liczonej).
    pub hardened: usize,
    /// Szczegóły — do `--compat --verbose`.
    pub entries: Vec<UnitCompat>,
    /// Transakcja bootu `multi-user.target`: ile usług realnie startuje
    /// przy boocie i jaka jest ich ocena (osobno od wszystkich plików,
    /// w tym szablonów, których systemd nigdy nie uruchamia wprost).
    pub boot_total: usize,
    pub boot_full: usize,
    pub boot_partial: usize,
    pub boot_unsupported: usize,
    /// Ocena transakcji bootu 0.0–1.0.
    pub boot_score: f64,
}

impl CompatReport {
    pub fn score_percent(&self) -> f64 {
        self.score * 100.0
    }

    pub fn boot_score_percent(&self) -> f64 {
        self.boot_score * 100.0
    }
}

/// Klucze piaskownicy: pomijamy je, ale liczymy osobno.
const HARDENING_PREFIXES: &[&str] = &[
    "Protect",
    "Private",
    "Restrict",
    "Limit",
    "Capability",
    "MemoryDeny",
    "SystemCall",
    "NoNewPrivileges",
    "ReadOnlyPaths",
    "ReadWritePaths",
    "InaccessiblePaths",
    "LockPersonality",
    "OOMScoreAdjust",
    "DeviceAllow",
    "DevicePolicy",
    "TasksMax",
    "RestrictNamespaces",
];

/// Klucze, które zmieniają zachowanie, a których jeszcze nie mamy.
const UNSUPPORTED_KEYS: &[&str] = &[
    "ExecStartPre",
    "ExecStartPost",
    "ExecCondition",
    "RuntimeMaxSec",
    // ExecStopPost obsługuje menedżer (5b) — bez luki.
    // NotifyAccess pomijamy jak piaskownicę (słabsza kontrola, ale działa).
    "FileDescriptorStoreMax",
    "OOMPolicy",
];

/// Znane targety specjalne systemd. Transakcja bootu przyjmuje dowolny
/// target (`--target`), więc każdy z nich jest obsługiwany jako cel;
/// pozostałe nazwy (np. literówki) liczymy jako lukę.
const SUPPORTED_TARGETS: &[&str] = &[
    "multi-user.target",
    "network.target",
    "network-online.target",
    "sysinit.target",
    "basic.target",
    "shutdown.target",
    "local-fs.target",
    "remote-fs.target",
    "graphical.target",
    "default.target",
    "sockets.target",
    "paths.target",
    "timers.target",
    "swap.target",
    "rescue.target",
    "emergency.target",
    "getty.target",
    "initrd.target",
    "initrd-switch-root.target",
    "umount.target",
    "kexec.target",
    "halt.target",
    "poweroff.target",
    "reboot.target",
    "soft-reboot.target",
    "machines.target",
    "printer.target",
];

/// Analizuje jedną usługę.
pub fn analyze_unit(ini: &IniFile, unit: &Unit) -> UnitCompat {
    let mut gaps = Vec::new();

    if unit.name.contains('@') {
        gaps.push(Gap::Template);
    }

    if unit.service.exec_start.is_none() && unit.service.exec_stop.is_none() {
        gaps.push(Gap::NoCommand);
    }

    match &unit.service.service_type {
        ServiceType::Other(name) => gaps.push(Gap::UnknownType(name.clone())),
        // Czekanie na nazwę w busie robimy przez busctl (narzędzie
        // zewnętrzne, z fallbackiem) — dlatego nadal częściowa zgodność.
        ServiceType::Dbus => gaps.push(Gap::BusActivation),
        // notify-reload: menedżer przekazuje SIGUSR1 i czeka na READY —
        // obsługiwane, bez luki.
        _ => {}
    }

    // WatchdogSec: menedżer tworzy NOTIFY_SOCKET dla każdej usługi
    // z WatchdogSec i pilnuje terminów — obsługiwane dla każdego typu.

    if let Some(service) = ini.section("Service") {
        if service.has("Sockets") {
            gaps.push(Gap::SocketsDirective);
        }
        // oneshot wykonuje wszystkie ExecStart po kolei — to nie luka.
        if service.get_all("ExecStart").len() > 1
            && !matches!(unit.service.service_type, ServiceType::Oneshot)
        {
            gaps.push(Gap::MultipleExecStart);
        }
        for key in UNSUPPORTED_KEYS {
            if service.has(key) {
                gaps.push(Gap::UnsupportedKey((*key).to_string()));
            }
        }
    }

    if let Some(unit_section) = ini.section("Unit") {
        // BindsTo/OnFailure obsługuje menedżer (5b). PartOf/Upholds jeszcze
        // nie — dlatego luka tylko dla nich.
        for key in ["PartOf", "Upholds"] {
            if unit_section.has(key) {
                gaps.push(Gap::Binding);
                break;
            }
        }
        // Warunki obsługiwane (podzbiór z conditions.rs) nie są luką;
        // luka tylko, gdy występuje dyrektywa spoza podzbioru.
        let has_unsupported_condition = unit
            .conditions
            .iter()
            .chain(unit.asserts.iter())
            .any(|condition| !conditions::is_supported_directive(&condition.directive));
        if has_unsupported_condition {
            gaps.push(Gap::Conditions);
        }
        if unit_section.has("RequiresMountsFor") {
            gaps.push(Gap::MountDependency);
        }
    }

    // Zależności do .socket / .mount / obcych targetów.
    let all_dependencies = unit
        .after
        .iter()
        .chain(unit.before.iter())
        .chain(unit.requires.iter())
        .chain(unit.wants.iter());
    for dependency in all_dependencies {
        if dependency.ends_with(".socket") && !gaps.contains(&Gap::SocketDependency) {
            gaps.push(Gap::SocketDependency);
        }
        if (dependency.ends_with(".mount") || dependency.ends_with(".automount"))
            && !gaps.contains(&Gap::MountDependency)
        {
            gaps.push(Gap::MountDependency);
        }
        // Cele pośrednie obsługujemy jako węzły porządkowe — nie są luką.
        // (Nieznany target w `WantedBy` nadal jest luką, bo wpływa na wybór
        // usług do startu.)
    }

    for target in &unit.install.wanted_by {
        if !SUPPORTED_TARGETS.contains(&target.as_str()) {
            let gap = Gap::UncommonTarget(target.clone());
            if !gaps.contains(&gap) {
                gaps.push(gap);
            }
        }
    }

    let level = if gaps.iter().any(Gap::is_blocking) {
        Level::Unsupported
    } else if gaps.is_empty() {
        Level::Full
    } else {
        Level::Partial
    };

    UnitCompat {
        name: unit.name.clone(),
        level,
        gaps,
    }
}

/// Czy usługa używa dyrektyw piaskownicy.
fn uses_hardening(ini: &IniFile) -> bool {
    ini.sections.iter().any(|section| {
        section.entries.iter().any(|entry| {
            HARDENING_PREFIXES
                .iter()
                .any(|prefix| entry.key.starts_with(prefix))
        })
    })
}

/// Analizuje wszystkie usługi i liczy raport.
pub fn analyze(units: &[(IniFile, Unit)]) -> CompatReport {
    let mut report = CompatReport {
        total: units.len(),
        ..CompatReport::default()
    };

    for (ini, unit) in units {
        let compat = analyze_unit(ini, unit);
        match compat.level {
            Level::Full => report.full += 1,
            Level::Partial => report.partial += 1,
            Level::Unsupported => report.unsupported += 1,
        }
        if uses_hardening(ini) {
            report.hardened += 1;
        }
        for gap in &compat.gaps {
            *report.reasons.entry(gap.label()).or_insert(0) += 1;
        }
        report.entries.push(compat);
    }

    report.score = if report.total == 0 {
        0.0
    } else {
        let points: f64 = report.entries.iter().map(|entry| entry.level.score()).sum();
        points / report.total as f64
    };

    // Transakcja bootu: usługi wybrane przez WantedBy=multi-user.target
    // (plus domknięcie Requires/Wants). To miara "większości pakietów,
    // które naprawdę startują przy boocie" — szablony i usługi spoza
    // transakcji tu nie wchodzą (ale wciąż są w wyniku głównym).
    let all_units: Vec<Unit> = units.iter().map(|(_, unit)| unit.clone()).collect();
    let boot_names: std::collections::BTreeSet<String> =
        graph::units_for_target(&all_units, "multi-user.target")
            .into_iter()
            .map(|unit| unit.name)
            .collect();
    let mut boot_points = 0.0;
    for entry in &report.entries {
        if boot_names.contains(&entry.name) {
            report.boot_total += 1;
            boot_points += entry.level.score();
            match entry.level {
                Level::Full => report.boot_full += 1,
                Level::Partial => report.boot_partial += 1,
                Level::Unsupported => report.boot_unsupported += 1,
            }
        }
    }
    report.boot_score = if report.boot_total == 0 {
        0.0
    } else {
        boot_points / report.boot_total as f64
    };

    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit::ini;

    fn analyze_text(name: &str, text: &str) -> UnitCompat {
        let ini = ini::parse(text).unwrap();
        let unit = Unit::from_ini(name, &ini);
        analyze_unit(&ini, &unit)
    }

    #[test]
    fn prosta_usluga_jest_pelna() {
        let compat = analyze_text(
            "a.service",
            "[Service]\nExecStart=/bin/true\nRestart=on-failure\n",
        );
        assert_eq!(compat.level, Level::Full);
        assert!(compat.gaps.is_empty());
    }

    #[test]
    fn szablon_jest_niezgodny() {
        let compat = analyze_text("getty@.service", "[Service]\nExecStart=/sbin/agetty %I\n");
        assert_eq!(compat.level, Level::Unsupported);
        assert!(compat.gaps.contains(&Gap::Template));
    }

    #[test]
    fn aktywacja_gniazdem_jest_niezgodna() {
        let compat = analyze_text(
            "foo.service",
            "[Unit]\nRequires=foo.socket\n[Service]\nExecStart=/bin/foo\nSockets=foo.socket\n",
        );
        assert_eq!(compat.level, Level::Unsupported);
        assert!(compat.gaps.contains(&Gap::SocketsDirective));
    }

    #[test]
    fn dbus_jest_czesciowy() {
        let compat = analyze_text(
            "a.service",
            "[Service]\nType=dbus\nBusName=org.x\nExecStart=/bin/true\n",
        );
        assert_eq!(compat.level, Level::Partial);
        assert!(compat.gaps.contains(&Gap::BusActivation));
    }

    #[test]
    fn warunki_i_binds_to_daja_czesciowa() {
        // BindsTo obsługuje menedżer (5b), ConditionPathExists też —
        // usługa jest w pełni zgodna.
        let compat = analyze_text(
            "a.service",
            "[Unit]\nBindsTo=b.service\nConditionPathExists=/x\n[Service]\nExecStart=/bin/true\n",
        );
        assert_eq!(compat.level, Level::Full, "{:?}", compat.gaps);
    }

    #[test]
    fn partof_jest_luka() {
        let compat = analyze_text(
            "a.service",
            "[Unit]\nPartOf=b.service\n[Service]\nExecStart=/bin/true\n",
        );
        assert_eq!(compat.level, Level::Partial);
        assert!(compat.gaps.contains(&Gap::Binding));
    }

    #[test]
    fn obslugiwane_warunki_nie_sa_luka() {
        let compat = analyze_text(
            "a.service",
            "[Unit]\nConditionPathExists=/x\nConditionDirectoryNotEmpty=/y\nConditionVirtualization=!container\n[Service]\nExecStart=/bin/true\n",
        );
        assert_eq!(compat.level, Level::Full, "{:?}", compat.gaps);
    }

    #[test]
    fn nieobslugiwany_warunek_jest_luka() {
        let compat = analyze_text(
            "a.service",
            "[Unit]\nConditionJakisNieznany=/x\n[Service]\nExecStart=/bin/true\n",
        );
        assert_eq!(compat.level, Level::Partial);
        assert!(compat.gaps.contains(&Gap::Conditions));
    }

    #[test]
    fn oneshot_z_wieloma_execstart_nie_jest_luka() {
        let compat = analyze_text(
            "a.service",
            "[Service]\nType=oneshot\nExecStart=/bin/true\nExecStart=/bin/true\n",
        );
        assert!(
            !compat.gaps.contains(&Gap::MultipleExecStart),
            "{:?}",
            compat.gaps
        );
    }

    #[test]
    fn success_exit_status_jest_obslugiwany() {
        let compat = analyze_text(
            "a.service",
            "[Service]\nExecStart=/bin/true\nSuccessExitStatus=3 SIGTERM\n",
        );
        assert_eq!(compat.level, Level::Full, "{:?}", compat.gaps);
    }

    #[test]
    fn ocena_bootu_liczy_tylko_transakcje() {
        let make = |name: &str, text: &str| {
            let ini = ini::parse(text).unwrap();
            let unit = Unit::from_ini(name.to_string(), &ini);
            (ini, unit)
        };
        let units = vec![
            make(
                "a.service",
                "[Service]\nExecStart=/bin/true\n[Install]\nWantedBy=multi-user.target\n",
            ),
            make(
                "b.service",
                "[Unit]\nRequires=c.service\n[Service]\nExecStart=/bin/true\n[Install]\nWantedBy=multi-user.target\n",
            ),
            make(
                "c.service",
                "[Service]\nExecStart=/bin/true\n",
            ),
            // Poza transakcją: szablon (powinien liczyć się tylko w wyniku głównym).
            make(
                "szablon@.service",
                "[Service]\nExecStart=/bin/true\n",
            ),
        ];

        let report = analyze(&units);
        assert_eq!(report.boot_total, 3, "{:?}", report.entries);
        assert_eq!(report.boot_full, 3);
        assert!((report.boot_score - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn piaskownica_nie_liczy_sie_jako_luka() {
        let compat = analyze_text(
            "a.service",
            "[Service]\nExecStart=/bin/true\nProtectSystem=strict\nLimitNOFILE=1024\n",
        );
        assert_eq!(compat.level, Level::Full);
    }

    #[test]
    fn brak_polecenia_jest_niezgodny() {
        let compat = analyze_text("a.service", "[Service]\nType=oneshot\n");
        assert_eq!(compat.level, Level::Unsupported);
        assert!(compat.gaps.contains(&Gap::NoCommand));
    }

    #[test]
    fn ocena_liczy_polowe_punktu_za_czesciowa() {
        let units = vec![
            (
                ini::parse("[Service]\nExecStart=/bin/true\n").unwrap(),
                Unit::from_ini(
                    "a",
                    &ini::parse("[Service]\nExecStart=/bin/true\n").unwrap(),
                ),
            ),
            (
                ini::parse("[Service]\nType=dbus\nExecStart=/bin/true\n").unwrap(),
                Unit::from_ini(
                    "b",
                    &ini::parse("[Service]\nType=dbus\nExecStart=/bin/true\n").unwrap(),
                ),
            ),
        ];

        let report = analyze(&units);
        assert_eq!(report.total, 2);
        assert_eq!(report.full, 1);
        assert_eq!(report.partial, 1);
        assert!((report.score - 0.75).abs() < f64::EPSILON);
    }
}
