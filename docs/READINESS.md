# Where things stand

This page is an honest look at how well each part of Nimbus has been tested, and it's kept in step with [ROADMAP.md](ROADMAP.md). "Ready" here means there's evidence for it in the repository: automated tests, CI, or a note about what was tried and where. It isn't a promise that Nimbus will work on every machine.

Last updated Dec 26, 2026.

| Area | State |
|---|---|
| Windows desktop | The most complete. Playback, diagnostics, recovery, database upgrades and in-app video have all been tried on a real PC. |
| Linux desktop | Verified across Debian (`.deb`), CentOS (`.rpm`), Arch and Manjaro (`PKGBUILD`), and `.flatpak` (Dec 25, 2026), plus Ubuntu (WSL2 with hardware decoding) and an external tester report. AppImage on a real machine and ARM64 remain untried. |
| Nimbus OS (Debian 13 A/B `.img.xz` + `.raucb`) | Hybrid UEFI + Legacy BIOS A/B boot, signed RAUC upgrade, and automatic failed-slot rollback verified end-to-end in QEMU, alongside CI validation (`shellcheck`, dry-run image/QEMU checks, RAUC/GRUB contract checks, Rust CLI/sysfs parser tests, and frontend System panel tests). PRs 1–3 hardened the kiosk account (locked password, no `sudo`, scoped Polkit + read-only RAUC D-Bus), added `login1` playback sleep inhibition, randomized target UUIDs in `install-nimbus-os`, hardened `nimbus-boot-health` PID start-time stability & `nimbus-rauc-update` staged-version checks, and added in-app `OsUpdateCard` UI. Untried on real laptop hardware yet. |
| macOS desktop (Apple Silicon) | Experimental. Unsigned `aarch64-apple-darwin` `.dmg` with bundled `libmpv.2.dylib` builds, passes `otool -L` standalone verification, and smoke-tests in CI on `macos-15`. Untried on a real Mac. |
| ARM64 desktop | Experimental. Windows and Linux ARM64 packages build in CI, and nobody has run them. |
| Android TV | Runs on the emulator and on two real TVs (a Fire TV and a TCL). No automated tests run on a device. |
| Android phone | A first version, tried on the emulator and one real phone, including background audio and the notification controls. |
| Testing | CI runs on GitHub: formatting, Clippy, the Rust and frontend tests, `cargo audit`, Nimbus OS script/config validation, an Android job (with cached Robolectric Maven artifacts) and desktop bundles for Windows (x64/ARM64), Linux (x64/ARM64), and macOS (`macos-15`, Apple Silicon). The Android screenshot tests now also run on Windows. |
| Publisher identity | Not decided yet: the Windows signing name, Apple Developer ID, app identifier, and Android package and key. |
| Signing | The release workflow builds, signs (updater signatures), builds Nimbus OS before flipping `draft=false`, and publishes releases. Android release builds **fail closed** without keystore credentials (only `rust-ci.yml` passes `-Pnimbus.allowDebugReleaseSigning=true`). There is no Windows Authenticode or Apple Developer signing/notarization yet (macOS `.dmg` builds are ad-hoc signed). |

## Windows

**Working and tried on a real PC:** the NSIS installer and the portable zip (its own `data` folder, fresh start), libmpv playback inside the window, hardware decoding with a learned fallback, the in-app updater (check, signed download, install, relaunch), Windows media controls (Nimbus shows up in the volume flyout and play/pause, Next and Previous work), audio filters, the warning shown when Windows HDR is off, correcting where a title was left, HDR output on a 4K HDR10 file, and the Channels line in the stats overlay.

**Still open:**
- Experimental: VobSub subtitle pairs, and Dolby Vision profile 5 (no HDR10 base layer) with HDR on. Both were used on a real PC and reported working, from memory rather than a recorded test.
- Updating with a wrong signing key hasn't been tried.
- The ARM64 build is experimental: it has never run on an ARM PC.

One lesson from real use: slow providers can take around 30 seconds to open a stream, so the start deadline is the "give up on a stalled connection" setting plus 10 seconds (**40 seconds** by default), unified across both HTTP and torrent sources. The same allowance covers resolving a playback link, redirects included.

**Refresh-rate matching & Collections/Ratings scope:** Fullscreen display refresh-rate matching is supported on **Windows desktop** (with display-mode restore) and **Android** (`FrameRateMatcher`); the toggle is hidden on Linux and macOS. Collections and star ratings have full SQLite/PostgreSQL sync backend support, while UI wiring is still partial (`apps/desktop/src/services/userLists.ts` is unused on desktop; Android TV and phone Library tabs are currently read-only).

### Trying the Windows ARM64 build

You'll need an ARM64 PC (Snapdragon X, Surface Pro 11 and similar) and the ARM64 installer. You can build it from an x64 PC with the Visual Studio "ARM64/ARM64EC build tools" component, using the command in [BUILDING.md](BUILDING.md). Without hardware, the checks so far confirm that the ARM64 libmpv DLL really is ARM64, that the Tauri config swaps it in, that `build.rs` picks the DLL by target CPU, and that CI builds `aarch64-pc-windows-msvc`.

1. Install, launch, add the test provider and play the 90-second test video. The decoder line in the stats overlay should say d3d11va, not Software.
2. Play a real 1080p H.264 source and a 4K HEVC one, and note dropped frames and CPU use.
3. Try the portable zip: unzip, run, and confirm a `data` folder appears.
4. Check that Settings → About shows the right version and build, and that the update button works (`scripts/test-updater.ps1` only builds x64 for now).
5. Uninstall from Apps and make sure nothing is left in the install folder.

## Linux

**Working:**
- The deb, rpm and AppImage build in CI, and the Linux packages are checked by `scripts/verify-linux-packages.sh` and `scripts/smoke-linux-package.sh` before a release is published. Both passed on x86_64 and ARM64 in the 0.4.1 release run.
- The app starts under WSLg on Ubuntu with both Wayland and X11, and the Rust tests pass on Linux.
- Playback works, including NVDEC hardware decoding (an RTX 4070 through WSL).
- Secrets use the Secret Service, with a file as a fallback.
- On Debian 13 (WSL) the release deb and rpm build. The deb declares `libmpv2`, `libwebkit2gtk-4.1-0` and `libgtk-3-0`, the rpm requires the matching sonames and `libmpv.so.2`, and the extracted binary opens a window.

**Real-distro verification, Dec 25, 2026:** Tested and confirmed working across **Debian** (`.deb`), **CentOS** (`.rpm`), **Arch** and **Manjaro** (`packaging/arch/PKGBUILD`), and **`.flatpak`** across distributions. Earlier in December 2026, an external tester also reported the Linux app works like the Windows version.

**Video in the window:** since Nov 27, 2026 video renders inside the app window through mpv's render API into a GTK GL area, with the Nimbus controls on top. If the picture looks wrong on your hardware, set `NIMBUS_SEPARATE_PLAYER_WINDOW=1` to get mpv's own window back, and please tell us your GPU, driver and session type.

**Still open:**
- The AppImage is built and published, but we have no report of it on a real machine, and it doesn't bundle libmpv.
- ARM64 Linux packages build in CI, but nobody has run them on ARM64 Linux hardware.
- Flatpak Discord status, casting, keyring integration, and an ARM64 Flatpak build haven't been individually checked yet.
- Broader desktop/GPU matrix notes (Fedora/openSUSE, HiDPI fractional scaling, AMD/Intel VA-API through the embedded GTK GL area).

**Black window on X11 without a usable GPU** (VMs, WSL): fixed on Dec 24, 2026, after 0.4.2. GTK's quick way of drawing the page fails with software OpenGL, so Nimbus now sets `GDK_GL=software-draw-surface` when no `/dev/dri/renderD*` node can be opened. On 0.4.2 and older, set it yourself.

A bug worth knowing about, since it comes up on any GTK app: GTK sets a non-C numeric locale, which made `mpv_create` return null. The player now forces `LC_NUMERIC=C`.

## macOS (Apple Silicon)

**Working in CI:**
- `aarch64-apple-darwin` builds on `macos-15` and bundles Homebrew `libmpv.2.dylib` plus all transitive dylibs inside `Nimbus.app/Contents/Frameworks/` with `@executable_path/../Frameworks/` install names.
- `scripts/verify-macos-bundle.sh` verifies via `otool -L` that `Nimbus.app` and every bundled framework have zero remaining `/opt/homebrew` or `/usr/local` references, and checks ad-hoc signatures with `codesign --verify --deep --strict`.
- `scripts/smoke-macos-dmg.sh` mounts the `.dmg`, runs the standalone verification, and launches `Nimbus.app` briefly to verify startup.
- On macOS, mpv opens its own native Cocoa/Metal/OpenGL player window without X11/Wayland dependencies, and secrets use the macOS Keychain (`keyring` `apple-native`).

**Still open:**
- Untried on a real Apple Silicon Mac (VideoToolbox hardware decoding, audio output, Keychain prompts, and full playback flow).
- Unsigned and not notarized: users must bypass Gatekeeper via **System Settings → Privacy & Security → Open Anyway** or `xattr -cr /Applications/Nimbus.app`.
- No in-window video embedding, macOS media keys, or in-app self-updater yet.

## Android phone

**Working on the emulator:** touch screens for Home, Search, Library, Details, Sources, Extensions and Settings, plus a touch player (tap, double-tap to skip, drag to seek, and an audio and subtitle panel). Settings has compact Profiles and Sync layouts for narrow screens. Picture-in-picture works: pressing Home during playback keeps the player alive and progress keeps saving, which the core does every 10 seconds while playing and on pause or stop.

**Still open:**
- Tapping (rather than dragging) the seek bar didn't seek under `adb input tap`.
- Background audio, the media notification, headset buttons and network changes are built. The core side is tested, the Android side has only a small service test, and the owner tried the 0.4.3 build on a phone on Dec 24, 2026 and reported that it passed.
- It has run on one real phone, and on no tablet.

## Android TV

**Working:** a Leanback launcher entry and banner, and the native core, debug APK and release APK build on Windows. The release APK passes `scripts/verify-apk.sh` with the release key. The unit and screenshot tests pass against a host build of the Rust core, and skip themselves without one.

**Real hardware:**
- *Amazon Fire TV (Android 9, armeabi-v7a, 1080p), Nov 2, 2026:* build 24 installed and launched, and D-pad navigation to Extensions works.
- *TCL Smart TV (Android 12, armeabi-v7a, 1080p display override), Nov 3, 2026:* Home with Continue Watching and TMDB rows, Discover with live AIOMetadata catalogs and genre chips, Library tabs and filters, the Home editor, the backup screen, the D-pad escape from the Extensions URL field, and Big Buck Bunny resumed through Details with MediaCodec playback at 1280×720.

**Emulator (NimbusTV64):** Discover, Home row hide and reorder, Library filters, extension health labels, backup and restore, and audio track switching (the mock source's English and Spanish tracks). The emulator ran with `-no-audio`, so audible output wasn't checked.

**Still open:**
- The TCL's automatically chosen PenguPlay source had no audio track. The emulator fixture's track switching is the only verified audio-track result.
- Torrentio rows show as playable and reach the torrent backend, but every Big Buck Bunny row tried had too few peers, so torrent playback isn't verified on the TV.
- The TV keyboard eats the first Back press, so leaving Extensions from an open keyboard takes two presses.
- No automated tests cover focus, playback controls or overscan on a device, and 4K and HDR on TV are untested.
- "See all", extension refresh, recent searches, high contrast and the audio-format setting are covered by screenshot tests but haven't been used on a TV.
- The profile panels compile and pass JVM tests but haven't been used on a TV.
