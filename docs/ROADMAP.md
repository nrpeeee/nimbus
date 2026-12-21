# Roadmap

What's done, what's partly done, and what's next. It's meant to be honest: **done** means built and tested, **partial** says what's missing, and **deferred** says why. For how well each platform has actually been tried, see [READINESS.md](READINESS.md). Items marked *(unverified on hardware)* have tests but haven't run on a real device.

Last reviewed Dec 21, 2026. Version 0.4.1 is released, with Windows and Linux packages for x64 and ARM64 built by CI (no Android APK). The Windows desktop app has been used end to end. Android TV has run on two real TVs, and the Linux desktop and ARM64 builds still need a pass on real hardware.

## Done

| Item | Where |
|---|---|
| Source ranking with reasons | `crates/stream-resolver` weighs resolution, language, codec, HDR or SDR, bitrate, how well a file fits your connection, and codecs that struggled on this device. The reasons show under "Why this order", and a manual choice sticks. |
| Automatic fallback and recovery | `playback.rs` switches to another source when one fails to start in time, stalls three times in 45 seconds, or has the wrong audio language. It keeps your position, switches at most twice, and quietly retries the same source once after a drop. |
| Playback stats overlay | Press **I** while playing: decoder, codec, size, frame rate, bitrate, HDR, dropped frames, network and buffer. |
| Diagnostics and bug reports | `diagnostics.rs` keeps a rotating log and crash reports, and builds a redacted report with a "what happened" box and a preview before you save or copy it. |
| Local-first storage and sync | `local-store` and `sync-*`: an offline queue, per-field merging, tombstones, device revocation. See [SYNC.md](SYNC.md). |
| Buffering and timeouts | Settings → Advanced playback: cache size, wait after running dry, network timeout. |
| Advanced audio | Output device, stereo downmix, volume leveling, audio delay. *(Leveling checked by ear; delay not individually confirmed.)* |
| Subtitles | SRT, ASS, SSA, VTT and MicroDVD through libmpv; your own files with encoding conversion; font, color, size, height, outline, shadow and background; delay, optionally remembered per language. |
| History controls | Mark watched or unwatched, remove from history, hide from Continue Watching. All of it syncs. |
| Extension management | Enable or disable, priority order, refresh as a health check, per-extension timings, failures and last error. |
| Profiles | A picker at launch and in the sidebar, separate saved titles, history and settings per profile, an optional PIN (salted, hashed and rate-limited), colors, rename, delete, and an "ask at launch" switch. Every profile syncs, but PINs stay on the device. Older servers and apps keep working with the main profile only. Android TV has a picker, a drawer entry and a Settings panel. *(Desktop verified in the app; the TV profile panels haven't been used on a TV.)* |
| Extension safety | Extensions are remote HTTP servers, not code that runs locally. The protections are the network policy (private and cloud addresses blocked), validated and size-limited responses, and a header allowlist. See [SECURITY.md](SECURITY.md). |
| Linux packages | The `.deb` declares `libmpv2` (Ubuntu 22.04 and Mint 21 only have `libmpv1`, which Nimbus refuses, so those need the planned Flatpak). Release builds run in an Ubuntu 22.04 container to keep the glibc requirement low. The `.rpm` covers Fedora and openSUSE, and `packaging/arch/PKGBUILD` covers Arch and Manjaro. BUILDING.md lists build packages per distribution. *(The PKGBUILD hasn't been run on Arch yet.)* |
| Chromecast | Cast from the desktop player. |

## Partly done

| Item | What's missing |
|---|---|
| Source selection | An audio-format preference (Atmos is detected but not a preference). |
| Device compatibility | Nimbus learns from how playback actually went and doesn't probe the hardware up front, on purpose, because advertised support is unreliable. It reads the display's HDR state for the Windows HDR-off warning *(not yet tried on a PC)*. There's no audio-chain detection. |
| Advanced playback settings | Decoder, renderer, graphics API, tone mapping, deinterlacing and picture quality are all there (Settings → Advanced → Video). Frame-rate matching isn't, and can't work while mpv draws inside the app window. |
| Watch history | "Count as watched at" (70 to 100 percent, synced) and a button to correct where a title was left. Not individually confirmed in the UI. Trailers can't play, since YouTube sources aren't supported. |
| Search | It searches providers at the same time and removes duplicates by id. It can't merge across id systems and keeps no search history. |
| Extension management | Trust labels. Version pinning and dependencies don't apply to remote manifests. Backup and restore is built and tested but the UI isn't individually confirmed. |
| VobSub subtitles | `.idx` and `.sub` pairs work on the desktop (up to 32 MB for the `.sub`), with tests but not yet a real file. Not on Android TV, and picture subtitles ignore the font and color settings. |
| Preloading | "Up next" prepares the following episode. There's no background prefetch of metadata or artwork beyond the cache. |
| Accessibility | Labels and keyboard use exist in places. There's been no audit, and there's no high-contrast theme or scalable UI. |
| Windows media controls | Play, pause, Stop and headphone buttons work. Next and Previous are written but not yet tried on a PC. |
| Android TV parity | Subtitle style, audio, buffering, playback stats (Info key), codec, HDR and bitrate preferences, and a diagnostic report are built. Still desktop-only: per-row "See all", per-language subtitle delay, extension refresh, cache size (the TV keeps its smaller cache on purpose) and live settings (the TV player applies them from the next video). |
| Android phone | A first version, emulator only. Open: no background audio or notification controls, no network-change handling, and no real phone or tablet yet. |
| ARM64 builds | CI builds Windows ARM64 and Linux ARM64, and the Android APKs ship `arm64-v8a` and `armeabi-v7a`. None of them have run on real hardware yet. |
| Linux desktop | See [READINESS.md](READINESS.md): it works under WSL2, and everything else is still to be tried. |

## Next, in order

1. **Linux desktop on real hardware.** Install each format on Debian or Ubuntu, Fedora and Arch; try GNOME and KDE, Wayland and X11, AMD and Intel; run `makepkg -si` once; and decide the AppImage and libmpv story.
2. **Linux in-window video on real hardware.** Try a real GPU with VA-API or NVDEC, a real Wayland session, HiDPI, fullscreen and WSLg. `NIMBUS_SEPARATE_PLAYER_WINDOW=1` is the escape hatch.
3. **An ARM64 pass.** Run the Windows ARM64 checklist in READINESS.md, install the Linux ARM64 packages on an ARM machine, and try the Android APK on a real TV and phone.
4. **Try the code-only desktop features** on a real PC: Next and Previous media keys, the HDR-off warning, VobSub with a real file, the extension backup UI, the watched threshold and position correction, and Dolby Vision profile 5.
5. **Finish profiles on Android TV,** by using the screens on a real TV.
6. **An accessibility pass** before a public release.
7. **Android TV parity** for the remaining desktop features, plus a pass over the TV stats panel and report on the emulator.
8. **A Flatpak** (Arch is done).

## Deferred or not planned

- **Downloads and an offline library.** They don't fit a streaming-first design, most sources can't be downloaded, and there's a legal side to it. We'll revisit it only for a specific need.
- **Merging and correcting metadata.** It needs a second metadata source that Nimbus doesn't have.
- **Plugin sandboxing.** It's only needed if scripted local plugins are ever added.
- **Handing playback off between devices, and remote control.** This needs presence on the sync server, so it comes after TV parity and profiles.
- **Frame-rate matching.** It can't work while mpv draws inside the app window, which is now true on Linux as well.
- **Bundling libmpv in the AppImage.** Shipping the `.so` without its FFmpeg and library closure would break on other machines, so the AppImage expects a system libmpv, or `NIMBUS_LIBMPV` pointing at one.
- **Linux embedding through `--wid`.** It was tried and dropped in favor of the render API.
- **Watch parties, shared lists, voice search, ambient mode, intro and credit detection, bookmarks, and picture-in-picture on desktop.** They're low value for this app, and picture-in-picture is awkward with mpv embedded in the window.

## Before a public release

- Check the license of the libmpv build we ship (the LGPL and GPL variants differ). See [BUILDING.md](BUILDING.md).
- Torrent streaming shows other peers your IP address. This is documented in Settings.
- Extensions are outside Nimbus's control: what a user installs, and what those extensions point at, is up to them.
- On Linux, do at least one real-distro install of each package format, and state the AppImage's libmpv requirement.
