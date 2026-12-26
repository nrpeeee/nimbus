# Building

## Prerequisites

- Rust stable (`rustup`); the toolchain is pinned in `rust-toolchain.toml`
- Node.js 20+ and pnpm 10.16+ (`corepack enable`). The project sets `minimumReleaseAge: 1440` (refuse npm packages under 24 h old) in `apps/desktop/pnpm-workspace.yaml`
- Tauri's OS dependencies: <https://v2.tauri.app/start/prerequisites/>
- libmpv, for playback (not needed to build)

### Windows

1. Install the **Microsoft C++ Build Tools** ("Desktop development with C++") and **WebView2** (preinstalled on Windows 11).
2. `rustup default stable-msvc`
3. libmpv: run **`scripts\fetch-libmpv-windows.ps1`** once (add `-Arch aarch64` for ARM64; needs 7-Zip). It downloads the pinned shinchiro build (mpv 0.42.0-1) from this repository's `deps-libmpv` release, checks its SHA-256, and puts `libmpv-2.dll` in **`apps\desktop\src-tauri\libmpv\x86_64\`** (or **`libmpv\aarch64\`**). CI runs the same script. Every build then copies the DLL for the CPU you're building for next to the exe (`target\debug`, `target\release`, or `target\<triple>\release` with `--target`), and the installer installs it next to `Nimbus.exe`. (Or set `NIMBUS_LIBMPV=C:\path\to\libmpv-2.dll` to use it from elsewhere.)

### Linux

Build dependencies, by distribution:

```bash
# Debian, Ubuntu, Mint, Pop!_OS, Zorin
sudo apt install build-essential pkg-config libssl-dev libwebkit2gtk-4.1-dev \
  libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libmpv-dev

# Fedora, CentOS Stream, RHEL
sudo dnf install gcc gcc-c++ make pkgconf-pkg-config openssl-devel \
  webkit2gtk4.1-devel gtk3-devel libappindicator-gtk3-devel librsvg2-devel mpv-libs-devel

# openSUSE (Tumbleweed / Leap)
sudo zypper install gcc gcc-c++ make pkg-config libopenssl-devel \
  webkit2gtk4.1-devel gtk3-devel libappindicator3-1 librsvg-devel mpv-devel

# Arch, Manjaro, EndeavourOS
sudo pacman -S --needed base-devel pkgconf openssl webkit2gtk-4.1 gtk3 \
  libayatana-appindicator librsvg mpv
```

libmpv is only needed at runtime (the player loads it with `dlopen`), but the headless playback tests use it too. Built packages carry the dependency: `.deb` (`libmpv2`), `.rpm` (`libmpv.so.2`), and `packaging/arch/PKGBUILD` (`mpv`). Nimbus needs libmpv client API 2.x (mpv 0.35 or newer), so `libmpv1` is not accepted.

Under WSL2 the window shows through WSLg. On Linux, video renders inside the app window via mpv's render API into a GTK GL area (set `NIMBUS_SEPARATE_PLAYER_WINDOW=1` to fall back to mpv's own window; see docs/PLAYBACK.md).

### macOS (Apple Silicon)

1. Install Xcode Command Line Tools (`xcode-select --install`).
2. Install libmpv and `dylibbundler` via Homebrew:

```bash
brew install mpv dylibbundler
```

At runtime Nimbus looks for `libmpv.2.dylib` / `libmpv.dylib` in `Nimbus.app/Contents/Frameworks/` first (for standalone `.dmg` installs), then in `/opt/homebrew/lib` and `/usr/local/lib`, or at `$NIMBUS_LIBMPV`. On macOS, playback opens mpv in its own native Cocoa/Metal/OpenGL window.

## Run

```bash
cargo run -p nimbus-test-fixtures          # optional: test provider on :7878
cd apps/desktop && pnpm install && pnpm tauri dev
```

## Release build

```bash
cd apps/desktop
pnpm tauri build                 # all bundle targets for this OS
pnpm tauri build --bundles deb   # Linux .deb only (or deb,rpm,appimage)
pnpm tauri build --bundles nsis  # Windows installer
```

### Other CPUs (Windows / Linux, x64 and ARM64)

Pass a Rust target. Output lands in `target/<triple>/release/bundle/`.

```bash
rustup target add aarch64-pc-windows-msvc aarch64-unknown-linux-gnu
```

```powershell
# Windows x64 (the default on an x64 PC)
pnpm tauri build --target x86_64-pc-windows-msvc --bundles nsis

# Windows ARM64: needs "MSVC v143 - VS 2022 C++ ARM64/ARM64EC build tools" in the
# Visual Studio Installer. The extra config swaps in the ARM64 libmpv.
pnpm tauri build --target aarch64-pc-windows-msvc --bundles nsis --config src-tauri/tauri.windows-arm64.conf.json
```

```bash
# Linux: build on a machine of that CPU (an ARM64 Linux box or runner for ARM64).
# deb + rpm + AppImage covers Debian/Ubuntu, Fedora/openSUSE and everything else.
pnpm tauri build --target aarch64-unknown-linux-gnu --bundles deb,rpm,appimage
```

Release builds for Linux are made in an Ubuntu 22.04 container (see `.github/workflows/release.yml`), so they need glibc 2.35 or newer: Ubuntu 22.04+, Debian 12+, Mint 21+, Fedora 36+. A build made on a newer system only runs on systems at least that new.

On Linux libmpv is loaded from the system at runtime. The `.deb` depends on `libmpv2` and the `.rpm` on `libmpv.so.2`, so installing either pulls it in. Ubuntu 22.04 and Mint 21 only ship `libmpv1` (too old), so the `.deb` won't install there; use the Flatpak (below) or an AppImage with a newer libmpv. The AppImage doesn't bundle it: install libmpv first (Debian/Ubuntu `libmpv2`, Fedora/openSUSE `mpv-libs`, Arch `mpv`) or point `NIMBUS_LIBMPV` at a `libmpv.so.2`.

### Arch Linux package

`packaging/arch/PKGBUILD` builds the working tree, so it works before the repository is published. From the repo root:

```bash
cd packaging/arch && makepkg -si
```

It installs `/usr/bin/nimbus`, the icon and a desktop entry, and declares the GTK, WebKitGTK, libmpv and OpenSSL dependencies.

### Flatpak

`packaging/flatpak/build.sh` puts a `.deb` you built (or one from a release, passed as its argument) into a Flatpak with its own libmpv 0.42. It needs `flatpak` and `flatpak-builder`, and downloads the GNOME 51 runtime and SDK from Flathub the first time:

```bash
cd apps/desktop && pnpm tauri build --bundles deb && cd ../..
bash packaging/flatpak/build.sh
flatpak install --user target/flatpak/nimbus.flatpak
```

`scripts/smoke-flatpak.sh` installs the result and checks its version, license texts, playback and app window. For releases, `.github/workflows/flatpak-release.yml` does all of this with the x64 `.deb` of the same run and attaches the Flatpak before the release goes public. It also runs on pull requests that change the Flatpak, using the latest release's `.deb`.

Its libmpv has no Lua, so mpv's own on-screen controller isn't in it; Nimbus draws its own controls.

### macOS Apple Silicon (.dmg)

Build the unsigned `.app` bundle, bundle `libmpv.2.dylib` and its transitive Homebrew dylibs into `Nimbus.app/Contents/Frameworks/` with `@executable_path/../Frameworks/` install names, verify with `otool -L` that no `/opt/homebrew` or `/usr/local` references remain, and package `Nimbus-<version>-aarch64.dmg`:

```bash
cd apps/desktop
pnpm tauri build --target aarch64-apple-darwin --bundles app --config src-tauri/tauri.ci.conf.json
cd ../..
bash scripts/bundle-macos-libmpv.sh target/aarch64-apple-darwin/release/bundle/macos/Nimbus.app
bash scripts/verify-macos-bundle.sh target/aarch64-apple-darwin/release/bundle/macos/Nimbus.app
bash scripts/make-macos-dmg.sh target/aarch64-apple-darwin/release/bundle/macos/Nimbus.app target/aarch64-apple-darwin/release/bundle/dmg
bash scripts/smoke-macos-dmg.sh target/aarch64-apple-darwin/release/bundle/dmg
```

When Apple Developer signing secrets are absent, the bundle is ad-hoc signed (`codesign --force --sign -`) and Apple notarization is skipped. To open an unsigned build on macOS, drag `Nimbus.app` to `/Applications`, then either allow it under **System Settings → Privacy & Security → Open Anyway** or run `xattr -cr /Applications/Nimbus.app`.

CI (`desktop.yml`) builds Windows x64/ARM64, Linux x64/ARM64 (deb, rpm, AppImage), and unsigned macOS Apple Silicon (`.dmg`).

`bash scripts/verify-linux-packages.sh target/release/bundle` checks a Linux build's deb/rpm dependency fields, installed binary, desktop entry and icons (needs `dpkg-deb` and `rpm`). CI runs it for both Linux architectures after the build.

`bash scripts/smoke-linux-package.sh target/release/bundle` extracts the deb, starts its binary and waits for a Nimbus window before stopping it. It uses the current `DISPLAY`, or starts Xvfb when there is none (needs `dpkg-deb`, `xwininfo` and, on a headless machine, `xvfb-run`). CI runs it on both Linux architectures.

Windows installers include `libmpv-2.dll` automatically (`tauri.windows.conf.json` lists it as a resource, and Tauri installs resources next to the exe on Windows). Building an installer without the DLL in `src-tauri\libmpv\` fails on purpose, so you can't ship one that can't play video. Nimbus is GPLv3-or-later, so the GPL libmpv builds (the full `mpv-dev-x86_64-*` archives) are fine to ship; if you ever relicense Nimbus under a permissive license, switch to the LGPL libmpv variant first.

### Local test builds without the signing key

`pnpm tauri build` fails at the end ("A public key has been found, but no private key") unless `TAURI_SIGNING_PRIVATE_KEY` is set; the installers are already built by then. For a test build, add `--config src-tauri/tauri.ci.conf.json` (it turns the updater artifacts off), for example `pnpm tauri build --bundles deb --config src-tauri/tauri.ci.conf.json`. Only release builds need the key.

### Installer look (Windows)

The installer and uninstaller use standard light Windows pages with Nimbus artwork: a graphite sidebar with the cloud mark on the welcome and finish pages, a graphite header strip on the others, and Nimbus wording. It is set in `apps/desktop/src-tauri/tauri.windows.conf.json` (`bundle > windows > nsis`): `installer/installer-hooks.nsh` holds the wording, and `installer/sidebar.bmp`, `header.bmp` and `uninstall-header.bmp` are the pictures. Redraw them with `python3 scripts/make-installer-art.py` (needs Pillow, and resvg_py or cairosvg). The pictures are saved at 3x their nominal size because NSIS stretches them to fit and Windows scales them on high-DPI screens; shrinking stays sharp where enlarging pixelates.

The page colors are deliberately not themed dark: NSIS draws the finish-page checkboxes in the system text color and Tauri's template has no hook to recolor them, so dark pages made "Run Nimbus" and "Create desktop shortcut" unreadable. A different look (a dark web-style window) would mean replacing the installer front end; a wrapper around the silent NSIS installer was tried and dropped. Tauri also lets you point `bundle > windows > nsis > template` at your own copy of its installer template (in the `tauri` repository under `crates/tauri-bundler/src/bundle/windows/nsis/installer.nsi`); keep the hooks file working if you do.

### Version and build number

`version.json` at the repository root is the single source: `version` (semver shown to installers and the updater), `build` (a counter) and `channel` (development, beta or stable). Builds do not change it, so two builds of one commit carry the same number and parallel builds can't race on the file. Increment it on purpose, once per release, with `pnpm bump` in `apps/desktop` (or `node scripts/version.mjs bump`) and commit the result. `scripts/build-android.sh` and `.ps1` bump once before assembling. The Android `versionCode` is `build` and `versionName` is `<version> (build <n>)`. Settings > About shows the build number, channel and git commit (`nogit` until the first commit).

To release a new version run `node scripts/version.mjs set 0.4.0 beta`: it rewrites the semver in the root `Cargo.toml`, `apps/desktop/src-tauri/tauri.conf.json` and `apps/desktop/package.json`, then run cargo to refresh `Cargo.lock`. `node scripts/version.mjs show` prints the current values. Set `NIMBUS_SKIP_BUMP=1` to stop a build from incrementing. The Windows installer file name and update check carry only the semver, not the build number.

### Testing the updater without GitHub

`scripts/test-updater.ps1` runs the real in-app update (Settings > About > Check for updates > Install) on one PC against a local server:

1. `.\scripts\test-updater.ps1 -Step old` builds an installer whose update address is `http://127.0.0.1:8765/latest.json`. Install it.
2. `.\scripts\test-updater.ps1 -Step new -KeyPath C:\path\to\updater.key` builds the next version (`-NewVersion`, default 0.3.1) signed with your updater private key, copies it and its `.sig` to `dist-update-test\` and writes `latest.json`. If the key has a password, set `$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD` first. The repository version is restored afterwards (it is changed temporarily with `scripts/version.mjs`).
3. `.\scripts\test-updater.ps1 -Step serve` serves that folder on loopback. Open the installed app, check for updates, install, and let it relaunch.

The key must be the private half of the public key in `tauri.conf.json`, or the app refuses the update ("signature" errors): that refusal is also worth testing once with a wrong key. The test address and the plain-HTTP allowance live in a temporary config file that the script deletes; they never reach `tauri.conf.json`. The portable zip does not self-update (it reports that), so test with the installed copy.

### Windows portable zip

`pwsh scripts/make-portable.ps1 -Target x86_64-pc-windows-msvc` (after a release build) makes `dist-portable/Nimbus-<version>-portable-x64.zip`: `Nimbus.exe`, `libmpv-2.dll` and a `portable.txt`. Unzip anywhere and run it. With `portable.txt` next to the exe the app keeps its database, logs, reports and web view storage in a `data` folder beside it; delete that file to use the normal user-profile location. Not covered: the saved window size and position (a plugin keeps those in `%APPDATA%\dev.nimbus.media`), and a signed-in sync account's refresh token, which lives in Windows Credential Manager on that PC. The target PC needs the WebView2 runtime (part of Windows 11 and current Windows 10). `release.yml` attaches the zip to each release.

### Windows code signing (optional)

Unsigned installers work but show a SmartScreen warning. With an Authenticode certificate installed on the build machine, add to `apps/desktop/src-tauri/tauri.windows.conf.json`:

```json
"bundle": { "windows": { "certificateThumbprint": "<SHA-1 thumbprint>", "digestAlgorithm": "sha256", "timestampUrl": "http://timestamp.digicert.com" } }
```

(keeping the existing `resources` entry). Tauri then signs the exe and the installer.

## Checks

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cd apps/desktop && pnpm typecheck
```

## Android TV

The app is a Gradle project in `apps/android-tv` (Kotlin, Compose for TV). The Rust core goes in as `libnimbus_ffi.so` for each ABI under `app/src/main/jniLibs`, with Kotlin bindings generated by UniFFI.

Release APKs contain only `arm64-v8a` and `armeabi-v7a` (the ABIs real TVs use). The debug build also includes `x86_64` for the Android TV emulator; the native libraries are stored uncompressed, so dropping it from release saves tens of MB. `cargo ndk` still builds all three.

Video plays through libmpv on Android 8.0+ and through Media3 on Android 7.x. The libmpv library (mpv 0.41 + FFmpeg + the JNI wrapper, from `jarnedemeulemeester/libmpv-android` v1.0.0) is a local AAR in `apps/android-tv/app/libs/`. It isn't committed: `scripts/fetch-libmpv-android.sh` (or `.ps1`) downloads it from Maven Central and checks its SHA-256, and `build-android.*` and CI run that for you.

### Install a build on a TV

1. On the TV, open **Settings → System → About** (older Android TV: **Settings → Device Preferences → About**) and select **Android TV OS build** (or **Build**) seven times to unlock developer options. Then turn on **USB debugging** (and **Network debugging** if it's listed) under **Developer options** in the same menu.
2. On your PC, install Android's platform tools (`winget install Google.PlatformTools` on Windows), then:

   ```powershell
   adb connect 192.168.1.50        # the TV's IP (Settings → Network); accept the prompt on the TV
   adb install -r nimbus-tv-0.3.0.apk
   ```

   Nimbus appears in the TV's app row. `adb logcat -s Nimbus NimbusMpv ExoPlayerImpl` shows player logs.

Sideloading without adb also works: copy the APK with a file manager app (Send Files to TV, a USB stick) and allow "install unknown apps" for that file manager.

### Test provider on your network

The TV can't reach `127.0.0.1` on your PC, so run the mock provider in LAN mode:

```powershell
cargo run -p nimbus-test-fixtures -- --lan        # prints http://<your-pc-ip>:7878/stremio/manifest.json
```

Allow it through Windows Firewall when asked (private networks). In Nimbus on the TV, open **Extensions**, enter that URL, and allow the local address when asked. Typing on a TV is slow: the Google TV app on your phone can type or paste into the TV's text boxes, or use `adb shell input text "http://192.168.1.20:7878/stremio/manifest.json"` while the box is focused.

### Build it yourself

Needs Android Studio (or the command-line SDK) with SDK platform 36 and NDK r28, JDK 17+, and `cargo-ndk`:

```bash
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
cargo install cargo-ndk --locked

# 1. the Rust core for each ABI (ANDROID_NDK_HOME must point at the NDK)
cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 --platform 24 \
  -o apps/android-tv/app/src/main/jniLibs build --release -p nimbus-ffi

# 2. only when the FFI surface changes: regenerate the Kotlin bindings
cargo build -p nimbus-ffi
cargo run -p nimbus-ffi --features cli --bin uniffi-bindgen -- generate \
  --library target/debug/libnimbus_ffi.so --language kotlin --no-format \
  --out-dir apps/android-tv/app/src/main/java          # .dll on Windows, .dylib on macOS

# 3. the APK
cd apps/android-tv
./gradlew assembleRelease        # app/build/outputs/apk/release/app-release.apk
```

`scripts/build-android.ps1` and `scripts/build-android.sh` run all three steps.

### Release signing

Without configuration, release APKs are signed with the Android debug key (Gradle says so): fine for your own TV, not for handing out. To use your own key:

```bash
keytool -genkeypair -keystore nimbus-release.jks -alias nimbus -keyalg RSA -keysize 3072 -validity 10000
```

Keep the `.jks` and its passwords somewhere safe and outside the repository: losing it means users can't upgrade. Then either create `apps/android-tv/keystore.properties` (ignored by git):

```properties
storeFile=C:/keys/nimbus-release.jks
storePassword=...
keyAlias=nimbus
keyPassword=...
```

or set `NIMBUS_KEYSTORE`, `NIMBUS_KEYSTORE_PASSWORD`, `NIMBUS_KEY_ALIAS`, `NIMBUS_KEY_PASSWORD` (handy in CI). Check the result with `scripts/verify-apk.sh <apk>`: signature, 16 KB alignment, not debuggable, all three ABIs present. Switching an installed TV from the debug-signed build to your key needs one uninstall (see OPERATIONS.md).

For releases, `.github/workflows/android-release.yml` does this from four repository secrets: `ANDROID_KEYSTORE_BASE64` (the keystore file as base64), `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS` and `ANDROID_KEY_PASSWORD`. A `v*` tag builds the signed APK and attaches it before the release goes public; the keystore and `keystore.properties` are deleted right after the build. It fails if the APK isn't signed with the certificate named in the workflow. To test the secrets without a release, run the workflow by hand from the Actions tab.

Android tests run on the JVM against a host build of the core:

```bash
cargo build -p nimbus-ffi -p nimbus-test-fixtures
cd apps/android-tv && ./gradlew testDebugUnitTest   # bindings round trip + screenshots in app/build/screens
```

The screenshot tests render each screen at TV size with Robolectric, using the real core and the mock provider, and include a D-pad walk into a title and back.

## Data location

The desktop app keeps `nimbus.db` (SQLite) in the OS app-data folder, for example `%APPDATA%\dev.nimbus.media`, `~/.local/share/dev.nimbus.media`, or `~/Library/Application Support/dev.nimbus.media`. Settings → About shows the exact path. On Android TV it lives in the app's private storage (`/data/data/dev.nimbus.media.tv/files/nimbus`) and is removed when the app is uninstalled.

## Updates

Nimbus can check for and install its own updates (Settings → About → Check for updates). Updates are signed: the app only installs one whose signature matches `plugins.updater.pubkey` in `tauri.conf.json`.

- **Keys.** Made once with `pnpm tauri signer generate -w "$HOME\.tauri\nimbus.key"`. The public key (`nimbus.key.pub`) is in the config. **Keep `nimbus.key` and its password private and out of git**: whoever has them can sign an update that every install will accept. If the key is lost or replaced, installs made with the old public key can never update; they need a reinstall.
- **Building a release.** Set `TAURI_SIGNING_PRIVATE_KEY` to the key file's contents (in PowerShell: `$env:TAURI_SIGNING_PRIVATE_KEY = Get-Content -Raw C:\path\to\nimbus.key`; the CLI did not accept a `_PATH` variable) and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, then `pnpm tauri build`. `createUpdaterArtifacts` makes it produce a `.sig` next to each installer; the build fails without the key, on purpose. `pnpm tauri dev` needs none of this.
- **Publishing.** Each release needs the installer, its `.sig`, and a `latest.json` that the app fetches from the `plugins.updater.endpoints` URL. `tauri-apps/tauri-action` in GitHub Actions builds, signs and uploads all three. The endpoint is `https://github.com/nrpeeee/nimbus/releases/latest/download/latest.json`; the release workflow refuses to build if it doesn't point at the repository being released.
- **Releasing from GitHub.** `.github/workflows/release.yml` runs when you push a tag such as `v0.3.1`. One-time setup: create the repository, add the repository secrets `TAURI_SIGNING_PRIVATE_KEY` (the contents of `nimbus.key`) and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, Then bump `version` in `tauri.conf.json`, `package.json` and the workspace `Cargo.toml`, commit, and `git tag v0.3.1 && git push --tags`. The workflow refuses a tag that doesn't match `tauri.conf.json`, builds the four desktop targets, signs them, uploads the installers, `.sig` files and `latest.json` to a draft release, and publishes it once every build has finished. Ordinary pushes and pull requests (`desktop.yml`) build unsigned test bundles via `tauri.ci.conf.json`.
- **How each install updates.** Settings → About → Updates checks the same release manifest everywhere and then does what the install allows (`install_info` command in `src-tauri/src/commands.rs`):

  | Install | Button after a check |
  |---|---|
  | Windows installer | Install and restart (signed, in the app) |
  | Windows portable zip | Says to download the new zip and replace the folder (the `data` folder is kept) |
  | Linux AppImage | Install and restart (the only Linux format Tauri's updater can replace) |
  | Linux deb / rpm / Arch | Says to install the new package or use the package manager |
  | Flatpak | Says to install the new `.flatpak` from the release page |
  | macOS (`.dmg`) | Says to download the new `.dmg` from the release page |

  The core also has an `update_check` command (`crates/application/src/updates.rs`, `{"manifestUrl": ...}`) that compares a manifest's version with the running build; the Android TV app will use it with an Android manifest (version, `url`, `sha256`) published next to `latest.json`. That manifest and the TV install flow are not built yet.
- **Windows** installs with `installMode: passive` (a progress window, no questions) and then restarts the app.

