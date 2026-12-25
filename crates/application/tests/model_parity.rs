//! The data that crosses the Rust / TypeScript / Kotlin boundary is declared three times. A field added in Rust but not
//! in the other two is silently dropped by the Android app (which ignores unknown keys) or read as `undefined` by the
//! frontend, and then lost again the next time that client saves. These tests read the three declarations and check that
//! each client's field list matches the Rust one, name for name.

use regex::Regex;
use std::collections::BTreeSet;

const KOTLIN: &str = "apps/android-tv/app/src/main/java/dev/nimbus/media/tv/core/Models.kt";
const TYPESCRIPT: &str = "apps/desktop/src/services/types.ts";

fn source(path: &str) -> String {
    let full = format!("{}/../../{path}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&full).unwrap_or_else(|e| panic!("can't read {full}: {e}")).replace("\r\n", "\n")
}

fn camel(snake: &str) -> String {
    let mut parts = snake.split('_');
    let first = parts.next().unwrap_or_default().to_owned();
    first + &parts.map(|p| p[..1].to_uppercase() + &p[1..]).collect::<String>()
}

/// The public fields of `pub struct name { … }` (serialized in camelCase, which every one of these structs uses).
fn rust_fields(path: &str, name: &str) -> BTreeSet<String> {
    let text = source(path);
    let start = text.find(&format!("pub struct {name} {{")).unwrap_or_else(|| panic!("pub struct {name} in {path}"));
    let body = &text[start..start + text[start..].find("\n}\n").expect("end of struct")];
    Regex::new(r"(?m)^\s+pub (\w+):").unwrap().captures_iter(body).map(|c| camel(&c[1])).collect()
}

/// The `val` names in the parameter list of `data class name(…)`.
fn kotlin_fields(name: &str) -> BTreeSet<String> {
    let text = source(KOTLIN);
    let from = text.find(&format!("data class {name}(")).unwrap_or_else(|| panic!("data class {name} in Models.kt"));
    let open = from + format!("data class {name}").len();
    let mut depth = 0;
    let mut end = open;
    for (i, c) in text[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    end = open + i;
                    break;
                }
            }
            _ => {}
        }
    }
    let body = Regex::new(r"//[^\n]*").unwrap().replace_all(&text[open..end], "");
    Regex::new(r"\bval (\w+)\s*:").unwrap().captures_iter(&body).map(|c| c[1].to_owned()).collect()
}

/// The keys of `export interface name { … }`.
fn ts_fields(name: &str) -> BTreeSet<String> {
    let text = source(TYPESCRIPT);
    let start = text.find(&format!("export interface {name} {{")).unwrap_or_else(|| panic!("interface {name} in types.ts"));
    let body = &text[start..start + text[start..].find("\n}\n").expect("end of interface")];
    let body = Regex::new(r"//[^\n]*|/\*[\s\S]*?\*/").unwrap().replace_all(body, "");
    Regex::new(r"(?m)^\s*(\w+)\??:").unwrap().captures_iter(&body).map(|c| c[1].to_owned()).collect()
}

fn diff(label: &str, rust: &BTreeSet<String>, other: &BTreeSet<String>, problems: &mut Vec<String>) {
    let missing: Vec<_> = rust.difference(other).collect();
    let extra: Vec<_> = other.difference(rust).collect();
    if !missing.is_empty() {
        problems.push(format!("{label} lacks {missing:?}"));
    }
    if !extra.is_empty() {
        problems.push(format!("{label} has {extra:?}, which Rust doesn't send"));
    }
}

/// (Rust file, type, in Kotlin, in TypeScript). The Kotlin and TypeScript types carry the Rust type's name.
const MODELS: &[(&str, &str, bool, bool)] = &[
    ("crates/application/src/settings.rs", "Settings", true, true),
    ("crates/application/src/settings.rs", "NetworkSettings", true, true),
    ("crates/application/src/profiles.rs", "ProfileView", true, true),
    ("crates/application/src/video.rs", "VideoChoices", false, true),
    ("crates/application/src/views.rs", "AppStatus", true, true),
    ("crates/application/src/views.rs", "ProviderInfo", true, true),
    ("crates/application/src/views.rs", "ProviderPreview", true, true),
    ("crates/application/src/views.rs", "NextVideo", true, true),
    ("crates/application/src/views.rs", "NowPlayingInfo", true, true),
    ("crates/application/src/views.rs", "PlayerView", true, true),
    ("crates/application/src/views.rs", "StreamsView", true, true),
    ("crates/application/src/collections.rs", "CollectionView", true, true),
    ("crates/application/src/collections.rs", "RatingView", true, true),
    ("crates/application/src/vault.rs", "VaultStatusView", true, true),
    ("crates/playback-contract/src/lib.rs", "PlayerSnapshot", true, true),
    ("crates/playback-contract/src/lib.rs", "Track", true, true),
    ("crates/stream-resolver/src/lib.rs", "QualityInfo", true, true),
    ("crates/stream-resolver/src/lib.rs", "RankedStream", true, true),
    ("crates/domain/src/lib.rs", "MediaSummary", true, true),
    ("crates/domain/src/lib.rs", "MediaDetails", true, false),
    ("crates/domain/src/lib.rs", "StreamDescriptor", true, true),
    ("crates/domain/src/lib.rs", "SubtitleDescriptor", true, true),
    ("crates/domain/src/progress.rs", "PlaybackProgress", true, true),
];

#[test]
fn clients_declare_the_same_fields_as_rust() {
    let mut problems = Vec::new();
    for (path, name, kotlin, typescript) in MODELS {
        let rust = rust_fields(path, name);
        assert!(!rust.is_empty(), "no fields found for {name}; has the struct layout changed?");
        if *kotlin {
            diff(&format!("Kotlin {name}"), &rust, &kotlin_fields(name), &mut problems);
        }
        if *typescript {
            diff(&format!("TypeScript {name}"), &rust, &ts_fields(name), &mut problems);
        }
    }
    assert!(problems.is_empty(), "the clients' models have drifted from Rust:\n{}", problems.join("\n"));
}

#[test]
fn the_field_readers_find_what_they_should() {
    // A reader that quietly finds nothing would make the check above pass for the wrong reason.
    assert!(rust_fields("crates/application/src/settings.rs", "Settings").contains("discordRichPresence"));
    assert!(kotlin_fields("Settings").contains("discordRichPresence"));
    assert!(ts_fields("Settings").contains("discordRichPresence"));
    assert_eq!(camel("net_bytes_per_sec"), "netBytesPerSec");
}
