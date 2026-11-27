// The commands the frontend may call. The list is read from `generate_handler![…]` in `src/lib.rs`, so a command is
// added in one place (its function in `src/commands.rs`, plus that list), and this script checks the rest:
//
// * every `#[tauri::command]` function in `src/commands.rs` is registered, and nothing registered is missing;
// * `capabilities/default.json` grants exactly these commands (`allow-<name>`) to the main window: a new command
//   isn't callable until it is granted there, and a removed one mustn't stay granted.
//
// Tauri generates an `allow-<command>` permission for each name given to `AppManifest::commands`.

/// `commands::name` entries of the `generate_handler![…]` list in `lib.rs`.
fn registered_commands(lib_rs: &str) -> Vec<String> {
    let start = lib_rs.find("generate_handler![").expect("src/lib.rs has no generate_handler![…] list");
    let list = &lib_rs[start + "generate_handler![".len()..];
    let list = &list[..list.find(']').expect("generate_handler![ is not closed")];
    list.split(',').map(str::trim).filter(|s| !s.is_empty()).map(|s| s.trim_start_matches("commands::").to_owned()).collect()
}

/// Names of the functions marked `#[tauri::command]` in `commands.rs`.
fn defined_commands(commands_rs: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut lines = commands_rs.lines();
    while let Some(line) = lines.next() {
        if line.trim() != "#[tauri::command]" {
            continue;
        }
        // The next line that starts the function (doc comments and other attributes may come between).
        let Some(sig) = lines.by_ref().map(str::trim).find(|l| l.starts_with("pub ")) else { break };
        let after_fn = sig.split_once("fn ").map(|(_, rest)| rest).unwrap_or_default();
        let name: String = after_fn.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        if !name.is_empty() {
            names.push(name);
        }
    }
    names
}

/// The `allow-…` permissions `capabilities/default.json` grants (the plugin ones, `name:…`, aren't commands of ours).
fn granted_commands(capability_json: &str) -> Vec<String> {
    let v: serde_json::Value = serde_json::from_str(capability_json).expect("capabilities/default.json is not valid JSON");
    v["permissions"]
        .as_array()
        .expect("capabilities/default.json has no permissions list")
        .iter()
        .filter_map(|p| p.as_str())
        .filter(|p| !p.contains(':'))
        .filter_map(|p| p.strip_prefix("allow-"))
        .map(|p| p.replace('-', "_"))
        .collect()
}

/// Panic (fail the build) with a message naming what is out of step.
fn check_same(what: &str, expected: &[String], found: &[String], fix: &str) {
    let missing: Vec<&String> = expected.iter().filter(|c| !found.contains(c)).collect();
    let extra: Vec<&String> = found.iter().filter(|c| !expected.contains(c)).collect();
    if !missing.is_empty() || !extra.is_empty() {
        panic!("\n{what} is out of step with the commands in src/lib.rs.\n  missing: {missing:?}\n  extra:   {extra:?}\n{fix}\n");
    }
    let mut seen = std::collections::HashSet::new();
    if let Some(dup) = found.iter().find(|c| !seen.insert(*c)) {
        panic!("\n{what} lists '{dup}' twice.\n");
    }
}

fn commands() -> Vec<String> {
    println!("cargo:rerun-if-changed=src/lib.rs");
    println!("cargo:rerun-if-changed=src/commands.rs");
    println!("cargo:rerun-if-changed=capabilities/default.json");
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_else(|e| panic!("can't read {p}: {e}"));
    let registered = registered_commands(&read("src/lib.rs"));
    assert!(!registered.is_empty(), "no commands found in generate_handler![…] in src/lib.rs");
    check_same(
        "src/commands.rs (its #[tauri::command] functions)",
        &registered,
        &defined_commands(&read("src/commands.rs")),
        "Register each command in generate_handler![…] in src/lib.rs (or remove the function).",
    );
    let allow = |names: &[&String]| names.iter().map(|n| format!("\"allow-{}\"", n.replace('_', "-"))).collect::<Vec<_>>().join(", ");
    let granted = granted_commands(&read("capabilities/default.json"));
    let missing: Vec<&String> = registered.iter().filter(|c| !granted.contains(c)).collect();
    let extra: Vec<&String> = granted.iter().filter(|c| !registered.contains(c)).collect();
    check_same(
        "capabilities/default.json",
        &registered,
        &granted,
        &[
            (!missing.is_empty()).then(|| format!("Add to its permissions: {}", allow(&missing))),
            (!extra.is_empty()).then(|| format!("Remove: {}", allow(&extra))),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n"),
    );
    registered
}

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
    // The build script runs once per build, so leaking the list (which Tauri wants as `&'static`) costs nothing.
    let names: &'static [&'static str] = Vec::leak(commands().into_iter().map(|c| &*String::leak(c)).collect());
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(names)))
        .expect("failed to run tauri-build");
}
