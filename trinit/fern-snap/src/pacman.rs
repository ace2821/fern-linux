//! Wykrywanie „dużej aktualizacji" w argumentach pacmana.
//!
//! Wspólne dla `fpkg` (argumenty linii poleceń) i dla trybu `hook-pre`
//! (lista pakietów transakcji ze stdin hooka alpm z `NeedsTargets`).
//!
//! Definicja dużej aktualizacji (decyzja właściciela — automat tylko
//! przed dużą aktualizacją):
//! - pełny upgrade: `-Syu` / `-Syyu` / `-Su` (sync z `-u`), albo
//! - cel krytyczny: `linux*` (linux, linux-zen, linux-lts, linux-cachyos*),
//!   `glibc`, `trinit`, `fpkg`, `fern-snap`.
//!
//! Zapytania (`-Q`, `-Ss`, `-Si`, `-Sl`, `--search`, `--info`...) **nie** są
//! transakcjami i nigdy nie robią migawki. Transakcja bez tych cech
//! (np. `pacman -S nano`) też nie robi migawki.

/// Ile pakietów w transakcji (lista ze stdin hooka) uznajemy za „dużą
/// aktualizację", gdy żaden pakiet nie jest krytyczny. Hook alpm widzi
/// listę pakietów, ale nie oryginalne `-Syu`; goły `pacman -Syu` z reguły
/// niesie dziesiątki pakietów, pojedyncza instalacja — jeden. Próg 20 to
/// świadoma heurystyka „do weryfikacji" (patrz raport końcowy).
pub const LARGE_TRANSACTION_PACKAGE_COUNT: usize = 20;

/// Czy pakiet jest „krytyczny" (`linux*`, glibc, trinit, fpkg, fern-snap)?
/// Nazwa pliku pakietu z `-U` (np. `/x/linux-zen-6.12.pkg.tar.zst`) jest
/// najpierw sprowadzana do nazwy pakietu.
pub fn is_critical_package(name: &str) -> bool {
    let package = package_name_of(name);
    package == "glibc"
        || package == "trinit"
        || package == "fpkg"
        || package == "fern-snap"
        || package.starts_with("linux")
}

/// Sprowadza cel pacmana do nazwy pakietu: bierze basename i obcina
/// sufiks wersji z nazwy pliku (`linux-zen-6.12.4-1.pkg.tar.zst` → `linux-zen`).
fn package_name_of(target: &str) -> String {
    let base = target.rsplit('/').next().unwrap_or(target);
    let base = match base.find(".pkg.tar") {
        Some(index) => &base[..index],
        None => base,
    };
    // Nazwa pliku: `<nazwa>-<cyfra>...` — wersja zaczyna się od cyfry.
    let bytes = base.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'-' {
            if let Some(next) = bytes.get(index + 1) {
                if next.is_ascii_digit() {
                    // Ucinamy tylko, gdy po nazwie jest też pkg-config —
                    // dla czystych nazw (linux-zen) warunek nie zajdzie,
                    // bo po `-zen` nie ma cyfry.
                    return base[..index].to_string();
                }
            }
        }
        index += 1;
    }
    base.to_string()
}

/// Wynik analizy argumentów pacmana.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PacmanAnalysis {
    /// Czy argumenty opisują transakcję (sync-instalacja/-R remove/-U z pliku),
    /// a nie zapytanie (`-Q`, `-Ss`, `-Si`...).
    pub is_transaction: bool,
    /// Czy to duża aktualizacja wg definicji modułu (transakcja + pełny
    /// upgrade albo krytyczny cel).
    pub is_large_update: bool,
    /// Czy był pełny upgrade (`-S...u...` / `--sysupgrade`).
    pub full_upgrade: bool,
    /// Cele pacmana (pakiety) z argumentów, bez flag i ich wartości.
    pub targets: Vec<String>,
    /// Krytyczne cele spośród `targets`.
    pub critical_targets: Vec<String>,
}

/// Długie opcje pacmana biorące wartość w **następnym** argumencie
/// (żeby nie pomylić wartości np. `--root /mnt` z celem pakietu).
const LONG_VALUE_OPTIONS: &[&str] = &[
    "--root",
    "--dbpath",
    "--cachedir",
    "--gpgdir",
    "--logfile",
    "--ignore",
    "--ignoregroup",
    "--print-format",
];

// Krótkie opcje pacmana biorące wartość w następnym argumencie (tylko
// samodzielne tokeny, np. samotne `-r`).
const SHORT_VALUE_OPTIONS: &[char] = &['r', 'b', 'c'];

/// Analizuje argumenty pacmana (bez nazwy programu).
pub fn analyze_pacman_args(args: &[String]) -> PacmanAnalysis {
    let mut has_sync_transaction = false;
    let mut has_remove = false;
    let mut has_upgrade_file = false;
    let mut has_query = false;
    let mut full_upgrade = false;
    let mut targets: Vec<String> = Vec::new();

    let mut index = 0;
    let mut end_of_options = false;
    while index < args.len() {
        let arg = &args[index];
        index += 1;

        if end_of_options {
            targets.push(arg.clone());
            continue;
        }
        if arg == "--" {
            end_of_options = true;
            continue;
        }
        if let Some(long) = arg.strip_prefix("--") {
            let (name, inline_value) = match long.split_once('=') {
                Some((name, value)) => (name, Some(value.to_string())),
                None => (long, None),
            };
            match name {
                "sync" => has_sync_transaction = true,
                "sysupgrade" => {
                    has_sync_transaction = true;
                    full_upgrade = true;
                }
                "refresh" | "needed" | "noconfirm" | "noprogressbar" | "nodeps" | "force"
                | "asexplicit" | "asdeps" | "yes" | "ask" => {}
                "remove" => has_remove = true,
                "upgrade" => has_upgrade_file = true,
                "query" | "search" | "info" | "list" | "group" | "groups" | "deptest" | "files" => {
                    has_query = true
                }
                _ => {}
            }
            // Wartość opcji w następnym argumencie pomijamy jako cel.
            let flag_text = format!("--{name}");
            if inline_value.is_none() && LONG_VALUE_OPTIONS.contains(&flag_text.as_str()) {
                index += 1; // pomiń wartość
            }
            continue;
        }
        if arg.starts_with('-') && arg.len() > 1 {
            let letters: Vec<char> = arg[1..].chars().collect();
            if letters.contains(&'Q') {
                has_query = true;
            }
            // -Ss/-Si/-Sl/-Sg to zapytania sync, nie transakcje.
            let sync_queryish = letters.contains(&'S')
                && letters.iter().any(|c| matches!(c, 's' | 'i' | 'l' | 'g'));
            if sync_queryish {
                has_query = true;
            }
            if letters.contains(&'S') && !sync_queryish {
                has_sync_transaction = true;
                if letters.contains(&'u') {
                    full_upgrade = true;
                }
            }
            if letters.contains(&'R') {
                has_remove = true;
            }
            if letters.contains(&'U') {
                has_upgrade_file = true;
            }
            // Samotne `-r`/`-b`/`-c` biorą wartość z następnego argumentu.
            if letters.len() == 1 && SHORT_VALUE_OPTIONS.contains(&letters[0]) {
                index += 1;
            }
            continue;
        }
        targets.push(arg.clone());
    }

    let critical_targets: Vec<String> = targets
        .iter()
        .filter(|target| is_critical_package(target))
        .cloned()
        .collect();
    let is_transaction = (has_sync_transaction || has_remove || has_upgrade_file) && !has_query;
    PacmanAnalysis {
        is_transaction,
        is_large_update: is_transaction && (full_upgrade || !critical_targets.is_empty()),
        full_upgrade,
        targets,
        critical_targets,
    }
}

/// Czy lista pakietów transakcji (stdin hooka alpm z `NeedsTargets`)
/// oznacza dużą aktualizację: krytyczny pakiet albo co najmniej
/// `LARGE_TRANSACTION_PACKAGE_COUNT` pakietów.
pub fn targets_are_large(targets: &[String]) -> bool {
    targets.iter().any(|t| is_critical_package(t))
        || targets.len() >= LARGE_TRANSACTION_PACKAGE_COUNT
}

#[cfg(test)]
mod tests {
    use super::*;

    fn analiza(args: &[&str]) -> PacmanAnalysis {
        let owned: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        analyze_pacman_args(&owned)
    }

    #[test]
    fn pelny_upgrade_jest_duzy() {
        for args in [
            vec!["-Syu"],
            vec!["-Syyu"],
            vec!["-Su"],
            vec!["-Syu", "nano"],
            vec!["--sync", "--sysupgrade"],
            vec!["--sysupgrade"],
        ] {
            let wynik = analiza(&args);
            assert!(wynik.is_transaction, "args: {args:?}");
            assert!(wynik.is_large_update, "args: {args:?}");
            assert!(wynik.full_upgrade, "args: {args:?}");
        }
    }

    #[test]
    fn krytyczny_pakiet_jest_duzy() {
        for args in [
            vec!["-S", "linux-zen"],
            vec!["-S", "linux"],
            vec!["-S", "linux-cachyos"],
            vec!["-S", "glibc"],
            vec!["-S", "trinit"],
            vec!["-S", "fpkg"],
            vec!["-S", "fern-snap"],
            vec!["-S", "nano", "linux-lts"],
            vec!["-R", "linux-lts"],
            vec!["-U", "/tmp/linux-zen-6.12-1-x86_64.pkg.tar.zst"],
        ] {
            let wynik = analiza(&args);
            assert!(wynik.is_large_update, "args: {args:?}, wynik: {wynik:?}");
            assert!(!wynik.critical_targets.is_empty(), "args: {args:?}");
        }
    }

    #[test]
    fn mala_transakcja_nie_jest_duza() {
        for args in [
            vec!["-S", "nano"],
            vec!["-Sy", "nano", "htop"],
            vec!["-R", "nano"],
        ] {
            let wynik = analiza(&args);
            assert!(wynik.is_transaction, "args: {args:?}");
            assert!(!wynik.is_large_update, "args: {args:?}");
        }
    }

    #[test]
    fn zapytania_nie_sa_transakcja() {
        for args in [
            vec!["-Q"],
            vec!["-Q", "linux-zen"],
            vec!["-Qs", "linux"],
            vec!["-Ss", "linux"],
            vec!["-Si", "linux-zen"],
            vec!["-Sl"],
            vec!["--query", "glibc"],
            vec!["--search", "linux"],
            vec!["--info", "trinit"],
        ] {
            let wynik = analiza(&args);
            assert!(!wynik.is_transaction, "args: {args:?}, wynik: {wynik:?}");
            assert!(!wynik.is_large_update, "args: {args:?}");
        }
    }

    #[test]
    fn wartosci_opcji_nie_sa_celami() {
        let wynik = analiza(&["-S", "nano", "--root", "/mnt/linux-test"]);
        assert_eq!(wynik.targets, vec!["nano".to_string()]);
        assert!(!wynik.is_large_update);
        let wynik = analiza(&["-r", "/mnt", "-S", "glibc"]);
        assert!(wynik.is_large_update, "wynik: {wynik:?}");
    }

    #[test]
    fn wykrywanie_z_listy_hooka() {
        assert!(targets_are_large(&["linux-zen".to_string()]));
        assert!(targets_are_large(&["glibc".to_string()]));
        assert!(!targets_are_large(&["nano".to_string()]));
        let duzo: Vec<String> = (0..25).map(|i| format!("pakiet-{i}")).collect();
        assert!(targets_are_large(&duzo));
        let malo: Vec<String> = (0..3).map(|i| format!("pakiet-{i}")).collect();
        assert!(!targets_are_large(&malo));
    }

    #[test]
    fn nazwy_z_plikow_pakietow() {
        assert!(is_critical_package("linux-zen"));
        assert!(is_critical_package("/x/linux-zen-6.12-1.pkg.tar.zst"));
        assert!(is_critical_package("glibc"));
        assert!(!is_critical_package("nano"));
        // Uwaga: `linux-tools` zaczyna się od linux — glob `linux*` z definicji
        // właściciela go łapie (tak jak linux-api-headers). To świadome.
        assert!(is_critical_package("linux-tools"));
    }
}
