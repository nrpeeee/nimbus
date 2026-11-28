# Nimbus

A local-first media discovery and playback app with a shared Rust core. You can browse catalogs from Stremio-compatible add-ons or Nimbus providers, compare ranked sources, and play them in an embedded native player. Your library and progress stay on the device.

![Nimbus home screen](docs/screenshots/home.webp)

## Install

Grab the latest build from [**Releases**](https://github.com/nrpeeee/nimbus/releases/latest):

- **Windows 10/11:** run the `x64-setup.exe` installer, or unzip the `portable` zip anywhere and run `Nimbus.exe`. The installer isn't code-signed yet, so SmartScreen may say "Windows protected your PC": choose **More info → Run anyway**.
- **Linux:** `.deb` (Ubuntu 23.04+, Debian 12+), `.rpm` or `.AppImage`; Arch users can build from `packaging/arch/PKGBUILD`.

Nimbus ships with no content. Open **Add-ons** and paste a Stremio add-on or Nimbus provider URL. To look around first, run the built-in test provider (a fictional catalog and a 90 s test video):

```bash
cargo run -p nimbus-test-fixtures     # serves http://127.0.0.1:7878
```

then add `http://127.0.0.1:7878/stremio/manifest.json` in **Add-ons**. Running from source is covered under [Try it](#try-it); the Android TV app is not on Releases yet.

## Status

**✅ Verified** means it has been run on real hardware or a real server. **🛠️ Built** means it compiles and has automated tests or CI, but hasn't been exercised outside a sandbox. [docs/READINESS.md](docs/READINESS.md) has the details and [docs/ROADMAP.md](docs/ROADMAP.md) what is missing.

| | | |
|---|---|---|
| Rust core | ✅ Verified | Shared models, provider contract, SSRF-safe HTTP, stream ranking, SQLite store. |
| Providers | ✅ Verified | Stremio add-ons and the Nimbus provider API, producing identical models. |
| Windows app | ✅ Verified | Tauri 2 + React; libmpv playback inside the window with an overlay, Up next, source fallback and a stats overlay (**I**). |
| Windows packaging | ✅ Verified | NSIS installer and portable zip, both checked on a real PC. |
| Everyday features | ✅ Verified | Profiles with PIN, Customize Home, Library filters, subtitle and audio options, redacted bug-report export. |
| Discord Rich Presence | ✅ Verified | Optional "Watching Nimbus" status with poster and progress; on by default, off in Settings → Playback. |
| Account sync | ✅ Verified | Optional, self-hosted (Axum, PostgreSQL, your own OIDC provider); tested against Docker and Keycloak. |
| Android TV | ✅ Verified | Kotlin + Compose over the same core; checked on a TCL Android 12 TV and the emulator, no on-device automated tests. |
| Linux desktop | 🛠️ Built | Packages built in CI; plays on Ubuntu (WSL2). In-window video is only tested with software GL in a sandbox. |
| Windows on ARM64 | 🛠️ Built | Builds in CI; never run on an ARM PC. |
| Android phone | 🛠️ Built | Touch screens from the TV app; emulator only. |

## Screenshots

| | |
|---|---|
| ![Home](docs/screenshots/home.webp) | ![Details](docs/screenshots/details.webp) |
| **Home:** continue watching and catalogs from your add-ons | **Details:** title page with sources ranked and explained |
| ![Discover](docs/screenshots/discover.webp) | ![Library](docs/screenshots/library.webp) |
| **Discover:** every catalog your add-ons provide, with genre filters | **Library:** continue watching, saved titles and history, stored on the device |
| ![Add-ons](docs/screenshots/addons.webp) | ![Local network approval](docs/screenshots/local-network-prompt.webp) |
| **Add-ons:** health, priority order, backup and restore; URLs hidden by default | **Local addresses need approval:** add-ons can't reach devices on your network unless you allow them |
| ![Profiles](docs/screenshots/profiles.webp) | ![Playback settings](docs/screenshots/settings-playback.webp) |
| **Profiles:** each person gets their own library, history and settings | **Playback settings:** including the Discord Rich Presence switch |
| ![Player with playback stats](docs/screenshots/player.webp) | |
| **Player:** libmpv inside the app window, hardware decoding, stats overlay | |

<sub>Screenshots use the built-in test provider's fictional catalog. Android TV screenshots are not in the gallery yet.</sub>

## Platforms

64-bit only on desktop: there are no 32-bit Windows or Linux builds.

| Platform | CPUs | Packages | State |
|---|---|---|---|
| Windows 10/11 | x64, ARM64 | installer (NSIS), portable zip | x64 installer and portable zip tested on real hardware. ARM64 builds in CI, not yet run on hardware |
| Linux (glibc) | x64, ARM64 | `.deb`, `.rpm`, `.AppImage`; Arch PKGBUILD; Flatpak planned | x64 tested on Ubuntu (WSL2): installs, plays, hardware decoding. Video renders inside the window (software GL in a sandbox only; not yet checked on a real GPU or Wayland desktop). ARM64 builds in CI, not yet run |
| Android TV | arm64-v8a, armeabi-v7a (32-bit TVs are still common) | APK | builds, passes JVM tests and runs on the Android Studio TV emulator. Build 24 was reinstalled on a TCL Android 12 TV on Nov 3, 2026 and checked there for Discover with live AIOMetadata catalogs, the Home editor, Library tab/filter controls, the backup screen, the add-on D-pad escape and MediaCodec playback. Home hide/save, Library filtering and backup parsing were checked on NimbusTV64/JVM. No automated on-device tests |
| Android phone | arm64-v8a, armeabi-v7a | APK (same app as TV) | first version: touch screens for Home, Search, Library, Details, Sources, Add-ons, Settings and a touch player; checked on the emulator only |

Details and open items: [docs/READINESS.md](docs/READINESS.md).

## Try it

From source (Rust, Node and pnpm needed):

```bash
# 1. a deterministic test provider (fictional catalog + a 90 s test video)
cargo run -p nimbus-test-fixtures            # serves http://127.0.0.1:7878

# 2. the desktop app
cd apps/desktop
pnpm install
pnpm tauri dev
```

In the app, open **Add-ons** and paste `http://127.0.0.1:7878/stremio/manifest.json`. It's on loopback, so Nimbus asks you to allow `127.0.0.1:7878` before it connects. Then play anything from Home.

Playback needs libmpv (`libmpv-2.dll` next to the app on Windows, `libmpv2` on Linux). See [docs/BUILDING.md](docs/BUILDING.md).

### Android TV

Install `nimbus-tv-*.apk` with `adb install` (see [docs/BUILDING.md](docs/BUILDING.md#android-tv)). To try it with the test provider, run it in LAN mode so the TV can reach your PC:

```bash
cargo run -p nimbus-test-fixtures -- --lan    # prints http://<your-pc-ip>:7878/stremio/manifest.json
```

### UI in a normal browser (development)

```bash
cargo run -p nimbus-dev-bridge -- --headless   # same core over loopback HTTP, mpv without a window
cd apps/desktop && pnpm dev:browser            # http://localhost:5173
```

## Layout

```
crates/
  domain              ids, media models, progress rules
  provider-api        MediaProvider trait, manifests, capabilities
  security            network policy, safe HTTP client, header checks, log redaction
  stremio-adapter     Stremio add-on protocol
  custom-provider     Nimbus provider API v1
  stream-resolver     compatibility + deterministic, explained ranking
  playback-contract   Player trait, events, progress throttle
  playback-mpv        libmpv adapter (desktop)
  local-store         SQLite schema, repositories, outbox
  application         AppCore: the use cases every client calls (+ the JSON command table, sync engine)
  sync-protocol       sync wire types and the conflict rules both sides apply
  sync-client         OIDC sign-in (PKCE loopback, device flow) and the sync API client
  ffi                 UniFFI facade for Android (NimbusCore, NativePlayer, EventListener)
  test-fixtures       mock provider (both protocols) + test video
apps/
  desktop             Tauri 2 shell (src-tauri) + React/TypeScript UI (src)
  android-tv          Kotlin, Compose for TV, Media3 (Gradle project)
  sync-server         the sync service (Axum + PostgreSQL)
  dev-bridge          dev-only HTTP bridge for browser testing
deploy/sync/          Dockerfile + compose file for the sync server
docs/                 architecture, protocol, security, playback, building
schemas/              custom provider JSON schema
migrations/local/     SQLite migrations
migrations/sync/      PostgreSQL migrations (sync server)
```

## Tests

```bash
cargo test --workspace      # SSRF cases, adapters, ranking, store, end-to-end flows, FFI, real libmpv (skipped if absent)
eval "$(scripts/test-postgres.sh)" && cargo test -p nimbus-sync-server -p nimbus-application   # + sync against real PostgreSQL
cd apps/desktop && pnpm typecheck && pnpm test
cd apps/android-tv && ./gradlew testDebugUnitTest   # Kotlin bindings + TV screenshots (needs a host build of the core)
```

## Docs

- [Architecture](docs/ARCHITECTURE.md)
- [Provider protocol](docs/PROVIDER_PROTOCOL.md)
- [Security](docs/SECURITY.md)
- [Playback](docs/PLAYBACK.md)
- [Database](docs/DATABASE.md)
- [Building](docs/BUILDING.md)
- [Operations](docs/OPERATIONS.md): install, upgrade, backup, restore, deletion, uninstall, release checklist
- [Account sync](docs/SYNC.md) (running your own server) and its [API](docs/sync-api.yaml)

## License

Nimbus is free software under the [GNU General Public License, version 3 or later](LICENSE). Copyright (c) 2026 nrpe.

Nimbus loads libmpv at runtime and does not include it in this repository. The Windows installer and portable zip ship a copy of libmpv (a GPL build, which is compatible with Nimbus's GPLv3 license); see [docs/BUILDING.md](docs/BUILDING.md). [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) lists what Nimbus ships or loads and where its source is; each release also carries the full license texts of every Rust crate and JavaScript package in the desktop app.
