# Building

Developer guide for building, running, testing, and packaging Nimbus from source. For everyday user downloads and setup, see [README.md](../README.md).

## Quick Start: Build & Run

You'll need Rust stable, Node.js 20+, and pnpm 10.16+.

- **Windows:**
  ```powershell
  .\scripts\fetch-libmpv-windows.ps1            # once; needs 7-Zip (-Arch aarch64 for ARM64)
  cargo run -p nimbus-test-fixtures             # optional mock catalog on http://127.0.0.1:7878
  cd apps/desktop; pnpm install; pnpm tauri dev
  ```
- **Linux (Debian/Ubuntu):**
  ```bash
  # Install OS deps listed under Prerequisites -> Linux below
  cargo run -p nimbus-test-fixtures             # optional mock catalog on http://127.0.0.1:7878
  cd apps/desktop && pnpm install && pnpm tauri dev
  ```
- **macOS (Apple Silicon):**
  ```bash
  brew install mpv dylibbundler
  cargo run -p nimbus-test-fixtures             # optional mock catalog on http://127.0.0.1:7878
  cd apps/desktop && pnpm install && pnpm tauri dev
  ```
- **Android TV / Phone:**
  ```bash
  bash scripts/build-android.sh                 # or .\scripts\build-android.ps1 on Windows
  adb install -r apps/android-tv/app/build/outputs/apk/debug/app-debug.apk
  ```
- **Nimbus OS (Debian 13 A/B appliance image):**
  See [docs/NIMBUS-OS.md](NIMBUS-OS.md#1-building-nimbus-os-image--signed-rauc-bundle) for `packaging/nimbus-os/build-image.sh` and automated QEMU UEFI/BIOS tests.

In the desktop app, open **Extensions** and paste `http://127.0.0.1:7878/stremio/manifest.json` (approve `127.0.0.1:7878` when prompted).

### The test provider (`nimbus-test-fixtures`)

`nimbus-test-fixtures` serves a fictional catalog and a 90-second test video over both the Stremio add-on protocol and Nimbus provider API v1:

```bash
cargo run -p nimbus-test-fixtures                # http://127.0.0.1:7878/stremio/manifest.json
cargo run -p nimbus-test-fixtures -- --lan       # reachable from a TV/phone on your LAN
cargo run -p nimbus-test-fixtures -- --public-ip <ip>  # IPv4 or IPv6
cargo run -p nimbus-test-fixtures -- --idp 7879  # also runs a test OIDC provider for sync
```

For Android TV on your LAN, allow port `7878` through your firewall (private networks), then enter `http://<your-pc-ip>:7878/stremio/manifest.json` in **Extensions** (or use `adb shell input text "..."` while the field is focused).

### The UI in a normal browser (for development)

Run the same Rust core over loopback HTTP with headless `libmpv`, and open the React UI in any browser:

```bash
cargo run -p nimbus-dev-bridge -- --headless   # loopback HTTP bridge + headless mpv
cd apps/desktop && pnpm dev:browser            # http://localhost:5173
```

## Project layout

```
crates/
  domain              ids, media models, progress rules
  provider-api        MediaProvider trait, manifests, capabilities
  security            network policy, safe HTTP client, StreamProxy, header checks, log redaction
  stremio-adapter     Stremio add-on protocol
  custom-provider     Nimbus provider API v1
  jellyfin-adapter    native Jellyfin server provider (header auth, per-install DeviceId)
  stream-resolver     compatibility checks and deterministic, explained ranking
  playback-contract   Player trait, events, progress throttle, shared mpv options
  playback-mpv        libmpv adapter (desktop)
  torrent             BitTorrent streaming engine (bounded ring storage + loopback HTTP server)
  local-store         SQLite schema, repositories, outbox, vault/collections/connect tables
  application         AppCore: use cases, command table, sync engine, Nimbus Connect
  sync-protocol       sync wire types and LWW conflict rules shared by client and server
  sync-client         OIDC sign-in (PKCE loopback, device flow) and sync API client
  ffi                 UniFFI facade for Android (NimbusCore, NativePlayer, EventListener)
  test-fixtures       mock provider (both protocols), test video, and test OIDC provider
apps/
  desktop             Tauri 2 shell (src-tauri) and React/TypeScript UI (src)
  android-tv          Kotlin, Compose for TV + phone UI, libmpv (Android 8+) & Media3 (7.x)
  sync-server         self-hosted sync service (Axum and PostgreSQL)
  dev-bridge          dev-only HTTP bridge for browser testing
deploy/sync/          Dockerfile and compose file for the sync server
packaging/            Arch Linux PKGBUILD, Flatpak, Nimbus OS Debian 13 A/B + RAUC builder
docs/                 architecture, protocol, security, playback, building, Nimbus OS
schemas/              custom provider JSON schema
migrations/local/     SQLite migrations (0001–0006)
migrations/sync/      PostgreSQL migrations (0001–0006)
```

## Prerequisites

- Rust stable (`rustup`); the toolchain is pinned in `rust-toolchain.toml`
- Node.js 20+ and pnpm 10.16+ (`corepack enable`). The project sets `minimumReleaseAge: 1440` (refuse npm packages under 24 h old) in `apps/desktop/pnpm-workspace.yaml`
- Tauri's OS dependencies: <https://v2.tauri.app/start/prerequisites/>
- `libmpv`, for playback (not needed to compile)

### Windows

1. Install the **Microsoft C++ Build Tools** ("Desktop development with C++") and **WebView2** (preinstalled on Windows 11).
2. `rustup default stable-msvc`
3. `libmpv`: run **`scripts\fetch-libmpv-windows.ps1`** once (add `-Arch aarch64` for ARM64; needs 7-Zip). It downloads the pinned shinchiro build (mpv 0.42.0-1) from this repository's `deps-libmpv` release, checks its SHA-256, and puts `libmpv-2.dll` in **`apps\desktop\src-tauri\libmpv\x86_64\`** (or **`libmpv\aarch64\`**). CI runs the same script. Every build copies the DLL next to the exe (`target\debug`, `target\release`, or `target\<triple>\release` with `--target`), and the installer places it next to `Nimbus.exe`. (Or set `NIMBUS_LIBMPV=C:\path\to\libmpv-2.dll` to use it from elsewhere.)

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

`libmpv` is only needed at runtime (the player loads it with `dlopen`), and headless playback tests use it too. Built packages carry the dependency: `.deb` (`libmpv2`), `.rpm` (`libmpv.so.2`), and `packaging/arch/PKGBUILD` (`mpv`). Nimbus needs libmpv client API 2.x (mpv 0.35 or newer), so `libmpv1` is not accepted.

Under WSL2 the window shows through WSLg. On Linux, video renders inside the app window via mpv's render API into a GTK GL area (set `NIMBUS_SEPARATE_PLAYER_WINDOW=1` to fall back to mpv's own window; see [docs/PLAYBACK.md](PLAYBACK.md)).

### macOS (Apple Silicon)

1. Install Xcode Command Line Tools (`xcode-select --install`).
2. Install `libmpv` and `dylibbundler` via Homebrew:

```bash
brew install mpv dylibbundler
```

At runtime Nimbus looks for `libmpv.2.dylib` / `libmpv.dylib` in `Nimbus.app/Contents/Frameworks/` first (for standalone `.dmg` installs), then in `/opt/homebrew/lib` and `/usr/local/lib`, or at `$NIMBUS_LIBMPV`. On macOS, playback opens mpv in its own native Cocoa/Metal/OpenGL window.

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

On Linux `libmpv` is loaded from the system at runtime. The `.deb` depends on `libmpv2` and the `.rpm` on `libmpv.so.2`, so installing either pulls it in. Ubuntu 22.04 and Mint 21 only ship `libmpv1` (too old), so the `.deb` won't install there; use the Flatpak (below) or an AppImage with a newer `libmpv`. The AppImage doesn't bundle it: install `libmpv` first (Debian/Ubuntu `libmpv2`, Fedora/openSUSE `mpv-libs`, Arch `mpv`) or point `NIMBUS_LIBMPV` at a `libmpv.so.2`.

### Arch Linux package

`packaging/arch/PKGBUILD` builds the working tree. From the repo root:

```bash
cd packaging/arch && makepkg -si
```

It installs `/usr/bin/nimbus`, the icon, and a desktop entry, and declares the GTK, WebKitGTK, `libmpv`, and OpenSSL dependencies.

### Flatpak

`packaging/flatpak/build.sh` puts a `.deb` you built (or one from a release, passed as its argument) into a Flatpak with its own `libmpv` 0.42. It needs `flatpak` and `flatpak-builder`, and downloads the GNOME 51 runtime and SDK from Flathub the first time:

```bash
cd apps/desktop && pnpm tauri build --bundles deb && cd ../..
bash packaging/flatpak/build.sh
flatpak install --user target/flatpak/nimbus.flatpak
```

`scripts/smoke-flatpak.sh` installs the result and checks its version, license texts, playback, and app window. For releases, `.github/workflows/flatpak-release.yml` wraps the x64 `.deb` from the same run and attaches the Flatpak before `publish` flips `draft=false`. It also runs on pull requests that change the Flatpak, using the latest release's `.deb`.

Its `libmpv` has no Lua, so mpv's own on-screen controller isn't in it; Nimbus draws its own controls.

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

CI (`desktop.yml`) builds Windows x64/ARM64, Linux x64/ARM64 (`deb`, `rpm`, `AppImage`), and unsigned macOS Apple Silicon (`.dmg`).

`bash scripts/verify-linux-packages.sh target/release/bundle` checks a Linux build's deb/rpm dependency fields, installed binary, desktop entry, and icons (needs `dpkg-deb` and `rpm`). CI runs it for both Linux architectures after the build.

`bash scripts/smoke-linux-package.sh target/release/bundle` extracts the `.deb`, starts its binary, and waits for a Nimbus window before stopping it. It uses the current `DISPLAY`, or starts Xvfb when there is none (needs `dpkg-deb`, `xwininfo`, and `xvfb-run`). CI runs it on both Linux architectures.

Windows installers include `libmpv-2.dll` automatically (`tauri.windows.conf.json` lists it as a resource, and Tauri installs resources next to the exe on Windows). Building an installer without the DLL in `src-tauri\libmpv\` fails on purpose, so you can't ship one that can't play video. Nimbus is GPLv3-or-later, so the GPL `libmpv` builds (the full `mpv-dev-x86_64-*` archives) are compatible to ship.

### Local test builds without the signing key

`pnpm tauri build` fails at the end ("A public key has been found, but no private key") unless `TAURI_SIGNING_PRIVATE_KEY` is set. For a test build, add `--config src-tauri/tauri.ci.conf.json` (which turns updater artifacts off), for example `pnpm tauri build --bundles deb --config src-tauri/tauri.ci.conf.json`. Only release builds need the key.

### Installer look (Windows)

The installer and uninstaller use standard light Windows pages with Nimbus artwork: a graphite sidebar with the cloud mark on the welcome and finish pages, a graphite header strip on the others, and Nimbus wording. It is set in `apps/desktop/src-tauri/tauri.windows.conf.json` (`bundle > windows > nsis`): `installer/installer-hooks.nsh` holds the wording, and `installer/sidebar.bmp`, `header.bmp`, and `uninstall-header.bmp` are the pictures. Redraw them with `python3 scripts/make-installer-art.py` (needs Pillow, and `resvg_py` or `cairosvg`). The pictures are saved at 3x their nominal size because NSIS stretches them to fit and Windows scales them on high-DPI screens.

The page colors are deliberately not themed dark: NSIS draws the finish-page checkboxes in the system text color and Tauri's template has no hook to recolor them.

### Version and build number

`version.json` at the repository root is the single source: `version` (semver shown to installers and the updater), `build` (a counter), and `channel` (development, beta, or stable). Builds do not change it, so two builds of one commit carry the same number. Increment it once per release with `pnpm bump` in `apps/desktop` (or `node scripts/version.mjs bump`) and commit the result. `scripts/build-android.sh` and `.ps1` bump once before assembling. The Android `versionCode` is `build` and `versionName` is `<version> (build <n>)`. Settings → About shows the build number, channel, and git commit.

To release a new version run `node scripts/version.mjs set 0.5.1` (updates `version.json`, root `Cargo.toml`, `apps/desktop/src-tauri/tauri.conf.json`, `apps/desktop/package.json`, and `packaging/flatpak/dev.nimbus.media.metainfo.xml`), then run `cargo update --workspace` to refresh `Cargo.lock`. `node scripts/version.mjs show` prints the current values. Set `NIMBUS_SKIP_BUMP=1` to stop a build from incrementing.

### Testing the updater without GitHub

`scripts/test-updater.ps1` runs the real in-app update (Settings → About → Check for updates → Install) on one PC against a local server:

1. `.\scripts\test-updater.ps1 -Step old` builds an installer whose update address is `http://127.0.0.1:8765/latest.json`. Install it.
2. `.\scripts\test-updater.ps1 -Step new -KeyPath C:\path\to\updater.key` builds the next version (`-NewVersion`, e.g. `0.5.1`) signed with your updater private key, copies it and its `.sig` to `dist-update-test\`, and writes `latest.json`. If the key has a password, set `$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD` first. The repository version is restored afterwards.
3. `.\scripts\test-updater.ps1 -Step serve` serves that folder on loopback. Open the installed app, check for updates, install, and let it relaunch.

The key must be the private half of the public key in `tauri.conf.json`, or the app refuses the update. The portable zip does not self-update.

### Windows portable zip

`pwsh scripts/make-portable.ps1 -Target x86_64-pc-windows-msvc` (after a release build) makes `dist-portable/Nimbus-<version>-portable-x64.zip`: `Nimbus.exe`, `libmpv-2.dll`, and a `portable.txt`. Unzip anywhere and run it. With `portable.txt` next to the exe, the app keeps its database, logs, reports, and webview storage in a `data` folder beside it; delete that file to use the normal user-profile location. Not covered: saved window size/position (`%APPDATA%\dev.nimbus.media`) and a signed-in sync account's refresh token (Windows Credential Manager). `release.yml` attaches the zip to each release.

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
eval "$(scripts/test-postgres.sh)" && cargo test -p nimbus-sync-server -p nimbus-application   # sync against real PostgreSQL
cd apps/desktop && pnpm typecheck && pnpm test && pnpm build
cd apps/android-tv && ./gradlew testDebugUnitTest   # Kotlin bindings & TV/phone tests (needs host build of core)
```

## Android TV

The app is a Gradle project in `apps/android-tv` (Kotlin, Compose for TV + phone UI under `phone/`). The Rust core goes in as `libnimbus_ffi.so` for each ABI under `app/src/main/jniLibs`, with Kotlin bindings generated by UniFFI.

Release APKs contain only `arm64-v8a` and `armeabi-v7a` (the ABIs real TVs use). The debug build also includes `x86_64` for the emulator; native libraries are stored uncompressed, so dropping it from release saves tens of MB. `cargo ndk` still builds all three for debug.

Video plays through **`libmpv` on Android 8.0+** and falls back to **Media3 on Android 7.x**. The `libmpv` library (mpv 0.41 + FFmpeg + JNI wrapper, from `jarnedemeulemeester/libmpv-android` v1.0.0) is a local AAR in `apps/android-tv/app/libs/` (not committed): `scripts/fetch-libmpv-android.sh` (or `.ps1`) downloads it from Maven Central and checks its SHA-256, and `build-android.*` and CI run that automatically.

### Install a build on a TV

Sideloading without `adb` works best for most users: copy the APK with a USB stick or **Send Files to TV** and allow **Install unknown apps** for that file manager.

For developers using `adb`:

1. On the TV, open **Settings → System → About** (older Android TV: **Settings → Device Preferences → About**) and select **Build** seven times to unlock Developer Options. Enable **USB debugging** (and **Network debugging** if listed).
2. Install Android platform tools (`winget install Google.PlatformTools` on Windows), then:

   ```powershell
   adb connect 192.168.1.50        # TV IP (Settings → Network); accept the prompt
   adb install -r Nimbus-0.5.0-android.apk
   ```

   `adb logcat -s Nimbus NimbusMpv ExoPlayerImpl` shows player logs.

### Build it yourself

Needs Android Studio (or command-line SDK) with SDK platform 36 and NDK r28, JDK 17+, and `cargo-ndk`:

```bash
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
cargo install cargo-ndk --locked

# 1. Rust core for each ABI (ANDROID_NDK_HOME must point at the NDK)
cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 --platform 24 \
  -o apps/android-tv/app/src/main/jniLibs build --release -p nimbus-ffi

# 2. Only when the FFI surface changes: regenerate the Kotlin bindings
cargo build -p nimbus-ffi
cargo run -p nimbus-ffi --features cli --bin uniffi-bindgen -- generate \
  --library target/debug/libnimbus_ffi.so --language kotlin --no-format \
  --out-dir apps/android-tv/app/src/main/java          # .dll on Windows, .dylib on macOS

# 3. APK (requires release signing credentials; see below)
cd apps/android-tv
./gradlew assembleRelease        # app/build/outputs/apk/release/app-release.apk
```

`scripts/build-android.ps1` and `scripts/build-android.sh` run all three steps.

### Release signing

**Release builds fail closed when signing credentials are missing**—Gradle will never silently sign a release APK with the debug key. To create your own key:

```bash
keytool -genkeypair -keystore nimbus-release.jks -alias nimbus -keyalg RSA -keysize 3072 -validity 10000
```

Keep the `.jks` and its passwords outside the repository: losing it means installed copies can't upgrade. Configure either `apps/android-tv/keystore.properties` (ignored by git):

```properties
storeFile=C:/keys/nimbus-release.jks
storePassword=...
keyAlias=nimbus
keyPassword=...
```

or set `NIMBUS_KEYSTORE`, `NIMBUS_KEYSTORE_PASSWORD`, `NIMBUS_KEY_ALIAS`, and `NIMBUS_KEY_PASSWORD`.

For unsigned local or CI test builds **only**, pass `-Pnimbus.allowDebugReleaseSigning=true` explicitly (used by `.github/workflows/rust-ci.yml`; never used by `.github/workflows/android-release.yml`).

Verify a signed APK with `scripts/verify-apk.sh <apk>`: signature, 16 KB alignment, not debuggable, and expected ABIs. For tagged releases, `.github/workflows/android-release.yml` configures signing from `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, and `ANDROID_KEY_PASSWORD`, verifies the exact release certificate SHA-256, and deletes the temporary keystore right after building.

### Android JVM & screenshot tests

```bash
cargo build -p nimbus-ffi -p nimbus-test-fixtures
cd apps/android-tv && ./gradlew testDebugUnitTest
```

`ScreenshotTest.kt` uses Robolectric against the host core and mock provider. Hardcoded recording is disabled: pass `-Proborazzi.test.record=true` to write rendered PNGs to `app/build/screens/`, or `-Proborazzi.test.verify=true` once baseline PNGs are committed.

## Nimbus OS

Nimbus OS is built from `packaging/nimbus-os/build-image.sh` as a Debian 13 (`trixie`) read-only A/B disk image (`.img.xz`) plus a signed RAUC update bundle (`.raucb`). See [docs/NIMBUS-OS.md](NIMBUS-OS.md) for prerequisites, dev-cert builds, production signing, and the automated QEMU UEFI + Legacy BIOS fallback test suite.

## Data location

The desktop app keeps `nimbus.db` (SQLite) in the OS app-data folder (`%APPDATA%\dev.nimbus.media`, `~/.local/share/dev.nimbus.media`, or `~/Library/Application Support/dev.nimbus.media`). **Settings → About** shows the exact path. On Android it lives in app-private storage (`/data/data/dev.nimbus.media.tv/files/nimbus`) and is removed when uninstalled.

## Updates

Nimbus checks for and installs its own updates (**Settings → About → Check for updates**). Updates are signed: the app only installs one whose signature matches `plugins.updater.pubkey` in `tauri.conf.json`.

- **Keys.** Generated once with `pnpm tauri signer generate -w "$HOME\.tauri\nimbus.key"`. The public key is committed in `tauri.conf.json`. **Keep `nimbus.key` and its password private and out of git.**
- **Building a release.** Set `TAURI_SIGNING_PRIVATE_KEY` to the key file's contents and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, then run `pnpm tauri build`.
- **Releasing from GitHub.** `.github/workflows/release.yml` runs on every `v*` tag: it verifies the tag matches `tauri.conf.json` and `dev.nimbus.media.metainfo.xml`, builds Windows (x64/ARM64), Linux (x64/ARM64), macOS (ARM64, non-blocking), Flatpak (x64), Android (signed APK), `THIRD_PARTY_LICENSES.md`, and **Nimbus OS** (`.img.xz` + `.raucb` from the `linux-x64-deb` artifact), uploads all assets to the draft release, and only flips `draft=false` in `publish` once every required job (including `nimbus-os`) succeeds.
- **How each install updates:**

  | Install | Behavior |
  |---|---|
  | Windows installer | Install and restart (signed, in-app) |
  | Windows portable zip | Prompt to download new zip and replace folder (`data` kept) |
  | Linux AppImage | Install and restart (signed, in-app) |
  | Linux deb / rpm / Arch / Flatpak | Prompt to install new package |
  | macOS (`.dmg`) | Prompt to download new `.dmg` |
  | Nimbus OS | Signed RAUC A/B update via `nimbus-rauc-update` timer or **Settings → System** |

- **Windows** installs with `installMode: passive` and restarts automatically.
