# Roadmap

Status of the working backlog against what is in the repository. Keep this honest: **done** means it is built and tested, **partial** says what is missing, **deferred** says why. Priorities are the backlog's: P0 foundational, P1 high value, P2 useful, P3 later.

Last reviewed: Nov 2, 2026. Items marked *(unverified on hardware)* have tests but haven't been run against a real device. As of this date the Windows desktop has been used end to end (user-reported); Android TV build 24 launched on a Fire TV AFTDCT31, but its add-on and playback path is still open; Linux desktop and the ARM64 builds still need a hardware pass.

## Done

| Item | Where |
|---|---|
| Source ranking with reasons (P0) | `crates/stream-resolver`: resolution, language, codec, HDR/SDR, max bitrate, connection fit, codecs that struggled on this device. Reasons shown under "Why this order"; manual choice stays. |
| Automatic fallback and recovery (P0) | `playback.rs`: switches on failure, no start in the start deadline (connection time-out + 10 s), 3 stalls in 45 s, wrong audio language; keeps position; at most 2 switches; one quiet retry of the same source after a mid-playback drop. |
| Playback diagnostics overlay (P0) | Press **I** while playing: decoder, codec, size, frame rate, bitrates, HDR, dropped frames, network, buffer. |
| Central diagnostics and bug-report export (P0) | `diagnostics.rs`: rotating log, crash reports, redacted report with a "what happened" box and a preview before it is saved or copied (system, GPU, player, add-on health and requests, learned compatibility, logs). |
| Local-first storage and multi-device sync (P0) | `local-store`, `sync-*`: offline outbox, per-field merge, tombstones, device revocation, tests. See SYNC.md. |
| Buffering and timeout settings (P1) | Settings → Advanced playback (cache size, wait after running dry, network timeout). |
| Advanced audio (P1) | Output device, stereo downmix, volume leveling, audio delay. *(leveling checked by ear Nov 1, 2026; delay not individually confirmed)* |
| Subtitles (P1) | SRT, ASS, SSA, VTT, MicroDVD via libmpv; own files with encoding conversion; font, color, size, height, outline, shadow, background; delay, optionally remembered per language. |
| History controls (P1) | Mark watched/unwatched, remove from history, Continue Watching hide; all sync as ordinary progress changes. |
| Addon management and diagnostics (P1/P2) | Enable/disable, priority, refresh as health check, per-add-on timings, failures and last error. |
| Profiles, desktop (P1) | Picker at launch and from the sidebar, separate saved titles / history / Continue Watching / settings per profile, optional PIN (salted, hashed, rate-limited), colors, rename, delete, "ask at launch" switch. Every profile syncs with the account (Nov 27, 2026: profile ids in the sync protocol and server tables, the profile list syncs, PINs stay local, deleting removes it everywhere; older servers and apps keep working with the main profile only); extra profiles use one database file each. Also on Android TV: picker, drawer entry and a Settings panel. *(desktop verified in the app; TV code compiles and its unit tests pass; the basic TV UI ran on a Fire TV on Nov 2, 2026, but the profile panels were not exercised there)* |
| Plugin security (P0) | By design: add-ons are remote HTTP servers, not code run locally. Protections are the network policy (private/cloud addresses blocked), validated and bounded responses and a header allowlist. See SECURITY.md. |
| Linux packaging breadth (P1) | `.deb` declares `libmpv2` (Ubuntu 22.04/Mint 21 only have `libmpv1`, client API 1.x, which Nimbus refuses; those systems need the planned Flatpak); Linux release builds run in an Ubuntu 22.04 container for a glibc 2.35 floor, `.rpm` keeps the soname for Fedora/openSUSE, and `packaging/arch/PKGBUILD` builds the working tree for Arch/Manjaro with GTK, WebKitGTK, libmpv and OpenSSL dependencies, installing `/usr/bin/nimbus`, the icon and a desktop entry. BUILDING.md lists build packages per distribution; the missing-libmpv error names them per distro. *(PKGBUILD not yet run on Arch; see Next.)* |

## Partial

| Item | Missing |
|---|---|
| Intelligent source selection | Audio-format preference (Atmos is parsed, not a preference). |
| Device compatibility (P0) | Learns from how playback actually went; no up-front capability probing (deliberately: advertised support is unreliable). Display HDR is read for the HDR-off warning on Windows (code written Nov 1, 2026, not yet run); no audio-chain detection. |
| Advanced playback settings (P1) | Decoder, renderer, graphics API, tone-mapping, deinterlacing and picture quality are built (Settings → Advanced → Video). Frame-rate matching is not, and can't work while mpv draws inside the app window. |
| Playback session and history (P1) | Built Nov 1, 2026, core tests pass: Settings → Playback → "Count as watched at" (70–100%, synced), and a clock button on Library → History rows to correct where a title was left. Not individually confirmed in the desktop UI. Trailers can't play (YouTube sources unsupported), so excluding them is moot. |
| Unified search (P1) | Searches providers concurrently and de-duplicates by id; no merging across id systems, no search history. |
| Addon management (P1) | Trust labels. Version pinning and dependencies don't apply to remote manifests. Backup and restore is built (order, on/off; warns that links can carry tokens; restores from pasted text, skips installed ones and reports failures by host only) — logic tested, UI not individually confirmed. |
| Subtitles | VobSub `.idx`/`.sub` pairs are built for the desktop (code and tests pass; not yet tried with a real file), up to 32 MB for the `.sub`; not on Android TV, and picture subtitles ignore the font and color settings. "Use subtitles from add-ons" is in Settings → Subtitles (synced; it also skips asking add-ons for them). |
| Smart preloading (P1) | "Up next" prepares the following episode; no background metadata/artwork prefetch beyond the cache. |
| Accessibility (P1) | Labels and keyboard use exist in places; no audit, high-contrast theme or scalable UI. |
| Windows media controls (P1) | `souvlaki` puts Nimbus in the volume flyout with its title; play/pause verified Nov 1, 2026. Next/Previous media keys were written Nov 1, 2026 but not yet tried on the PC; Stop, headphone buttons and play/pause share the same path. |
| Android TV parity | Checked on the NimbusTV64 emulator Nov 2, 2026: Discover with catalog and genre filters, Home row order/hide and the Continue toggle, Library tabs with name/kind/status filters and A–Z sorting, add-on backup/restore, add-on capability and health labels, and the Add-ons URL D-pad escape. Also built: subtitle style, audio (stereo downmix, sound processing), buffering settings, playback stats (Info key), codec/HDR/bitrate preferences and Settings → Diagnostic report (no player section, because the shared core can't read the TV player's stats). Still desktop only: per-row “See all” links, per-language subtitle delay, an add-on refresh action, cache size (the TV keeps its smaller built-in cache on purpose), and live settings (the TV player applies them from the next video). No automated on-device tests. Rechecked the current build on the TCL (Android 12, 1080p override) on Nov 3, 2026: live AIOMetadata Discover catalogs and genre chips, Home editor, Library tabs/filters, backup screen, URL-to-Preview D-pad escape and MediaCodec playback. |
| Android phone | First version (Nov 1, 2026): touch Home, Search, Library, Details, Sources, Add-ons, Settings and a touch player, checked on the emulator. Settings now uses compact Profiles and Sync layouts on narrow screens (checked on the phone emulator Nov 2, 2026). Picture-in-picture works on the phone emulator (checked Nov 2, 2026; playback continued and saved progress advanced from 61.8 s to 71.9 s). Progress saves every 10 s while playing and on pause/stop. Open: no background audio or notification controls, no network-change handling, not run on a real phone or tablet. |
| ARM64 desktop builds | CI builds Windows ARM64 (`aarch64-pc-windows-msvc`, ARM64 libmpv staged by `build.rs`) and Linux ARM64 (deb/rpm/AppImage); neither has run on hardware. Android release APKs already ship `arm64-v8a` and `armeabi-v7a`, also untested on a real device. |
| Linux desktop | Runs, plays and uses NVDEC hardware decoding on Ubuntu under WSL2 (Oct 31, 2026), and builds and starts on Debian 13 WSL. The release `.deb` and `.rpm` were built on Debian 13 (Nov 2, 2026): the deb declares `libmpv2 \| libmpv1`, `libwebkit2gtk-4.1-0` and `libgtk-3-0`, the rpm requires the WebKitGTK/GTK sonames plus `libmpv.so.2`, and the extracted deb binary opens its 1360×860 window. Video now plays inside the window through mpv's render API (Nov 27, 2026, sandbox/software GL only; see item 2 below). The PKGBUILD's prepare()/package() were simulated with a stub, not built by makepkg on Arch; AppImage was not built here, and nothing has been tried on real Debian/Fedora/Arch, GNOME/KDE, AMD/Intel or a real Wayland session. |

## Next (in order)

1. **Linux desktop on real hardware.** Install each format on at least Debian/Ubuntu, Fedora and Arch; try GNOME and KDE, Wayland and X11, AMD and Intel; run `makepkg -si` once; decide the AppImage/libmpv story. Today the evidence is Ubuntu under WSL2 only.
2. **Linux in-app video on real hardware.** Implemented Nov 27, 2026: mpv's render API into a GTK GL area under a transparent webview (`--wid` was tried on Nov 2, 2026 and abandoned). Tested only with software GL under Xvfb and headless Weston. Still to do: a real GPU with VA-API/NVDEC, a real Wayland session, HiDPI and fullscreen, and WSLg. `NIMBUS_SEPARATE_PLAYER_WINDOW=1` is the escape hatch.
3. **ARM64 pass.** Run the Windows ARM64 installer checklist in READINESS.md, install the Linux ARM64 packages on an ARM machine, and try the Android release APK on a real TV/phone.
4. **Desktop additions that are code-only so far:** Next/Previous media keys, the HDR-off warning, VobSub pairs with a real file, add-on backup/restore UI, watched threshold and manual position correction, and Dolby Vision profile 5.
5. **Profiles: finish.** The desktop is built and tested; the Android TV screens compile and the JVM tests pass but have not been exercised on a TV. Syncing extra profiles is done (Nov 27, 2026; covered by server API tests and a two-device end-to-end test).
6. **Accessibility pass** before any public release.
7. **Android TV parity for the remaining desktop features** listed above, and a pass over the TV stats panel/report in the emulator.
8. **Flatpak packaging** (Arch is done).

## Deferred or not planned

- **Downloads and offline library** (P1 in the backlog): conflicts with a streaming-first design; most sources aren't downloadable; legal surface. Revisit only for a specific need.
- **Metadata merging and correction**: needs a second metadata source Nimbus doesn't have.
- **Plugin sandboxing**: only needed if scripted local plugins are ever added.
- **Playback handoff and remote control**: needs presence on the sync server; after TV parity and profiles.
- **Frame-rate matching**: can't work while mpv draws inside the app window (and likewise on Linux now that video is drawn in the window).
- **Bundling libmpv in the AppImage**: shipping the `.so` without its FFmpeg/library closure would break on other machines. The AppImage expects system libmpv, or `NIMBUS_LIBMPV` pointing at one.
- **Linux embedding via `--wid`**: tried and dropped; replaced by the render-API route.
- Watch parties, shared lists, voice search, ambient mode, intro/credit detection, bookmarks, picture-in-picture: low value for this app. Picture-in-picture is also awkward with mpv embedded in the window.

## Before a public release

- License of the libmpv build shipped (LGPL or GPL variants differ); see BUILDING.md.
- Torrent streaming: peers see the user's IP (documented in Settings).
- What the add-ons users install point at is outside the app's control.
- Linux: at least one real-distro install of each package format, and a stated AppImage/libmpv requirement.
