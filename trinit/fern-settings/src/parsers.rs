//! Parsery wyjścia zewnętrznych narzędzi (czyste funkcje, bez GTK).
//!
//! Każda funkcja przyjmuje tekst wyjścia polecenia albo mapę plików
//! sysfs i zwraca struktury do wyświetlenia. Dzięki temu da się je
//! testować na przykładowych tekstach bez sesji Wayland ani sprzętu.

use std::collections::BTreeMap;

// ---------------------------------------------------------------------------
// Monitory (`wlr-randr`)
// ---------------------------------------------------------------------------

/// Jeden tryb monitora z `wlr-randr`.
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorMode {
    pub width: u32,
    pub height: u32,
    /// Odświeżanie jako tekst z wyjścia, np. `119.999001` (dokładnie tak,
    /// jak oczekuje `wlr-randr --mode WxH@<refresh>Hz`).
    pub refresh_text: String,
    pub refresh_hz: f64,
    pub preferred: bool,
    pub current: bool,
}

impl MonitorMode {
    /// Tekst argumentu `--mode`, np. `2560x1440@119.999001Hz`.
    pub fn mode_arg(&self) -> String {
        format!("{}x{}@{}Hz", self.width, self.height, self.refresh_text)
    }

    /// Etykieta do listy: `2560×1440 @ 120 Hz` (+ marker bieżącego).
    pub fn label(&self) -> String {
        let mut text = format!("{}×{} @ {:.0} Hz", self.width, self.height, self.refresh_hz);
        if self.current {
            text.push_str(" (bieżący)");
        } else if self.preferred {
            text.push_str(" (preferowany)");
        }
        text
    }
}

/// Jedno wyjście (monitor) z `wlr-randr`.
#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    pub name: String,
    pub description: String,
    pub enabled: bool,
    pub position: String,
    pub modes: Vec<MonitorMode>,
}

impl Monitor {
    /// Bieżący tryb, o ile wyjście jest włączone i tryb oznaczono.
    pub fn current_mode(&self) -> Option<&MonitorMode> {
        self.modes.iter().find(|mode| mode.current)
    }
}

/// Parsuje pełne wyjście `wlr-randr`.
pub fn parse_wlr_randr(text: &str) -> Vec<Monitor> {
    let mut monitors: Vec<Monitor> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !line.starts_with(char::is_whitespace) && line.contains('"') {
            // Nagłówek: `HDMI-A-1 "Samsung ... (HDMI-A-1)"`
            let name = line.split_whitespace().next().unwrap_or("").to_string();
            let description = line.split('"').nth(1).unwrap_or("").trim().to_string();
            if !name.is_empty() {
                monitors.push(Monitor {
                    name,
                    description,
                    enabled: false,
                    position: String::new(),
                    modes: Vec::new(),
                });
            }
            continue;
        }
        let Some(monitor) = monitors.last_mut() else {
            continue;
        };
        if let Some(value) = trimmed.strip_prefix("Enabled:") {
            monitor.enabled = value.trim() == "yes";
        } else if let Some(value) = trimmed.strip_prefix("Position:") {
            monitor.position = value.trim().to_string();
        } else if let Some(mode) = parse_monitor_mode(trimmed) {
            monitor.modes.push(mode);
        }
    }
    monitors
}

/// Parsuje jedną linię trybu: `2560x1440 px, 119.999001 Hz (preferred, current)`.
fn parse_monitor_mode(line: &str) -> Option<MonitorMode> {
    let (size, rest) = line.split_once(" px,")?;
    let (width_text, height_text) = size.trim().split_once('x')?;
    let width: u32 = width_text.trim().parse().ok()?;
    let height: u32 = height_text.trim().parse().ok()?;
    let refresh_text = rest
        .trim()
        .strip_suffix(" Hz")
        .or_else(|| rest.trim().split(" Hz").next())
        .unwrap_or("")
        .trim()
        .to_string();
    let refresh_hz: f64 = refresh_text.parse().ok()?;
    Some(MonitorMode {
        width,
        height,
        refresh_text,
        refresh_hz,
        preferred: line.contains("preferred"),
        current: line.contains("current"),
    })
}

// ---------------------------------------------------------------------------
// WiFi (`nmcli -t -f IN-USE,SSID,SIGNAL,SECURITY device wifi list`)
// ---------------------------------------------------------------------------

/// Jedna sieć WiFi z listy `nmcli`.
#[derive(Debug, Clone, PartialEq)]
pub struct WifiNetwork {
    pub in_use: bool,
    pub ssid: String,
    pub signal: i32,
    pub security: String,
}

impl WifiNetwork {
    /// Czy sieć jest otwarta (bez hasła). `nmcli` wypisuje wtedy `--`.
    pub fn is_open(&self) -> bool {
        self.security.is_empty() || self.security == "--"
    }
}

/// Dzieli linię terse `nmcli` po nieescapowanych dwukropkach.
fn split_terse(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some(next) => current.push(next),
                None => current.push('\\'),
            }
        } else if ch == ':' {
            fields.push(std::mem::take(&mut current));
        } else {
            current.push(ch);
        }
    }
    fields.push(current);
    fields
}

/// Parsuje `nmcli -t -f IN-USE,SSID,SIGNAL,SECURITY device wifi list`.
pub fn parse_nmcli_wifi(text: &str) -> Vec<WifiNetwork> {
    let mut networks = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let fields = split_terse(line);
        if fields.len() < 4 {
            continue;
        }
        networks.push(WifiNetwork {
            in_use: fields[0].trim() == "*",
            ssid: fields[1].clone(),
            signal: fields[2].trim().parse().unwrap_or(0),
            security: fields[3].trim().to_string(),
        });
    }
    networks
}

// ---------------------------------------------------------------------------
// Dźwięk (`wpctl status`)
// ---------------------------------------------------------------------------

/// Jedno urządzenie audio (sink/source) z `wpctl status`.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioDevice {
    pub id: u32,
    pub name: String,
    pub active: bool,
    pub volume: Option<f64>,
}

/// Parsuje sekcje Sinks/Sources z `wpctl status` (tylko część Audio).
pub fn parse_wpctl_status(text: &str) -> (Vec<AudioDevice>, Vec<AudioDevice>) {
    #[derive(PartialEq, Clone, Copy)]
    enum Section {
        None,
        Sinks,
        Sources,
        Other,
    }
    let mut sinks = Vec::new();
    let mut sources = Vec::new();
    let mut in_audio = false;
    let mut section = Section::None;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed == "Audio" {
            in_audio = true;
            section = Section::None;
            continue;
        }
        if trimmed == "Video" {
            in_audio = false;
            section = Section::None;
            continue;
        }
        if !in_audio {
            continue;
        }
        if trimmed.contains("Sinks:") {
            section = Section::Sinks;
            continue;
        }
        if trimmed.contains("Sources:") {
            section = Section::Sources;
            continue;
        }
        if trimmed.contains("Devices:")
            || trimmed.contains("Filters:")
            || trimmed.contains("Streams:")
        {
            section = Section::Other;
            continue;
        }
        if section != Section::Sinks && section != Section::Sources {
            continue;
        }
        if let Some(device) = parse_wpctl_device_line(line) {
            if section == Section::Sinks {
                sinks.push(device);
            } else {
                sources.push(device);
            }
        }
    }
    (sinks, sources)
}

/// Parsuje jedną linię urządzenia, np. `│  *   62. Speaker [vol: 0.59]`.
fn parse_wpctl_device_line(line: &str) -> Option<AudioDevice> {
    let cleaned = line.trim_start_matches([' ', '│', '├', '└', '-']);
    let (active, rest) = match cleaned.strip_prefix('*') {
        Some(rest) => (true, rest.trim_start()),
        None => (false, cleaned),
    };
    let (id_text, after_id) = rest.split_once('.')?;
    let id: u32 = id_text.trim().parse().ok()?;
    let mut name = after_id.trim().to_string();
    let mut volume = None;
    if let Some(vol_start) = name.find("[vol:") {
        let vol_part = &name[vol_start + "[vol:".len()..];
        volume = vol_part
            .trim_start()
            .trim_end_matches([' ', ']'])
            .split_whitespace()
            .next()
            .and_then(|value| value.parse().ok());
        name.truncate(vol_start);
        name = name.trim().to_string();
    } else if let Some(bracket) = name.find(" [") {
        name.truncate(bracket);
        name = name.trim().to_string();
    }
    if name.is_empty() {
        return None;
    }
    Some(AudioDevice {
        id,
        name,
        active,
        volume,
    })
}

/// Parsuje `wpctl get-volume`, np. `Volume: 0.59 [MUTED]` → (59, true).
pub fn parse_wpctl_volume(text: &str) -> (i32, bool) {
    let muted = text.to_uppercase().contains("MUTED");
    let percent = text
        .split_whitespace()
        .find_map(|token| token.parse::<f64>().ok())
        .map(|value| (value * 100.0).round() as i32);
    (percent.unwrap_or(50), muted)
}

// ---------------------------------------------------------------------------
// Bluetooth (`bluetoothctl show` / `devices Paired`)
// ---------------------------------------------------------------------------

/// Stan kontrolera Bluetooth z `bluetoothctl show`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BluetoothInfo {
    pub powered: Option<bool>,
    pub address: Option<String>,
}

/// Parsuje `bluetoothctl show`.
pub fn parse_bluetooth_show(text: &str) -> BluetoothInfo {
    let mut info = BluetoothInfo::default();
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Controller ") {
            if info.address.is_none() {
                info.address = rest.split_whitespace().next().map(str::to_string);
            }
        } else if let Some(value) = trimmed.strip_prefix("Powered:") {
            info.powered = Some(value.trim() == "yes");
        } else if let Some(value) = trimmed.strip_prefix("PowerState:") {
            if info.powered.is_none() {
                info.powered = Some(value.trim() == "on");
            }
        }
    }
    info
}

/// Parsuje `bluetoothctl devices Paired` → lista (MAC, nazwa).
pub fn parse_bluetooth_devices(text: &str) -> Vec<(String, String)> {
    let mut devices = Vec::new();
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix("Device ") else {
            continue;
        };
        let mut parts = rest.splitn(2, char::is_whitespace);
        let Some(mac) = parts.next() else { continue };
        if mac.is_empty() {
            continue;
        }
        let name = parts.next().unwrap_or("").trim().to_string();
        devices.push((
            mac.to_string(),
            if name.is_empty() {
                mac.to_string()
            } else {
                name
            },
        ));
    }
    devices
}

// ---------------------------------------------------------------------------
// Bateria (`/sys/class/power_supply/BAT*`)
// ---------------------------------------------------------------------------

/// Dane baterii zebrane z sysfs (wartości tekstowe parsowane raz).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BatteryInfo {
    pub capacity: Option<i32>,
    pub status: String,
    pub energy_now: Option<i64>,
    pub energy_full: Option<i64>,
    pub power_now: Option<i64>,
}

impl BatteryInfo {
    /// Szacunek czasu: do rozładowania albo do pełna, np. `3h 07m`.
    pub fn time_estimate(&self) -> String {
        let power = self.power_now.unwrap_or(0);
        if power <= 0 {
            return "—".to_string();
        }
        let energy = if self.status.contains("Discharging") {
            self.energy_now
        } else if self.status.contains("Charging") && !self.status.contains("Not charging") {
            match (self.energy_full, self.energy_now) {
                (Some(full), Some(now)) if full > now => Some(full - now),
                _ => None,
            }
        } else {
            None
        };
        let Some(energy) = energy else {
            return "—".to_string();
        };
        // energy_* (µWh) i power_* (µW) mają tę samą jednostkę ilorazu: godziny.
        let minutes = ((energy as f64) * 60.0 / power as f64).round() as i64;
        format!("{}h {:02}m", minutes / 60, minutes % 60)
    }

    /// Etykieta czasu zależna od statusu.
    pub fn time_label(&self) -> String {
        if self.power_now.unwrap_or(0) <= 0 {
            return "—".to_string();
        }
        let estimate = self.time_estimate();
        if estimate == "—" {
            return estimate;
        }
        if self.status.contains("Discharging") {
            format!("{estimate} do rozładowania")
        } else if self.status.contains("Charging") && !self.status.contains("Not charging") {
            format!("{estimate} do pełna")
        } else {
            estimate
        }
    }
}

/// Buduje [`BatteryInfo`] z mapy nazw plików sysfs na ich treści.
pub fn battery_from_map(files: &BTreeMap<String, String>) -> BatteryInfo {
    let parse_i64 = |key: &str| {
        files
            .get(key)
            .and_then(|value| value.trim().parse::<i64>().ok())
    };
    BatteryInfo {
        capacity: parse_i64("capacity").map(|value| value as i32),
        status: files
            .get("status")
            .map(|value| value.trim().to_string())
            .unwrap_or_default(),
        energy_now: parse_i64("energy_now"),
        energy_full: parse_i64("energy_full"),
        power_now: parse_i64("power_now"),
    }
}

// ---------------------------------------------------------------------------
// Klawiatura / locale (`/etc/vconsole.conf`, `/etc/locale.conf`)
// ---------------------------------------------------------------------------

/// Parsuje plik `KLUCZ=wartość` (komentarze `#` i `;` pomijane).
pub fn parse_kv(text: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            if !key.is_empty() {
                map.insert(key.to_string(), value.trim().to_string());
            }
        }
    }
    map
}

/// Wyciąga strefę z celu dowiązania `/etc/localtime`, np.
/// `/usr/share/zoneinfo/Europe/Warsaw` → `Europe/Warsaw`.
pub fn timezone_from_localtime_target(target: &str) -> Option<String> {
    let zone = target.strip_prefix("/usr/share/zoneinfo/")?.trim();
    if zone.is_empty() || zone.starts_with("posix/") || zone.starts_with("right/") {
        return None;
    }
    Some(zone.to_string())
}

// ---------------------------------------------------------------------------
// Jasność (`brightnessctl`)
// ---------------------------------------------------------------------------

/// Procent jasności z bieżącej i maksymalnej wartości `brightnessctl`.
pub fn brightness_percent(current: i64, max: i64) -> Option<i32> {
    if max <= 0 {
        return None;
    }
    let percent = (current * 100 + max - 1) / max;
    Some(percent.clamp(0, 100) as i32)
}

// ---------------------------------------------------------------------------
// Skróty labwc (`rc.xml`, tylko odczyt)
// ---------------------------------------------------------------------------

/// Jeden skrót klawiszowy z `rc.xml` labwc.
#[derive(Debug, Clone, PartialEq)]
pub struct Keybind {
    pub key: String,
    pub description: String,
}

/// Wyciąga atrybut `nazwa="wartość"` z fragmentu znacznika XML.
fn xml_attr(fragment: &str, name: &str) -> Option<String> {
    let pattern = format!("{name}=\"");
    let start = fragment.find(&pattern)? + pattern.len();
    let rest = &fragment[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

/// Parsuje `<keybind key="...">` z `rc.xml` (bez parsera XML, tylko odczyt).
pub fn parse_labwc_keybinds(text: &str) -> Vec<Keybind> {
    let mut result = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("<keybind") {
        let after = &rest[start..];
        let Some(tag_end) = after.find('>') else {
            break;
        };
        let open_tag = &after[..tag_end];
        let Some(key) = xml_attr(open_tag, "key") else {
            rest = &after[tag_end + 1..];
            continue;
        };
        let body_start = tag_end + 1;
        let body_end = after[body_start..]
            .find("</keybind>")
            .map(|idx| body_start + idx)
            .unwrap_or(after.len());
        let body = &after[body_start..body_end];
        let mut parts: Vec<String> = Vec::new();
        let mut action_rest = body;
        while let Some(action_start) = action_rest.find("<action") {
            let segment = &action_rest[action_start..];
            let Some(segment_end) = segment.find('>') else {
                break;
            };
            let tag = &segment[..segment_end];
            let action_name = xml_attr(tag, "name").unwrap_or_default();
            let command = xml_attr(tag, "command");
            let description = match command {
                Some(cmd) if !cmd.is_empty() => format!("{action_name} {cmd}"),
                _ => action_name,
            };
            if !description.trim().is_empty() {
                parts.push(description);
            }
            action_rest = &segment[segment_end + 1..];
        }
        result.push(Keybind {
            key,
            description: parts.join("; "),
        });
        rest = &after[body_end..];
    }
    result
}

// ---------------------------------------------------------------------------
// Aktualizacje (`pacman -Qu`)
// ---------------------------------------------------------------------------

/// Liczba dostępnych aktualizacji z `pacman -Qu` (niepuste linie).
pub fn pacman_updates_count(text: &str) -> usize {
    text.lines().filter(|line| !line.trim().is_empty()).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    const WLR_RANDR: &str = r#"HDMI-A-1 "Samsung Electric Company Odyssey G61SD HNAY900047 (HDMI-A-1)"
  Make: Samsung Electric Company
  Enabled: yes
  Modes:
    2560x1440 px, 119.999001 Hz (preferred, current)
    2560x1440 px, 59.999001 Hz
    1920x1080 px, 60.000000 Hz
  Position: 0,0
  Scale: 1.000000
eDP-1 "AU Optronics 0x559C (eDP-1)"
  Enabled: no
  Position: -1920,0
"#;

    #[test]
    fn parsuje_wlr_randr() {
        let monitors = parse_wlr_randr(WLR_RANDR);
        assert_eq!(monitors.len(), 2);
        let hdmi = &monitors[0];
        assert_eq!(hdmi.name, "HDMI-A-1");
        assert!(hdmi.enabled);
        assert_eq!(hdmi.position, "0,0");
        assert_eq!(hdmi.modes.len(), 3);
        let current = hdmi.current_mode().expect("bieżący tryb");
        assert_eq!((current.width, current.height), (2560, 1440));
        assert!(current.preferred);
        assert_eq!(current.mode_arg(), "2560x1440@119.999001Hz");
        assert_eq!(current.label(), "2560×1440 @ 120 Hz (bieżący)");
        let edp = &monitors[1];
        assert_eq!(edp.name, "eDP-1");
        assert!(!edp.enabled);
        assert!(edp.current_mode().is_none());
        assert!(parse_wlr_randr("").is_empty());
    }

    #[test]
    fn parsuje_nmcli_wifi_terse() {
        let text = "*:OstNet-b77e66:53:WPA2\n:Free Wifi\\:5G:81:--\n*:Dom:100:WPA1 WPA2\n";
        let nets = parse_nmcli_wifi(text);
        assert_eq!(nets.len(), 3);
        assert!(nets[0].in_use);
        assert_eq!(nets[0].ssid, "OstNet-b77e66");
        assert_eq!(nets[0].signal, 53);
        assert_eq!(nets[0].security, "WPA2");
        assert!(!nets[1].in_use);
        assert_eq!(nets[1].ssid, "Free Wifi:5G");
        assert!(nets[1].is_open());
        assert_eq!(nets[2].signal, 100);
        assert!(parse_nmcli_wifi("").is_empty());
        assert!(parse_nmcli_wifi("zla linia\n").is_empty());
    }

    const WPCTL: &str = r#"PipeWire 'pipewire-0' [1.6.12]
Audio
 ├─ Devices:
 │      50. Kontroler audio [alsa]
 ├─ Sinks:
 │      59. Wyjście HDMI [vol: 1.00]
 │  *   62. Głośniki [vol: 0.59]
 ├─ Sources:
 │      63. Mikrofon [vol: 1.00]
 │  *   64. Mikrofon cyfrowy [vol: 1.00]
 ├─ Filters:
 └─ Streams:
Video
 ├─ Sinks:
 └─ Sources:
  *   80. Kamera
"#;

    #[test]
    fn parsuje_wpctl_status() {
        let (sinks, sources) = parse_wpctl_status(WPCTL);
        assert_eq!(sinks.len(), 2);
        assert_eq!(sinks[1].id, 62);
        assert!(sinks[1].active);
        assert_eq!(sinks[1].name, "Głośniki");
        assert_eq!(sinks[1].volume, Some(0.59));
        assert!(!sinks[0].active);
        assert_eq!(sources.len(), 2);
        assert!(sources[1].active);
        assert_eq!(sources[1].id, 64);
        // Sekcja Video nie trafia do źródeł audio.
        assert!(sources.iter().all(|dev| dev.id != 80));
        assert_eq!(parse_wpctl_volume("Volume: 0.59 [MUTED]"), (59, true));
        assert_eq!(parse_wpctl_volume("Volume: 1.00"), (100, false));
    }

    #[test]
    fn parsuje_bluetooth() {
        let show = "Controller CC:47:40:F5:3D:67 (public)\n\tPowered: yes\n\tPowerState: on\n";
        let info = parse_bluetooth_show(show);
        assert_eq!(info.address.as_deref(), Some("CC:47:40:F5:3D:67"));
        assert_eq!(info.powered, Some(true));
        let off = parse_bluetooth_show("Controller AA:BB (public)\n\tPowered: no\n");
        assert_eq!(off.powered, Some(false));
        let devices = parse_bluetooth_devices(
            "Device 14:06:A7:99:D1:7B WH-CH520\nDevice 5D:65:FA:16:81:AC Polaroid P1\n",
        );
        assert_eq!(devices.len(), 2);
        assert_eq!(
            devices[0],
            ("14:06:A7:99:D1:7B".to_string(), "WH-CH520".to_string())
        );
        assert_eq!(devices[1].1, "Polaroid P1");
    }

    #[test]
    fn bateria_liczy_procent_i_czas() {
        let mut files = BTreeMap::new();
        files.insert("capacity".to_string(), "77\n".to_string());
        files.insert("status".to_string(), "Discharging\n".to_string());
        files.insert("energy_now".to_string(), "15000000".to_string());
        files.insert("energy_full".to_string(), "30000000".to_string());
        files.insert("power_now".to_string(), "5000000".to_string());
        let battery = battery_from_map(&files);
        assert_eq!(battery.capacity, Some(77));
        // 15 Wh / 5 W = 3h.
        assert_eq!(battery.time_estimate(), "3h 00m");
        assert_eq!(battery.time_label(), "3h 00m do rozładowania");

        files.insert("status".to_string(), "Charging".to_string());
        let charging = battery_from_map(&files);
        assert_eq!(charging.time_label(), "3h 00m do pełna");

        files.insert("power_now".to_string(), "0".to_string());
        let idle = battery_from_map(&files);
        assert_eq!(idle.time_estimate(), "—");
        assert_eq!(BatteryInfo::default().capacity, None);
    }

    #[test]
    fn parsuje_vconsole_locale_i_strefe() {
        let vconsole = "# komentarz\nKEYMAP=pl2\nXKBLAYOUT=pl\nXKBMODEL=pc105\n";
        let map = parse_kv(vconsole);
        assert_eq!(map.get("KEYMAP").map(String::as_str), Some("pl2"));
        assert_eq!(map.get("XKBLAYOUT").map(String::as_str), Some("pl"));
        let locale = parse_kv("LANG=pl_PL.UTF-8\n; komentarz\n");
        assert_eq!(locale.get("LANG").map(String::as_str), Some("pl_PL.UTF-8"));
        assert_eq!(
            timezone_from_localtime_target("/usr/share/zoneinfo/Europe/Warsaw").as_deref(),
            Some("Europe/Warsaw")
        );
        assert_eq!(
            timezone_from_localtime_target("/usr/share/zoneinfo/Poland").as_deref(),
            Some("Poland")
        );
        assert_eq!(timezone_from_localtime_target("/etc/localtime"), None);
    }

    #[test]
    fn jasnosc_w_procentach() {
        assert_eq!(brightness_percent(67200, 96000), Some(70));
        assert_eq!(brightness_percent(1, 3), Some(34));
        assert_eq!(brightness_percent(0, 96000), Some(0));
        assert_eq!(brightness_percent(10, 0), None);
    }

    #[test]
    fn parsuje_skroty_labwc() {
        let xml = r#"<labwc_config>
  <keyboard>
    <keybind key="W-Return">
      <action name="Execute" command="foot" />
    </keybind>
    <keybind key="A-Tab">
      <action name="NextWindow" />
    </keybind>
    <keybind key="W-q"><action name="Close" /></keybind>
  </keyboard>
</labwc_config>"#;
        let binds = parse_labwc_keybinds(xml);
        assert_eq!(binds.len(), 3);
        assert_eq!(binds[0].key, "W-Return");
        assert_eq!(binds[0].description, "Execute foot");
        assert_eq!(binds[1].description, "NextWindow");
        assert_eq!(binds[2].key, "W-q");
        assert_eq!(binds[2].description, "Close");
        assert!(parse_labwc_keybinds("<x/>").is_empty());
    }

    #[test]
    fn liczy_aktualizacje_pacmana() {
        assert_eq!(pacman_updates_count("linux 1\nfirefox 2\n"), 2);
        assert_eq!(pacman_updates_count(""), 0);
        assert_eq!(pacman_updates_count("\n\n"), 0);
    }
}
