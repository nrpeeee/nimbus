//! The add-on backup: the installed add-ons' links as text to keep, and reading such text back. One implementation
//! for every client (the desktop app, the dev bridge and Android used to each have their own copy).
//!
//! The format is `{"format":"nimbus-addons","version":1,"addons":[{"url":…,"enabled":…}]}`. Reading also accepts just a
//! JSON list of links, or one link per line.

use crate::AppCore;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;

/// Marks the file as a Nimbus add-on list, so a random pasted JSON isn't mistaken for one.
pub const FORMAT: &str = "nimbus-addons";
/// The backup layout this build writes and reads; a higher number comes from a newer Nimbus.
const VERSION: u64 = 1;
const MAX_ENTRIES: usize = 200;
const MAX_URL_LENGTH: usize = 2048;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupEntry {
    pub url: String,
    pub enabled: bool,
}

#[derive(Serialize)]
struct BackupFile<'a> {
    format: &'a str,
    version: u32,
    addons: &'a [BackupEntry],
}

/// The add-ons, in priority order, as text to keep. The links can contain private tokens.
pub fn build(addons: &[BackupEntry]) -> String {
    serde_json::to_string_pretty(&BackupFile { format: FORMAT, version: VERSION as u32, addons }).expect("a plain struct serializes")
}

fn is_installable(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    ["http://", "https://", "stremio://"].iter().any(|p| lower.starts_with(p) && url.len() > p.len())
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Read a backup back: the object [`build`] writes, a list of links, or one link per line. Drops duplicates, keeping
/// the first occurrence's order. The error is a message fit to show.
pub fn parse(text: &str) -> Result<Vec<BackupEntry>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Paste a backup first.".into());
    }
    let raw: Value = if text.starts_with('{') || text.starts_with('[') {
        serde_json::from_str(text).map_err(|_| "That doesn't look like a complete backup (it isn't valid JSON).".to_owned())?
    } else {
        Value::Array(text.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| Value::String(l.to_owned())).collect())
    };
    let items = match &raw {
        Value::Array(a) => a,
        Value::Object(o) if o.get("format").and_then(Value::as_str) == Some(FORMAT) => {
            // No version means the first layout; a layout this build doesn't know could mean something else by its fields.
            if o.get("version").and_then(Value::as_u64).unwrap_or(1) != VERSION {
                return Err("That backup was made by a newer version of Nimbus. Update Nimbus to restore it.".into());
            }
            match o.get("addons") {
                Some(Value::Array(a)) => a,
                _ => return Err("That isn't a Nimbus add-on backup.".into()),
            }
        }
        _ => return Err("That isn't a Nimbus add-on backup.".into()),
    };
    if items.len() > MAX_ENTRIES {
        return Err(format!("That backup lists {} add-ons; the limit is {MAX_ENTRIES}.", items.len()));
    }
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    for item in items {
        let url = match item {
            Value::String(s) => Some(s.as_str()),
            Value::Object(o) => o.get("url").and_then(Value::as_str),
            _ => None,
        };
        let Some(url) = url.map(str::trim) else { continue };
        if url.is_empty() || url.chars().count() > MAX_URL_LENGTH || !is_installable(url) || !seen.insert(url.to_owned()) {
            continue;
        }
        let enabled = item.as_object().is_none_or(|o| o.get("enabled") != Some(&Value::Bool(false)));
        entries.push(BackupEntry { url: url.to_owned(), enabled });
    }
    if entries.is_empty() {
        return Err("No add-on links were found in that backup.".into());
    }
    Ok(entries)
}

impl AppCore {
    /// The installed add-ons as backup text (see [`build`]).
    pub fn addons_backup(&self) -> String {
        let entries: Vec<BackupEntry> = self
            .list_providers()
            .into_iter()
            // Personal media servers store tokens in the OS credential store, not in their URL.
            .filter(|p| p.manifest.protocol != nimbus_provider_api::ProviderProtocol::Jellyfin)
            .map(|p| BackupEntry { url: p.manifest_url, enabled: p.enabled })
            .collect();
        build(&entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(url: &str, enabled: bool) -> BackupEntry {
        BackupEntry { url: url.into(), enabled }
    }

    #[test]
    fn round_trips_what_it_writes() {
        let list = vec![entry("https://a.example/manifest.json", true), entry("stremio://b.example/manifest.json", false)];
        let text = build(&list);
        assert!(text.contains("nimbus-addons"));
        assert_eq!(parse(&text).unwrap(), list);
    }

    #[test]
    fn accepts_one_link_per_line_and_a_plain_list() {
        let lines = parse("https://a.example/manifest.json\r\n\r\n stremio://b.example/manifest.json \n").unwrap();
        assert_eq!(lines, vec![entry("https://a.example/manifest.json", true), entry("stremio://b.example/manifest.json", true)]);
        assert_eq!(parse(r#"["https://a.example/m.json"]"#).unwrap(), vec![entry("https://a.example/m.json", true)]);
    }

    #[test]
    fn drops_duplicates_and_unsafe_links_and_keeps_the_enabled_flag() {
        let text = r#"{"format":"nimbus-addons","addons":[
            {"url":"https://a/x","enabled":false},{"url":"https://a/x"},{"url":"javascript:alert(1)"},{"url":"https://b/x"},"ftp://c/x",
            "https://has space/x"]}"#;
        assert_eq!(parse(text).unwrap(), vec![entry("https://a/x", false), entry("https://b/x", true)]);
    }

    #[test]
    fn says_why_a_backup_can_not_be_read() {
        assert_eq!(parse("   ").unwrap_err(), "Paste a backup first.");
        assert!(parse(r#"{"format":"#).unwrap_err().contains("isn't valid JSON"));
        assert_eq!(parse(r#"{"hello":1}"#).unwrap_err(), "That isn't a Nimbus add-on backup.");
        assert_eq!(parse(r#"{"format":"other","addons":[]}"#).unwrap_err(), "That isn't a Nimbus add-on backup.");
        assert_eq!(parse(r#"["nope"]"#).unwrap_err(), "No add-on links were found in that backup.");
        let many = format!("[{}]", (0..201).map(|i| format!("\"https://h{i}/x\"")).collect::<Vec<_>>().join(","));
        assert!(parse(&many).unwrap_err().contains("the limit is 200"));
        assert!(parse(r#"{"format":"nimbus-addons","version":2,"addons":["https://a/x"]}"#).unwrap_err().contains("newer version"));
        // A control character inside a link is refused like whitespace.
        assert_eq!(parse("[\"https://a/x\\u0007\"]").unwrap_err(), "No add-on links were found in that backup.");
    }
}
