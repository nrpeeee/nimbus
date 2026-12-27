//! Every client speaks the same command names, but they're written in several places and languages: the Tauri shell
//! (Rust), the frontend (`api.ts`), the Android app (`Core.kt`) and the shared `dispatch` that the dev bridge and Android
//! run. A name that's missing or misspelled in one of them only shows up when someone uses that screen. These tests
//! read the sources and check that the lists agree. (Within the Tauri shell, its `build.rs` checks the command
//! functions and `capabilities/default.json` against `generate_handler!`.)

use regex::Regex;
use std::collections::BTreeSet;

/// Commands only the desktop shell has: they need a window or the desktop's own player and installer, so `dispatch`
/// doesn't, and each other client answers them itself or does without.
const DESKTOP_ONLY: &[&str] = &[
    "startup_failure",
    "startup_open_data_folder",
    "startup_set_database_aside",
    "deep_link_take_pending",
    "install_info",
    "player_engine",
    "display_hdr",
    "window_fullscreen",
    "diagnostics_open",
    "sync_open_login_page",
    // Desktop-only network adapter enumeration for torrent VPN pinning (Android routes VPNs through OS VpnService).
    "network_adapters_list",
    // Casting talks to Chromecasts on the local network from the desktop shell.
    "start_cast_discovery",
    "stop_cast_discovery",
    "get_cast_devices",
    "cast_load_media",
    "cast_play",
    "cast_pause",
    "cast_seek",
    "cast_set_volume",
    "cast_stop",
    // Kiosk / Appliance mode talks to Linux hardware/system services and desktop-local caregiver PIN lock.
    "kiosk_config",
    "kiosk_system_status",
    "kiosk_wifi_scan",
    "kiosk_wifi_connect",
    "kiosk_wifi_forget",
    "kiosk_bluetooth_list",
    "kiosk_bluetooth_connect",
    "kiosk_bluetooth_disconnect",
    "kiosk_bluetooth_remove",
    "kiosk_brightness_get",
    "kiosk_brightness_set",
    "kiosk_audio_get",
    "kiosk_audio_set_volume",
    "kiosk_audio_set_mute",
    "kiosk_audio_set_sink",
    "kiosk_power_action",
    "kiosk_os_update_status",
    "kiosk_os_update_trigger",
    "kiosk_lock_status",
    "kiosk_lock_verify",
    "kiosk_lock_relock",
    "kiosk_lock_configure",
];

/// Commands `dispatch` handles for the other clients that the desktop app doesn't have (it updates through Tauri, and
/// a PC doesn't hop between Wi-Fi and mobile data).
const NOT_ON_DESKTOP: &[&str] = &["update_check", "network_changed"];

const FRONTEND_API: &str = "apps/desktop/src/services/api.ts";
/// `call<T>('name', …)` in `api.ts`.
const FRONTEND_CALL: &str = r"call(?:<[^(]*>)?\('(\w+)'";
const ANDROID_CORE: &str = "apps/android-tv/app/src/main/java/dev/nimbus/media/tv/core/Core.kt";
/// `call("name", …)` / `call<T>("name")` / `raw("name")` in `Core.kt`.
const ANDROID_CALL: &str = r#"(?:call|raw)(?:<[^(]*>)?\(\s*"(\w+)""#;

fn source(path: &str) -> String {
    let full = format!("{}/../../{path}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&full).unwrap_or_else(|e| panic!("can't read {full}: {e}"))
}

fn names(text: &str, pattern: &str) -> BTreeSet<String> {
    Regex::new(pattern).unwrap().captures_iter(text).map(|c| c[1].to_owned()).collect()
}

/// `commands::name` in the shell's `generate_handler![…]`.
fn desktop() -> BTreeSet<String> {
    let lib = source("apps/desktop/src-tauri/src/lib.rs");
    let start = lib.find("generate_handler![").expect("generate_handler![ in the shell's lib.rs");
    let list = &lib[start..start + lib[start..].find(']').unwrap()];
    names(list, r"commands::(\w+)")
}

/// The arms of `dispatch`'s `match cmd { "name" => … }`.
fn dispatched() -> BTreeSet<String> {
    let src = source("crates/application/src/commands.rs");
    let body = &src[src.find("pub async fn dispatch").expect("fn dispatch")..];
    names(body, r#"(?m)^\s+"(\w+)" =>"#)
}

/// Names a `match` on the command answers before handing the rest to `dispatch` (the dev bridge, the Android FFI).
fn answered_by(path: &str, function: &str) -> BTreeSet<String> {
    let src = source(path);
    let body = &src[src.find(function).unwrap_or_else(|| panic!("{function} in {path}"))..];
    // Up to where it hands the rest over (searching past its own name, which may be `dispatch` too).
    let handoff = body[function.len()..].find("dispatch(").unwrap_or_else(|| panic!("{function} in {path} hands the rest to dispatch"));
    let body = &body[..function.len() + handoff];
    names(body, r#"(?m)^\s+"(\w+)" =>"#)
}

fn set(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn the_sources_are_read_correctly() {
    // Guards the checks below against a pattern that quietly stopped matching.
    assert!(desktop().len() > 60, "{:?}", desktop());
    assert!(dispatched().len() > 60, "{:?}", dispatched());
    assert!(names(&source(FRONTEND_API), FRONTEND_CALL).len() > 60);
    assert!(names(&source(ANDROID_CORE), ANDROID_CALL).len() > 40);
    assert_eq!(answered_by("crates/ffi/src/lib.rs", "pub fn call("), set(&["player_engine"]));
    // The dev bridge answers every desktop-only command itself (with a stand-in where it has no window or installer).
    assert_eq!(answered_by("apps/dev-bridge/src/main.rs", "async fn dispatch("), set(DESKTOP_ONLY));
}

#[test]
fn the_frontend_only_calls_commands_the_desktop_app_has() {
    let called = names(&source(FRONTEND_API), FRONTEND_CALL);
    let desktop = desktop();
    let missing: Vec<_> = called.difference(&desktop).collect();
    assert!(missing.is_empty(), "api.ts calls commands the Tauri shell doesn't register in generate_handler!: {missing:?}");
}

#[test]
fn every_desktop_command_works_for_the_other_clients_too() {
    let (desktop, dispatched, only) = (desktop(), dispatched(), set(DESKTOP_ONLY));
    let missing: Vec<_> = desktop.difference(&dispatched).filter(|c| !only.contains(*c)).collect();
    assert!(
        missing.is_empty(),
        "commands the desktop app has but dispatch (dev bridge, Android) doesn't: {missing:?}. Add them to dispatch in \
         crates/application/src/commands.rs, or to DESKTOP_ONLY here if they can only work on the desktop."
    );
    // Keep both exception lists honest.
    for c in &only {
        assert!(desktop.contains(c), "DESKTOP_ONLY names '{c}', which the desktop app doesn't have");
        assert!(!dispatched.contains(c), "DESKTOP_ONLY names '{c}', but dispatch handles it");
    }
    let extra: Vec<_> = dispatched.difference(&desktop).filter(|c| !NOT_ON_DESKTOP.contains(&c.as_str())).collect();
    assert!(
        extra.is_empty(),
        "dispatch handles commands the desktop app doesn't have (a typo, or one to add to NOT_ON_DESKTOP): {extra:?}"
    );
}

#[test]
fn the_android_app_only_calls_commands_that_are_handled() {
    let called = names(&source(ANDROID_CORE), ANDROID_CALL);
    let (dispatched, ffi) = (dispatched(), answered_by("crates/ffi/src/lib.rs", "pub fn call("));
    let handled: BTreeSet<String> = dispatched.union(&ffi).cloned().collect();
    let missing: Vec<_> = called.difference(&handled).collect();
    assert!(missing.is_empty(), "Core.kt calls commands that neither the Android FFI nor dispatch handles: {missing:?}");
}
