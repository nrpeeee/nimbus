# Changelog

Notable changes per release. Dates are when the tag was created. Versions follow [Semantic Versioning](https://semver.org/); while Nimbus is 0.x, any release may change behavior.

## 0.7.1 (Dec 31, 2026)

- **Close to tray (desktop):** Closing the window now keeps Nimbus in the system tray, and stops playback on this computer. A cast keeps playing on the TV. Quit from the tray menu. A video sent from another device brings the window back and opens the player. Where there is no tray (kiosk mode, the Flatpak, some Linux desktops), closing quits as before.

## 0.7.0 (Dec 27, 2026)

- **Jellyfin:** Catalogs, details pages and episode playback now ask your server for much less data. These changes were tested with a mock server only, not a real Jellyfin server.
- **Smoother next episode on Windows:** With frame-rate matching on in fullscreen, the display now keeps its matched refresh rate from one episode to the next, instead of switching back and matching again. If the next video needs a different rate, it changes only once.
- **VPN watcher for torrents (desktop):** With torrents bound to your VPN adapter, Nimbus now watches the adapter while the torrent engine runs. If the VPN drops, torrents and playback stop right away. When the same adapter is back, playback resumes where it was. Nimbus never switches to another adapter.
- **Torrent VPN setting (desktop):** Adapter binding can no longer be on without an adapter, which let torrents use your normal connection. If yours was saved that way, torrents are blocked until you choose an adapter or turn binding off in Settings → Torrents.
- **Clearer Settings (desktop):** Settings is now split into General, Profiles, Playback, Quality, Audio, Subtitles, Torrents, Devices & sync, Advanced and About.
- **Profiles are kept:** If the list of profiles can't be read at startup, Nimbus now says so and leaves it alone, instead of replacing it with only the main profile.
- **Next episode on Android:** After you finish an episode, the title page and the phone's Home banner now offer the next one instead of the first. Unit tested only, not tested on a real device.
- **Nimbus Connect with a VPN on:** Your other devices can now find this one on your home network while a VPN is connected.
- **Extensions that can't load:** They now stay in the list with the reason, and you can allow their address, try again, reconnect (Jellyfin) or remove them. Before, they disappeared until a restart. Allowing an address again brings its extension back right away.
- **Sending a video to another device:** Nimbus now waits until the video plays there and then pauses it here, instead of saying "Device didn't answer in time" while both kept playing. If the other device can't play it, you see why and yours plays on. Works with 0.6.4 on the other device, but update both for the best result. Tested between separate copies on one PC, including with 0.6.4, but not on two real devices.
- **When Nimbus can't open its database (desktop):** a window now says why and where your data is, instead of nothing opening at all. If the database is damaged or from a newer version, you can choose to set it aside and start fresh. The old one is renamed, never deleted.
- **Jellyfin sign-in:** if the server's address isn't encrypted (http://) and isn't on your home network, Nimbus now warns you and asks before it sends your password or API key, on desktop, TV and phone.
- **Next episode:** Nimbus no longer offers an episode that isn't out yet, and after the last special it no longer jumps to season 1, episode 1. Your next regular episode is suggested instead.
- **Settings (desktop):** if your settings can't be read, the page now says why and has a Try again button, instead of loading forever.
- **Faster and lighter:** Less repeated work for the catalog, artwork, sync, Nimbus Connect and download stats, and slow database, keyring and PIN work no longer holds up other tasks.
- **PIN limits:** A wrong-PIN try is now counted before the PIN is checked, so guesses sent at the same moment can't get past the limit.
- **Settings lock:** The kiosk Settings lock now stays on when the list of profiles can't be read.
- **Casting:** Ending a cast now also closes the local connections and stream proxy it opened.
- **Torrent playback:** Fixed a rare race that could give the player the wrong part of a video.
- **Security update (desktop):** Updated react-router, which had known security advisories.

## 0.6.4 (Dec 27, 2026)

- **Update every device, then pair again:** Pairing changed, so update all of your devices to 0.6.4 and then pair them again.
- **Vault passphrase:** A new vault passphrase needs at least 12 characters.
- **Android:** New Android pairing and vault changes are built and unit tested, but not tested on a real device.

## 0.6.3 (Dec 27, 2026)

### Added
- **Startup update popup:** Automatically checks for updates on desktop launch and displays a Nimbus-styled popup with **Install** and **Later** buttons without interrupting active video playback.
- **Linux `.deb` and `.rpm` self-updates:** Enabled in-app self-updates for `.deb` and `.rpm` packages (alongside AppImage and Windows installers), while Arch and Flatpak installs display an update notice without an Install button.

### Changed
- **In-app release notes:** Releases now populate updater `latest.json` notes with a concise user-facing summary from `CHANGELOG.md`, and the update popup hides generic GitHub release boilerplate.

## 0.6.2 (Dec 27, 2026)

### Added
- **Custom dark `<CustomSelect>` dropdowns:** Added custom dark `<CustomSelect>` dropdowns across Settings and Discover.

### Changed
- **Desktop navigation & chrome:** Removed the top header search bar, reorganized `NavRail` with larger icons (Search up top, Extensions above Settings), and removed the Hero carousel pill.
- **Discover grid & filters:** Switched Discover to a flush 5-column grid with an always-available Genre/Time-window filter bar.

## 0.6.1 (Dec 26, 2026)

### Added
- **Windows torrent VPN adapter binding & automatic reconnect recovery:** Added kernel-level Windows socket interface pinning (`IP_UNICAST_IF` / `IPV6_UNICAST_IF`) in `librqbit`, a **Settings → Playback** network adapter picker with fail-closed behavior and `NIMBUS_TORRENT_BIND` override support, and automatic `TorrentEngine` restart (or fail-closed shutdown) when a bound VPN adapter changes `if_index`/IP or disconnects.
- **One-click `stremio://` deep-link installation:** Registered the `stremio://` URL scheme in Nimbus Desktop with an in-app confirmation modal for reviewing and installing add-ons from external links.

### Fixed
- **Stremio manifest URL preservation:** Preserved special symbols, encoded path segments, and query parameters in Stremio add-on manifest URLs during normalization and requests.

## 0.6.0 (Dec 26, 2026)

### Security
- **SSRF, proxy & TLS hardening:** `StreamProxy` now sniffs `#EXTM3U` and `<MPD` magic bytes (including XML prologs), fails closed (`403`) on unproxied DASH manifests, rewrites `#EXT-X-PREFETCH:` tags, forwards `HEAD` as upstream `HEAD`, disables gzip on the stream client, and propagates `getrandom` errors for capability tokens.
- **Casting & Media3 subtitles:** Chromecast FFmpeg remux inputs now route through `StreamProxy` with CRLF/control-char header rejection and clean `MediaBridge` shutdown on exit. Media3 external subtitles are proxied through `StreamProxy` and enforce loopback-only URLs.
- **Desktop & Android secrets / Jellyfin:** Jellyfin auth moved from `?api_key=` query strings to `Authorization: MediaBrowser ...` headers with per-install `DeviceId`, strict same-origin subtitle auth, and `StreamsView::sanitized_for_client()` header/URL stripping across IPC. Desktop fallback secrets now use AES-256-GCM + machine-bound HKDF-SHA256 (`0700`/`0600`) with transparent migration; `KeystoreSecrets` avoids regenerating the shared alias when other secrets exist and commits deletions immediately.
- **mpv, OIDC & torrents:** Enforced `tls-verify=yes` and dropped `httpproxy` from `protocol_whitelist` across desktop and Android. `SyncClient::discover()` enforces `matches_idp_origin` and blocks HTTPS → HTTP downgrades on OAuth endpoints. `librqbit` v9 loads a non-public IPv4/IPv6 peer blocklist (`file://`) with LSD disabled and passes magnet trackers via `&tr=`.
- **Nimbus OS hardening:** Locked `nimbus` password (`passwd -l`), removed `sudo` group membership, restricted passwordless autologin to `tty1` via PAM, scoped Polkit rules (`50-nimbus-kiosk.rules`) and read-only RAUC D-Bus access (`50-nimbus-rauc-readonly.conf`), and enforced kiosk Settings/Extensions PIN locks in the backend.

### Fixed
- **Playback, ring buffer & display refresh:** Hardened torrent ring-buffer piece pinning, `play_direct`/artwork handling, `libmpv` FFI lifecycle, and Windows display refresh-rate restoration. Unified HTTP/torrent auto-switch deadline (`network_timeout_secs + 10`, 40 s default) and added cross-platform sleep/display-idle inhibition during playback (`login1` D-Bus / `SetThreadExecutionState` / `IOPMAssertionCreateWithName`).
- **Kiosk & Android TV stability:** Fixed kiosk fullscreen/PIN locking, migrated spatial navigation, added **Settings → System** in-app RAUC update UI (`OsUpdateCard`), skipped kiosk status polling when unsupported or during playback, fixed `PlaybackService` foreground-start crash when `MediaControls` is null, decoupled `MpvNativePlayer.detachSurface()` from blocking native destroy, and synchronized `FrameRateMatcher` across threads.
- **Nimbus OS A/B reliability:** Hardened `nimbus-boot-health` with `/proc/<pid>/stat` start-time checks and `TimeoutStartSec=210s`, added staged-version deduplication to `nimbus-rauc-update`, and randomized disk/partition/filesystem UUIDs in `install-nimbus-os` so live USBs never collide with internal SSDs.
- **Pre-v0.5.1 release & UI polish:** Ordered `nimbus-os` before `publish` flips `draft=false` (passing the `linux-x64-deb` artifact directly), removed unused `.deb.sig` / `release-signing.pub` / deleted branch trigger remnants, made Android release signing fail closed without keystore credentials (`-Pnimbus.allowDebugReleaseSigning=true` reserved strictly for `rust-ci.yml`), removed hardcoded `roborazzi.test.record = true`, gated the dev-only `cargo run -p nimbus-test-fixtures` onboarding card behind `import.meta.env.DEV`, and aligned app/package descriptions.

### Changed
- **Documentation overhaul:** Rewrote `README.md` for everyday users first with exact per-device install guides and honest feature status, restructured `docs/BUILDING.md` with a developer Quick Start, updated `CONTRIBUTING.md`, and aligned technical docs (`SECURITY`, `PLAYBACK`, `NIMBUS-OS`, `ARCHITECTURE`, `DATABASE`, `OPERATIONS`, `PROVIDER_PROTOCOL`, `SYNC`, `READINESS`, `ROADMAP`) with `main`.

## 0.5.0 (Dec 25, 2026)

- **Stream ranking & torrent recovery:** Added seeder and debrid-cache ([RD+], [TB+], uncached) scoring, pre-flight disk space filtering, fast-fail startup timeouts, and unified HTTP/Torrent mid-stream auto-failover.
- **Android TV playback parity:** Bridged non-blocking PlaybackStats across UniFFI for codec drop-rate learning, added silent-audio-track failover, mid-playback stream switching, and device-local Torrent/Compatibility settings.
- **Zero-knowledge extension vault & synced collections:** Added client-side PBKDF2 + AES-256-GCM extension vault sync (preserving per-device LAN approvals) and typed synced Collections and ratings across Desktop and Android TV.
- **Nimbus Connect:** Added offline LAN mDNS + pinned Ed25519 mTLS and ephemeral Sync presence for zero-URL cross-device playback handoff, PIN-gated receiver enforcement, and companion remote control.
- **Home-theater A/V chain:** Added HDMI/S/PDIF bitstream passthrough, HDMI sink-aware audio ranking, and display frame-rate matching on Desktop and Android TV.
- **Native Jellyfin provider:** Added `nimbus-jellyfin-adapter` with OS Keychain/Keystore token storage, LAN approval enforcement, cross-ID stream lookup, and personal-server ranking boost.
- **Bounded torrent ring storage & loopback HLS proxy:** Added sliding-window ring-buffer storage for low-flash TVs and a DNS-pinned loopback HTTP/HLS .m3u8 policy proxy.
- **Chapters, offline Skip Intro & TV Live Channels:** Added container chapter parsing and Skip Intro/Credits pills on Desktop and Android TV, plus Android TV Live Channels with Now/Next EPG and channel zapping.
- **Nimbus OS:** Migrated to Debian 13 (`trixie`) read-only A/B images (`.img.xz`) with signed RAUC update bundles (`.raucb`), hybrid UEFI + Legacy BIOS GRUB fallback, `logo.png` Plymouth boot splash, and automated signed release uploads (`nimbus-os-release.yml`).


## 0.4.6 (Dec 24, 2026)

### Fixed
- **In-app updater (`latest.json`):** fixed Tauri release publishing (`uploadUpdaterJson`, `uploadUpdaterSignatures`, `updaterJsonPreferNsis`) and added CI verification so `latest.json` always contains signed `windows-x86_64` and `linux-x86_64` updater entries.
- **Nimbus OS boot & autologin:** fixed PAM `Authentication failure` on Debian 12 TTY1 autologin while keeping password authentication on TTY2+ (`nimbus` / `nimbus`), prevented `live-config` from overriding `getty@tty1` (`zz-nimbus-autologin.conf`, `live-config.username=nimbus live-config.noroot`, and `/lib/live/config/9990-nimbus-autologin`), restricted `.bash_profile` kiosk auto-launch to `/dev/tty1`, and added `WEBKIT_DISABLE_COMPOSITING_MODE=1` when falling back to software rendering (`WLR_RENDERER=pixman`) on QEMU and legacy GPUs. Verified live boot and internal disk installation in QEMU.
- **Nimbus OS ISO builder (`build-iso.sh`):** download release `.deb` before resolving ISO version/GRUB labels, guard root `EXIT` cleanup against active bind mounts (`findmnt` + `--one-file-system`), and clear stale `.deb` / `.iso` artifacts when reusing `--work-dir`.

### Security
- **Signed Nimbus OS updates:** release CI now signs the Linux x64 `.deb` with the project's minisign key (`.deb.sig`), and `nimbus-os-update` requires and verifies the minisign signature against `/etc/nimbus-os/release-signing.pub` before running `dpkg -i`.

## 0.4.5 (Dec 24, 2026)

### Added
- macOS Apple Silicon (`.dmg`): automated unsigned `aarch64.dmg` builds with self-contained `libmpv.2.dylib` and transitive libraries verified standalone via `otool -L` and smoke-tested in CI.
- Kiosk / Appliance Mode (`NIMBUS_KIOSK=1`) in Nimbus Desktop: fullscreen appliance mode hiding window controls, high-contrast top-corner Wi-Fi and laptop battery status badge (`/sys/class/power_supply/BAT*`), in-app **Settings → System** controls for Wi-Fi (`nmcli`), Bluetooth (`bluetoothctl`), display brightness (`brightnessctl` / `/sys/class/backlight/*`), audio output/volume (`wpctl` / `pactl`), power controls (`systemctl`), and optional caregiver/profile Settings PIN lock protecting Extensions and System settings.
- Nimbus OS (`packaging/nimbus-os/`): reproducible Debian 12 (*bookworm*) bootable x86_64 kiosk `.iso` builder with broad 2008–2026 laptop hardware support (`i965-va-driver`, `intel-media-va-driver`, `mesa-va-drivers`, `firmware-amd-graphics`, Intel/Realtek/Broadcom/Atheros Wi-Fi firmware, `zram-tools`), passwordless TTY1 `cage` kiosk session with restart loop, dark Plymouth boot splash, lid-close/idle suspend, interactive internal SSD/HDD installer (`install-nimbus-os`), quiet daily updater timer (`nimbus-os-update`), CI validation, and `docs/NIMBUS-OS.md`.

### Changed
- CI stability: cached Robolectric Maven dependencies (`~/.m2/repository`) with transient download retries and pinned macOS CI/release runners to `macos-15`.

## 0.4.4 (Dec 24, 2026)

### Added
- Android phone: new Discover screen with media type, catalog, and genre filters plus "See all" catalog rows.
- Android phone: extension backup & restore screen with clipboard copy/paste and share sheet support.
- Android & Android TV playback: VobSub (`.idx`/`.sub` pairs up to 32 MB) and local subtitle file loading.
- Search: cross-ID search result deduplication and metadata merging across IMDb, TMDb, TVDb, and Kitsu.
- Performance: bounded background metadata and artwork prefetching with an `ArtworkStore` 32 MiB LRU cache.
- CI & packaging: automated signed Android APK and x64 Flatpak builds attached directly to releases.

### Fixed
- Desktop accessibility: nested focus traps, keyboard navigation, screen-reader labels, and 4.5:1 / 7:1 WCAG contrast fixes across the video player and modal dialogs.

## 0.4.3 (Dec 24, 2026)

### Added
- Audio format preference (Any, Atmos, Surround, Stereo) for ranking sources. Labels such as `DDP5.1` and `AAC2.0` are now understood.
- Recent searches, per profile, on desktop, TV and phone. They stay on the device.
- High-contrast mode, which also follows the system's contrast setting.
- Extensions show how they are reached: local network, encrypted or not encrypted.
- Android TV: "See all" at the end of each Home row, and Refresh for extensions.
- Android phone: background audio with notification and lock-screen controls (off by default), extension health and Refresh.
- Android: headset and remote media buttons work through a media session. A video waits while the device is offline and reconnects when the network changes.
- The Android app (phone and TV) and an x64 Flatpak are on the release page. The Flatpak has its own libmpv, for distributions whose libmpv is too old.

### Fixed
- Linux: the window stayed black on X11 without a usable graphics card (virtual machines, WSL).
- Playback works with a libmpv built without Lua.
- Android phone: symbol buttons and the seek bar have names for screen readers.
- Android TV: the extension buttons sit below the name, so a long name isn't squeezed.
- The Android screenshot and binding tests, and `scripts/verify-apk.sh`, run on Windows.

## 0.4.2 (Dec 22, 2026)

### Changed
- Home and Details show up without waiting for slow extensions.
- "Up next" and the Home layout come from the shared core, so desktop, TV and phone behave the same. The phone has an "Up next" card with Cancel.
- Subtitles load in the background, and never get the video's login.
- Android: less work on the UI thread, cheaper posters, smaller release builds, and working playback statistics.

### Fixed
- Casting: controls, the next episode, position, volume and watch progress follow the TV; ended and dead sessions are noticed; HLS sources that need headers play.
- Playback: Stop always leaves nothing playing, a new choice interrupts a source that is still starting, and automatic retries don't override your choice.
- Sync: many fixes around signing in and out, wrong clocks, multi-line titles and settings from newer versions. The identity provider is pinned after sign-in, and playback no longer triggers a full sync every few seconds.
- Torrents: one that doesn't fit on the disk is refused.
- Discord: private poster links aren't sent.
- Android: a phone search crash, and errors shown for cancelled work.

## 0.4.1 (Dec 21, 2026)

### Changed
- Redesigned desktop and Android TV interface: graphite surfaces with an amber accent. The desktop app has a slim icon rail and a top bar with search (Ctrl+K), and titles open in a dialog.
- Windows: the app draws its own window buttons in place of the system title bar.
- New icons and installer art: a flat amber cloud.
- "Add-ons" are now called "Extensions" in the app and docs. Stremio add-ons keep their name.
- Updated `serde_json` to 1.0.157, fixing three security advisories.
- Docs: new screenshots.
- CI: the Linux package step retries on other mirrors, and re-running a release replaces the portable zips.

## 0.4.0 (Nov 29, 2026)

### Added
- Discord Rich Presence: an optional "Watching Nimbus" status with the poster, title and a progress bar while something plays. On by default; switch it off under Settings → Playback → Discord Rich Presence. The setting syncs with your account.
- Chromecast casting from the desktop player, with a cast button in the player controls.
- Android: add-on backup and restore.
- Library: the Continue watching tab has the same hover X as Home, to hide a title from it.
- Linux: video renders inside the app window (mpv's render API into a GTK GL area) with the Nimbus controls on top. Tested only with software GL in a sandbox; set `NIMBUS_SEPARATE_PLAYER_WINDOW=1` to get the old separate mpv window back.

### Changed
- A broad hardening pass: playback (volume and mute now carry across titles, player events stay in order, position handling is overflow-safe), profiles and PINs, sync (settings that stay on one device are never overwritten by the account), the local library (favorites, history and Continue Watching edge cases), add-on parsing, subtitles, updates, and Android focus and list handling.
- README: install section, a clearer verified-versus-built status table, refreshed screenshots.
- Security and correctness pass over the provider API, network policy, Stremio add-on parsing, stream ranking, sync client and protocol, and torrent streaming. Highlights: stricter URL, header and redirect checks; add-on catalogs, stream hashes and tracker lists are validated before use; the sync sign-in page for a device code must be on the identity provider's own domain; opening the same torrent as hex and as base32 no longer deletes the one that is playing; range requests and Host headers are parsed more strictly.
- The test provider rejects unknown catalogs and mismatched video ids, and exits with a clear error on a bad command-line value instead of ignoring it. `--public-ip` now accepts IPv6.
- Progress hints ("can take up to 40 seconds") and other status messages now use the same toast as every other message, with a warning style and a more readable background, instead of printing inside pages and menus.
- Docs: a root `SECURITY.md`, a pull request template, a note on regenerating the Kotlin bindings, and test screenshots that use the built-in test provider.
- CI: the Android job caches Gradle downloads.
- The cargo-about license template and config moved to `scripts/about/`.

## 0.3.2 (Nov 26, 2026)

### Changed
- Playback: one start-up at a time (the newest request wins, and Stop cancels a start-up); the player only receives headers that survive a cross-origin redirect.
- Sync: revoking a device ends its identity-provider session; reading or deleting an account requires a signed-in device; the server no longer holds a global lock while fetching keys, writes less per request and batches pushes.
- Network policy: torrent trackers are filtered too; 6to4, Teredo and local-use NAT64 addresses are classified by their embedded IPv4 address.
- Secrets fallback file is written atomically and kept private to the user; PIN lockout is counted per profile.
- Blocking work moved off the UI thread, so the window closes without freezing; caches evict least-recently-used entries instead of everything.
- Internal: playback, the mpv crate and the Settings page split into smaller modules; command lists across Tauri, capabilities, dispatch and the Android bridge are now checked against each other.
- Dependencies: rusqlite 0.43; two unfixable audit advisories are explicitly ignored.
- CI: frontend tests and `cargo audit` added; the release job no longer uses a build cache.

## 0.3.1 (Nov 5, 2026)

### Fixed
- Sync: several fixes from an end-to-end run against Docker and Keycloak.

### Changed
- US English spelling throughout; dates and times use en-US with a 12-hour clock.

## 0.3.0 (Nov 5, 2026)

First tagged release: Windows installer and portable zip, Linux `.deb`, `.rpm` and `.AppImage`, built-in updater with signed updates, release notes with a download guide.
