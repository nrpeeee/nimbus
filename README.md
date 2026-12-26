# Nimbus

No-nonsense, private media player for Windows, Linux, macOS, Android TV/phone, and Nimbus OS. Works with Stremio add-ons and Jellyfin—no account or tracking. Your library, watch history, and settings stay right on your device unless you choose to connect your own sync server.

![Nimbus home screen](docs/screenshots/home.webp)

## Download & Install

Grab the latest files from [**Releases**](https://github.com/nrpeeee/nimbus/releases/latest) (replace `<version>` with the release number, for example `0.5.0`):

### Windows 10 / 11

- **Recommended (installer):** Download `Nimbus_<version>_x64-setup.exe` and double-click it. It installs Nimbus and updates itself automatically later.
- **Portable (no install):** Download `Nimbus-<version>-portable-x64.zip`, unzip it anywhere, and open `Nimbus.exe`. Keep the included `data` folder next to it if you move the folder.
- **Windows warning:** Nimbus is not code-signed yet, so Windows SmartScreen may show a blue popup. Click **More info → Run anyway**.
- **ARM64 PCs (Surface Pro / Snapdragon):** `Nimbus_<version>_arm64-setup.exe` and `Nimbus-<version>-portable-arm64.zip` are built automatically, but haven't been tested on real ARM64 hardware yet.

### macOS (Apple Silicon)

- Download `Nimbus-<version>-aarch64.dmg`.
- Open it and drag **Nimbus.app** into your **Applications** folder.
- Because the app is unsigned, macOS will block the first launch. Go to **System Settings → Privacy & Security**, scroll down, and click **Open Anyway**. (Or run `xattr -cr /Applications/Nimbus.app` in Terminal.)
- *Note:* macOS builds are experimental—they build and pass automated startup checks, but haven't been tried on a real Mac yet.

### Linux

- **Debian 12+ / Ubuntu 23.04+:** Download the `.deb` file and install it with `sudo apt install ./Nimbus_<version>_amd64.deb`.
- **Ubuntu 22.04 / Linux Mint 21 / Universal (recommended if unsure):** Download `Nimbus-<version>-x86_64.flatpak` and install it with `flatpak install --user Nimbus-<version>-x86_64.flatpak`. It includes its own video engine, so it works even when your system ships an older one.
- **Fedora / CentOS / RHEL / openSUSE:** Download the `.rpm` file and install it with `sudo dnf install ./Nimbus-<version>-1.x86_64.rpm`.
- **AppImage:** Download the `.AppImage`, mark it executable, and run it. Your system needs `libmpv2` (or `mpv-libs` / `mpv`) installed first.
- **Arch / Manjaro / EndeavourOS:** Build and install locally with `cd packaging/arch && makepkg -si`.
- *Note:* Linux ARM64 packages are experimental and haven't been tested on real ARM64 hardware yet.

### Android TV & Phone

Download `Nimbus-<version>-android.apk` (one app works for both TVs and phones).

- **Easy way (no PC tools needed):**
  1. Copy the APK onto your TV or phone using a USB drive or an app like **Send Files to TV**.
  2. Open the APK from a file manager on the device.
  3. When Android asks, turn on **Install unknown apps** for that file manager, then tap **Install**.
- **Using a computer (`adb`):** With USB/Network debugging enabled on the device, run `adb install -r Nimbus-<version>-android.apk`.

### Nimbus OS (dedicated living-room box)

Turn a spare 64-bit laptop, mini-PC, or HTPC into a TV-first streaming box that boots straight into fullscreen Nimbus with automatic, safe updates.

1. Download `Nimbus-OS-<version>-amd64.img.xz`.
2. Flash it to a USB drive or target SSD using **Balena Etcher** or **Rufus** (both unpack `.xz` automatically).
3. See [Nimbus OS](docs/NIMBUS-OS.md) for setup, internal drive install, and troubleshooting.
- *Note:* Verified end-to-end (including updates and rollback) in virtual machines; not yet tested on real laptop hardware.

## Your First 5 Minutes

Nimbus comes **empty**—it does not include movies, TV shows, or channels of its own.

1. **Add your first catalog:** Open **Extensions** in the left menu. To browse movie and TV listings, you can install **Cinemeta** (metadata only, no video) directly from the welcome screen.
2. **Add Stremio add-ons:** Copy any Stremio add-on's `manifest.json` link and paste it into **Extensions** (Nimbus also accepts pasted `stremio://` links). Note: **1-click `stremio://` links from a web browser are not wired up yet**—copy and paste the link into Nimbus for now.
3. **Connect Jellyfin (optional):** In **Extensions**, sign in to your own Jellyfin server using your server address and username/password or API key. Your login is saved in your device's built-in secure storage.
4. **Approve local servers if asked:** If an add-on or Jellyfin server runs on your home network, Nimbus asks your permission before connecting. Other add-ons cannot peek at devices on your home network.
5. **Sync is 100% optional:** You never need an account. Everything works offline on the device you installed it on. If you want your library and watch progress on multiple devices, you can optionally point Nimbus at your own sync server ([docs/SYNC.md](docs/SYNC.md)).

## What it does

- **Browse & search:** Home, Discover (with genre filters), Library (saved titles, history, and Continue Watching), Live channels (when an extension provides them), Extensions, and Settings. Press **Ctrl+K** to search anywhere. Reorder or hide Home rows with **Customize Home**.
- **Ranked streams, explained:** Every title shows playable sources sorted by quality, language, audio format, seeders/debrid-cache tags, and whether the file fits your connection. Open **Why this order** to see the exact reasons. If a stream fails or stalls, Nimbus can automatically switch to the next one.
- **Built-in torrent streaming:** Extensions that offer torrent links play right inside Nimbus without installing a separate torrent app, using a capped temporary cache that clears when you stop. Other peers can see your IP address; you can limit uploads or turn torrents off in **Settings → Torrents**. See [Playback](docs/PLAYBACK.md#torrent-streaming-desktop-and-android-tv).
- **Jellyfin support:** Connect directly to your own self-hosted Jellyfin server alongside Stremio add-ons, with matching titles grouped together and local direct-play boosted in rankings.
- **Built-in video player:** Hardware-decoded playback with chapters, Skip Intro/Credits pills (when a file has chapter markers), **Up next**, live playback stats (**I**), subtitle styling, custom subtitle files (including VobSub pairs), and optional HDMI/S/PDIF audio passthrough.
- **Profiles & PINs:** Give each person in the house their own library, watch history, and settings, with an optional PIN lock.
- **Nimbus Connect:** Pair your devices on your home Wi-Fi (or through your sync server) to hand off what you're watching and use your phone or laptop as a remote control—no links or tokens exposed.
- **Extension Vault:** Back up your encrypted list of extensions through your own sync server using a passphrase only you know, so your server never sees your extension links or API keys.
- **Casting & Discord:** Cast to a Chromecast from desktop, and optionally show what you're watching on Discord (turn off anytime in **Settings → Playback**).
- **Appliance mode & Nimbus OS:** Run `NIMBUS_KIOSK=1` on Linux—or flash [Nimbus OS](docs/NIMBUS-OS.md)—for fullscreen living-room mode with built-in Wi-Fi, Bluetooth, brightness, volume, power, OS update controls, and an optional Settings PIN lock.
- **Private by default:** No accounts, no analytics, no tracking. Diagnostic bug reports automatically strip personal links and keys before you copy or save them.

## Screenshots

| | |
|---|---|
| ![Discover](docs/screenshots/discover.webp) | ![Details](docs/screenshots/details.webp) |
| **Discover:** browse every catalog your extensions offer, with genre filters | **Details:** ranked streams with clear explanations |
| ![Extensions](docs/screenshots/addons.webp) | ![Local network approval](docs/screenshots/local-network-prompt.webp) |
| **Extensions:** health checks, priority order, backup & restore | **Home network protection:** extensions ask before reaching local devices |
| ![Profiles](docs/screenshots/profiles.webp) | ![Player with playback stats](docs/screenshots/player.webp) |
| **Profiles:** separate library, history, and settings per person | **Player:** hardware decoding, chapters, and live stats |

<sub>Screenshots show the built-in fictional test catalog taken from the desktop interface. Android screenshots are not added yet.</sub>

## Status by Feature & Platform

Nimbus is actively developed and early-stage. **Verified** means tested on real hardware or a real server. **Built** means implemented and covered by automated tests/CI, but not yet verified on real hardware. See [docs/READINESS.md](docs/READINESS.md) and [docs/ROADMAP.md](docs/ROADMAP.md) for details.

| Area | Status | Notes |
|---|---|---|
| Windows 10/11 (x64) | ✅ Verified | Installer and portable zip tested on real PCs; in-window playback, auto-updates, HDR10, and refresh-rate matching. |
| Linux desktop (x64) | ✅ Verified | `.deb`, `.rpm`, `.flatpak`, and Arch `PKGBUILD` tested on Debian, CentOS, Arch, Manjaro, and Ubuntu (WSL2). AppImage is published but untested on a real machine. |
| macOS (Apple Silicon) | 🧪 Experimental | Unsigned `.dmg` with bundled `libmpv` builds and smoke-tests in CI; untried on a real Mac yet. |
| ARM64 desktop (Windows / Linux) | 🧪 Experimental | Packages build in CI; untried on ARM64 hardware yet. |
| Nimbus OS (x64 appliance) | 🛠️ Built (VM-verified) | Debian 13 A/B `.img.xz` + signed RAUC updates, locked kiosk user, sleep inhibition, and in-app update UI. Full upgrade/rollback verified in QEMU (UEFI + BIOS); untried on real laptops yet. |
| Android TV | ✅ Verified (core) | Runs on Fire TV and TCL Android 12 TV (`libmpv` on Android 8+, Media3 fallback on 7.x). Newer 0.5.x screens (Live Channels, Connect, passthrough, profiles) haven't been tested on a real TV yet. |
| Android phone | 🛠️ Built | Touch UI and background audio tried on the emulator and one real phone; newer screens unverified on hardware. |
| Stremio add-ons & Jellyfin | ✅ Verified (core) / 🛠️ Built (Jellyfin) | Stremio add-ons verified in real use; native Jellyfin adapter tested automatically and ready for broader real-server feedback. |
| Account sync (self-hosted) | ✅ Verified | Optional Axum + PostgreSQL + OIDC server tested with Docker and Keycloak. |
| Extension Vault | 🛠️ Built | Client-side encrypted backup/restore over self-hosted sync; covered by automated tests. |
| Nimbus Connect | 🛠️ Built | LAN discovery + pinned encrypted pairing for handoff and remote control; covered by automated tests. |
| Collections & star ratings | 🛠️ Built (partial UI) | Storage and sync backend work; Android TV/phone show read-only tabs and desktop UI controls aren't wired up yet. |

## For Developers

Want to build from source, run the test catalog, preview the UI in a browser, or run the test suite? Start with **[docs/BUILDING.md](docs/BUILDING.md)**.

## Documentation

| Guide | What's inside |
|---|---|
| [Building](docs/BUILDING.md) | Build & run by OS, test provider, browser mode, project layout, tests, and signing |
| [Nimbus OS](docs/NIMBUS-OS.md) | Turning a spare laptop or mini-PC into a living-room streaming box |
| [Playback](docs/PLAYBACK.md) | Video engines, torrents, ring buffer, auto-switching, refresh-rate matching, and sleep inhibition |
| [Security](docs/SECURITY.md) | Home-network blocking, stream proxy, secrets storage, Jellyfin, Connect, and Vault |
| [Account sync](docs/SYNC.md) | Running your own optional sync server with profiles, Vault, and collections |
| [Provider protocol](docs/PROVIDER_PROTOCOL.md) | Stremio add-ons, Nimbus provider API v1, and native Jellyfin |
| [Architecture](docs/ARCHITECTURE.md) | How the shared Rust core, desktop app, Android app, and sync server fit together |
| [Database](docs/DATABASE.md) | Local SQLite and sync PostgreSQL schemas |
| [Operations](docs/OPERATIONS.md) | Data locations, upgrades, backups, uninstalling, and release checklist |
| [Readiness](docs/READINESS.md) & [Roadmap](docs/ROADMAP.md) | Honest test status, open gaps, and what's next |
| [Contributing](CONTRIBUTING.md) & [Changelog](CHANGELOG.md) | How to help and what changed in each version |

## License

Nimbus is free software under the [GNU General Public License, version 3 or later](LICENSE). Copyright (c) 2026 nrpe.

Nimbus loads `libmpv` at runtime (not committed in this repo). Windows installers, portable zips, the Flatpak, and the macOS `.dmg` bundle compatible GPL builds of `libmpv`; see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and each release's `THIRD_PARTY_LICENSES.md` for full notices and source locations.
