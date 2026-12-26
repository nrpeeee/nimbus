# Roadmap

What's done, what's partly done, and what's next. It's meant to be honest: **done** means built and tested, **partial** says what's missing, and **deferred** says why. For how well each platform has actually been tried, see [READINESS.md](READINESS.md). Items marked *(unverified on hardware)* have tests but haven't run on a real device.

Last reviewed Dec 26, 2026. Version 0.5.0 is the latest release. Releases have Windows and Linux packages for x64 and ARM64, an unsigned macOS Apple Silicon `.dmg`, an x64 Flatpak, a signed Android APK, and signed Debian 13 A/B Nimbus OS disk images (`.img.xz`) + RAUC update bundles (`.raucb`) built and attached by CI. The Windows desktop app has been used end to end. Linux desktop packages (`.deb`, `.rpm`, Arch `PKGBUILD`, and `.flatpak`) have been tested and confirmed working on Debian, CentOS, Arch, and Manjaro. Android TV has run on two real TVs. The ARM64 desktop and macOS builds are experimental: nobody has run them.

## Done

| Item | Where |
|---|---|
| Source ranking with reasons | `crates/stream-resolver` weighs resolution, language, codec, HDR or SDR, audio format (Atmos, surround or stereo, *new*), bitrate, how well a file fits your connection, and codecs that struggled on this device. The reasons show under "Why this order", and a manual choice sticks. |
| Automatic fallback and recovery | `playback.rs` switches to another source when one fails to start in time, stalls three times in 45 seconds, or has the wrong audio language. It keeps your position, switches at most twice, and quietly retries the same source once after a drop. |
| Playback stats overlay | Press **I** while playing: decoder, codec, size, frame rate, bitrate, HDR, dropped frames, network and buffer. |
| Diagnostics and bug reports | `diagnostics.rs` keeps a rotating log and crash reports, and builds a redacted report with a "what happened" box and a preview before you save or copy it. |
| Local-first storage and sync | `local-store` and `sync-*`: an offline queue, per-field merging, tombstones, device revocation. See [SYNC.md](SYNC.md). |
| Buffering and timeouts | Settings → Advanced playback: cache size, wait after running dry, network timeout. |
| Advanced audio | Output device, stereo downmix, volume leveling, audio delay. *(Leveling checked by ear; delay not individually confirmed.)* |
| Subtitles | SRT, ASS, SSA, VTT and MicroDVD through libmpv; your own files with encoding conversion; font, color, size, height, outline, shadow and background; delay, optionally remembered per language. |
| History controls | Mark watched or unwatched, remove from history, hide from Continue Watching. All of it syncs. |
| Extension management | Enable or disable, priority order, refresh as a health check, per-extension timings, failures and last error, backup and restore, and a label for how each one is reached: local network, encrypted or not encrypted *(new)*. Nimbus can't know who runs an extension, so the label doesn't claim to. On desktop, TV and phone. |
| Profiles | A picker at launch and in the sidebar, separate saved titles, history and settings per profile, an optional PIN (salted, hashed and rate-limited), colors, rename, delete, and an "ask at launch" switch. Every profile syncs, but PINs stay on the device. Older servers and apps keep working with the main profile only. Android TV has a picker, a drawer entry and a Settings panel. *(Desktop verified in the app; the TV profile panels haven't been used on a TV.)* |
| Extension safety | Extensions are remote HTTP servers, not code that runs locally. The protections are the network policy (private and cloud addresses blocked), validated and size-limited responses, and a header allowlist. See [SECURITY.md](SECURITY.md). |
| Linux packages | The `.deb` declares `libmpv2` (Ubuntu 22.04 and Mint 21 only have `libmpv1`, which Nimbus refuses, so those need the Flatpak). Release builds run in an Ubuntu 22.04 container to keep the glibc requirement low. The `.rpm` covers Fedora, CentOS/RHEL and openSUSE, `packaging/arch/PKGBUILD` covers Arch and Manjaro, and `packaging/flatpak` ships a self-contained Flatpak with its own libmpv 0.42. Verified on real distros (Dec 25, 2026): Debian (`.deb`), CentOS (`.rpm`), Arch and Manjaro (`PKGBUILD`), and `.flatpak` all work. |
| Chromecast | Cast from the desktop player. |
| Windows media controls | Play, pause, Stop, Next, Previous and headphone buttons, all tried on a PC. Previous goes back to the start of what is playing. |
| Search history *(new)* | The last 12 searches per profile, on desktop, TV and phone, with buttons to forget one or all (the TV clears all at once). They stay on the device and never sync. |
| Appearance | Interface size on the desktop, dark, light and system themes on Android, and a high-contrast mode everywhere *(new)*, which also follows the system's own contrast setting. |
| Network changes on Android *(new)* | While offline, recovery waits up to 10 minutes and then carries on with the same source. After a switch from Wi-Fi to mobile data, a stalled video reconnects at once. The core has tests. *(Unverified on hardware.)* |
| Cross-ID search deduplication | Searches installed providers in parallel and merges matching titles across ID systems (`tt...`, `tmdb:...`, `tvdb:...`, `kitsu:...`, opaque), combining missing metadata while preserving remakes and distinct works. |
| Preloading and prefetching | "Up next" prepares the following episode, and background prefetching warms metadata and artwork for Continue Watching, leading Home rows, and opened titles within bounded cache limits. |
| Kiosk / Appliance Mode & Nimbus OS | `NIMBUS_KIOSK=1` enables borderless fullscreen appliance mode with a top-corner Wi-Fi/battery badge, hidden window controls, in-app **Settings → System** controls (Wi-Fi via `nmcli`, Bluetooth via `bluetoothctl`, brightness, PipeWire/PulseAudio volume & sink picker, power buttons), and optional caregiver/profile PIN lock. `packaging/nimbus-os/` builds a Debian 13 (`trixie`) read-only A/B hybrid UEFI + Legacy BIOS disk image (`.img.xz`) and signed RAUC update bundle (`.raucb`) with `cage`, `zram-tools`, broad laptop firmware/VA-API support, `logo.png` Plymouth splash, internal disk installer, automated GRUB boot-counting fallback, and quiet daily `nimbus-rauc-update` updates. Signed CI builds are attached to releases (`nimbus-os-release.yml`, called from `release.yml`). *(Full A/B install, upgrade, and failed-slot rollback verified in QEMU on both UEFI and Legacy BIOS; unverified on real laptop hardware.)* |
| Swarm- & debrid-cache-aware stream ranking *(0.5.0)* | Parses seeder counts and debrid cache indicators (`[RD+]`, `[TB+]`, ⚡ vs. uncached placeholders), checks free disk space before selecting torrents, and runs unified HTTP + torrent mid-stream auto-failover. |
| Zero-knowledge extension vault *(0.5.0)* | Client-side PBKDF2 + AES-256-GCM encrypted extension backup/restore over self-hosted sync (keeping per-device LAN approvals local). |
| Nimbus Connect *(0.5.0)* | Zero-trust playback handoff (by ID, never raw URLs) and companion remote control over offline LAN mDNS + pinned Ed25519 mTLS, with ephemeral Sync presence fallback and PIN-gated receiver enforcement. |
| Home-theater A/V chain *(0.5.0)* | HDMI/S/PDIF bitstream passthrough (AC-3, E-AC-3, DTS, DTS-HD, TrueHD), sink-aware audio stream ranking, and opt-in display refresh-rate matching on **Windows desktop** and **Android** (toggle hidden on Linux and macOS). |
| Native Jellyfin provider *(0.5.0)* | `nimbus-jellyfin-adapter` connects directly to self-hosted Jellyfin servers over `SafeHttpClient` with header-based auth (`Authorization: MediaBrowser ...`), per-install `DeviceId`, OS Keychain / Android Keystore token storage, same-origin subtitle auth, LAN approval enforcement, cross-ID stream merging, and local direct-play ranking boosts. |
| Bounded torrent ring storage & loopback HLS proxy *(0.5.0)* | Sliding-window ring-buffer torrent storage for low-flash Android TVs and a DNS-pinned capability-token loopback HTTP/HLS `.m3u8` policy proxy. |
| Container chapters, offline Skip Intro & TV Live Channels *(0.5.0)* | Embedded container chapter markers and zero-cloud Skip Intro/Credits pills on Desktop and Android TV, plus Android TV Live Channels with Now/Next EPG and D-pad zapping. |

## Partly done

| Item | What's missing |
|---|---|
| Device compatibility | Nimbus learns from how playback actually went (now bridged across UniFFI to Android TV as well) and avoids fragile up-front codec probing. It reads display HDR state on Windows and queries HDMI/audio-sink capabilities for bitstream passthrough and ranking. |
| Collections & star ratings | Backend storage and sync (`collections`, `collection_items`, `ratings`) are complete on SQLite and PostgreSQL. UI wiring is partial: Android TV and phone display read-only tabs, and desktop `userLists.ts` is not yet wired into any screen (create/add/remove/rate controls remain open). |
| Advanced playback settings | Decoder, renderer, graphics API, tone mapping, deinterlacing, picture quality, bitstream passthrough, and opt-in display refresh-rate matching (Windows + Android only; hidden on Linux and macOS) are built. *(Refresh-rate matching and passthrough need broader real-AVR/TV testing.)* |
| Watch history | "Count as watched at" (70 to 100 percent, synced) works in the UI, and so does the button to correct where a title was left. Trailers can't play, since YouTube sources aren't supported. |
| VobSub subtitles | `.idx` and `.sub` pairs (up to 32 MB for the `.sub`) work on desktop, Android and Android TV via libmpv, with automated tests. Experimental: used on Windows and reported working, not formally rechecked for 0.4.3 or verified on Android hardware, and picture subtitles ignore font and color settings. |
| Accessibility | The desktop pages, video player controls, and all modal dialogs are checked with automated tests (Dec 24, 2026): every control has an accessible name, modal dialogs trap and restore focus with keyboard navigation, text has at least 4.5:1 contrast (7:1 in high contrast), and there's one main heading per page. The phone player's symbol buttons and seek bar also speak. Still open: a manual pass over the apps with a real screen reader. |
| Android TV parity | Subtitle style, audio, buffering, playback stats (Info key), codec, HDR, audio-format and bitrate preferences, live settings, subtitle delay per language, extension backup, refresh *(new)*, "See all" on every Home row *(new)*, VobSub/local subtitle loading, and a diagnostic report are built. The TV keeps its smaller cache on purpose. The new screens are covered by screenshot tests and haven't been used on a TV. |
| Android phone | Tried on the emulator and one real phone. Background audio with lock-screen and notification controls is built *(new, off by default, Settings → Background audio)*, headset buttons work through a media session, and the Discover screen (with "See all" rows), extension backup & restore, and VobSub/local subtitle loading are all built and tested. *(New screens unverified on a real phone.)* |
| Flatpak | `packaging/flatpak` wraps the `.deb` with its own libmpv 0.42. CI builds and smoke-tests it for releases, and it has been tested and confirmed working across Linux distributions (Debian, CentOS, Arch, Manjaro) and WSL2. Still open: an ARM64 Flatpak build. |
| ARM64 desktop builds | Experimental. CI builds and checks Windows ARM64 and Linux ARM64, but nobody has run them and there's no ARM machine to try them on. Reports are welcome. |
| macOS Apple Silicon (`.dmg`) | Experimental. CI builds an unsigned standalone `aarch64-apple-darwin` `.dmg` with bundled `libmpv.2.dylib`, verifies zero `/opt/homebrew` or `/usr/local` references via `otool -L`, smoke-tests startup, and attaches it to releases. Still open: testing on a real Mac, Apple Developer signing & notarization, and in-window video embedding. |
| Linux desktop | Tested on Debian (`.deb`), CentOS (`.rpm`), Arch and Manjaro (`PKGBUILD`), and `.flatpak`, plus Ubuntu (WSL2) and a tester report. Still open: AppImage on a real machine, and broader Wayland/HiDPI/GPU matrix coverage. |

## Next, in order

1. **Remaining Linux & Nimbus OS hardware checks.** Native packages (`.deb`, `.rpm`, `PKGBUILD`) and `.flatpak` are confirmed working on Debian, CentOS, Arch, and Manjaro. Still worth trying: `.AppImage` on a real machine, specific Wayland/HiDPI/GPU combinations (`NIMBUS_SEPARATE_PLAYER_WINDOW=1` is the escape hatch), and flashing Nimbus OS `.img.xz` onto a real laptop/HTPC.
2. **Android on real devices.** The 0.4.3 APK passed on one phone. Still worth trying: more phones, a tablet and TalkBack, and the 0.5.0 release APK on a TV (Live Channels, Nimbus Connect, passthrough, "See all", refresh, recent searches and profile screens).
3. **Recheck VobSub and Dolby Vision profile 5** with known files. Both are reported working and stay experimental until then.
4. **A screen-reader pass** over the desktop app and the phone app before a public release.

## Deferred or not planned

- **Downloads and an offline library.** They don't fit a streaming-first design, most sources can't be downloaded, and there's a legal side to it. We'll revisit it only for a specific need.
- **Merging and correcting metadata.** It needs a second metadata source that Nimbus doesn't have.
- **Plugin sandboxing.** It's only needed if scripted local plugins are ever added.
- **Bundling libmpv in the AppImage.** Shipping the `.so` without its FFmpeg and library closure would break on other machines, so the AppImage expects a system libmpv, or `NIMBUS_LIBMPV` pointing at one.
- **Linux embedding through `--wid`.** It was tried and dropped in favor of the render API.
- **Watch parties, shared lists, voice search, ambient mode, cloud-crowdsourced intro timestamps, bookmarks, and picture-in-picture on desktop.** They're low value for this app (offline container-chapter Skip Intro/Credits is implemented instead), and picture-in-picture is awkward with mpv embedded in the window.

## Before a public release

- Check the license of the libmpv build we ship (the LGPL and GPL variants differ). See [BUILDING.md](BUILDING.md).
- Torrent streaming shows other peers your IP address. This is documented in Settings.
- Extensions are outside Nimbus's control: what a user installs, and what those extensions point at, is up to them.
- On Linux, `.deb`, `.rpm`, `PKGBUILD`, and `.flatpak` are verified on real distros (Debian, CentOS, Arch, Manjaro); still verify `.AppImage` on a real machine and keep its system `libmpv` requirement documented.
