# Release readiness by phase

Assessed 2026-11-03 from the code, CI and docs, plus the manual Android emulator and Fire TV checks noted below; "ready" means the evidence in the repository, not a general hardware guarantee. Keep it honest, like ROADMAP.md.

| Phase | Focus | State |
|---|---|---|
| 1 | Windows desktop stabilization | Closest. Playback, diagnostics, recovery and database upgrade tests done; embedded video verified in the app. |
| 2 | Linux desktop compatibility | Not ready. Embedded video is Windows-only; Linux uses mpv's own window. |
| 3 | Android phone compatibility | First version (2026-11-01). The Android app picks touch screens on anything that isn't a TV (`ui/phone/`): bottom navigation, Home, Search, Library, Details, Sources, Add-ons, Settings and a touch player (tap, double-tap skip, drag seek, audio/subtitle panel). Checked on the emulator (forced with `--ez phone true`); not run on a real phone. |
| 4 | Android TV compatibility | Debug APK builds on Windows with the native core and runs on the Android Studio TV emulator. The current build (24) was reinstalled on the TCL Android 12 TV (armeabi-v7a, 1080p display override): Discover with live AIOMetadata catalogs, the Home editor, Library tabs/filter controls, the backup screen, the add-on URL-to-Preview D-pad escape and MediaCodec playback were checked on 2026-11-03. Home hide/save, Library filtering and backup parsing were checked earlier on NimbusTV64/JVM. No automated on-device focus or playback tests. |
| 5 | Cross-platform regression testing | Partial. `cargo clippy --workspace --all-targets -D warnings` and `cargo test --workspace` pass locally (Windows and Ubuntu/WSL, 2026-10-31); CI never run on GitHub yet; no frontend tests. |
| 6 | Publisher identity | Undefined. Decide what it means (Windows signing name, app identifier, Android package and key). |
| 7 | Release signing and verification | Partial. Updater key and release workflow exist; no Windows code signing or Android release key. |
| 8 | Public distribution | Blocked on the above and on the "Before a public release" list in ROADMAP.md. |

## Windows
- Done: Tauri 2 NSIS packaging, libmpv-2.dll shipped next to the exe, hardware decoding with learned fallback, updater plumbing, database recovery tests.
- Done 2026-10-31 (not yet compiled or run): portable zip (`portable.txt` + `data` folder), install-kind detection for the update button, shared `update_check` in the core.
- Done and user-checked 2026-11-01: installer art redrawn at 3x (no pixelation) with readable finish page; automatic build number (`version.json`, shown in Settings > About); watched threshold, add-on subtitles and the position-correction button were not yet reported on.
- Done and user-checked 2026-11-01: portable zip (own `data` folder, fresh start), installer art, audio filters (louder with levelling on, as designed), Settings > Advanced > Video > "HDR output (experimental)" (HDR10 4K file showed HDR (PQ) with gpu-next; a TV may flash green when the window is minimized with HDR on, which looks like the TV switching modes, not the app), and the Channels line in the stats overlay.
- Done and user-checked 2026-11-01: in-app update end to end against a local server (`scripts/test-updater.ps1`): check, signed download, passive install, relaunch; About then showed the new version. Add-on backup and restore, Dolby Vision renderer choice (code only for the latter).
- Done and user-checked 2026-11-01: Windows media controls (`apps/desktop/src-tauri/src/media_keys.rs`, via `souvlaki`): Nimbus appears in the volume flyout with its title, and pause/play from it works. Media keys, headphone buttons and Stop go through the same path; Next and Previous are not handled yet.
- Written 2026-11-01, not yet run on the PC: Next/Previous media keys (Next starts the next episode via an app event; Previous restarts), "HDR output" warning when Windows HDR is off or the display can't do it (`display_hdr` command, Windows display API), VobSub pairs in "Add subtitle file…".
- Found from a diagnostic report 2026-11-01: a slow provider (PenguPlay) needed ~27 s to open a stream while the start watchdog gave up at a fixed 25 s, so every resume was abandoned two seconds early, re-linked (16 s) and repeated. Fixed in code, not yet tried on the PC: the deadline is now the "give up on a stalled connection" setting + 10 s (40 s by default), and the clock restarts once the stream has opened (`start_deadline`, `Trouble::note_tracks`). Idea not built: remember and prefer the source last watched on Resume.
- Found on the PC 2026-11-01 (build 19 installed, resume not yet seen working): the link check that resolves the real video address (`resolve_playback_url`) had a fixed 20 s limit, and PenguPlay's `/direct/hubcloud/` resolver now takes longer, so Resume failed with "request to … timed out". Fixed in code: the check gets the start allowance (connection time-out setting + 10 s, 40 s by default) for the WHOLE redirect chain, not per hop (`resolve_playback_url_within`), the error reads "<host> took too long to answer", and the page says "Finding a working source…" while it waits. Unit-tested; the provider itself was very slow during testing (a build with a per-hop limit waited over 2.5 minutes).
- Open: Dolby Vision profile 5 (no HDR10 base layer) is untested; the update endpoint (nrpeeee/nimbus) is set but untested until the repository and a first release exist; a wrong-key update was not tried; ARM64 build never run.

### Windows ARM64 checklist (needs an ARM PC; nothing here has run)
Checked without hardware 2026-11-01: `libmpv/aarch64/libmpv-2.dll` is an ARM64 binary and `libmpv/x86_64` an x64 one; `tauri.windows-arm64.conf.json` swaps them; `build.rs` stages the DLL by target CPU; CI builds `aarch64-pc-windows-msvc`.
On an ARM64 PC (Snapdragon X, Surface Pro 11 and similar), with the ARM64 installer:
1. Install, launch, add the test provider, play the 90 s test video (hardware decoding line in the stats overlay should say d3d11va, not Software).
2. Play a real 1080p H.264 and a 4K HEVC source; note dropped frames and CPU use.
3. Portable zip: unzip, run, confirm the `data` folder appears.
4. Settings > About shows the right version and build; the update button works (see `scripts/test-updater.ps1`, which builds x64 only for now).
5. Uninstall from Apps and confirm nothing is left in the install folder.
Build it from an x64 PC with the VS "ARM64/ARM64EC build tools" component, using the command in BUILDING.md.

## Linux
- Done: deb/rpm/AppImage build in CI; Secret Service with a file fallback for secrets. The app starts under WSLg on Ubuntu with both Wayland and X11 The .deb builds, installs and starts on Ubuntu (WSL2, WSLg). Rust tests pass on Linux. Playback works, including NVDEC hardware decoding (RTX 4070 through WSL). Fixed 2026-10-31: libmpv returned null from `mpv_create` because GTK sets a non-C numeric locale; the player now forces `LC_NUMERIC=C` (user-verified).
- Confirmed 2026-10-31: video opens in mpv's own window, with no Nimbus controls over it. Fine for a first Linux release if the release notes say so; embedding would need mpv's render API.
- Verified 2026-11-02 on Debian 13 WSL: the release `.deb` and `.rpm` build; the deb declares `libmpv2 | libmpv1`, `libwebkit2gtk-4.1-0` and `libgtk-3-0`, the rpm requires the WebKitGTK/GTK sonames and `libmpv.so.2`, and the extracted deb binary starts and maps a 1360x860 window. The PKGBUILD's prepare()/package() were simulated with a stub, not run through makepkg on Arch; the AppImage was not built.
- 2026-11-02: `desktop.yml` and `release.yml` now run `scripts/verify-linux-packages.sh` and `scripts/smoke-linux-package.sh` for Linux before uploading artifacts or publishing a release. Both scripts were exercised locally on Debian 13 WSL against the built deb/rpm, including the headless Xvfb branch (with a locally extracted Xvfb); neither workflow has run on GitHub.
- Open: video opens in mpv's own window (no embedded overlay, no on-screen controls); AppImage does not bundle libmpv; not yet tested on real Debian, Pop!_OS, GNOME or KDE desktops, with AMD or Intel graphics, or the AppImage.

## Android phone
- Done: touch UI in `apps/android-tv/app/src/main/java/dev/nimbus/media/tv/ui/phone/` over the same core and players; manifest no longer forces landscape (the TV path and the player still do); player goes landscape and full screen.
- Checked on the emulator: add-on install, Home, Details, playback with libmpv, skip, drag seek, audio/subtitle panel.
- Done 2026-11-02: Settings uses compact Profiles and Sync layouts on narrow screens; checked on the phone emulator (profile actions, PIN editor, add-profile fields, server field and diagnostics).
- Done 2026-11-02: picture-in-picture. Pressing Home during playback entered PiP on the phone emulator; the player stayed alive and saved progress advanced from 61.8 s to 71.9 s. Progress is saved by the core every 10 s while playing and on pause/stop.
- Open: tapping (not dragging) the seek bar didn't seek under `adb input tap`; no background audio or notification controls; no network-change handling; not run on a real phone or tablet.

## Android TV
- Done: Leanback launcher entry and banner; Kotlin compiles (profile code included); unit and screenshot tests pass (9 screenshot, 3 core tests; the core binding test is skipped without a host build of the Rust core).
- Done: native core (cargo-ndk) and the debug APK build on Windows.
- Fixed 2026-11-01: squashed "Add profile" / "Connect" buttons on narrow screens (fields now shrink, labels stay on one line).
- Real hardware 2026-11-02: build 24 installed and launched on an Amazon Fire TV AFTDCT31 (Android 9/API 28, armeabi-v7a, 1080p). The permanent sidebar rail and TV-button activation fixes make D-pad -> Open Add-ons work there.
- Real hardware 2026-11-03: the current build (24) was reinstalled on the TCL Smart TV (Android 12/API 31, armeabi-v7a, 1080p display override). The existing four add-ons remained installed. Verified Home with Continue Watching/TMDB rows, Discover with live AIOMetadata catalogs and genre chips, Library tabs/filter controls, the Home editor, the backup screen, the Add-ons URL-to-Preview D-pad escape (with a URL present) and Big Buck Bunny resumed through Details with MediaCodec playback (1280x720). The auto-selected PenguPlay source for Big Buck Bunny still had no audio track (mpv reported audio=eof). The local Nimbus Mock add-on installed but its catalogs did not appear on TV Home/Discover, so it was removed after the check.
- Emulator 2026-11-02 (NimbusTV64): current debug build; Discover with genres, Home row hide/reorder and save, Library name/kind/status filters on a saved title, add-on capability/health labels, Backup & restore screen, and D-pad escape from the Add-ons URL field to Preview. No app crash or ANR in logcat.
- Emulator 2026-11-03 (NimbusTV64): rebuilt APK installed; the local mock provider 1080p source played, the audio panel listed ENG and SPA AAC tracks, and switching to SPA produced mpv audio-reconfig/starting audio playback with --aid=2. The emulator was started with -no-audio, so audible output was not assessed.
- Real hardware 2026-11-03: the TV core now registers the torrent engine, so Torrentio rows show as playable and D-pad selection reaches `play` and the torrent backend instead of the old "Torrent streams aren't supported" message. The available Big Buck Bunny Torrentio rows (0–4 seeds, including the rows with 25 trackers) all timed out with "Couldn't find any peers for this torrent", so Torrentio playback is not verified on the TCL.
- Open: the Android TV keyboard consumes the first Back while it is open, so leaving Add-ons from an open URL keyboard takes two presses (the D-pad reaches Preview once the keyboard is closed); no automated on-device tests for focus, playback controls or overscan; per-language subtitle delay, add-on refresh, per-row “See all” and live settings remain desktop-only; 4K/HDR and Torrentio playback on TV are untested. The TCL's auto-selected PenguPlay source still has no audio track; the emulator fixture's ENG/SPA track switching is the only verified audio-track result.
