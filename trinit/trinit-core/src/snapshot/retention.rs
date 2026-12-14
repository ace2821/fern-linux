//! Polityka retencji migawki — czysta funkcja decyzji „usuń / zostaw".
//!
//! Dane wejściowe: lista migawki (metadane), id migawki aktualnie
//! bootowanej, dzisiejsza data oraz całkowity rozmiar partycji btrfs
//! (`btrfs_partition_total_gib` w kontekście). Dane wyjściowe:
//! decyzja dla każdej migawki (z powodem po polsku) oraz kolejność usuwania.
//! Executor (poza `trinit-core`) tylko wykonuje te decyzje — sama nie usuwa
//! niczego i nie dotyka dysku.
//!
//! Trzy limity z `[snapshots]` (patrz `docs/fern-toml.md`):
//! `max_count` (liczba), `max_age_days` (wiek w dniach) oraz
//! `max_disk_percent` (procent dysku zajmowany przez migawki razem).
//!
//! Definicja rozmiaru jest jedna i mieszka w `size`: `size_gib` każdej
//! migawki to rozmiar exclusive z `btrfs subvolume show` (v7.x: pole
//! `Usage exclusive`, już suma userdata + metadata; legacy: suma dwóch
//! pól exclusive), policzony wyłącznie parserem
//! `parse_btrfs_subvolume_show_size_gib` — executor nie wymyśla własnego
//! wzoru. Mianownikiem procentu jest wyłącznie
//! `btrfs_partition_total_gib` ze źródła opisanego przy tym polu.
//!
//! Twarde zabezpieczenia, które wygrywają z każdym limitem:
//! - migawka, z której system aktualnie bootuje, **nigdy** nie jest usuwana;
//! - **jedyna** migawka `pre-update` na liście też nigdy nie jest usuwana
//!   (to migawka dla aktualizacji w toku — gdyby było ich więcej, starsze
//!   mogą odejść według limitów, najmłodsza `pre-update` zostaje przez limit);
//! - gdy `enabled = false`, polityka zostawia wszystko.
//!
//! Kolejność usuwania (odpisz w tej kolejności, pierwsza przyczyna wygrywa):
//! 1. migawki uszkodzone (nieparsowalna data albo rozmiar nie jest skończoną
//!    liczbą ≥ 0) — od najstarszej daty, potem po id,
//! 2. przekroczony limit wieku — od najstarszej,
//! 3. nadmiar liczby ponad `max_count` — od najstarszej,
//! 4. przekroczony procent dysku — od najstarszej, aż procent zejdzie
//!    do limitu albo zabraknie migawki, którą wolno usunąć.
//!
//! Uszkodzone migawki executor powinien przekazywać jawnie jako dane
//! (np. z uszkodzonym `info.toml` podstawiając placeholder) — moduł
//! `metadata` takich danych przez `from_toml_str` nie przepuści, więc
//! uszkodzenie wykryte tutaj dotyczy wyłącznie migawki zbudowanej
//! bezpośrednio w kodzie.

use super::model::ordinal_from_created_at;
use super::{invalid, SnapshotConfig, SnapshotError, SnapshotMeta, SnapshotReason};

/// Kontekst potrzebny do decyzji retencji.
#[derive(Debug, Clone, PartialEq)]
pub struct RetentionContext {
    /// Id migawki, z której system bootuje w tej chwili (`None`, gdy
    /// bootujemy z bieżącego `@`). Taka migawka nigdy nie jest usuwana.
    pub booted_id: Option<String>,
    /// Dzisiejsza data `RRRR-MM-DD` — punkt odniesienia wieku migawki.
    pub today: String,
    /// Całkowity rozmiar partycji btrfs w GiB — mianownik procentu retencji.
    ///
    /// **Jedno wybrane źródło (executor nie ma wyboru):** pole `Device size`
    /// z sekcji `Overall` wyjścia `btrfs filesystem usage -b <montowanie>`,
    /// sparsowane parserem `size::parse_btrfs_usage_total_gib`
    /// (z `-b` to dokładne bajty; format zweryfikowano na prawdziwym
    /// wyjściu btrfs-progs v7.3). Wartość `Overall` jest już sumą po
    /// wszystkich urządzeniach btrfs — linii per-device **nie** dodajemy
    /// drugi raz. Świadomie nie używamy alternatywy `lsblk -n -o SIZE`
    /// (byłaby zła przy wielu urządzeniach).
    ///
    /// Procent liczymy jako
    /// `100 * suma(size_gib migawki) / btrfs_partition_total_gib`,
    /// gdzie każde `size_gib` pochodzi wyłącznie z parsera w `size`.
    pub btrfs_partition_total_gib: f64,
}

/// Co zrobić z jedną migawką.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetentionAction {
    /// Usunąć migawkę.
    Remove,
    /// Zostawić migawkę.
    Keep,
}

/// Powód decyzji (czytelny dla logu/jsona executora).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetentionReason {
    /// Migawka jest aktualnie bootowana — ochrona twarda.
    Booted,
    /// To jedyna migawka `pre-update` — ochrona twarda.
    OnlyPreUpdate,
    /// Migawki są wyłączone w `fern.toml` (`enabled = false`).
    SnapshotsDisabled,
    /// Migawka mieści się we wszystkich limitach.
    WithinLimits,
    /// Migawka uszkodzona (zła data albo rozmiar).
    Damaged,
    /// Wiek przekracza `max_age_days`.
    ExceedsMaxAge,
    /// Liczba migawki przekracza `max_count`.
    ExceedsMaxCount,
    /// Migawki razem przekraczają `max_disk_percent`.
    ExceedsMaxDiskPercent,
}

impl RetentionReason {
    /// Krótki, polski opis powodu do logu.
    pub fn as_str(&self) -> &'static str {
        match self {
            RetentionReason::Booted => "migawka bootowana",
            RetentionReason::OnlyPreUpdate => "jedyna migawka pre-update",
            RetentionReason::SnapshotsDisabled => "migawki wyłączone w fern.toml",
            RetentionReason::WithinLimits => "w granicach limitów",
            RetentionReason::Damaged => "migawka uszkodzona",
            RetentionReason::ExceedsMaxAge => "wiek ponad max_age_days",
            RetentionReason::ExceedsMaxCount => "liczba ponad max_count",
            RetentionReason::ExceedsMaxDiskPercent => "zajętość ponad max_disk_percent",
        }
    }
}

/// Decyzja dla jednej migawki.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetentionDecision {
    /// Id migawki, której decyzja dotyczy.
    pub snapshot_id: String,
    /// Usunąć albo zostawić.
    pub action: RetentionAction,
    /// Dlaczego tak zdecydowaliśmy.
    pub reason: RetentionReason,
}

/// Wynik polityki retencji.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetentionPlan {
    /// Decyzje w kolejności wejściowej listy migawki.
    pub decisions: Vec<RetentionDecision>,
    /// Id migawki do usunięcia, w kolejności usuwania (uszkodzone
    /// i najstarsze najpierw). Każde id występuje tu co najwyżej raz.
    pub remove_order: Vec<String>,
}

impl RetentionPlan {
    /// Czy plan niczego nie usuwa.
    pub fn is_empty_removal(&self) -> bool {
        self.remove_order.is_empty()
    }
}

/// Wewnętrzny, wzbogacony obraz migawki do obliczeń.
struct Candidate {
    id: String,
    /// Dzień utworzenia jako numer porządkowy; `None` = uszkodzona data.
    ordinal: Option<i64>,
    /// Rozmiar użyteczny do procentu: `size_gib` migawki (suma exclusive
    /// wg parsera z `size`); uszkodzony rozmiar → 0.
    size_gib: f64,
    damaged: bool,
    /// Powód ochrony twardej, jeśli migawka jest chroniona.
    protected: Option<RetentionReason>,
}

/// Liczy plan retencji dla podanej listy migawki.
///
/// Błędy (komunikaty po polsku): zła data `today`, duplikat `id` na liście,
/// niedodatni albo nieskończony `btrfs_partition_total_gib`.
pub fn plan_retention(
    config: &SnapshotConfig,
    snapshots: &[SnapshotMeta],
    context: &RetentionContext,
) -> Result<RetentionPlan, SnapshotError> {
    config.validate()?;

    let today_ordinal = match super::model::date_ordinal(&context.today) {
        Some(ordinal) => ordinal,
        None => {
            return Err(invalid(format!(
                "kontekst retencji: `today` musi być datą RRRR-MM-DD, jest: `{}`",
                context.today
            )));
        }
    };
    if !context.btrfs_partition_total_gib.is_finite() || context.btrfs_partition_total_gib <= 0.0 {
        return Err(invalid(format!(
            "kontekst retencji: całkowity rozmiar partycji btrfs \
             (`btrfs_partition_total_gib`) musi być dodatnią liczbą \
             skończoną (GiB), jest: {}",
            context.btrfs_partition_total_gib
        )));
    }

    // Duplikaty id psują każdą dalszą decyzję — odrzucamy całą listę.
    let mut seen_ids: Vec<&str> = Vec::new();
    for meta in snapshots {
        if seen_ids.contains(&meta.id.as_str()) {
            return Err(invalid(format!(
                "lista migawki ma dwa razy id `{}` — retencja wymaga unikalnych id",
                meta.id
            )));
        }
        seen_ids.push(meta.id.as_str());
    }

    let pre_update_count = snapshots
        .iter()
        .filter(|meta| meta.reason == SnapshotReason::PreUpdate)
        .count();

    let candidates: Vec<Candidate> = snapshots
        .iter()
        .map(|meta| {
            let ordinal = ordinal_from_created_at(&meta.created_at);
            let size_ok = meta.size_gib.is_finite() && meta.size_gib >= 0.0;
            let damaged = ordinal.is_none() || !size_ok;
            let protected = if context
                .booted_id
                .as_deref()
                .is_some_and(|booted| booted == meta.id)
            {
                Some(RetentionReason::Booted)
            } else if pre_update_count == 1 && meta.reason == SnapshotReason::PreUpdate {
                Some(RetentionReason::OnlyPreUpdate)
            } else {
                None
            };
            Candidate {
                id: meta.id.clone(),
                ordinal,
                size_gib: if size_ok { meta.size_gib } else { 0.0 },
                damaged,
                protected,
            }
        })
        .collect();

    let mut removed_reason: Vec<Option<RetentionReason>> = vec![None; candidates.len()];
    let mut remove_order: Vec<String> = Vec::new();

    // Wyłączone migawki: zostawiamy wszystko, decyzja jest prosta i bezpieczna.
    if !config.enabled {
        let decisions = candidates
            .iter()
            .map(|candidate| RetentionDecision {
                snapshot_id: candidate.id.clone(),
                action: RetentionAction::Keep,
                reason: RetentionReason::SnapshotsDisabled,
            })
            .collect();
        return Ok(RetentionPlan {
            decisions,
            remove_order,
        });
    }

    // Etap 1: uszkodzone i niechronione — zawsze najpierw.
    let mut damaged_indexes: Vec<usize> = candidates
        .iter()
        .enumerate()
        .filter(|(_, candidate)| candidate.damaged && candidate.protected.is_none())
        .map(|(index, _)| index)
        .collect();
    sort_oldest_first(&mut damaged_indexes, &candidates);
    for index in damaged_indexes {
        mark_removed(
            index,
            RetentionReason::Damaged,
            &candidates,
            &mut removed_reason,
            &mut remove_order,
        );
    }

    // Etap 2: wiek ściśle ponad limit.
    let max_age = i64::from(config.max_age_days);
    let mut aged_indexes: Vec<usize> = candidates
        .iter()
        .enumerate()
        .filter(|(index, candidate)| {
            removed_reason[*index].is_none()
                && candidate.protected.is_none()
                && match candidate.ordinal {
                    Some(ordinal) => today_ordinal - ordinal > max_age,
                    None => false,
                }
        })
        .map(|(index, _)| index)
        .collect();
    sort_oldest_first(&mut aged_indexes, &candidates);
    for index in aged_indexes {
        mark_removed(
            index,
            RetentionReason::ExceedsMaxAge,
            &candidates,
            &mut removed_reason,
            &mut remove_order,
        );
    }

    // Etap 3: nadmiar liczby ponad max_count — od najstarszej,
    // aż zostanę chronione, których usuwać nie wolno.
    loop {
        let remaining = candidates
            .iter()
            .enumerate()
            .filter(|(index, _)| removed_reason[*index].is_none())
            .count();
        if remaining <= config.max_count as usize {
            break;
        }
        match oldest_removable(&candidates, &removed_reason) {
            Some(index) => mark_removed(
                index,
                RetentionReason::ExceedsMaxCount,
                &candidates,
                &mut removed_reason,
                &mut remove_order,
            ),
            None => break,
        }
    }

    // Etap 4: procent dysku zajmowany przez migawki ponad limit —
    // od najstarszej, aż procent wróci do granicy albo skończą się
    // migawki, które wolno usunąć.
    loop {
        let remaining_size: f64 = candidates
            .iter()
            .enumerate()
            .filter(|(index, _)| removed_reason[*index].is_none())
            .map(|(_, candidate)| candidate.size_gib)
            .sum();
        let percent = remaining_size * 100.0 / context.btrfs_partition_total_gib;
        if percent <= f64::from(config.max_disk_percent) {
            break;
        }
        match oldest_removable(&candidates, &removed_reason) {
            Some(index) => mark_removed(
                index,
                RetentionReason::ExceedsMaxDiskPercent,
                &candidates,
                &mut removed_reason,
                &mut remove_order,
            ),
            None => break,
        }
    }

    let decisions = candidates
        .iter()
        .enumerate()
        .map(|(index, candidate)| match removed_reason[index] {
            Some(reason) => RetentionDecision {
                snapshot_id: candidate.id.clone(),
                action: RetentionAction::Remove,
                reason,
            },
            None => RetentionDecision {
                snapshot_id: candidate.id.clone(),
                action: RetentionAction::Keep,
                reason: match candidate.protected {
                    Some(reason) => reason,
                    None => RetentionReason::WithinLimits,
                },
            },
        })
        .collect();

    Ok(RetentionPlan {
        decisions,
        remove_order,
    })
}

/// Sortuje indeksy kandydatów od najstarszej migawki (brak daty = najstarsza,
/// czyli uszkodzona), przy remisie po id — kolejność jest więc powtarzalna.
fn sort_oldest_first(indexes: &mut [usize], candidates: &[Candidate]) {
    indexes.sort_by(|a, b| {
        let left = &candidates[*a];
        let right = &candidates[*b];
        match sort_key(left.ordinal).cmp(&sort_key(right.ordinal)) {
            std::cmp::Ordering::Equal => left.id.cmp(&right.id),
            other => other,
        }
    });
}

fn sort_key(ordinal: Option<i64>) -> i64 {
    ordinal.unwrap_or(i64::MIN)
}

/// Indeks najstarszej migawki, którą jeszcze wolno usunąć
/// (nieusunięta i niechroniona), albo `None`.
fn oldest_removable(
    candidates: &[Candidate],
    removed_reason: &[Option<RetentionReason>],
) -> Option<usize> {
    let mut best: Option<usize> = None;
    for (index, candidate) in candidates.iter().enumerate() {
        if removed_reason[index].is_some() || candidate.protected.is_some() {
            continue;
        }
        best = match best {
            None => Some(index),
            Some(current) => {
                let current_candidate = &candidates[current];
                let older = sort_key(candidate.ordinal) < sort_key(current_candidate.ordinal)
                    || (sort_key(candidate.ordinal) == sort_key(current_candidate.ordinal)
                        && candidate.id < current_candidate.id);
                if older {
                    Some(index)
                } else {
                    Some(current)
                }
            }
        };
    }
    best
}

/// Zapisuje decyzję „usuń” (pierwsza przyczyna wygrywa — etapów nie powtarzamy).
fn mark_removed(
    index: usize,
    reason: RetentionReason,
    candidates: &[Candidate],
    removed_reason: &mut [Option<RetentionReason>],
    remove_order: &mut Vec<String>,
) {
    if removed_reason[index].is_none() {
        removed_reason[index] = Some(reason);
        if let Some(candidate) = candidates.get(index) {
            remove_order.push(candidate.id.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::model::subvolume_path_for;
    use super::*;
    use crate::snapshot::Bootloader;

    fn migawka(id: &str, data: &str, rozmiar: f64, powod: SnapshotReason) -> SnapshotMeta {
        SnapshotMeta {
            id: id.to_string(),
            created_at: data.to_string(),
            reason: powod,
            bootloader: Bootloader::Grub,
            kernel: "6.12.4-1-zen".to_string(),
            size_gib: rozmiar,
            subvolume_path: subvolume_path_for(id),
            package_changes: Vec::new(),
        }
    }

    fn kontekst(bootowana: Option<&str>, dysk_gib: f64) -> RetentionContext {
        RetentionContext {
            booted_id: bootowana.map(|id| id.to_string()),
            today: "2026-12-15".to_string(),
            btrfs_partition_total_gib: dysk_gib,
        }
    }

    fn plan(
        config: &SnapshotConfig,
        lista: &[SnapshotMeta],
        kontekst: &RetentionContext,
    ) -> RetentionPlan {
        match plan_retention(config, lista, kontekst) {
            Ok(plan) => plan,
            Err(error) => panic!("plan retencji powinien powstać: {error}"),
        }
    }

    fn decyzja<'a>(plan: &'a RetentionPlan, id: &str) -> &'a RetentionDecision {
        match plan.decisions.iter().find(|d| d.snapshot_id == id) {
            Some(decyzja) => decyzja,
            None => panic!("brak decyzji dla migawki {id}"),
        }
    }

    #[test]
    fn bootowana_jest_chroniona_nawet_po_terminie() {
        let lista = vec![
            migawka(
                "20260101-100000",
                "2026-01-01T10:00:00+01:00",
                1.0,
                SnapshotReason::Manual,
            ),
            migawka(
                "20261214-100000",
                "2026-12-14T10:00:00+01:00",
                1.0,
                SnapshotReason::Manual,
            ),
        ];
        let wynik = plan(
            &SnapshotConfig::default(),
            &lista,
            &kontekst(Some("20260101-100000"), 100.0),
        );
        assert_eq!(
            decyzja(&wynik, "20260101-100000").action,
            RetentionAction::Keep
        );
        assert_eq!(
            decyzja(&wynik, "20260101-100000").reason,
            RetentionReason::Booted
        );
        assert!(wynik.remove_order.is_empty());
    }

    #[test]
    fn jedyna_pre_update_jest_chroniona() {
        let lista = vec![
            migawka(
                "20260101-100000",
                "2026-01-01T10:00:00+01:00",
                1.0,
                SnapshotReason::PreUpdate,
            ),
            migawka(
                "20260102-100000",
                "2026-01-02T10:00:00+01:00",
                1.0,
                SnapshotReason::Manual,
            ),
        ];
        let wynik = plan(&SnapshotConfig::default(), &lista, &kontekst(None, 100.0));
        assert_eq!(
            decyzja(&wynik, "20260101-100000").reason,
            RetentionReason::OnlyPreUpdate
        );
        assert_eq!(
            decyzja(&wynik, "20260102-100000").action,
            RetentionAction::Remove
        );
        assert_eq!(wynik.remove_order, vec!["20260102-100000".to_string()]);
    }

    #[test]
    fn uszkodzona_jest_usuwana_pierwsza_a_bootowana_uszkodzona_zostaje() {
        let lista = vec![
            migawka(
                "20260101-100000",
                "2026-01-01T10:00:00+01:00",
                1.0,
                SnapshotReason::Manual,
            ),
            migawka("zepsuta", "nie-data", 1.0, SnapshotReason::Manual),
            migawka(
                "zepsuta-bootowana",
                "też-nie-data",
                1.0,
                SnapshotReason::Manual,
            ),
        ];
        let config = SnapshotConfig {
            max_age_days: 7,
            ..SnapshotConfig::default()
        };
        let wynik = plan(&config, &lista, &kontekst(Some("zepsuta-bootowana"), 100.0));
        // Uszkodzona (niebootowana) odchodzi przed wszystkimi limitami.
        assert_eq!(
            wynik.remove_order.first().map(|s| s.as_str()),
            Some("zepsuta")
        );
        assert_eq!(decyzja(&wynik, "zepsuta").reason, RetentionReason::Damaged);
        assert_eq!(
            decyzja(&wynik, "zepsuta-bootowana").action,
            RetentionAction::Keep
        );
        assert_eq!(
            decyzja(&wynik, "20260101-100000").reason,
            RetentionReason::ExceedsMaxAge
        );
        assert_eq!(
            wynik.remove_order,
            vec!["zepsuta".to_string(), "20260101-100000".to_string()]
        );
    }

    #[test]
    fn wiek_usuwany_od_najstarszej() {
        let lista = vec![
            migawka(
                "c-mlodsza",
                "2026-12-10T10:00:00+01:00",
                1.0,
                SnapshotReason::Manual,
            ),
            migawka(
                "a-najstarsza",
                "2026-11-01T10:00:00+01:00",
                1.0,
                SnapshotReason::Manual,
            ),
            migawka(
                "b-srodkowa",
                "2026-11-20T10:00:00+01:00",
                1.0,
                SnapshotReason::Manual,
            ),
        ];
        // limit 14 dni przy dziś = 2026-12-15: a i b po terminie, c zostaje.
        let wynik = plan(&SnapshotConfig::default(), &lista, &kontekst(None, 100.0));
        assert_eq!(
            wynik.remove_order,
            vec!["a-najstarsza".to_string(), "b-srodkowa".to_string()]
        );
        assert_eq!(decyzja(&wynik, "c-mlodsza").action, RetentionAction::Keep);
    }

    #[test]
    fn liczba_usuwana_od_najstarszej() {
        let lista = vec![
            migawka(
                "20261213-100000",
                "2026-12-13T10:00:00+01:00",
                1.0,
                SnapshotReason::Manual,
            ),
            migawka(
                "20261210-100000",
                "2026-12-10T10:00:00+01:00",
                1.0,
                SnapshotReason::Manual,
            ),
            migawka(
                "20261212-100000",
                "2026-12-12T10:00:00+01:00",
                1.0,
                SnapshotReason::Manual,
            ),
            migawka(
                "20261214-100000",
                "2026-12-14T10:00:00+01:00",
                1.0,
                SnapshotReason::Manual,
            ),
        ];
        let config = SnapshotConfig {
            max_count: 2,
            ..SnapshotConfig::default()
        };
        let wynik = plan(&config, &lista, &kontekst(None, 100.0));
        assert_eq!(
            wynik.remove_order,
            vec!["20261210-100000".to_string(), "20261212-100000".to_string()]
        );
        assert!(wynik
            .decisions
            .iter()
            .all(|d| d.action == RetentionAction::Keep
                || d.reason == RetentionReason::ExceedsMaxCount));
    }

    #[test]
    fn procent_dysku_usuwany_od_najstarszej_az_do_limitu() {
        // Dysk 100 GiB, limit 20%: migawki razem 30 GiB → odejść muszą
        // najstarsze, aż zostanie ≤ 20 GiB (zostają 2 po 10 GiB = 20%).
        let lista = vec![
            migawka(
                "n1",
                "2026-12-12T10:00:00+01:00",
                10.0,
                SnapshotReason::Manual,
            ),
            migawka(
                "n2",
                "2026-12-13T10:00:00+01:00",
                10.0,
                SnapshotReason::Manual,
            ),
            migawka(
                "n3",
                "2026-12-14T10:00:00+01:00",
                10.0,
                SnapshotReason::Manual,
            ),
        ];
        let wynik = plan(&SnapshotConfig::default(), &lista, &kontekst(None, 100.0));
        assert_eq!(wynik.remove_order, vec!["n1".to_string()]);
        assert_eq!(
            decyzja(&wynik, "n1").reason,
            RetentionReason::ExceedsMaxDiskPercent
        );
    }

    #[test]
    fn procent_nie_usuwa_chronionej() {
        // Sama bootowana zajmuje już ponad limit — zostaje mimo to.
        let lista = vec![
            migawka(
                "boot",
                "2026-12-14T10:00:00+01:00",
                50.0,
                SnapshotReason::Manual,
            ),
            migawka(
                "nowa",
                "2026-12-14T11:00:00+01:00",
                1.0,
                SnapshotReason::Manual,
            ),
        ];
        let wynik = plan(
            &SnapshotConfig::default(),
            &lista,
            &kontekst(Some("boot"), 100.0),
        );
        assert_eq!(decyzja(&wynik, "boot").action, RetentionAction::Keep);
        assert_eq!(decyzja(&wynik, "nowa").action, RetentionAction::Remove);
    }

    #[test]
    fn wylaczone_migawki_zostawiaja_wszystko() {
        let lista = vec![migawka(
            "stara",
            "2026-01-01T10:00:00+01:00",
            1.0,
            SnapshotReason::Manual,
        )];
        let config = SnapshotConfig {
            enabled: false,
            ..SnapshotConfig::default()
        };
        let wynik = plan(&config, &lista, &kontekst(None, 100.0));
        assert!(wynik.is_empty_removal());
        assert_eq!(
            wynik.decisions[0].reason,
            RetentionReason::SnapshotsDisabled
        );
    }

    #[test]
    fn duplikat_id_to_blad() {
        let lista = vec![
            migawka(
                "dup",
                "2026-12-14T10:00:00+01:00",
                1.0,
                SnapshotReason::Manual,
            ),
            migawka(
                "dup",
                "2026-12-14T11:00:00+01:00",
                1.0,
                SnapshotReason::Manual,
            ),
        ];
        assert!(
            plan_retention(&SnapshotConfig::default(), &lista, &kontekst(None, 100.0)).is_err()
        );
    }

    #[test]
    fn koniec_do_konca_show_rozmiar_retencja_procentowa() {
        // Cały łańcuch jednej definicji rozmiaru: tekst
        // `btrfs subvolume show` (tu postać legacy: para pól exclusive)
        // → parser → `size_gib` → decyzja.
        use super::super::size::parse_btrfs_subvolume_show_size_gib;

        fn migawka_z_show(id: &str, data: &str, show: &str) -> SnapshotMeta {
            let mut meta = migawka(id, data, 0.0, SnapshotReason::Manual);
            meta.size_gib = match parse_btrfs_subvolume_show_size_gib(show) {
                Ok(gib) => gib,
                Err(error) => panic!("fixture show powinien się parsować: {error}"),
            };
            meta
        }

        // Najstarsza: 14 GiB userdata + 1024 MiB metadata = 15 GiB.
        let najstarsza = migawka_z_show(
            "20261212-100000",
            "2026-12-12T10:00:00+01:00",
            "Userdata exclusive:   14.00 GiB\nMetadata bytes exclusive: 1024.00 MiB\n",
        );
        // Środkowa i najnowsza po 10 GiB (5 GiB + 5120 MiB).
        let srodkowa = migawka_z_show(
            "20261213-100000",
            "2026-12-13T10:00:00+01:00",
            "Userdata exclusive:   5.00 GiB\nMetadata bytes exclusive: 5120.00 MiB\n",
        );
        let najnowsza = migawka_z_show(
            "20261214-100000",
            "2026-12-14T10:00:00+01:00",
            "Userdata exclusive:   5.00 GiB\nMetadata bytes exclusive: 5120.00 MiB\n",
        );
        assert_eq!(najstarsza.size_gib, 15.0);
        assert_eq!(srodkowa.size_gib, 10.0);
        assert_eq!(najnowsza.size_gib, 10.0);

        // Partycja btrfs 100 GiB, domyślny limit 20% = 20 GiB.
        // Razem migawki mają 35 GiB, więc odejść musi najstarsza (15 GiB);
        // po niej zostaje dokładnie 20 GiB, czyli granica limitu.
        let lista = vec![najnowsza, najstarsza, srodkowa];
        let wynik = plan(&SnapshotConfig::default(), &lista, &kontekst(None, 100.0));
        assert_eq!(wynik.remove_order, vec!["20261212-100000".to_string()]);
        assert_eq!(
            decyzja(&wynik, "20261212-100000").reason,
            RetentionReason::ExceedsMaxDiskPercent
        );
        assert_eq!(
            decyzja(&wynik, "20261214-100000").action,
            RetentionAction::Keep
        );
    }

    #[test]
    fn zla_data_kontekstu_to_blad() {
        let zly = RetentionContext {
            booted_id: None,
            today: "15-12-2026".to_string(),
            btrfs_partition_total_gib: 100.0,
        };
        assert!(plan_retention(&SnapshotConfig::default(), &[], &zly).is_err());
    }
}
