//! "Is there a newer version?" as one check every client can use.
//!
//! Desktop installs still go through the signed Tauri updater. This answers the question the same way
//! on every platform, including Android, which has no updater plugin, from a small JSON manifest
//! published with each release. Tauri's `latest.json` and the Android manifest both fit the shape
//! read here; anything else in them is ignored.

use crate::{AppCore, AppResult, VERSION};
use serde::{Deserialize, Serialize};

const MAX_MANIFEST_BYTES: usize = 256 * 1024;

#[derive(Debug, Deserialize)]
struct Manifest {
    version: String,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    pub available: bool,
    pub notes: Option<String>,
    /// Where to get it (the APK, for Android). Absent in desktop manifests.
    pub url: Option<String>,
    /// SHA-256 of the file at `url`, hex, when the manifest gives one.
    pub sha256: Option<String>,
}

/// `1.2.3`, `v1.2.3`, `1.2.3-beta.1` and `1.2.3+build` become the three numbers and the pre-release
/// tag, if any. Fewer than three numbers read as zeros; more than three, or a non-number, is rejected.
fn parse_version(s: &str) -> Option<([u64; 3], Option<String>)> {
    let s = s.trim().trim_start_matches(['v', 'V']);
    let s = s.split('+').next()?;
    let (core, pre) = match s.split_once('-') {
        Some((c, p)) => (c, Some(p.to_string())),
        None => (s, None),
    };
    let mut nums = [0u64; 3];
    let mut parts = core.split('.');
    for slot in &mut nums {
        match parts.next() {
            Some(p) => *slot = p.parse().ok()?,
            None => break,
        }
    }
    if parts.next().is_some() {
        return None;
    }
    Some((nums, pre))
}

/// Is `candidate` newer than `current`? An unreadable version is never newer. A release is newer than a
/// pre-release of the same numbers; two pre-releases compare as plain text, which is enough for
/// `beta.1` before `beta.2`.
pub fn is_newer(current: &str, candidate: &str) -> bool {
    let (Some((a, ap)), Some((b, bp))) = (parse_version(current), parse_version(candidate)) else {
        return false;
    };
    match a.cmp(&b) {
        std::cmp::Ordering::Less => true,
        std::cmp::Ordering::Greater => false,
        std::cmp::Ordering::Equal => match (ap, bp) {
            (Some(_), None) => true,
            (None, _) => false,
            (Some(x), Some(y)) => x < y,
        },
    }
}

impl AppCore {
    /// Fetch a release manifest and say whether it describes a newer version than this build. The fetch
    /// goes through the same network policy as add-on requests (public https only, redirects checked).
    pub async fn check_update(&self, manifest_url: &str) -> AppResult<UpdateInfo> {
        let (_, m): (_, Manifest) = self.http.get_json(manifest_url, MAX_MANIFEST_BYTES).await?;
        Ok(UpdateInfo {
            current: VERSION.into(),
            available: is_newer(VERSION, &m.version),
            latest: m.version.trim_start_matches(['v', 'V']).to_string(),
            notes: m.notes,
            url: m.url,
            sha256: m.sha256,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_versions_are_detected() {
        assert!(is_newer("0.3.0", "0.3.1"));
        assert!(is_newer("0.3.9", "0.4.0"));
        assert!(is_newer("0.9.0", "1.0.0"));
        assert!(is_newer("0.3.0", "v0.3.1"));
        assert!(is_newer("0.3", "0.3.1"));
    }

    #[test]
    fn same_or_older_is_not_an_update() {
        assert!(!is_newer("0.3.0", "0.3.0"));
        assert!(!is_newer("0.3.1", "0.3.0"));
        assert!(!is_newer("1.0.0", "0.9.9"));
        assert!(!is_newer("0.3.0", "v0.3.0+build5"));
    }

    #[test]
    fn numbers_compare_as_numbers_not_text() {
        assert!(is_newer("0.9.0", "0.10.0"));
        assert!(!is_newer("0.10.0", "0.9.0"));
    }

    #[test]
    fn prereleases_sort_before_their_release() {
        assert!(is_newer("0.4.0-beta.1", "0.4.0"));
        assert!(!is_newer("0.4.0", "0.4.0-beta.1"));
        assert!(is_newer("0.4.0-beta.1", "0.4.0-beta.2"));
        assert!(is_newer("0.3.0", "0.4.0-beta.1"));
    }

    #[test]
    fn unreadable_versions_are_never_newer() {
        assert!(!is_newer("0.3.0", ""));
        assert!(!is_newer("0.3.0", "latest"));
        assert!(!is_newer("0.3.0", "1.2.3.4"));
        assert!(!is_newer("garbage", "1.0.0"));
    }

    #[test]
    fn a_tauri_manifest_parses() {
        let json = r#"{"version":"0.3.1","notes":"Fixes","pub_date":"2026-11-01T00:00:00Z","platforms":{"windows-x86_64":{"signature":"x","url":"https://example.com/a"}}}"#;
        let m: Manifest = serde_json::from_str(json).unwrap();
        assert_eq!(m.version, "0.3.1");
        assert_eq!(m.notes.as_deref(), Some("Fixes"));
        assert!(m.url.is_none());
    }

    #[test]
    fn an_android_manifest_parses() {
        let json = r#"{"version":"0.3.1","url":"https://example.com/nimbus-tv.apk","sha256":"abc123","versionCode":31}"#;
        let m: Manifest = serde_json::from_str(json).unwrap();
        assert_eq!(m.url.as_deref(), Some("https://example.com/nimbus-tv.apk"));
        assert_eq!(m.sha256.as_deref(), Some("abc123"));
    }
}
