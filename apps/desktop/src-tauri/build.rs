// Every command the frontend may call is declared here. Tauri generates an
// `allow-<command>` permission for each, and `capabilities/default.json`
// grants them to the main window only.
const COMMANDS: &[&str] = &[
    "app_status",
    "install_info",
    "player_engine",
    "display_hdr",
    "window_fullscreen",
    "settings_get",
    "settings_set",
    "network_get",
    "network_set_hosts",
    "network_approve_host",
    "providers_list",
    "provider_preview",
    "provider_install",
    "provider_remove",
    "provider_set_enabled",
    "provider_move",
    "provider_refresh",
    "home",
    "discover_catalogs",
    "catalog_page",
    "search",
    "details",
    "streams",
    "play",
    "player_state",
    "player_pause",
    "player_resume",
    "player_seek",
    "player_audio",
    "player_subtitle",
    "player_sub_delay",
    "player_volume",
    "player_mute",
    "player_stop",
    "library",
    "favorite_set",
    "continue_hide",
    "watched_set",
    "progress_set_position",
    "history_remove",
    "profiles_list",
    "profile_select",
    "profile_create",
    "profile_update",
    "profile_set_pin",
    "profile_delete",
    "profile_ask_at_launch",
    "video_choices",
    "player_stats",
    "compat_list",
    "compat_forget",
    "player_audio_delay",
    "audio_devices",
    "player_subtitle_file",
    "player_subtitle_vobsub",
    "diagnostics_report",
    "diagnostics_preview",
    "diagnostics_open",
    "diagnostics_crashes",
    "diagnostics_clear",
    "sync_status",
    "sync_set_server",
    "sync_sign_in",
    "sync_cancel_sign_in",
    "sync_now",
    "sync_sign_out",
    "sync_devices",
    "sync_revoke_device",
    "sync_delete_cloud_data",
];

/// Windows: copy `libmpv/<arch>/libmpv-2.dll` (or `$NIMBUS_LIBMPV`) next to the
/// built exe, where `<arch>` is the CPU being built for (`x86_64` or `aarch64`),
/// not the CPU of the build machine. So `pnpm tauri dev` and `pnpm tauri build` both run without
/// copying it by hand. The installer picks it up via `tauri.windows.conf.json`.
fn stage_libmpv() {
    println!("cargo:rerun-if-env-changed=NIMBUS_LIBMPV");
    println!("cargo:rerun-if-changed=libmpv");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let src = std::env::var_os("NIMBUS_LIBMPV")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::Path::new("libmpv").join(&arch).join("libmpv-2.dll"));
    if !src.is_file() {
        println!(
            "cargo:warning=libmpv-2.dll not found at {}: the app will build but can't play video. See docs/BUILDING.md.",
            src.display()
        );
        return;
    }
    // OUT_DIR is target/<profile>/build/<crate>-<hash>/out; the exe goes in target/<profile>.
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let Some(profile_dir) = out.ancestors().nth(3) else { return };
    let dest = profile_dir.join("libmpv-2.dll");
    let same = std::fs::metadata(&dest)
        .ok()
        .zip(std::fs::metadata(&src).ok())
        .is_some_and(|(a, b)| a.len() == b.len() && a.modified().ok() >= b.modified().ok());
    if !same && let Err(e) = std::fs::copy(&src, &dest) {
        println!("cargo:warning=couldn't copy libmpv-2.dll to {}: {e} (is the app still running?)", dest.display());
    }
}

fn main() {
    stage_libmpv();
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)))
        .expect("failed to run tauri-build");
}
