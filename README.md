# Nimbus

Nimbus is a media app that keeps everything on your own devices. Point it at the Stremio add-ons you already use (or a Nimbus provider), browse what they offer, pick from a ranked and explained list of streams, and watch in a built-in player. Your library, history and settings stay on your machine unless you choose to sync them to a server you run yourself.

It's one Rust core shared by a Windows and Linux desktop app and an Android TV and phone app.

![Nimbus home screen](docs/screenshots/home.webp)

## Get it

Download the latest build from [**Releases**](https://github.com/nrpeeee/nimbus/releases/latest):

- **Windows 10/11:** run the `x64-setup.exe` installer, or unzip the `portable` zip anywhere and start `Nimbus.exe`. The installer isn't code-signed yet, so SmartScreen may warn you. Choose **More info → Run anyway**.
- **Linux:** a `.deb` (Debian 12+, Ubuntu 23.04+), an `.rpm` (Fedora, CentOS/RHEL, openSUSE), a `.flatpak`, or an `.AppImage`. On Arch and Manjaro, build it from `packaging/arch/PKGBUILD`.
- **macOS (Apple Silicon):** the unsigned `aarch64.dmg` installer (drag `Nimbus.app` to Applications, then allow it via **System Settings → Privacy & Security → Open Anyway** or `xattr -cr /Applications/Nimbus.app`).
- **Nimbus OS (Debian 13 A/B `.img.xz` + signed `.raucb`):** turn any spare 64-bit laptop, mini-PC, or HTPC into a zero-bloat living-room streaming box (similar to LibreELEC/Kodi or SteamOS) that boots straight into Nimbus fullscreen with read-only A/B slots, atomic RAUC updates, hardware video decoding, and built-in Wi-Fi, Bluetooth, audio, and power controls. See [Nimbus OS](docs/NIMBUS-OS.md).
- **Android TV and phone:** the `android.apk` file on the release page. See [Android](#android) below.

Nimbus doesn't come with any content. Open **Extensions** and paste the URL of a Stremio add-on or Nimbus provider. If you just want to look around first, run the built-in test provider, which serves a made-up catalog and a 90-second test video:

```bash
cargo run -p nimbus-test-fixtures     # serves http://127.0.0.1:7878
```

Then add `http://127.0.0.1:7878/stremio/manifest.json` under **Extensions**. Add `--lan` (or `--public-ip <address>`, IPv4 or IPv6) to reach it from another device, and `--idp 7879` to also run a test sign-in provider for trying sync. See [Account sync](docs/SYNC.md).

## What it does

- **Browse and discover:** a slim icon rail takes you to Home, Discover (with genre filters), Library (saved titles, history and Continue Watching), Live (when an extension offers live channels), Extensions and Settings. Search from the top bar or with **Ctrl+K**. Customize Home lets you reorder or hide rows.
- **Streams you can understand:** every title opens with its streams ranked by quality and language, and by how well the file size fits your connection. The reasons are shown under "Why this order". If a stream fails, Nimbus can fall back to the next one.
- **Torrent streams:** extensions that list a torrent can play too, through a built-in engine that downloads only the file you're watching and clears it when you stop. Peers can see your IP address, so you can cap uploads or bind it to a VPN adapter; see [Playback](docs/PLAYBACK.md#torrent-streaming-desktop-and-android-tv).
- **A real player:** libmpv inside the app window with hardware decoding, Up next, playback stats (press **I**), subtitle and audio options, and subtitle delay you can remember per language.
- **Profiles:** each person gets their own library, history and settings, with an optional PIN.
- **Appliance mode & Nimbus OS:** run `NIMBUS_KIOSK=1` (or flash the Debian 13 A/B [Nimbus OS](docs/NIMBUS-OS.md) `.img.xz`) to turn a spare laptop, mini-PC, or HTPC into a dedicated living-room streaming appliance with read-only A/B updates via signed RAUC bundles, built-in Wi-Fi, Bluetooth, brightness, audio, and power controls, and an optional Settings PIN lock.
- **Casting and Discord:** cast to a Chromecast, and show a "Watching Nimbus" status in Discord if you want it (off any time in Settings → Playback).
- **Optional sync:** keep favorites, progress and settings in step across your devices through a server you host. See [Account sync](docs/SYNC.md).
- **Private by default:** extensions can't reach devices on your network unless you approve them, and bug reports are redacted before you share them.

## How far along is it?

Nimbus is an early release. **Verified** below means it has run on real hardware or a real server. **Built** means it compiles and has automated tests or CI, but hasn't been tried beyond a sandbox yet. [docs/READINESS.md](docs/READINESS.md) has the details and [docs/ROADMAP.md](docs/ROADMAP.md) covers what's missing.

| | | |
|---|---|---|
| Rust core | ✅ Verified | Shared models, provider contract, SSRF-safe HTTP, stream ranking, SQLite store. |
| Providers | ✅ Verified | Stremio add-ons and the Nimbus provider API, both producing the same models. |
| Windows app | ✅ Verified | Tauri 2 and React, with libmpv playback in the window, Up next, source fallback and a stats overlay. |
| Windows packaging | ✅ Verified | NSIS installer and portable zip, both tried on a real PC. |
| Everyday features | ✅ Verified | Profiles with PIN, Customize Home, Library filters, subtitle and audio options, redacted bug reports. |
| Discord Rich Presence | ✅ Verified | Optional status with poster and progress. |
| Account sync | ✅ Verified | Self-hosted (Axum, PostgreSQL, your own OIDC provider), tested against Docker and Keycloak. |
| Android TV | ✅ Verified | Kotlin and Compose over the same core. Tried on a TCL Android 12 TV and the emulator; no automated on-device tests. |
| Linux desktop | ✅ Verified | Tested on Debian (`.deb`), CentOS (`.rpm`), Arch and Manjaro (`PKGBUILD`), and via `.flatpak`, plus Ubuntu (WSL2) and a tester report. |
| ARM64 desktop (Windows, Linux) | 🧪 Experimental | Builds in CI, but nobody has run it. |
| Android phone | 🛠️ Built | Touch screens on top of the TV app, tried on the emulator and one real phone. |

## Screenshots

| | |
|---|---|
| ![Discover](docs/screenshots/discover.webp) | ![Details](docs/screenshots/details.webp) |
| **Discover:** every catalog your extensions offer, with genre filters | **Details:** a title's page, with streams ranked and explained |
| ![Extensions](docs/screenshots/addons.webp) | ![Local network approval](docs/screenshots/local-network-prompt.webp) |
| **Extensions:** health, priority order, backup and restore; URLs hidden by default | **Local addresses need your OK:** extensions can't reach your network unless you allow it |
| ![Profiles](docs/screenshots/profiles.webp) | ![Player with playback stats](docs/screenshots/player.webp) |
| **Profiles:** your own library, history and settings for each person | **Player:** libmpv in the app window, hardware decoding and playback stats |

<sub>The screenshots use the test provider's made-up catalog. They're taken from the desktop UI running in a browser; the player shot shows a frame of the test video behind the real controls. There are no Android screenshots yet.</sub>

## Platforms

Desktop builds are 64-bit only.

| Platform | CPUs | Packages | State |
|---|---|---|---|
| Windows 10/11 | x64, ARM64 | installer (NSIS), portable zip | The x64 installer and portable zip have been tried on real hardware. ARM64 is experimental: it builds in CI but nobody has run it. |
| Linux (glibc) | x64, ARM64 | `.deb`, `.rpm`, `.AppImage`, Arch PKGBUILD; Flatpak (x64) | x64 verified on Debian (`.deb`), CentOS (`.rpm`), Arch and Manjaro (`PKGBUILD`), `.flatpak`, and Ubuntu (WSL2 with hardware decoding), plus a tester report. ARM64 is experimental: it builds in CI but nobody has run it. |
| Nimbus OS (appliance Linux) | x64 | Debian 13 (`trixie`) A/B `.img.xz` + signed RAUC `.raucb` (`packaging/nimbus-os/`) | Turns any spare 64-bit laptop, mini-PC, or HTPC into a dedicated fullscreen streaming box with read-only A/B slots, atomic signed RAUC updates, VA-API hardware decoding, and in-app system controls. Signed builds published via CI and A/B upgrade/rollback verified in QEMU (UEFI + Legacy BIOS); untried on real hardware yet. |
| macOS (Apple Silicon) | ARM64 | unsigned `.dmg` (bundled `libmpv`) | Experimental: builds and smoke-tests in CI on `macos-15`, untried on a real Mac. |
| Android TV | arm64-v8a, armeabi-v7a (many TVs are still 32-bit) | APK | Builds, passes the JVM tests and runs on the Android Studio TV emulator. Build 24 was reinstalled on a TCL Android 12 TV on Nov 3, 2026 and checked for Discover with live AIOMetadata catalogs, the Home editor, Library tabs and filters, the backup screen, D-pad navigation in Extensions, and MediaCodec playback. |
| Android phone | arm64-v8a, armeabi-v7a | APK (same app as TV) | A first version with touch screens for Home, Search, Library, Details, Sources, Extensions and Settings, plus a touch player. Tried on the emulator, and the 0.4.3 build on one real phone on Dec 24, 2026. |

More detail and open items: [docs/READINESS.md](docs/READINESS.md).

## Run it from source

You'll need Rust, Node and pnpm.

```bash
# 1. the test provider (fictional catalog plus a 90 s test video)
cargo run -p nimbus-test-fixtures            # serves http://127.0.0.1:7878

# 2. the desktop app
cd apps/desktop
pnpm install
pnpm tauri dev
```

In the app, open **Extensions** and paste `http://127.0.0.1:7878/stremio/manifest.json`. That address is on your own machine, so Nimbus asks you to allow `127.0.0.1:7878` before it connects. After that, play anything from Home.

Playback needs libmpv: `libmpv-2.dll` next to the app on Windows, `libmpv2` on Linux. [docs/BUILDING.md](docs/BUILDING.md) has the details.

### Android

Install `nimbus-tv-*.apk` with `adb install` (see [docs/BUILDING.md](docs/BUILDING.md#android-tv)). To try it with the test provider, start the provider in LAN mode so the TV can reach your PC:

```bash
cargo run -p nimbus-test-fixtures -- --lan    # prints http://<your-pc-ip>:7878/stremio/manifest.json
```

### The UI in a normal browser (for development)

```bash
cargo run -p nimbus-dev-bridge -- --headless   # same core over loopback HTTP, mpv without a window
cd apps/desktop && pnpm dev:browser            # http://localhost:5173
```

## Project layout

```
crates/
  domain              ids, media models, progress rules
  provider-api        MediaProvider trait, manifests, capabilities
  security            network policy, safe HTTP client, header checks, log redaction
  stremio-adapter     Stremio add-on protocol
  custom-provider     Nimbus provider API v1
  stream-resolver     compatibility checks and deterministic, explained ranking
  playback-contract   Player trait, events, progress throttle
  playback-mpv        libmpv adapter (desktop)
  torrent             BitTorrent streaming engine: a loopback HTTP server for the file being played
  local-store         SQLite schema, repositories, outbox
  application         AppCore: the use cases every client calls, plus the command table and sync engine
  sync-protocol       sync wire types and the conflict rules both sides apply
  sync-client         OIDC sign-in (PKCE loopback, device flow) and the sync API client
  ffi                 UniFFI facade for Android (NimbusCore, NativePlayer, EventListener)
  test-fixtures       mock provider (both protocols) and a test video
apps/
  desktop             Tauri 2 shell (src-tauri) and React/TypeScript UI (src)
  android-tv          Kotlin, Compose for TV, Media3 (Gradle project)
  sync-server         the sync service (Axum and PostgreSQL)
  dev-bridge          dev-only HTTP bridge for browser testing
deploy/sync/          Dockerfile and compose file for the sync server
packaging/            Arch Linux PKGBUILD, Flatpak, Nimbus OS Debian 13 A/B image & RAUC bundle builder
docs/                 architecture, protocol, security, playback, building
schemas/              custom provider JSON schema
migrations/local/     SQLite migrations
migrations/sync/      PostgreSQL migrations (sync server)
```

## Tests

```bash
cargo test --workspace      # SSRF cases, adapters, ranking, store, end-to-end flows, FFI, real libmpv (skipped if absent)
eval "$(scripts/test-postgres.sh)" && cargo test -p nimbus-sync-server -p nimbus-application   # plus sync against real PostgreSQL
cd apps/desktop && pnpm typecheck && pnpm test
cd apps/android-tv && ./gradlew testDebugUnitTest   # Kotlin bindings and TV screenshots (needs a host build of the core)
```

## More documentation

- [Architecture](docs/ARCHITECTURE.md)
- [Provider protocol](docs/PROVIDER_PROTOCOL.md)
- [Security](docs/SECURITY.md)
- [Playback](docs/PLAYBACK.md)
- [Database](docs/DATABASE.md)
- [Building](docs/BUILDING.md)
- [Nimbus OS](docs/NIMBUS-OS.md): turning a spare laptop, mini-PC, or HTPC into a dedicated living-room streaming box
- [Readiness](docs/READINESS.md) and the [roadmap](docs/ROADMAP.md)
- [Operations](docs/OPERATIONS.md): installing, upgrading, backup, restore, deleting your data, uninstalling, and the release checklist
- [Account sync](docs/SYNC.md) (running your own server) and its [API](docs/sync-api.yaml)
- [Contributing](CONTRIBUTING.md) and the [changelog](CHANGELOG.md)

## License

Nimbus is free software under the [GNU General Public License, version 3 or later](LICENSE). Copyright (c) 2026 nrpe.

Nimbus loads libmpv at runtime and doesn't include it in this repository. The Windows installer and portable zip ship a copy of libmpv (a GPL build, which is compatible with Nimbus's GPLv3 license); see [docs/BUILDING.md](docs/BUILDING.md). [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) lists everything Nimbus ships or loads and where to find its source, and each release includes the full license texts of every Rust crate and JavaScript package in the desktop app.
