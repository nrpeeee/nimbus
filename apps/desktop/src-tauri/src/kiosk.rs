//! Kiosk / Appliance Mode (`NIMBUS_KIOSK=1`): Linux hardware status, Wi-Fi (`nmcli`),
//! Bluetooth (`bluetoothctl`), display brightness (`brightnessctl` / `/sys/class/backlight`),
//! PipeWire/PulseAudio volume & sink selection (`wpctl` / `pactl`), power controls (`systemctl`),
//! and optional caregiver/profile Settings PIN lock.
//!
//! All external CLI output parsers are pure functions so they are unit-tested on every platform.

use crate::private_file;
use nimbus_application::{AppCore, AppError, AppResult, ErrorCode};
use ring::digest::{Context, SHA256};
use ring::pbkdf2::{self, PBKDF2_HMAC_SHA256};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const LOCK_FILE: &str = "kiosk-lock.json";
const LEGACY_PIN_ROUNDS: u32 = 20_000;
const PIN_PBKDF2_ROUNDS: u32 = 210_000;
const MAX_PIN_TRIES: u32 = 5;
const PIN_LOCKOUT: Duration = Duration::from_secs(30);
#[cfg(target_os = "linux")]
const CMD_TIMEOUT: Duration = Duration::from_secs(15);
/// Minimum screen brightness percentage so non-technical users cannot accidentally blank the display.
pub const MIN_BRIGHTNESS_PERCENT: u8 = 5;

// ───────────────────────────── environment & config ─────────────────────────────

/// Whether `NIMBUS_KIOSK` is enabled in the current process environment.
pub fn is_env_enabled() -> bool {
    parse_env_flag(std::env::var("NIMBUS_KIOSK").ok().as_deref())
}

/// Parse a boolean environment flag (`1`, `true`, `yes`, `on`, case-insensitive).
pub fn parse_env_flag(raw: Option<&str>) -> bool {
    let Some(v) = raw else { return false };
    matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on")
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KioskConfig {
    pub env_enabled: bool,
    pub platform: &'static str,
    pub system_controls_supported: bool,
}

pub fn kiosk_config() -> KioskConfig {
    KioskConfig { env_enabled: is_env_enabled(), platform: std::env::consts::OS, system_controls_supported: cfg!(target_os = "linux") }
}

// ───────────────────────────── status models ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatteryStatus {
    pub percent: u8,
    pub charging: bool,
    pub status: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkStatus {
    pub connected: bool,
    /// `"wifi"`, `"ethernet"`, or `"disconnected"`.
    pub kind: String,
    pub ssid: Option<String>,
    pub signal: Option<u8>,
    pub device: Option<String>,
}

impl Default for NetworkStatus {
    fn default() -> Self {
        Self { connected: false, kind: "disconnected".into(), ssid: None, signal: None, device: None }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WifiNetwork {
    pub ssid: String,
    pub signal: u8,
    pub security: String,
    pub in_use: bool,
    pub saved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BluetoothDevice {
    pub address: String,
    pub name: String,
    pub paired: bool,
    pub connected: bool,
    pub trusted: bool,
    pub icon: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrightnessInfo {
    pub available: bool,
    pub percent: u8,
    pub device: Option<String>,
}

impl Default for BrightnessInfo {
    fn default() -> Self {
        Self { available: false, percent: 100, device: None }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioSink {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioSystemStatus {
    pub available: bool,
    pub volume_percent: u8,
    pub muted: bool,
    pub sinks: Vec<AudioSink>,
    pub backend: Option<String>,
}

impl Default for AudioSystemStatus {
    fn default() -> Self {
        Self { available: false, volume_percent: 100, muted: false, sinks: Vec::new(), backend: None }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KioskSystemStatus {
    pub network: NetworkStatus,
    pub battery: Option<BatteryStatus>,
    pub brightness: BrightnessInfo,
    pub audio: AudioSystemStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PowerAction {
    Sleep,
    Restart,
    Shutdown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OsUpdateStatus {
    /// True when running on a Nimbus OS RAUC A/B installation.
    pub available: bool,
    /// Booted RAUC slot (`"A"` or `"B"`).
    pub active_slot: Option<String>,
    /// Currently running Nimbus OS version.
    pub active_version: Option<String>,
    /// Version staged in the inactive A/B slot awaiting reboot.
    pub staged_version: Option<String>,
    /// Boot health of the active slot: `"good"`, `"verifying"`, `"unconfirmed"`, `"bad"`, or `"unknown"`.
    pub boot_health: String,
    /// True when a newer image is staged in the inactive slot and will activate on reboot.
    pub reboot_required: bool,
    /// True while `nimbus-rauc-update.service` is actively running.
    pub updating: bool,
    /// `"idle"`, `"running"`, `"staged"`, or `"failed"`.
    pub update_state: String,
    /// Optional human-readable detail or error.
    pub detail: Option<String>,
}

impl Default for OsUpdateStatus {
    fn default() -> Self {
        Self {
            available: false,
            active_slot: None,
            active_version: None,
            staged_version: None,
            boot_health: "unknown".into(),
            reboot_required: false,
            updating: false,
            update_state: "idle".into(),
            detail: None,
        }
    }
}

pub fn power_action_systemctl_arg(action: PowerAction) -> &'static str {
    match action {
        PowerAction::Sleep => "suspend",
        PowerAction::Restart => "reboot",
        PowerAction::Shutdown => "poweroff",
    }
}

// ───────────────────────────── pure parsers ─────────────────────────────

/// Parse a `/sys/class/power_supply/BAT*` battery's `capacity` and `status` contents.
pub fn parse_battery_files(name: &str, capacity_raw: &str, status_raw: &str) -> Option<BatteryStatus> {
    let pct = capacity_raw.trim().parse::<i32>().ok()?;
    let percent = pct.clamp(0, 100) as u8;
    let status_trimmed = status_raw.trim();
    let status = if status_trimmed.is_empty() { "Unknown".to_owned() } else { status_trimmed.to_owned() };
    let charging = status.eq_ignore_ascii_case("charging");
    Some(BatteryStatus { percent, charging, status, name: name.to_owned() })
}

/// Read the primary laptop battery from a sysfs `power_supply` directory (`/sys/class/power_supply`).
/// Returns `None` cleanly when the directory does not exist or no `BAT*` supply is present.
pub fn read_battery_from_dir(power_supply_dir: &Path) -> Option<BatteryStatus> {
    let entries = std::fs::read_dir(power_supply_dir).ok()?;
    let mut bats: Vec<(String, PathBuf)> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            name.starts_with("BAT").then(|| (name, e.path()))
        })
        .collect();
    bats.sort_by(|a, b| a.0.cmp(&b.0));

    for (name, path) in bats {
        let Ok(capacity) = std::fs::read_to_string(path.join("capacity")) else {
            continue;
        };
        let status = std::fs::read_to_string(path.join("status")).unwrap_or_else(|_| "Unknown".into());
        if let Some(bat) = parse_battery_files(&name, &capacity, &status) {
            return Some(bat);
        }
    }
    None
}

/// Split a single `nmcli -t` (terse mode) line on unescaped `:`, unescaping `\:` and `\\`.
pub fn split_nmcli_escaped(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(next) = chars.next() {
                current.push(next);
            } else {
                current.push('\\');
            }
        } else if c == ':' {
            fields.push(std::mem::take(&mut current));
        } else {
            current.push(c);
        }
    }
    fields.push(current);
    fields
}

/// Parse `nmcli -t -f DEVICE,TYPE,STATE,CONNECTION dev status`.
pub fn parse_nmcli_dev_status(output: &str) -> NetworkStatus {
    let mut best: Option<NetworkStatus> = None;
    for raw_line in output.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let fields = split_nmcli_escaped(line);
        if fields.len() < 4 {
            continue;
        }
        let device = fields[0].trim();
        let dev_type = fields[1].trim();
        let state = fields[2].trim();
        let connection = fields[3].trim();

        let is_connected = state == "connected" || state.starts_with("connected ");
        if !is_connected {
            continue;
        }
        let kind = match dev_type {
            "wifi" => "wifi",
            "ethernet" => "ethernet",
            _ => continue,
        };
        let ssid = if kind == "wifi" && !connection.is_empty() && connection != "--" { Some(connection.to_owned()) } else { None };
        let candidate = NetworkStatus { connected: true, kind: kind.to_owned(), ssid, signal: None, device: Some(device.to_owned()) };
        // Prefer active Wi-Fi if both are present only if we don't have ethernet; actually prefer ethernet if wired,
        // or keep wifi if only wifi is connected.
        if best.is_none() || (best.as_ref().is_some_and(|b| b.kind != "wifi") && candidate.kind == "wifi") {
            best = Some(candidate);
        }
    }
    best.unwrap_or_default()
}

/// Parse `nmcli -t -f NAME,TYPE connection show` and return saved Wi-Fi connection names.
pub fn parse_nmcli_saved_wifi(output: &str) -> HashSet<String> {
    let mut saved = HashSet::new();
    for raw_line in output.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let fields = split_nmcli_escaped(line);
        if fields.len() >= 2 && fields[1].trim() == "802-11-wireless" {
            let name = fields[0].trim();
            if !name.is_empty() {
                saved.insert(name.to_owned());
            }
        }
    }
    saved
}

/// Parse `nmcli -t -f IN-USE,SSID,SIGNAL,SECURITY dev wifi list`.
/// Deduplicates multiple BSSIDs for the same SSID (keeping the strongest signal) and sorts
/// active network first, then strongest signal, then SSID alphabetically.
pub fn parse_nmcli_wifi_list(output: &str, saved: &HashSet<String>) -> Vec<WifiNetwork> {
    let mut by_ssid: HashMap<String, WifiNetwork> = HashMap::new();
    for raw_line in output.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let fields = split_nmcli_escaped(line);
        if fields.len() < 4 {
            continue;
        }
        let in_use = fields[0].trim() == "*";
        let ssid = fields[1].trim().to_owned();
        if ssid.is_empty() || ssid == "--" {
            continue;
        }
        let signal = fields[2].trim().parse::<u8>().unwrap_or(0).min(100);
        let security_raw = fields[3].trim();
        let security = if security_raw.is_empty() || security_raw == "--" { "Open".to_owned() } else { security_raw.to_owned() };
        let is_saved = saved.contains(&ssid);

        by_ssid
            .entry(ssid.clone())
            .and_modify(|existing| {
                existing.in_use |= in_use;
                if signal > existing.signal {
                    existing.signal = signal;
                }
                if existing.security == "Open" && security != "Open" {
                    existing.security = security.clone();
                }
            })
            .or_insert(WifiNetwork { ssid, signal, security, in_use, saved: is_saved });
    }
    let mut list: Vec<WifiNetwork> = by_ssid.into_values().collect();
    list.sort_by(|a, b| {
        b.in_use.cmp(&a.in_use).then_with(|| b.signal.cmp(&a.signal)).then_with(|| a.ssid.to_lowercase().cmp(&b.ssid.to_lowercase()))
    });
    list
}

/// Strip ANSI escape sequences (`ESC [ ... letter`) from CLI output such as `bluetoothctl`.
pub fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for next in chars.by_ref() {
                if next.is_ascii_alphabetic() {
                    break;
                }
            }
        } else if c != '\r' {
            out.push(c);
        }
    }
    out
}

/// Strictly validate a Bluetooth MAC address (`AA:BB:CC:DD:EE:FF`).
pub fn is_valid_mac(addr: &str) -> bool {
    let bytes = addr.as_bytes();
    if bytes.len() != 17 {
        return false;
    }
    for (i, b) in bytes.iter().enumerate() {
        if i % 3 == 2 {
            if *b != b':' {
                return false;
            }
        } else if !b.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

/// Parse `bluetoothctl devices` output into `(address, name)` pairs.
pub fn parse_bluetoothctl_devices(output: &str) -> Vec<(String, String)> {
    let cleaned = strip_ansi(output);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for line in cleaned.lines() {
        let trimmed = line.trim();
        let Some(idx) = trimmed.find("Device ") else {
            continue;
        };
        let rest = &trimmed[idx + "Device ".len()..];
        let mut parts = rest.splitn(2, ' ');
        let Some(addr_raw) = parts.next() else {
            continue;
        };
        let addr = addr_raw.trim().to_ascii_uppercase();
        if !is_valid_mac(&addr) || !seen.insert(addr.clone()) {
            continue;
        }
        let name = parts.next().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(&addr).to_owned();
        out.push((addr, name));
    }
    out
}

/// Parse `bluetoothctl info <MAC>` output into a [`BluetoothDevice`].
pub fn parse_bluetoothctl_info(address: &str, output: &str, fallback_name: Option<&str>) -> BluetoothDevice {
    let cleaned = strip_ansi(output);
    let mut name: Option<String> = None;
    let mut alias: Option<String> = None;
    let mut paired = false;
    let mut connected = false;
    let mut trusted = false;
    let mut icon: Option<String> = None;

    for line in cleaned.lines() {
        let trimmed = line.trim();
        let Some((key, val)) = trimmed.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let val = val.trim();
        match key {
            "Name" if !val.is_empty() => name = Some(val.to_owned()),
            "Alias" if !val.is_empty() => alias = Some(val.to_owned()),
            "Paired" => paired = val.eq_ignore_ascii_case("yes"),
            "Connected" => connected = val.eq_ignore_ascii_case("yes"),
            "Trusted" => trusted = val.eq_ignore_ascii_case("yes"),
            "Icon" if !val.is_empty() => icon = Some(val.to_owned()),
            _ => {}
        }
    }

    let display_name = alias.or(name).or_else(|| fallback_name.map(str::to_owned)).unwrap_or_else(|| address.to_owned());
    BluetoothDevice { address: address.to_ascii_uppercase(), name: display_name, paired, connected, trusted, icon }
}

/// Parse `brightnessctl -m` machine-readable output: `<device>,<class>,<current>,<percent>%,<max>`.
pub fn parse_brightnessctl_machine(output: &str) -> Option<BrightnessInfo> {
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let parts: Vec<&str> = trimmed.split(',').collect();
        if parts.len() < 5 {
            continue;
        }
        let device = parts[0].trim();
        let pct_str = parts[3].trim().trim_end_matches('%');
        if let Ok(pct) = pct_str.parse::<u8>() {
            return Some(BrightnessInfo {
                available: true,
                percent: pct.min(100),
                device: (!device.is_empty()).then(|| device.to_owned()),
            });
        }
    }
    None
}

/// Read brightness directly from a sysfs `/sys/class/backlight` directory.
pub fn read_backlight_from_dir(backlight_dir: &Path) -> Option<BrightnessInfo> {
    let entries = std::fs::read_dir(backlight_dir).ok()?;
    let mut devices: Vec<(String, PathBuf)> =
        entries.filter_map(|e| e.ok()).filter_map(|e| e.file_name().into_string().ok().map(|n| (n, e.path()))).collect();
    devices.sort_by(|a, b| a.0.cmp(&b.0));

    for (name, path) in devices {
        let Ok(cur_s) = std::fs::read_to_string(path.join("brightness")) else { continue };
        let Ok(max_s) = std::fs::read_to_string(path.join("max_brightness")) else { continue };
        let Ok(cur) = cur_s.trim().parse::<u64>() else { continue };
        let Ok(max) = max_s.trim().parse::<u64>() else { continue };
        if max == 0 {
            continue;
        }
        let percent = ((cur.saturating_mul(100) + (max / 2)) / max).min(100) as u8;
        return Some(BrightnessInfo { available: true, percent, device: Some(name) });
    }
    None
}

/// Parse `wpctl get-volume @DEFAULT_AUDIO_SINK@` (e.g. `Volume: 0.65` or `Volume: 0.40 [MUTED]`).
pub fn parse_wpctl_volume(output: &str) -> Option<(u8, bool)> {
    let line = output.lines().find(|l| l.contains("Volume:"))?;
    let muted = line.contains("[MUTED]");
    let after = line.split("Volume:").nth(1)?.trim();
    let num_str = after.split_whitespace().next()?;
    let val = num_str.parse::<f64>().ok()?;
    let pct = (val * 100.0).round().clamp(0.0, 100.0) as u8;
    Some((pct, muted))
}

/// Parse `wpctl status` and extract audio sinks under `Audio -> Sinks:`.
pub fn parse_wpctl_sinks(output: &str) -> Vec<AudioSink> {
    let mut in_audio = false;
    let mut in_sinks = false;
    let mut sinks = Vec::new();

    for raw_line in output.lines() {
        let line = raw_line.trim_end_matches('\r');
        let trimmed = line.trim();
        if trimmed == "Audio" {
            in_audio = true;
            in_sinks = false;
            continue;
        }
        if in_audio && (trimmed == "Video" || trimmed == "Settings" || trimmed == "Clients") {
            break;
        }
        if !in_audio {
            continue;
        }
        // Strip tree-drawing prefix (`│`, `├`, `└`, `─`, spaces)
        let stripped = line.trim_start_matches([' ', '\t', '│', '├', '└', '─', '|']);
        if stripped.starts_with("Sinks:") {
            in_sinks = true;
            continue;
        }
        if in_sinks {
            if stripped.is_empty() || stripped.ends_with(':') {
                in_sinks = false;
                continue;
            }
            let is_default = stripped.starts_with('*');
            let rest = stripped.trim_start_matches('*').trim();
            let Some((id_str, after_id)) = rest.split_once('.') else {
                continue;
            };
            let id = id_str.trim();
            if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let name_part = after_id.split("[vol:").next().unwrap_or(after_id).trim();
            if name_part.is_empty() {
                continue;
            }
            sinks.push(AudioSink { id: id.to_owned(), name: name_part.to_owned(), is_default });
        }
    }
    sinks
}

/// Parse `pactl get-sink-volume @DEFAULT_SINK@` (extracts the first percentage).
pub fn parse_pactl_volume(output: &str) -> Option<u8> {
    for token in output.split_whitespace() {
        if let Some(num) = token.strip_suffix('%')
            && let Ok(pct) = num.parse::<u16>()
        {
            return Some(pct.min(100) as u8);
        }
    }
    None
}

/// Parse `pactl get-sink-mute @DEFAULT_SINK@` (`Mute: yes` / `Mute: no`).
pub fn parse_pactl_mute(output: &str) -> Option<bool> {
    let line = output.lines().find(|l| l.contains("Mute:"))?;
    let val = line.split("Mute:").nth(1)?.trim();
    Some(val.eq_ignore_ascii_case("yes"))
}

/// Parse `pactl list short sinks` (`<index>\t<name>\t<module>\t<format>\t<state>`).
pub fn parse_pactl_sinks(output: &str, default_sink: Option<&str>) -> Vec<AudioSink> {
    let default_name = default_sink.map(str::trim);
    let mut sinks = Vec::new();
    for line in output.lines() {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 2 {
            continue;
        }
        let name = cols[1].trim();
        if name.is_empty() {
            continue;
        }
        let is_default = default_name.is_some_and(|d| d == name);
        sinks.push(AudioSink { id: name.to_owned(), name: name.to_owned(), is_default });
    }
    sinks
}

// ───────────────────────────── RAUC / OS update parsers ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RaucSlotInfo {
    pub name: String,
    pub bootname: Option<String>,
    pub state: String,
    pub boot_status: Option<String>,
    pub slot_status: Option<String>,
    pub bundle_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RaucParsedStatus {
    pub booted: Option<String>,
    pub primary: Option<String>,
    pub slots: Vec<RaucSlotInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SystemdUnitState {
    pub active_state: String,
    pub sub_state: String,
    pub result: String,
}

/// Extract `rauc.slot=<A|B>` from `/proc/cmdline`.
pub fn parse_cmdline_rauc_slot(cmdline: &str) -> Option<String> {
    for token in cmdline.split_whitespace() {
        if let Some(slot) = token.strip_prefix("rauc.slot=") {
            let trimmed = slot.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

/// Parse `systemctl show -p ActiveState,SubState,Result <unit>` output.
pub fn parse_systemd_unit_show(output: &str) -> SystemdUnitState {
    let mut st = SystemdUnitState::default();
    for line in output.lines() {
        let Some((k, v)) = line.trim().split_once('=') else { continue };
        match k {
            "ActiveState" => st.active_state = v.trim().to_owned(),
            "SubState" => st.sub_state = v.trim().to_owned(),
            "Result" => st.result = v.trim().to_owned(),
            _ => {}
        }
    }
    st
}

/// Parse `rauc status --output-format=json`.
pub fn parse_rauc_status_json(output: &str) -> Option<RaucParsedStatus> {
    let root: serde_json::Value = serde_json::from_str(output).ok()?;
    let obj = root.as_object()?;
    let booted = obj.get("booted").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(str::to_owned);
    let primary =
        obj.get("boot_primary").or_else(|| obj.get("primary")).and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(str::to_owned);

    let mut slots = Vec::new();
    if let Some(arr) = obj.get("slots").and_then(|v| v.as_array()) {
        for entry in arr {
            let Some(map) = entry.as_object() else { continue };
            for (slot_name, val) in map {
                let Some(so) = val.as_object() else { continue };
                let bootname = so.get("bootname").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(str::to_owned);
                let state = so.get("state").and_then(|v| v.as_str()).unwrap_or_default().to_owned();
                let boot_status = so.get("boot_status").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(str::to_owned);
                let status_obj = so.get("slot_status").and_then(|v| v.as_object());
                let slot_status =
                    status_obj.and_then(|s| s.get("status")).and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(str::to_owned);
                let bundle_version = status_obj
                    .and_then(|s| s.get("bundle"))
                    .and_then(|b| b.get("version"))
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                slots.push(RaucSlotInfo { name: slot_name.clone(), bootname, state, boot_status, slot_status, bundle_version });
            }
        }
    }
    Some(RaucParsedStatus { booted, primary, slots })
}

fn unquote_shell_value(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('\'') && trimmed.ends_with('\'')) || (trimmed.starts_with('"') && trimmed.ends_with('"')))
    {
        trimmed[1..trimmed.len() - 1].to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Fallback parser for `rauc status --output-format=shell`.
pub fn parse_rauc_status_shell(output: &str) -> Option<RaucParsedStatus> {
    let mut booted: Option<String> = None;
    let mut primary: Option<String> = None;
    let mut by_idx: HashMap<String, RaucSlotInfo> = HashMap::new();
    let mut saw_any = false;

    for raw_line in output.lines() {
        let line = raw_line.trim();
        let Some((k, v)) = line.split_once('=') else { continue };
        let val = unquote_shell_value(v);
        if k == "RAUC_SYSTEM_BOOTED_BOOTNAME" || k == "RAUC_SLOT_BOOTED" {
            if !val.is_empty() {
                booted = Some(val);
                saw_any = true;
            }
        } else if k == "RAUC_SYSTEM_BOOT_PRIMARY" || k == "RAUC_BOOT_PRIMARY" {
            if !val.is_empty() {
                primary = Some(val);
                saw_any = true;
            }
        } else if let Some(idx) = k.strip_prefix("RAUC_SLOT_NAME_") {
            saw_any = true;
            by_idx.entry(idx.to_owned()).or_default().name = val;
        } else if let Some(idx) = k.strip_prefix("RAUC_SLOT_BOOTNAME_") {
            saw_any = true;
            if !val.is_empty() {
                by_idx.entry(idx.to_owned()).or_default().bootname = Some(val);
            }
        } else if let Some(idx) = k.strip_prefix("RAUC_SLOT_STATE_") {
            saw_any = true;
            by_idx.entry(idx.to_owned()).or_default().state = val;
        } else if let Some(idx) = k.strip_prefix("RAUC_SLOT_BOOT_STATUS_") {
            saw_any = true;
            if !val.is_empty() {
                by_idx.entry(idx.to_owned()).or_default().boot_status = Some(val);
            }
        } else if let Some(idx) = k.strip_prefix("RAUC_SLOT_STATUS_") {
            saw_any = true;
            if !val.is_empty() {
                by_idx.entry(idx.to_owned()).or_default().slot_status = Some(val);
            }
        } else if let Some(idx) = k.strip_prefix("RAUC_SLOT_BUNDLE_VERSION_") {
            saw_any = true;
            if !val.is_empty() {
                by_idx.entry(idx.to_owned()).or_default().bundle_version = Some(val);
            }
        }
    }

    if !saw_any {
        return None;
    }
    let mut keys: Vec<String> = by_idx.keys().cloned().collect();
    keys.sort();
    let slots = keys.into_iter().filter_map(|k| by_idx.remove(&k)).collect();
    Some(RaucParsedStatus { booted, primary, slots })
}

/// Assemble user-facing [`OsUpdateStatus`] from RAUC status, version files, and systemd service states.
pub fn assemble_os_update_status(
    rauc: Option<&RaucParsedStatus>,
    version_file: Option<&str>,
    staged_file: Option<&str>,
    cmdline_slot: Option<&str>,
    update_unit: Option<&SystemdUnitState>,
    health_unit: Option<&SystemdUnitState>,
) -> OsUpdateStatus {
    let clean_opt = |s: Option<&str>| -> Option<String> { s.map(str::trim).filter(|v| !v.is_empty()).map(str::to_owned) };
    let file_ver = clean_opt(version_file);
    let staged_marker = clean_opt(staged_file);
    let cmdline_slot = clean_opt(cmdline_slot);

    let available = rauc.is_some() || file_ver.is_some() || cmdline_slot.is_some();
    if !available {
        return OsUpdateStatus::default();
    }

    let booted_slot = rauc.and_then(|r| {
        r.slots
            .iter()
            .find(|s| s.state == "booted")
            .or_else(|| r.booted.as_ref().and_then(|b| r.slots.iter().find(|s| s.bootname.as_deref() == Some(b.as_str()))))
    });
    let inactive_slot = rauc.and_then(|r| r.slots.iter().find(|s| s.state == "inactive"));

    let active_slot = booted_slot.and_then(|s| s.bootname.clone()).or_else(|| rauc.and_then(|r| r.booted.clone())).or(cmdline_slot);

    let active_version = file_ver.or_else(|| booted_slot.and_then(|s| s.bundle_version.clone()));

    let inactive_is_bad = inactive_slot.and_then(|s| s.boot_status.as_deref()).is_some_and(|b| b.eq_ignore_ascii_case("bad"));
    let inactive_is_primary = rauc
        .and_then(|r| r.primary.as_deref())
        .is_some_and(|p| inactive_slot.is_some_and(|s| s.name == p || s.bootname.as_deref() == Some(p)));

    // Only treat the inactive slot as a staged pending update when it is marked primary (next boot target)
    // or matches the staged-version marker written by `nimbus-rauc-update` (and is not marked bad).
    let staged_version = if inactive_is_bad {
        None
    } else if inactive_is_primary {
        inactive_slot.and_then(|s| s.bundle_version.clone()).or(staged_marker).filter(|v| active_version.as_deref() != Some(v.as_str()))
    } else {
        staged_marker.filter(|v| active_version.as_deref() != Some(v.as_str()))
    };

    let reboot_required = staged_version.is_some() || (inactive_is_primary && !inactive_is_bad);

    let boot_health = match booted_slot.and_then(|s| s.boot_status.as_deref()) {
        Some(s) if s.eq_ignore_ascii_case("good") => "good".to_owned(),
        Some(s) if s.eq_ignore_ascii_case("bad") => "bad".to_owned(),
        _ => match health_unit {
            Some(u) if u.active_state == "activating" => "verifying".to_owned(),
            Some(u) if u.active_state == "active" || (u.active_state == "inactive" && u.result == "success") => "good".to_owned(),
            Some(u) if u.active_state == "failed" => "unconfirmed".to_owned(),
            _ => "unknown".to_owned(),
        },
    };

    let updating = update_unit.is_some_and(|u| u.active_state == "activating" || u.active_state == "active");
    let failed = update_unit.is_some_and(|u| u.active_state == "failed");
    let (update_state, detail) = if updating {
        ("running".to_owned(), Some("Checking for and installing Nimbus OS updates in the background…".to_owned()))
    } else if failed {
        let res = update_unit.map(|u| u.result.as_str()).filter(|s| !s.is_empty()).unwrap_or("error");
        ("failed".to_owned(), Some(format!("OS update service failed ({res}). Check journalctl -u nimbus-rauc-update.service.")))
    } else if reboot_required {
        ("staged".to_owned(), None)
    } else {
        ("idle".to_owned(), None)
    };

    OsUpdateStatus { available, active_slot, active_version, staged_version, boot_health, reboot_required, updating, update_state, detail }
}

// ───────────────────────────── settings PIN lock ─────────────────────────────

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PinKdf {
    #[default]
    LegacySha256,
    Pbkdf2Sha256,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum LockConfig {
    #[default]
    Off,
    #[serde(rename_all = "camelCase")]
    Profile { profile_id: String },
    #[serde(rename_all = "camelCase")]
    Caregiver {
        salt: String,
        hash: String,
        #[serde(default)]
        kdf: PinKdf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        iterations: Option<u32>,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KioskLockView {
    pub enabled: bool,
    /// `"off"`, `"profile"`, or `"caregiver"`.
    pub mode: &'static str,
    pub profile_id: Option<String>,
    pub profile_name: Option<String>,
    pub unlocked: bool,
}

#[derive(Default)]
struct LockAttempts {
    failures: u32,
    last_failure: Option<Instant>,
}

struct LockInner {
    config: LockConfig,
    unlocked: bool,
    attempts: LockAttempts,
}

pub struct KioskLockState {
    path: PathBuf,
    inner: Mutex<LockInner>,
}

fn valid_pin(pin: &str) -> bool {
    (4..=8).contains(&pin.len()) && pin.bytes().all(|b| b.is_ascii_digit())
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hex_decode(hex: &str) -> Option<Vec<u8>> {
    let (chunks, rem) = hex.as_bytes().as_chunks::<2>();
    if !rem.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(chunks.len());
    for pair in chunks {
        let s = std::str::from_utf8(pair).ok()?;
        out.push(u8::from_str_radix(s, 16).ok()?);
    }
    Some(out)
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b.iter()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn hash_pin_legacy_sha256(salt: &str, pin: &str) -> String {
    let mut ctx = Context::new(&SHA256);
    ctx.update(salt.as_bytes());
    ctx.update(b":");
    ctx.update(pin.as_bytes());
    let mut digest = ctx.finish();
    for _ in 0..LEGACY_PIN_ROUNDS {
        let mut next = Context::new(&SHA256);
        next.update(digest.as_ref());
        digest = next.finish();
    }
    hex_encode(digest.as_ref())
}

fn hash_pin_pbkdf2(salt: &str, pin: &str, iterations: u32) -> String {
    let iters = NonZeroU32::new(iterations.max(1)).expect("non-zero iterations");
    let mut out = [0u8; 32];
    pbkdf2::derive(PBKDF2_HMAC_SHA256, iters, salt.as_bytes(), pin.as_bytes(), &mut out);
    hex_encode(&out)
}

fn verify_pin_hash(kdf: PinKdf, iterations: Option<u32>, salt: &str, expected_hex: &str, pin: &str) -> bool {
    if !valid_pin(pin) {
        return false;
    }
    match kdf {
        PinKdf::LegacySha256 => {
            let computed = hash_pin_legacy_sha256(salt, pin);
            constant_time_eq(computed.as_bytes(), expected_hex.as_bytes())
        }
        PinKdf::Pbkdf2Sha256 => {
            let Some(expected_bytes) = hex_decode(expected_hex) else {
                return false;
            };
            let Some(iters) = NonZeroU32::new(iterations.unwrap_or(PIN_PBKDF2_ROUNDS)) else {
                return false;
            };
            pbkdf2::verify(PBKDF2_HMAC_SHA256, iters, salt.as_bytes(), pin.as_bytes(), &expected_bytes).is_ok()
        }
    }
}

fn random_hex(bytes: usize) -> AppResult<String> {
    let mut buf = vec![0u8; bytes];
    getrandom::getrandom(&mut buf)
        .map_err(|e| AppError::new(ErrorCode::Storage, format!("OS random number generator unavailable: {e}")))?;
    Ok(hex_encode(&buf))
}

impl KioskLockState {
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join(LOCK_FILE);
        private_file::tighten(&path);
        let config = std::fs::read(&path).ok().and_then(|bytes| serde_json::from_slice::<LockConfig>(&bytes).ok()).unwrap_or_default();
        let unlocked = matches!(config, LockConfig::Off);
        Self { path, inner: Mutex::new(LockInner { config, unlocked, attempts: LockAttempts::default() }) }
    }

    fn save_config(&self, config: &LockConfig) -> AppResult<()> {
        let bytes = serde_json::to_vec_pretty(config).map_err(|e| AppError::new(ErrorCode::Storage, e.to_string()))?;
        private_file::write(&self.path, &bytes).map_err(|e| AppError::new(ErrorCode::Storage, format!("couldn't save kiosk lock: {e}")))
    }

    /// Enforce server-side that the kiosk Settings PIN lock is either disabled or currently unlocked.
    pub async fn require_unlocked(&self, core: &AppCore) -> AppResult<()> {
        let view = self.view(core).await;
        if view.enabled && !view.unlocked {
            return Err(AppError::new(ErrorCode::Blocked, "Settings PIN lock is active. Unlock in Settings → System or Extensions first."));
        }
        Ok(())
    }

    pub async fn view(&self, core: &AppCore) -> KioskLockView {
        let profiles = core.try_profiles_view_async().await;
        let mut guard = self.inner.lock().expect("kiosk lock mutex poisoned");
        match &guard.config {
            LockConfig::Off => KioskLockView { enabled: false, mode: "off", profile_id: None, profile_name: None, unlocked: true },
            LockConfig::Profile { profile_id } => {
                let profiles = match profiles {
                    Ok(profiles) => profiles,
                    Err(e) => {
                        // Not knowing whether the profile still has its PIN is no reason to drop the lock.
                        tracing::warn!("couldn't read the profile list for the Settings lock: {e}");
                        return KioskLockView {
                            enabled: true,
                            mode: "profile",
                            profile_id: Some(profile_id.clone()),
                            profile_name: None,
                            unlocked: guard.unlocked,
                        };
                    }
                };
                let found = profiles.profiles.iter().find(|p| p.id == *profile_id && p.has_pin);
                match found {
                    Some(p) => KioskLockView {
                        enabled: true,
                        mode: "profile",
                        profile_id: Some(p.id.clone()),
                        profile_name: Some(p.name.clone()),
                        unlocked: guard.unlocked,
                    },
                    None => {
                        // The referenced profile was deleted or had its PIN removed: avoid permanently locking out the user.
                        guard.config = LockConfig::Off;
                        guard.unlocked = true;
                        let _ = self.save_config(&LockConfig::Off);
                        KioskLockView { enabled: false, mode: "off", profile_id: None, profile_name: None, unlocked: true }
                    }
                }
            }
            LockConfig::Caregiver { .. } => {
                KioskLockView { enabled: true, mode: "caregiver", profile_id: None, profile_name: None, unlocked: guard.unlocked }
            }
        }
    }

    /// Every try is counted as a wrong one before it is hashed, and forgiven if it turns out right: guesses sent at the
    /// same time can't all get in before the first of them is counted.
    async fn verify_caregiver(&self, salt: String, hash: String, kdf: PinKdf, iterations: Option<u32>, pin: &str) -> AppResult<()> {
        {
            let mut guard = self.inner.lock().expect("kiosk lock mutex poisoned");
            if guard.attempts.failures >= MAX_PIN_TRIES {
                if guard.attempts.last_failure.is_some_and(|t| t.elapsed() < PIN_LOCKOUT) {
                    return Err(AppError::invalid("Too many wrong PINs. Wait half a minute and try again."));
                }
                guard.attempts.failures = 0;
            }
            guard.attempts.failures += 1;
            guard.attempts.last_failure = Some(Instant::now());
        }

        let pin_owned = pin.to_owned();
        let salt_check = salt.clone();
        let hash_check = hash.clone();
        let matched = tokio::task::spawn_blocking(move || verify_pin_hash(kdf, iterations, &salt_check, &hash_check, &pin_owned))
            .await
            .map_err(|e| AppError::new(ErrorCode::Storage, e.to_string()))?;

        if !matched {
            return Err(AppError::invalid("That PIN isn't right"));
        }

        // Transparently upgrade legacy 20k bare SHA-256 PINs to CSPRNG-salted PBKDF2-HMAC-SHA256 (210k).
        let upgraded = if kdf == PinKdf::LegacySha256 {
            if let Ok(new_salt) = random_hex(16) {
                let salt_for_hash = new_salt.clone();
                let pin_for_hash = pin.to_owned();
                tokio::task::spawn_blocking(move || hash_pin_pbkdf2(&salt_for_hash, &pin_for_hash, PIN_PBKDF2_ROUNDS)).await.ok().map(
                    |new_hash| LockConfig::Caregiver {
                        salt: new_salt,
                        hash: new_hash,
                        kdf: PinKdf::Pbkdf2Sha256,
                        iterations: Some(PIN_PBKDF2_ROUNDS),
                    },
                )
            } else {
                None
            }
        } else {
            None
        };

        if let Some(next_cfg) = upgraded
            && self.save_config(&next_cfg).is_ok()
        {
            let mut guard = self.inner.lock().expect("kiosk lock mutex poisoned");
            if matches!(guard.config, LockConfig::Caregiver { kdf: PinKdf::LegacySha256, .. }) {
                guard.config = next_cfg;
            }
            guard.attempts.failures = 0;
            guard.attempts.last_failure = None;
            return Ok(());
        }

        let mut guard = self.inner.lock().expect("kiosk lock mutex poisoned");
        guard.attempts.failures = 0;
        guard.attempts.last_failure = None;
        Ok(())
    }

    async fn verify_current(&self, core: &AppCore, pin: Option<&str>) -> AppResult<()> {
        let snapshot = self.inner.lock().expect("kiosk lock mutex poisoned").config.clone();
        match snapshot {
            LockConfig::Off => Ok(()),
            LockConfig::Profile { profile_id } => {
                let profiles = core.try_profiles_view_async().await?;
                if !profiles.profiles.iter().any(|p| p.id == profile_id && p.has_pin) {
                    return Ok(());
                }
                let pin = pin.ok_or_else(|| AppError::invalid("Enter the current PIN to continue"))?;
                core.verify_profile_pin(&profile_id, pin).await
            }
            LockConfig::Caregiver { salt, hash, kdf, iterations } => {
                let pin = pin.ok_or_else(|| AppError::invalid("Enter the current PIN to continue"))?;
                self.verify_caregiver(salt, hash, kdf, iterations, pin).await
            }
        }
    }

    pub async fn verify_and_unlock(&self, core: &AppCore, pin: &str) -> AppResult<KioskLockView> {
        self.verify_current(core, Some(pin)).await?;
        {
            let mut guard = self.inner.lock().expect("kiosk lock mutex poisoned");
            guard.unlocked = true;
        }
        Ok(self.view(core).await)
    }

    pub async fn relock(&self, core: &AppCore) -> KioskLockView {
        {
            let mut guard = self.inner.lock().expect("kiosk lock mutex poisoned");
            if !matches!(guard.config, LockConfig::Off) {
                guard.unlocked = false;
            }
        }
        self.view(core).await
    }

    pub async fn configure(
        &self,
        core: &AppCore,
        mode: &str,
        profile_id: Option<String>,
        new_pin: Option<String>,
        current_pin: Option<String>,
    ) -> AppResult<KioskLockView> {
        let already_unlocked = {
            let guard = self.inner.lock().expect("kiosk lock mutex poisoned");
            matches!(guard.config, LockConfig::Off) || guard.unlocked
        };
        // If lock is active, require current PIN when locked OR when turning lock off / changing mode without being unlocked.
        if !already_unlocked || (mode == "off" && current_pin.is_some()) {
            self.verify_current(core, current_pin.as_deref()).await?;
        }

        let next = match mode {
            "off" => LockConfig::Off,
            "profile" => {
                let pid = profile_id.ok_or_else(|| AppError::invalid("Choose a profile that has a PIN"))?;
                let profiles = core.profiles_view_async().await;
                let target =
                    profiles.profiles.iter().find(|p| p.id == pid).ok_or_else(|| AppError::not_found("That profile doesn't exist"))?;
                if !target.has_pin {
                    return Err(AppError::invalid("Set a PIN on that profile first (Settings → Profiles)"));
                }
                LockConfig::Profile { profile_id: pid }
            }
            "caregiver" => {
                let pin = new_pin.ok_or_else(|| AppError::invalid("Enter a 4 to 8 digit Settings PIN"))?;
                if !valid_pin(&pin) {
                    return Err(AppError::invalid("A PIN is 4 to 8 digits"));
                }
                let salt = random_hex(16)?;
                let salt_for_hash = salt.clone();
                let hash = tokio::task::spawn_blocking(move || hash_pin_pbkdf2(&salt_for_hash, &pin, PIN_PBKDF2_ROUNDS))
                    .await
                    .map_err(|e| AppError::new(ErrorCode::Storage, e.to_string()))?;
                LockConfig::Caregiver { salt, hash, kdf: PinKdf::Pbkdf2Sha256, iterations: Some(PIN_PBKDF2_ROUNDS) }
            }
            _ => return Err(AppError::invalid("Unknown lock mode")),
        };

        self.save_config(&next)?;
        {
            let mut guard = self.inner.lock().expect("kiosk lock mutex poisoned");
            guard.config = next;
            // Stay unlocked for the current caregiver session so they can finish configuring settings.
            guard.unlocked = true;
            guard.attempts = LockAttempts::default();
        }
        Ok(self.view(core).await)
    }
}

// ───────────────────────────── Linux runtime commands ─────────────────────────────

#[cfg(target_os = "linux")]
async fn run_cmd(program: &str, args: &[&str]) -> Result<String, String> {
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let child = cmd.spawn().map_err(|e| format!("{program} unavailable: {e}"))?;
    let output = match tokio::time::timeout(CMD_TIMEOUT, child.wait_with_output()).await {
        Ok(res) => res.map_err(|e| format!("{program} failed: {e}"))?,
        Err(_) => return Err(format!("{program} timed out after {}s", CMD_TIMEOUT.as_secs())),
    };
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        let detail = if !stderr.is_empty() { stderr } else { stdout };
        Err(if detail.is_empty() { format!("{program} exited with {}", output.status) } else { detail })
    }
}

pub async fn system_status() -> KioskSystemStatus {
    #[cfg(target_os = "linux")]
    {
        let (network, battery, brightness, audio) = tokio::join!(
            read_network_status_linux(),
            async { tokio::task::spawn_blocking(|| read_battery_from_dir(Path::new("/sys/class/power_supply"))).await.ok().flatten() },
            brightness_get_linux(),
            audio_get_linux(),
        );
        KioskSystemStatus { network, battery, brightness, audio }
    }
    #[cfg(not(target_os = "linux"))]
    {
        KioskSystemStatus {
            network: NetworkStatus::default(),
            battery: None,
            brightness: BrightnessInfo::default(),
            audio: AudioSystemStatus::default(),
        }
    }
}

#[cfg(target_os = "linux")]
async fn read_network_status_linux() -> NetworkStatus {
    let mut status = match run_cmd("nmcli", &["-t", "-f", "DEVICE,TYPE,STATE,CONNECTION", "dev", "status"]).await {
        Ok(out) => parse_nmcli_dev_status(&out),
        Err(_) => NetworkStatus::default(),
    };
    if status.connected
        && status.kind == "wifi"
        && let Ok(wifi_out) = run_cmd("nmcli", &["-t", "-f", "IN-USE,SSID,SIGNAL,SECURITY", "dev", "wifi", "list", "--rescan", "no"]).await
    {
        let nets = parse_nmcli_wifi_list(&wifi_out, &HashSet::new());
        if let Some(active) = nets.into_iter().find(|n| n.in_use) {
            status.signal = Some(active.signal);
            if status.ssid.is_none() {
                status.ssid = Some(active.ssid);
            }
        }
    }
    status
}

pub async fn wifi_scan() -> AppResult<Vec<WifiNetwork>> {
    #[cfg(target_os = "linux")]
    {
        let saved = run_cmd("nmcli", &["-t", "-f", "NAME,TYPE", "connection", "show"])
            .await
            .map(|o| parse_nmcli_saved_wifi(&o))
            .unwrap_or_default();
        let out = run_cmd("nmcli", &["-t", "-f", "IN-USE,SSID,SIGNAL,SECURITY", "dev", "wifi", "list", "--rescan", "yes"])
            .await
            .map_err(|e| AppError::new(ErrorCode::Network, format!("Wi-Fi scan failed: {e}")))?;
        Ok(parse_nmcli_wifi_list(&out, &saved))
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err(AppError::invalid("Wi-Fi management is only available on Linux"))
    }
}

pub async fn wifi_connect(ssid: &str, password: Option<&str>) -> AppResult<()> {
    let ssid = ssid.trim();
    if ssid.is_empty() || ssid.chars().any(char::is_control) {
        return Err(AppError::invalid("Invalid Wi-Fi network name"));
    }
    if let Some(pw) = password
        && pw.chars().any(char::is_control)
    {
        return Err(AppError::invalid("Invalid Wi-Fi password"));
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(pw) = password.filter(|p| !p.is_empty()) {
            run_cmd("nmcli", &["--", "dev", "wifi", "connect", ssid, "password", pw])
                .await
                .map(|_| ())
                .map_err(|e| AppError::new(ErrorCode::Network, format!("Could not connect to {ssid}: {e}")))
        } else {
            // Try bringing up an existing saved profile first, then fall back to connecting directly (open network).
            if run_cmd("nmcli", &["--", "connection", "up", "id", ssid]).await.is_ok() {
                return Ok(());
            }
            run_cmd("nmcli", &["--", "dev", "wifi", "connect", ssid])
                .await
                .map(|_| ())
                .map_err(|e| AppError::new(ErrorCode::Network, format!("Could not connect to {ssid}: {e}")))
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = password;
        Err(AppError::invalid("Wi-Fi management is only available on Linux"))
    }
}

pub async fn wifi_forget(ssid: &str) -> AppResult<()> {
    let ssid = ssid.trim();
    if ssid.is_empty() || ssid.chars().any(char::is_control) {
        return Err(AppError::invalid("Invalid Wi-Fi network name"));
    }
    #[cfg(target_os = "linux")]
    {
        run_cmd("nmcli", &["--", "connection", "delete", "id", ssid])
            .await
            .map(|_| ())
            .map_err(|e| AppError::new(ErrorCode::Network, format!("Could not forget {ssid}: {e}")))
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err(AppError::invalid("Wi-Fi management is only available on Linux"))
    }
}

pub async fn bluetooth_list(scan: bool) -> AppResult<Vec<BluetoothDevice>> {
    #[cfg(target_os = "linux")]
    {
        if scan {
            // Scan briefly; ignore timeout exit code since `bluetoothctl --timeout` exits after scanning.
            let _ = run_cmd("bluetoothctl", &["--timeout", "6", "scan", "on"]).await;
        }
        let out = run_cmd("bluetoothctl", &["devices"])
            .await
            .map_err(|e| AppError::new(ErrorCode::Invalid, format!("Bluetooth unavailable: {e}")))?;
        let raw_devices = parse_bluetoothctl_devices(&out);
        let mut devices = Vec::with_capacity(raw_devices.len());
        for (addr, fallback_name) in raw_devices {
            let dev = match run_cmd("bluetoothctl", &["info", &addr]).await {
                Ok(info_out) => parse_bluetoothctl_info(&addr, &info_out, Some(&fallback_name)),
                Err(_) => {
                    BluetoothDevice { address: addr, name: fallback_name, paired: false, connected: false, trusted: false, icon: None }
                }
            };
            devices.push(dev);
        }
        devices.sort_by(|a, b| {
            b.connected
                .cmp(&a.connected)
                .then_with(|| b.paired.cmp(&a.paired))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Ok(devices)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = scan;
        Err(AppError::invalid("Bluetooth management is only available on Linux"))
    }
}

pub async fn bluetooth_connect(address: &str) -> AppResult<()> {
    let addr = address.trim().to_ascii_uppercase();
    if !is_valid_mac(&addr) {
        return Err(AppError::invalid("Invalid Bluetooth address"));
    }
    #[cfg(target_os = "linux")]
    {
        let paired =
            run_cmd("bluetoothctl", &["info", &addr]).await.map(|out| parse_bluetoothctl_info(&addr, &out, None).paired).unwrap_or(false);
        if !paired {
            run_cmd("bluetoothctl", &["pair", &addr])
                .await
                .map_err(|e| AppError::new(ErrorCode::Invalid, format!("Could not pair Bluetooth device: {e}")))?;
        }
        let _ = run_cmd("bluetoothctl", &["trust", &addr]).await;
        run_cmd("bluetoothctl", &["connect", &addr])
            .await
            .map(|_| ())
            .map_err(|e| AppError::new(ErrorCode::Invalid, format!("Could not connect Bluetooth device: {e}")))
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err(AppError::invalid("Bluetooth management is only available on Linux"))
    }
}

pub async fn bluetooth_disconnect(address: &str) -> AppResult<()> {
    let addr = address.trim().to_ascii_uppercase();
    if !is_valid_mac(&addr) {
        return Err(AppError::invalid("Invalid Bluetooth address"));
    }
    #[cfg(target_os = "linux")]
    {
        run_cmd("bluetoothctl", &["disconnect", &addr])
            .await
            .map(|_| ())
            .map_err(|e| AppError::new(ErrorCode::Invalid, format!("Could not disconnect Bluetooth device: {e}")))
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err(AppError::invalid("Bluetooth management is only available on Linux"))
    }
}

pub async fn bluetooth_remove(address: &str) -> AppResult<()> {
    let addr = address.trim().to_ascii_uppercase();
    if !is_valid_mac(&addr) {
        return Err(AppError::invalid("Invalid Bluetooth address"));
    }
    #[cfg(target_os = "linux")]
    {
        run_cmd("bluetoothctl", &["remove", &addr])
            .await
            .map(|_| ())
            .map_err(|e| AppError::new(ErrorCode::Invalid, format!("Could not remove Bluetooth device: {e}")))
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err(AppError::invalid("Bluetooth management is only available on Linux"))
    }
}

#[cfg(target_os = "linux")]
async fn brightness_get_linux() -> BrightnessInfo {
    if let Ok(out) = run_cmd("brightnessctl", &["-m"]).await
        && let Some(info) = parse_brightnessctl_machine(&out)
    {
        return info;
    }
    tokio::task::spawn_blocking(|| read_backlight_from_dir(Path::new("/sys/class/backlight"))).await.ok().flatten().unwrap_or_default()
}

pub async fn brightness_get() -> BrightnessInfo {
    #[cfg(target_os = "linux")]
    {
        brightness_get_linux().await
    }
    #[cfg(not(target_os = "linux"))]
    {
        BrightnessInfo::default()
    }
}

pub async fn brightness_set(percent: u8) -> AppResult<BrightnessInfo> {
    let clamped = percent.clamp(MIN_BRIGHTNESS_PERCENT, 100);
    #[cfg(target_os = "linux")]
    {
        let arg = format!("{clamped}%");
        if run_cmd("brightnessctl", &["set", &arg]).await.is_ok() {
            return Ok(brightness_get_linux().await);
        }
        // Fallback: write directly to `/sys/class/backlight/<dev>/brightness` if permitted (e.g., video group + udev rule).
        let wrote = tokio::task::spawn_blocking(move || -> Result<(), String> {
            let dir = Path::new("/sys/class/backlight");
            let info = read_backlight_from_dir(dir).ok_or_else(|| "No backlight device found".to_owned())?;
            let dev = info.device.ok_or_else(|| "No backlight device found".to_owned())?;
            let max: u64 = std::fs::read_to_string(dir.join(&dev).join("max_brightness"))
                .map_err(|e| e.to_string())?
                .trim()
                .parse()
                .map_err(|e: std::num::ParseIntError| e.to_string())?;
            let target = ((max.saturating_mul(clamped as u64) + 50) / 100).clamp(1, max);
            std::fs::write(dir.join(&dev).join("brightness"), target.to_string()).map_err(|e| e.to_string())
        })
        .await
        .map_err(|e| AppError::new(ErrorCode::Invalid, e.to_string()))?;
        wrote.map_err(|e| AppError::new(ErrorCode::Invalid, format!("Could not change screen brightness: {e}")))?;
        Ok(brightness_get_linux().await)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = clamped;
        Err(AppError::invalid("Display brightness controls are only available on Linux"))
    }
}

#[cfg(target_os = "linux")]
async fn audio_get_linux() -> AudioSystemStatus {
    // Prefer WirePlumber (`wpctl`), fall back to PulseAudio / pipewire-pulse (`pactl`).
    if let Ok(vol_out) = run_cmd("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"]).await
        && let Some((volume_percent, muted)) = parse_wpctl_volume(&vol_out)
    {
        let sinks = run_cmd("wpctl", &["status"]).await.map(|o| parse_wpctl_sinks(&o)).unwrap_or_default();
        return AudioSystemStatus { available: true, volume_percent, muted, sinks, backend: Some("wpctl".into()) };
    }
    if let Ok(vol_out) = run_cmd("pactl", &["get-sink-volume", "@DEFAULT_SINK@"]).await
        && let Some(volume_percent) = parse_pactl_volume(&vol_out)
    {
        let muted = run_cmd("pactl", &["get-sink-mute", "@DEFAULT_SINK@"]).await.ok().and_then(|o| parse_pactl_mute(&o)).unwrap_or(false);
        let default_sink = run_cmd("pactl", &["get-default-sink"]).await.ok();
        let sinks =
            run_cmd("pactl", &["list", "short", "sinks"]).await.map(|o| parse_pactl_sinks(&o, default_sink.as_deref())).unwrap_or_default();
        return AudioSystemStatus { available: true, volume_percent, muted, sinks, backend: Some("pactl".into()) };
    }
    AudioSystemStatus::default()
}

pub async fn audio_get() -> AudioSystemStatus {
    #[cfg(target_os = "linux")]
    {
        audio_get_linux().await
    }
    #[cfg(not(target_os = "linux"))]
    {
        AudioSystemStatus::default()
    }
}

pub async fn audio_set_volume(percent: u8) -> AppResult<AudioSystemStatus> {
    let clamped = percent.min(100);
    #[cfg(target_os = "linux")]
    {
        let wp_arg = format!("{:.2}", clamped as f64 / 100.0);
        if run_cmd("wpctl", &["set-volume", "@DEFAULT_AUDIO_SINK@", &wp_arg]).await.is_ok() {
            return Ok(audio_get_linux().await);
        }
        let pa_arg = format!("{clamped}%");
        run_cmd("pactl", &["set-sink-volume", "--", "@DEFAULT_SINK@", &pa_arg])
            .await
            .map_err(|e| AppError::new(ErrorCode::Player, format!("Could not set volume: {e}")))?;
        Ok(audio_get_linux().await)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = clamped;
        Err(AppError::invalid("System audio controls are only available on Linux"))
    }
}

pub async fn audio_set_mute(muted: bool) -> AppResult<AudioSystemStatus> {
    #[cfg(target_os = "linux")]
    {
        let flag = if muted { "1" } else { "0" };
        if run_cmd("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", flag]).await.is_ok() {
            return Ok(audio_get_linux().await);
        }
        run_cmd("pactl", &["set-sink-mute", "--", "@DEFAULT_SINK@", flag])
            .await
            .map_err(|e| AppError::new(ErrorCode::Player, format!("Could not change mute state: {e}")))?;
        Ok(audio_get_linux().await)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = muted;
        Err(AppError::invalid("System audio controls are only available on Linux"))
    }
}

pub async fn audio_set_sink(sink_id: &str) -> AppResult<AudioSystemStatus> {
    let id = sink_id.trim();
    if id.is_empty() || id.chars().any(char::is_control) {
        return Err(AppError::invalid("Invalid audio output device"));
    }
    #[cfg(target_os = "linux")]
    {
        if id.bytes().all(|b| b.is_ascii_digit()) && run_cmd("wpctl", &["set-default", id]).await.is_ok() {
            return Ok(audio_get_linux().await);
        }
        run_cmd("pactl", &["set-default-sink", "--", id])
            .await
            .map_err(|e| AppError::new(ErrorCode::Player, format!("Could not switch audio output: {e}")))?;
        Ok(audio_get_linux().await)
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err(AppError::invalid("System audio controls are only available on Linux"))
    }
}

pub async fn power_action(core: &AppCore, action: PowerAction) -> AppResult<()> {
    // Save playback progress cleanly before suspending, rebooting, or shutting down.
    let _ = tokio::time::timeout(Duration::from_secs(4), core.stop()).await;
    #[cfg(target_os = "linux")]
    {
        let arg = power_action_systemctl_arg(action);
        run_cmd("systemctl", &[arg])
            .await
            .map(|_| ())
            .map_err(|e| AppError::new(ErrorCode::Invalid, format!("Power action ({arg}) failed: {e}")))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = power_action_systemctl_arg(action);
        Err(AppError::invalid("Power controls are only available on Linux"))
    }
}

/// Read-only Nimbus OS RAUC A/B slot status, active/staged versions, boot health, and updater state.
/// Runs as the unprivileged `nimbus` user over D-Bus (never invokes `sudo`).
pub async fn os_update_status() -> OsUpdateStatus {
    #[cfg(target_os = "linux")]
    {
        let rauc = async {
            if let Ok(json_out) = run_cmd("rauc", &["status", "--output-format=json"]).await
                && let Some(parsed) = parse_rauc_status_json(&json_out)
            {
                return Some(parsed);
            }
            if let Ok(shell_out) = run_cmd("rauc", &["status", "--output-format=shell"]).await {
                return parse_rauc_status_shell(&shell_out);
            }
            None
        };
        let files = tokio::task::spawn_blocking(|| {
            let ver = std::fs::read_to_string("/etc/nimbus-os/version").ok();
            let staged = std::fs::read_to_string("/data/rauc/staged-version").ok();
            let cmdline = std::fs::read_to_string("/proc/cmdline").ok();
            (ver, staged, cmdline)
        });
        let update_unit = run_cmd("systemctl", &["show", "-p", "ActiveState,SubState,Result", "nimbus-rauc-update.service"]);
        let health_unit = run_cmd("systemctl", &["show", "-p", "ActiveState,SubState,Result", "nimbus-boot-health.service"]);

        let (rauc, files_res, update_res, health_res) = tokio::join!(rauc, files, update_unit, health_unit);
        let (ver, staged, cmdline) = files_res.unwrap_or((None, None, None));
        let cmdline_slot = cmdline.as_deref().and_then(parse_cmdline_rauc_slot);
        let update_state = update_res.ok().map(|o| parse_systemd_unit_show(&o));
        let health_state = health_res.ok().map(|o| parse_systemd_unit_show(&o));

        assemble_os_update_status(
            rauc.as_ref(),
            ver.as_deref(),
            staged.as_deref(),
            cmdline_slot.as_deref(),
            update_state.as_ref(),
            health_state.as_ref(),
        )
    }
    #[cfg(not(target_os = "linux"))]
    {
        OsUpdateStatus::default()
    }
}

/// Manually start `nimbus-rauc-update.service` (non-blocking) via systemd + Polkit (no `sudo`).
pub async fn os_update_trigger() -> AppResult<OsUpdateStatus> {
    #[cfg(target_os = "linux")]
    {
        run_cmd("systemctl", &["start", "--no-block", "nimbus-rauc-update.service"])
            .await
            .map_err(|e| AppError::new(ErrorCode::Invalid, format!("Could not start Nimbus OS updater: {e}")))?;
        Ok(os_update_status().await)
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err(AppError::invalid("Nimbus OS updates are only available on Linux (Nimbus OS)"))
    }
}

// ───────────────────────────── unit tests ─────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nimbus-kiosk-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_kiosk_env_flag() {
        assert!(parse_env_flag(Some("1")));
        assert!(parse_env_flag(Some("true")));
        assert!(parse_env_flag(Some("TRUE")));
        assert!(parse_env_flag(Some(" yes ")));
        assert!(parse_env_flag(Some("on")));
        assert!(!parse_env_flag(None));
        assert!(!parse_env_flag(Some("")));
        assert!(!parse_env_flag(Some("0")));
        assert!(!parse_env_flag(Some("false")));
        assert!(!parse_env_flag(Some("no")));
    }

    #[test]
    fn parses_sys_class_power_supply_battery_files() {
        let dir = temp_dir("battery");
        // Non-battery supplies (AC adapter, mouse) should be ignored.
        std::fs::create_dir_all(dir.join("AC")).unwrap();
        std::fs::write(dir.join("AC/online"), "1\n").unwrap();

        assert_eq!(read_battery_from_dir(&dir), None, "clean fallback when no BAT* exists");

        // Add BAT0 charging at 84%.
        std::fs::create_dir_all(dir.join("BAT0")).unwrap();
        std::fs::write(dir.join("BAT0/capacity"), "84\n").unwrap();
        std::fs::write(dir.join("BAT0/status"), "Charging\n").unwrap();

        let bat = read_battery_from_dir(&dir).expect("reads BAT0");
        assert_eq!(bat, BatteryStatus { percent: 84, charging: true, status: "Charging".into(), name: "BAT0".into() });

        // Out-of-range capacity is clamped cleanly.
        let clamped = parse_battery_files("BAT1", "105\n", "Discharging\n").unwrap();
        assert_eq!(clamped.percent, 100);
        assert!(!clamped.charging);
        assert_eq!(clamped.status, "Discharging");

        // Missing directory returns None cleanly.
        assert_eq!(read_battery_from_dir(&dir.join("nonexistent")), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn parses_nmcli_dev_status_and_escaped_wifi_list() {
        let dev_out = "\
wlp2s0:wifi:connected:Grandma\\:Home 5G
enp0s31f6:ethernet:unavailable:
lo:loopback:connected (externally):lo
";
        let net = parse_nmcli_dev_status(dev_out);
        assert!(net.connected);
        assert_eq!(net.kind, "wifi");
        assert_eq!(net.ssid.as_deref(), Some("Grandma:Home 5G"));
        assert_eq!(net.device.as_deref(), Some("wlp2s0"));

        let saved_out = "\
Grandma\\:Home 5G:802-11-wireless
CoffeeShop:802-11-wireless
Wired connection 1:802-3-ethernet
";
        let saved = parse_nmcli_saved_wifi(saved_out);
        assert!(saved.contains("Grandma:Home 5G"));
        assert!(saved.contains("CoffeeShop"));
        assert!(!saved.contains("Wired connection 1"));

        let wifi_out = "\
*:Grandma\\:Home 5G:72:WPA2
 :Grandma\\:Home 5G:88:WPA2
 :NeighborNet:95:WPA2 WPA3
 :CoffeeShop:40:--
 ::60:WPA2
";
        let list = parse_nmcli_wifi_list(wifi_out, &saved);
        assert_eq!(list.len(), 3, "empty SSID dropped and duplicate BSSID merged");
        // Active network first even if another SSID has stronger signal.
        assert_eq!(list[0].ssid, "Grandma:Home 5G");
        assert!(list[0].in_use);
        assert!(list[0].saved);
        assert_eq!(list[0].signal, 88, "keeps strongest signal across BSSIDs");
        assert_eq!(list[1].ssid, "NeighborNet");
        assert!(!list[1].saved);
        assert_eq!(list[2].ssid, "CoffeeShop");
        assert_eq!(list[2].security, "Open");
        assert!(list[2].saved);
    }

    #[test]
    fn parses_nmcli_disconnected_and_ethernet() {
        let disconnected = "wlp2s0:wifi:disconnected:\nenp0s31f6:ethernet:unavailable:\n";
        let net = parse_nmcli_dev_status(disconnected);
        assert!(!net.connected);
        assert_eq!(net.kind, "disconnected");
        assert_eq!(net.ssid, None);

        let eth = "enp0s31f6:ethernet:connected:Wired connection 1\nwlp2s0:wifi:disconnected:\n";
        let net_eth = parse_nmcli_dev_status(eth);
        assert!(net_eth.connected);
        assert_eq!(net_eth.kind, "ethernet");
        assert_eq!(net_eth.ssid, None);
    }

    #[test]
    fn parses_bluetoothctl_devices_and_info() {
        let devices_out = "\
\x1b[0;92mDevice AA:BB:CC:DD:EE:FF Sony WH-1000XM4\x1b[0m
Device 11:22:33:44:55:66 Living Room Remote
Device AA:BB:CC:DD:EE:FF Sony WH-1000XM4
Device NOT-A-MAC Bad Entry
";
        let devs = parse_bluetoothctl_devices(devices_out);
        assert_eq!(
            devs,
            vec![
                ("AA:BB:CC:DD:EE:FF".to_owned(), "Sony WH-1000XM4".to_owned()),
                ("11:22:33:44:55:66".to_owned(), "Living Room Remote".to_owned()),
            ]
        );

        let info_out = "\
Device AA:BB:CC:DD:EE:FF (public)
\tName: WH-1000XM4
\tAlias: Grandpa's Headphones
\tIcon: audio-headset
\tPaired: yes
\tBonded: yes
\tTrusted: yes
\tConnected: yes
";
        let parsed = parse_bluetoothctl_info("aa:bb:cc:dd:ee:ff", info_out, Some("Fallback"));
        assert_eq!(parsed.address, "AA:BB:CC:DD:EE:FF");
        assert_eq!(parsed.name, "Grandpa's Headphones");
        assert!(parsed.paired);
        assert!(parsed.connected);
        assert!(parsed.trusted);
        assert_eq!(parsed.icon.as_deref(), Some("audio-headset"));

        assert!(is_valid_mac("AA:BB:CC:DD:EE:FF"));
        assert!(is_valid_mac("00:1a:2b:3c:4d:5e"));
        assert!(!is_valid_mac("AA:BB:CC:DD:EE:GG"));
        assert!(!is_valid_mac("AA:BB:CC:DD:EE;rm -rf /"));
    }

    #[test]
    fn parses_brightness_and_sysfs_backlight() {
        let b = parse_brightnessctl_machine("intel_backlight,backlight,480,50%,960\n").unwrap();
        assert!(b.available);
        assert_eq!(b.percent, 50);
        assert_eq!(b.device.as_deref(), Some("intel_backlight"));

        let dir = temp_dir("backlight");
        std::fs::create_dir_all(dir.join("acpi_video0")).unwrap();
        std::fs::write(dir.join("acpi_video0/brightness"), "75\n").unwrap();
        std::fs::write(dir.join("acpi_video0/max_brightness"), "100\n").unwrap();

        let sysfs = read_backlight_from_dir(&dir).unwrap();
        assert!(sysfs.available);
        assert_eq!(sysfs.percent, 75);
        assert_eq!(sysfs.device.as_deref(), Some("acpi_video0"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn parses_wpctl_and_pactl_audio_outputs() {
        assert_eq!(parse_wpctl_volume("Volume: 0.72\n"), Some((72, false)));
        assert_eq!(parse_wpctl_volume("Volume: 0.35 [MUTED]\n"), Some((35, true)));

        let wp_status = "\
PipeWire 'pipewire-0' [1.0.3]
Audio
 ├─ Devices:
 │      42. Built-in Audio [alsa]
 ├─ Sinks:
 │  *   47. Built-in Audio Analog Stereo     [vol: 0.72]
 │      53. Sony WH-1000XM4                  [vol: 0.85]
 ├─ Sources:
 │  *   48. Built-in Audio Analog Stereo     [vol: 1.00]
Video
";
        let sinks = parse_wpctl_sinks(wp_status);
        assert_eq!(
            sinks,
            vec![
                AudioSink { id: "47".into(), name: "Built-in Audio Analog Stereo".into(), is_default: true },
                AudioSink { id: "53".into(), name: "Sony WH-1000XM4".into(), is_default: false },
            ]
        );

        assert_eq!(parse_pactl_volume("Volume: front-left: 49152 /  75% / -7.50 dB,   front-right: 49152 /  75% / -7.50 dB"), Some(75));
        assert_eq!(parse_pactl_mute("Mute: yes\n"), Some(true));
        assert_eq!(parse_pactl_mute("Mute: no\n"), Some(false));

        let pa_sinks = "0\talsa_output.pci-0000_00_1f.3.analog-stereo\tPipeWire\ts32le 2ch 48000Hz\tRUNNING\n1\tbluez_output.AA_BB.1\tPipeWire\ts16le 2ch 48000Hz\tIDLE\n";
        let parsed_pa = parse_pactl_sinks(pa_sinks, Some("bluez_output.AA_BB.1\n"));
        assert_eq!(parsed_pa.len(), 2);
        assert!(!parsed_pa[0].is_default);
        assert!(parsed_pa[1].is_default);
        assert_eq!(parsed_pa[1].id, "bluez_output.AA_BB.1");
    }

    #[test]
    fn power_action_maps_to_systemctl_verbs() {
        assert_eq!(power_action_systemctl_arg(PowerAction::Sleep), "suspend");
        assert_eq!(power_action_systemctl_arg(PowerAction::Restart), "reboot");
        assert_eq!(power_action_systemctl_arg(PowerAction::Shutdown), "poweroff");
    }

    #[tokio::test]
    async fn kiosk_caregiver_pin_lock_round_trip() {
        let dir = temp_dir("lock");
        let core = nimbus_application::AppCore::start_in_memory(|_| {
            struct Noop;
            impl nimbus_playback::Player for Noop {
                fn prepare(&self, _: nimbus_playback::MediaSource) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn play(&self) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn pause(&self) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn seek(&self, _: i64) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn select_audio_track(&self, _: i64) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn select_subtitle_track(&self, _: Option<i64>) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn set_subtitle_delay(&self, _: i64) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn set_volume(&self, _: f64) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn set_muted(&self, _: bool) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn stop(&self) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn snapshot(&self) -> nimbus_playback::PlayerSnapshot {
                    nimbus_playback::PlayerSnapshot::default()
                }
            }
            std::sync::Arc::new(Noop)
        })
        .await
        .unwrap();

        let lock = KioskLockState::load(&dir);
        assert!(!lock.view(&core).await.enabled);

        // Configure a caregiver PIN.
        let view = lock.configure(&core, "caregiver", None, Some("2468".into()), None).await.unwrap();
        assert!(view.enabled);
        assert_eq!(view.mode, "caregiver");
        assert!(view.unlocked, "stays unlocked for the caregiver who just set it");

        // Reloading from disk starts locked.
        let reloaded = KioskLockState::load(&dir);
        assert!(reloaded.view(&core).await.enabled);
        assert!(!reloaded.view(&core).await.unlocked);

        // Wrong PIN rejected.
        assert!(reloaded.verify_and_unlock(&core, "0000").await.is_err());
        assert!(!reloaded.view(&core).await.unlocked);

        // Correct PIN unlocks.
        let unlocked = reloaded.verify_and_unlock(&core, "2468").await.unwrap();
        assert!(unlocked.unlocked);

        // Relock locks again.
        assert!(!reloaded.relock(&core).await.unlocked);

        // Disabling lock requires current PIN when locked.
        assert!(reloaded.configure(&core, "off", None, None, None).await.is_err());
        let off = reloaded.configure(&core, "off", None, None, Some("2468".into())).await.unwrap();
        assert!(!off.enabled);

        // Profile PIN mode works with a profile that has a PIN.
        core.set_profile_pin("default", Some("1357".into()), None).await.unwrap();
        let prof_lock = reloaded.configure(&core, "profile", Some("default".into()), None, None).await.unwrap();
        assert!(prof_lock.enabled);
        assert_eq!(prof_lock.mode, "profile");
        assert_eq!(prof_lock.profile_id.as_deref(), Some("default"));
        assert!(!reloaded.relock(&core).await.unlocked);
        assert!(reloaded.require_unlocked(&core).await.is_err(), "server-side gate blocks when locked");
        assert!(reloaded.verify_and_unlock(&core, "9999").await.is_err());
        assert!(reloaded.verify_and_unlock(&core, "1357").await.unwrap().unlocked);
        assert!(reloaded.require_unlocked(&core).await.is_ok(), "server-side gate allows when unlocked");

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn kiosk_profile_lock_stays_locked_when_the_profile_list_cannot_be_read() {
        let dir = temp_dir("lock-unreadable");
        let core = nimbus_application::AppCore::start(&dir, |_| {
            struct Noop;
            impl nimbus_playback::Player for Noop {
                fn prepare(&self, _: nimbus_playback::MediaSource) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn play(&self) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn pause(&self) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn seek(&self, _: i64) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn select_audio_track(&self, _: i64) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn select_subtitle_track(&self, _: Option<i64>) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn set_subtitle_delay(&self, _: i64) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn set_volume(&self, _: f64) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn set_muted(&self, _: bool) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn stop(&self) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn snapshot(&self) -> nimbus_playback::PlayerSnapshot {
                    nimbus_playback::PlayerSnapshot::default()
                }
            }
            std::sync::Arc::new(Noop)
        })
        .await
        .unwrap();

        core.set_profile_pin("default", Some("1357".into()), None).await.unwrap();
        let lock = KioskLockState::load(&dir);
        lock.configure(&core, "profile", Some("default".into()), None, None).await.unwrap();
        lock.relock(&core).await;

        // Make the saved profile list unreadable.
        nimbus_local_store::Store::open(&dir.join("nimbus.db")).unwrap().set_pref("profiles", &"not a list", false).unwrap();

        let view = lock.view(&core).await;
        assert!(view.enabled && !view.unlocked);
        assert_eq!(view.mode, "profile");
        assert!(lock.require_unlocked(&core).await.is_err());
        assert!(lock.verify_and_unlock(&core, "1357").await.is_err(), "the PIN can't be checked, so it doesn't unlock");
        assert!(lock.configure(&core, "off", None, None, None).await.is_err());
        // The lock is still saved for the next start.
        assert!(!KioskLockState::load(&dir).view(&core).await.unlocked);

        drop(core);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn kiosk_caregiver_guesses_sent_at_once_cannot_get_past_the_lockout() {
        let dir = temp_dir("lock-parallel");
        let lock = KioskLockState::load(&dir);
        let hash = hash_pin_pbkdf2("aa", "2468", 1_000);
        let guess = |pin: &'static str| lock.verify_caregiver("aa".into(), hash.clone(), PinKdf::Pbkdf2Sha256, Some(1_000), pin);

        // Five wrong tries and then the right PIN, all in flight at once: the sixth is already locked out.
        let results = tokio::join!(guess("0000"), guess("0001"), guess("0002"), guess("0003"), guess("0004"), guess("2468"));
        assert!(results.0.is_err() && results.4.is_err());
        assert!(results.5.is_err_and(|e| e.to_string().contains("Too many wrong PINs")));

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn kiosk_caregiver_pin_uses_pbkdf2_and_migrates_legacy_sha256() {
        let dir = temp_dir("lock-migrate");
        let core = nimbus_application::AppCore::start_in_memory(|_| {
            struct Noop;
            impl nimbus_playback::Player for Noop {
                fn prepare(&self, _: nimbus_playback::MediaSource) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn play(&self) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn pause(&self) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn seek(&self, _: i64) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn select_audio_track(&self, _: i64) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn select_subtitle_track(&self, _: Option<i64>) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn set_subtitle_delay(&self, _: i64) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn set_volume(&self, _: f64) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn set_muted(&self, _: bool) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn stop(&self) -> Result<(), nimbus_playback::PlayerError> {
                    Ok(())
                }
                fn snapshot(&self) -> nimbus_playback::PlayerSnapshot {
                    nimbus_playback::PlayerSnapshot::default()
                }
            }
            std::sync::Arc::new(Noop)
        })
        .await
        .unwrap();

        // 1. Write a legacy 20k bare SHA-256 kiosk-lock.json (no `kdf` field).
        let legacy_salt = "00112233445566778899aabbccddeeff";
        let legacy_hash = hash_pin_legacy_sha256(legacy_salt, "4321");
        let legacy_json = serde_json::json!({
            "mode": "caregiver",
            "salt": legacy_salt,
            "hash": legacy_hash,
        });
        std::fs::write(dir.join(LOCK_FILE), serde_json::to_vec_pretty(&legacy_json).unwrap()).unwrap();

        let lock = KioskLockState::load(&dir);
        assert!(lock.require_unlocked(&core).await.is_err());
        assert!(lock.verify_and_unlock(&core, "9999").await.is_err());

        // 2. Verifying the legacy PIN succeeds and transparently migrates on disk to PBKDF2-HMAC-SHA256.
        let unlocked = lock.verify_and_unlock(&core, "4321").await.unwrap();
        assert!(unlocked.unlocked);
        let saved: LockConfig = serde_json::from_slice(&std::fs::read(dir.join(LOCK_FILE)).unwrap()).unwrap();
        match saved {
            LockConfig::Caregiver { salt, kdf, iterations, .. } => {
                assert_eq!(kdf, PinKdf::Pbkdf2Sha256);
                assert_eq!(iterations, Some(PIN_PBKDF2_ROUNDS));
                assert_ne!(salt, legacy_salt, "migration generates a fresh CSPRNG salt");
                assert_eq!(salt.len(), 32);
            }
            other => panic!("expected migrated caregiver config, got {other:?}"),
        }

        // 3. Reloading the migrated file verifies the same PIN under PBKDF2.
        let reloaded = KioskLockState::load(&dir);
        assert!(reloaded.verify_and_unlock(&core, "4321").await.unwrap().unlocked);

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn parses_rauc_status_json_shell_and_assembles_os_update_status() {
        let json = r#"{
            "compatible": "nimbus-os-x86_64",
            "booted": "A",
            "boot_primary": "rootfs.1",
            "slots": [
                {
                    "rootfs.0": {
                        "bootname": "A",
                        "state": "booted",
                        "boot_status": "good",
                        "slot_status": { "status": "ok", "bundle": { "version": "0.5.0" } }
                    }
                },
                {
                    "rootfs.1": {
                        "bootname": "B",
                        "state": "inactive",
                        "boot_status": "good",
                        "slot_status": { "status": "ok", "bundle": { "version": "0.5.1" } }
                    }
                }
            ]
        }"#;
        let parsed = parse_rauc_status_json(json).expect("parses RAUC json");
        let st = assemble_os_update_status(Some(&parsed), Some("0.5.0\n"), None, Some("A"), None, None);
        assert!(st.available);
        assert_eq!(st.active_slot.as_deref(), Some("A"));
        assert_eq!(st.active_version.as_deref(), Some("0.5.0"));
        assert_eq!(st.staged_version.as_deref(), Some("0.5.1"));
        assert_eq!(st.boot_health, "good");
        assert!(st.reboot_required);
        assert_eq!(st.update_state, "staged");

        // When active slot A is primary and inactive slot B only holds an older rollback image, reboot is NOT required.
        let idle_shell = "\
RAUC_SYSTEM_BOOTED_BOOTNAME='A'
RAUC_SYSTEM_BOOT_PRIMARY='rootfs.0'
RAUC_SLOT_NAME_0='rootfs.0'
RAUC_SLOT_BOOTNAME_0='A'
RAUC_SLOT_STATE_0='booted'
RAUC_SLOT_BOOT_STATUS_0='good'
RAUC_SLOT_BUNDLE_VERSION_0='0.5.1'
RAUC_SLOT_NAME_1='rootfs.1'
RAUC_SLOT_BOOTNAME_1='B'
RAUC_SLOT_STATE_1='inactive'
RAUC_SLOT_BOOT_STATUS_1='good'
RAUC_SLOT_BUNDLE_VERSION_1='0.5.0'
";
        let parsed_shell = parse_rauc_status_shell(idle_shell).expect("parses RAUC shell");
        let running = parse_systemd_unit_show("ActiveState=activating\nSubState=start\nResult=success\n");
        let st_running = assemble_os_update_status(Some(&parsed_shell), Some("0.5.1"), None, None, Some(&running), None);
        assert!(!st_running.reboot_required);
        assert_eq!(st_running.staged_version, None);
        assert!(st_running.updating);
        assert_eq!(st_running.update_state, "running");

        assert_eq!(parse_cmdline_rauc_slot("quiet splash rauc.slot=B loglevel=3").as_deref(), Some("B"));
        assert!(!assemble_os_update_status(None, None, None, None, None, None).available);
    }
}
