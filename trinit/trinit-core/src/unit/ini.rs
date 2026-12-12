//! Parser formatu INI, którego systemd używa w plikach `.service`.
//!
//! Ten moduł zajmuje się **wyłącznie strukturą pliku**:
//!
//! - sekcje `[Unit]`, `[Service]`, `[Install]`
//! - wpisy `klucz=wartość`
//! - komentarze zaczynające się od `#` lub `;`
//! - kontynuację linii znakiem `\` na końcu
//! - powtórzone klucze (systemd składa je w listy — u nas zostają
//!   jako osobne wpisy, w kolejności)
//!
//! Nie wie, co znaczy `ExecStart` ani `After`. Tłumaczeniem nazw na model
//! usługi zajmuje się wyższa warstwa (etap 2). Dzięki temu ten plik jest
//! mały i łatwy do przetestowania.
//!
//! Świadome uproszczenia wersji 0.1 (opisane w `docs/decyzje.md`):
//!
//! - kontynuacja linii jest sklejana **jednym odstępem** (systemd robi
//!   podobnie; dla list argumentów efekt jest ten sam),
//! - spacje wokół `=` i na końcu wartości są obcinane,
//! - klucz przed pierwszą sekcją to błąd (w prawdziwych plikach Archa
//!   się nie zdarza).

use std::fmt;
use std::path::Path;

/// Cały plik INI: sekcje w kolejności występowania.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IniFile {
    pub sections: Vec<IniSection>,
}

/// Jedna sekcja, np. `[Service]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IniSection {
    /// Nazwa bez nawiasów, np. `"Service"`.
    pub name: String,
    /// Wpisy w kolejności z pliku. Duplikaty **zostają**, bo systemd
    /// traktuje je jako listę (np. kilka linii `After=`).
    pub entries: Vec<IniEntry>,
    /// Numer linii nagłówka (od 1) — do czytelnych błędów.
    pub line: usize,
}

/// Pojedynczy wpis `klucz=wartość`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IniEntry {
    pub key: String,
    pub value: String,
    /// Numer linii, w której zaczyna się wpis (od 1).
    pub line: usize,
}

/// Błąd parsowania. Zawsze z numerem linii, żeby dało się go naprawić.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IniError {
    pub line: usize,
    pub message: String,
}

impl IniError {
    fn new(line: usize, message: impl Into<String>) -> Self {
        Self {
            line,
            message: message.into(),
        }
    }
}

impl fmt::Display for IniError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "linia {}: {}", self.line, self.message)
    }
}

impl std::error::Error for IniError {}

/// Błąd wczytywania pliku z dysku (I/O albo błąd składni).
#[derive(Debug)]
pub enum LoadError {
    Io(std::io::Error),
    Ini(IniError),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Io(e) => write!(f, "nie udało się wczytać pliku: {e}"),
            LoadError::Ini(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for LoadError {}

impl From<std::io::Error> for LoadError {
    fn from(e: std::io::Error) -> Self {
        LoadError::Io(e)
    }
}

impl From<IniError> for LoadError {
    fn from(e: IniError) -> Self {
        LoadError::Ini(e)
    }
}

impl IniFile {
    /// Pierwsza sekcja o podanej nazwie (rozróżniamy wielkość liter,
    /// tak jak systemd).
    pub fn section(&self, name: &str) -> Option<&IniSection> {
        self.sections.iter().find(|s| s.name == name)
    }

    /// Nazwy wszystkich sekcji w kolejności — przydatne do diagnostyki.
    pub fn section_names(&self) -> Vec<&str> {
        self.sections.iter().map(|s| s.name.as_str()).collect()
    }
}

impl IniSection {
    /// Pierwsza wartość klucza (albo `None`).
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|e| e.key == key)
            .map(|e| e.value.as_str())
    }

    /// Wszystkie wartości klucza w kolejności. systemd sumuje powtórzone
    /// klucze, np. `After=a.service` + `After=b.service`.
    pub fn get_all(&self, key: &str) -> Vec<&str> {
        self.entries
            .iter()
            .filter(|e| e.key == key)
            .map(|e| e.value.as_str())
            .collect()
    }

    /// Czy klucz w ogóle występuje (nawet z pustą wartością).
    pub fn has(&self, key: &str) -> bool {
        self.entries.iter().any(|e| e.key == key)
    }
}

/// Wczytuje i parsuje plik `.service` z dysku.
///
/// To tylko odczyt — nigdy nie modyfikujemy plików z pakietów.
pub fn load_file(path: impl AsRef<Path>) -> Result<IniFile, LoadError> {
    let text = std::fs::read_to_string(path)?;
    Ok(parse(&text)?)
}

/// Parsuje tekst pliku INI.
pub fn parse(text: &str) -> Result<IniFile, IniError> {
    let mut file = IniFile::default();
    let mut current: Option<IniSection> = None;

    for (line_no, logical) in logical_lines(text) {
        let line = logical.trim();

        // Puste linie i komentarze pomijamy. Komentarz to `#` albo `;`
        // na początku linii (po spacjach) — wewnątrz wartości `#` jest
        // zwykłym znakiem.
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }

        // Nagłówek sekcji: [Nazwa]
        if line.starts_with('[') {
            if !line.ends_with(']') {
                return Err(IniError::new(
                    line_no,
                    "nagłówek sekcji musi kończyć się znakiem `]`",
                ));
            }
            let name = line[1..line.len() - 1].trim().to_string();
            if name.is_empty() {
                return Err(IniError::new(line_no, "nazwa sekcji nie może być pusta"));
            }
            // Zamykamy poprzednią sekcję.
            if let Some(section) = current.take() {
                file.sections.push(section);
            }
            current = Some(IniSection {
                name,
                entries: Vec::new(),
                line: line_no,
            });
            continue;
        }

        // Wpis klucz=wartość. Dzielimy na **pierwszym** `=`, bo wartości
        // mogą zawierać `=` (np. Environment=A=B).
        let Some(eq) = line.find('=') else {
            return Err(IniError::new(
                line_no,
                format!("oczekiwano `klucz=wartość`, a jest: `{line}`"),
            ));
        };

        let key = line[..eq].trim();
        let value = line[eq + 1..].trim();

        if key.is_empty() {
            return Err(IniError::new(
                line_no,
                "klucz przed znakiem `=` nie może być pusty",
            ));
        }
        // Klucze systemd to litery, cyfry, `-` i `_`. Spacja w środku
        // prawie zawsze oznacza literówkę, więc od razu zgłaszamy błąd.
        if key.chars().any(|c| c.is_whitespace()) {
            return Err(IniError::new(
                line_no,
                format!("klucz `{key}` nie może zawierać spacji"),
            ));
        }

        let Some(section) = current.as_mut() else {
            return Err(IniError::new(
                line_no,
                format!("klucz `{key}` występuje przed pierwszą sekcją, np. przed `[Unit]`"),
            ));
        };

        section.entries.push(IniEntry {
            key: key.to_string(),
            value: value.to_string(),
            line: line_no,
        });
    }

    // Nie zapomnij o ostatniej sekcji.
    if let Some(section) = current.take() {
        file.sections.push(section);
    }

    Ok(file)
}

/// Skleja fizyczne linie w logiczne, obsługując `\` na końcu.
///
/// Zwraca pary `(numer pierwszej linii, tekst logicznej linii)`.
/// Numer linii liczymy od 1, żeby komunikaty błędów pasowały do edytora.
fn logical_lines(text: &str) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, String)> = Vec::new();
    let mut buffer = String::new();
    let mut start_line = 0usize;
    let mut in_continuation = false;

    for (idx, raw) in text.lines().enumerate() {
        let line_no = idx + 1;
        // Obsługa plików z Windows: usuwamy końcowe `\r`.
        let raw = raw.strip_suffix('\r').unwrap_or(raw);

        let trimmed_start = raw.trim_start();
        let is_comment = trimmed_start.starts_with('#') || trimmed_start.starts_with(';');

        // Komentarza nie kontynuujemy — inaczej `\` w komentarzu
        // „zjadłby” następną linię, czego nikt by się nie spodziewał.
        if !is_comment && raw.trim_end().ends_with('\\') {
            if !in_continuation {
                start_line = line_no;
                in_continuation = true;
            }
            let without_backslash = raw.trim_end();
            buffer.push_str(&without_backslash[..without_backslash.len() - 1]);
            buffer.push(' ');
            continue;
        }

        if in_continuation {
            buffer.push_str(raw);
            out.push((start_line, std::mem::take(&mut buffer)));
            in_continuation = false;
        } else {
            out.push((line_no, raw.to_string()));
        }
    }

    // Plik kończy się `\` — oddajemy to, co zebraliśmy, zamiast gubić.
    if in_continuation {
        out.push((start_line, buffer));
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn czyta_proste_sekcje_i_klucze() {
        let ini = parse(
            "[Unit]\n\
             Description = System bus\n\
             \n\
             [Service]\n\
             ExecStart = /usr/bin/dbus-daemon --system\n",
        )
        .unwrap();

        assert_eq!(ini.section_names(), vec!["Unit", "Service"]);
        assert_eq!(
            ini.section("Unit").unwrap().get("Description"),
            Some("System bus")
        );
        assert_eq!(
            ini.section("Service").unwrap().get("ExecStart"),
            Some("/usr/bin/dbus-daemon --system")
        );
        assert_eq!(ini.section("Install"), None);
    }

    #[test]
    fn pomija_komentarze_i_puste_linie() {
        let ini = parse(
            "# komentarz\n\
             ; też komentarz\n\
             [Unit]\n\
             \n\
             Description=Test\n",
        )
        .unwrap();

        assert_eq!(ini.sections.len(), 1);
        assert_eq!(ini.section("Unit").unwrap().entries.len(), 1);
    }

    #[test]
    fn zachowuje_powtorzone_klucze_w_kolejnosci() {
        let ini = parse(
            "[Unit]\n\
             After=a.service\n\
             After=b.service\n\
             After=c.service\n",
        )
        .unwrap();

        let unit = ini.section("Unit").unwrap();
        assert_eq!(
            unit.get_all("After"),
            vec!["a.service", "b.service", "c.service"]
        );
        // `get` zwraca tylko pierwszą wartość.
        assert_eq!(unit.get("After"), Some("a.service"));
    }

    #[test]
    fn skleja_kontynuacje_linii() {
        let ini = parse(
            "[Service]\n\
             ExecStart=/bin/echo jeden \\\n\
                       dwa \\\n\
                       trzy\n",
        )
        .unwrap();

        let value = ini.section("Service").unwrap().get("ExecStart").unwrap();
        // Sklejamy jednym odstępem — dla listy argumentów to bez różnicy.
        assert_eq!(value, "/bin/echo jeden  dwa  trzy");
    }

    #[test]
    fn numer_linii_wskazuje_poczatek_kontynuacji() {
        let ini = parse(
            "[Service]\n\
             ExecStart=/bin/echo \\\n\
             dwa\n",
        )
        .unwrap();

        let entry = &ini.section("Service").unwrap().entries[0];
        assert_eq!(entry.line, 2);
    }

    #[test]
    fn wartosc_moze_zawierac_znak_rownosci() {
        let ini = parse("[Service]\nEnvironment=A=B\n").unwrap();
        assert_eq!(
            ini.section("Service").unwrap().get("Environment"),
            Some("A=B")
        );
    }

    #[test]
    fn pusta_wartosc_jest_dozwolona() {
        let ini = parse("[Service]\nExecStart=\n").unwrap();
        let section = ini.section("Service").unwrap();
        assert!(section.has("ExecStart"));
        assert_eq!(section.get("ExecStart"), Some(""));
    }

    #[test]
    fn obsluguje_konce_linii_z_windows() {
        let ini = parse("[Unit]\r\nDescription=Test\r\n").unwrap();
        assert_eq!(
            ini.section("Unit").unwrap().get("Description"),
            Some("Test")
        );
    }

    #[test]
    fn blad_gdy_brak_znaku_rownosci() {
        let err = parse("[Unit]\nDescription\n").unwrap_err();
        assert_eq!(err.line, 2);
        assert!(err.message.contains("klucz=wartość"), "{}", err.message);
    }

    #[test]
    fn blad_gdy_klucz_przed_sekcja() {
        let err = parse("Description=Test\n").unwrap_err();
        assert_eq!(err.line, 1);
        assert!(err.message.contains("przed pierwszą sekcją"));
    }

    #[test]
    fn blad_gdy_nazwa_sekcji_pusta() {
        let err = parse("[   ]\n").unwrap_err();
        assert_eq!(err.line, 1);
        assert!(err.message.contains("nazwa sekcji"));
    }

    #[test]
    fn blad_gdy_naglowek_nie_zamkniety() {
        let err = parse("[Unit\nDescription=Test\n").unwrap_err();
        assert_eq!(err.line, 1);
        assert!(err.message.contains("]"));
    }

    #[test]
    fn komentarz_z_backslashem_nie_skleja_linii() {
        let ini = parse(
            "[Unit]\n\
             # komentarz z backslashem \\\n\
             Description=Test\n",
        )
        .unwrap();

        assert_eq!(
            ini.section("Unit").unwrap().get("Description"),
            Some("Test")
        );
    }

    #[test]
    fn nazwa_sekcji_moze_zawierac_kropke_i_myslnik() {
        let ini = parse("[X-Custom.Section]\nA=1\n").unwrap();
        assert_eq!(ini.section_names(), vec!["X-Custom.Section"]);
    }

    #[test]
    fn dwabackslashe_na_koncu_zostawiaja_jeden_znak() {
        // Linia kończy się dwoma backslashami: jeden „ucieka”, drugi
        // zostaje w wartości. To nasze zachowanie — do porównania
        // z systemd (wpis w docs/decyzje.md).
        let ini = parse("[Service]\nExecStart=/bin/echo a\\\\\n  b\n").unwrap();
        let value = ini.section("Service").unwrap().get("ExecStart").unwrap();
        assert!(value.starts_with("/bin/echo a\\"), "wartość: {value:?}");
        assert!(value.trim_end().ends_with('b'), "wartość: {value:?}");
    }
}
