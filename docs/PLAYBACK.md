# Playback

## Contract (`crates/playback-contract`)

`Player`: `prepare(MediaSource)`, `play`, `pause`, `seek(ms)`, `select_audio_track`, `select_subtitle_track(Option)`, `set_subtitle_delay(ms)`, `set_volume`, `set_muted`, `stop`, `snapshot`.

Events: `StateChanged`, `Position` (throttled to about 2.5/s, with the final value always delivered), `TracksChanged`, `VolumeChanged`, `SubtitleDelayChanged`, `NetStats` (download speed and read-ahead buffer, about once a second while a file is loaded; the mpv adapter polls `demuxer-cache-state`/`demuxer-cache-duration`, and the Android players don't report it), `Error`, `Closed`.

Positions are integer milliseconds. Seconds only exist inside the mpv adapter.

## Progress rules (`crates/domain/src/progress.rs`)

- Saved every 10 s of playback, on seeks larger than 20 s, and on pause, stop, end and window close.
- **Watched** once 92% has played, or when under 2 minutes remain of anything longer than 10 minutes.
- Resume is offered after 30 s, rewinding 5 s for context.
- Series: Play resumes the latest unfinished episode, or offers the next one after a finished episode.

## Desktop: libmpv (`crates/playback-mpv`)

libmpv is **loaded at runtime** (`libloading`), so the app builds and starts without it and the sidebar shows "libmpv missing" instead of crashing. Search order:

1. `NIMBUS_LIBMPV` (full path)
2. next to the executable: `libmpv-2.dll` / `libmpv.so.2` / `libmpv.2.dylib`
3. the system library path

Each `prepare` creates a fresh mpv instance and `stop` destroys it. The adapter observes `time-pos`, `duration`, `pause`, `paused-for-cache`, `track-list`, `volume`, `mute` and `sub-delay`, and maps `END_FILE` to `Ended` or `Failed`.

### Windows: video inside the app window

On Windows the shell hands mpv the main window's `HWND` (`--wid`) and makes the WebView2 layer fully transparent (`set_background_color` with alpha 0), the same approach as Stremio's Windows shell:

- mpv creates a child window named `mpv` that fills the client area and follows resizes. Because new child windows go on top, the adapter keeps pushing it to the bottom of the stacking order (`crates/playback-mpv/src/embed.rs`) so the webview stays above it.
- The page paints its normal opaque background everywhere except the Player route, where `html.video-mode` turns it transparent and `VideoOverlay` draws the controls: seek bar, transport, volume, audio/subtitle panel, fullscreen, back. Controls auto-hide after about 3 s of no mouse movement while playing.
- In embedded mode mpv runs with `osc=no`, no input bindings and no OSD; all input goes to the webview.
- Keys: Space/K play-pause, ←/→ ±10 s, ↑/↓ volume, M mute, F fullscreen, Shift+N next episode, Esc closes the panel → leaves fullscreen → leaves the player. Click toggles pause, double-click toggles fullscreen.
- Next episode: a button beside play/pause (series only), using the same source choice as the Up next card (same binge group first).
- Meter: the pill in the bottom bar shows download speed and seconds buffered ahead; it turns amber under 4 s of buffer, and shows "idle" when mpv has enough buffered that nothing is being fetched.
- Escape hatch: start the app with `NIMBUS_SEPARATE_PLAYER_WINDOW=1` to use mpv's own window instead.

Linux draws video inside the app window with mpv's render API. libmpv is told `vo=libmpv`; the main window's webview is moved into a `GtkOverlay` above a `GtkGLArea`, the webview and window are made transparent, and mpv renders each frame into the area's framebuffer (`apps/desktop/src-tauri/src/linux_video.rs`, `crates/playback-mpv/src/render.rs`). The GL function loader is GLX on X11 and EGL on Wayland. A native display handle is only passed to mpv when a `/dev/dri/renderD*` node exists, because libva crashes without one. If the surface can't be attached, playback falls back to mpv's own window. Set `NIMBUS_SEPARATE_PLAYER_WINDOW=1` to force the separate window. The window needs an RGBA visual (any compositing desktop has one).

macOS still uses mpv's own window.

### Stats, buffering and subtitles

- **Stats panel**: press **I** while playing (or the info button). It polls `Player::stats()` once a second: hardware decoder, video codec and size, frame rate, video and audio bitrate, whether the picture is HDR, dropped frames (output and decoder), network and buffer, video output driver. The mpv adapter reads `hwdec-current`, `video-format`, `video-params/*`, `container-fps`, `estimated-vf-fps`, `video-bitrate`, `audio-bitrate`, `frame-drop-count` and `decoder-frame-drop-count`; anything mpv doesn't report is simply left out. Players without stats (Media3) return `None`.
- **Buffering** (Settings → Advanced playback, per device): `MediaSource.tuning.buffer` carries cache size (`demuxer-max-bytes`), the wait after running dry (`cache-pause-wait`) and the network timeout. Defaults are 150 MiB / 4 s / 30 s, exactly what was hardcoded before; values are clamped to 16–2048 MiB, 0–30 s and 5–120 s before reaching mpv.
- **Subtitle appearance** (Settings → Subtitles, per device): size, height, outline, shadow, a background box, font family and color, applied to mpv as `sub-scale`, `sub-pos`, `sub-outline-size`, `sub-shadow-offset`, `sub-border-style`, `sub-back-color`, `sub-font` and `sub-color`. The font must be a plain family name and the color `#RRGGBB`; anything else is replaced with the default before it reaches mpv. They are set one at a time and never fatally, so an older libmpv without one of them keeps its default for that. Subtitles with their own styling (many ASS files) keep it. Android's players ignore these for now.
- **Your own subtitle files**: the page reads the file and sends its bytes; the core checks the extension (`srt`, `ass`, `ssa`, `vtt`, `sub`) and size (5 MB), converts the text to UTF-8 (UTF-8 with or without a mark, UTF-16 with a mark, otherwise Windows-1252), saves it in `subtitle-imports/` (cleared at start-up) and has the player `sub-add` and select it. Picture-based VobSub (`.idx` plus a binary `.sub`) is selected as a pair: the core checks that the `.idx` says it is a VobSub index and that the `.sub` contains MPEG pack or private-stream markers, saves both under one generated name and has the player load the `.idx`. Choosing only the `.idx`, or a text `.sub`, gets a message saying to select both files together.
- **Remember delay per language** (off by default, per device): with it on, adjusting the delay saves it under the language of the subtitle track showing (`eng`, `en` and `en-US` are one key), and when a track in a language starts showing, that language's saved delay is applied (0 if none, so one language's fix never leaks into another). Stored locally under the `subtitle_delays` preference, never synced.

- **Audio** (Settings → Audio, per device): output device (listed from mpv's `audio-device-list`; empty is the system default), mix down to stereo (`audio-channels=stereo`), and volume leveling: *Even out* (`dynaudnorm`) or *Night mode* (`acompressor` plus `alimiter`), set through mpv's `af` as `lavfi=[...]`. Like the subtitle style they are applied one at a time and never fatally. **The filter strings use FFmpeg's documented option names but have not been run against a real libmpv**, so check Even out and Night mode by ear on first use. *Audio delay* (±1 minute, 50 ms steps in the audio menu) is per playback and resets for each video. Android's players don't support these yet.

- **Video** (Settings → Advanced → Video, per device, expert): hardware decoder (`hwdec`: automatic, or a specific API such as `d3d11va`, `nvdec`, `vaapi`), renderer (`vo`: `gpu-next,gpu` or `gpu`), graphics API (`gpu-api`), HDR tone-mapping, deinterlacing, HDR output, display refresh-rate matching, and a picture-quality preset (scaling and debanding). Every value comes from a fixed list in `VideoTuning` and anything else is replaced with the default before it reaches mpv; nothing is sent to mpv while the choices are at their defaults. Decoder, renderer and API are start-up options (next video); tone-mapping, deinterlacing and quality are set live. The list offered depends on the OS (`crates/application/src/video.rs`).
- **Refresh-rate matching:** Opt-in fullscreen display frame-rate matching is supported on **Windows desktop** (`refresh_rate_matching_supported: os == "windows"`, restoring the original display mode on stop/close) and **Android** (`FrameRateMatcher`, thread-synchronized, re-applying API 31+ `setFrameRate` when a surface attaches after `FILE_LOADED`). The toggle is hidden on **Linux** (embedded GTK GL area) and **macOS** (standalone Cocoa window), where display mode switching is not implemented.
- **Sleep & display-idle inhibition (`apps/desktop/src-tauri/src/sleep_inhibit.rs`):** While playback is `Playing` or `Buffering`, the desktop app holds an RAII OS inhibitor and releases it immediately on pause, stop, end, error, or close:
  - **Linux / Nimbus OS:** `org.freedesktop.login1.Manager.Inhibit("idle:sleep", ...)` over system D-Bus (releasing the file descriptor unlocks it).
  - **Windows:** `SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED)` held on a dedicated OS thread.
  - **macOS:** `IOPMAssertionCreateWithName` (`PreventUserIdleDisplaySleep`).
- **HDR & Dolby Vision limits:** On Windows, Nimbus reads DXGI HDR display state and supports experimental HDR10 output (Dolby Vision plays as its HDR10 base). On Linux (embedded GTK GL area) and Android, HDR10/Dolby Vision output depends heavily on GPU drivers, compositor/display support, and hardware decoders and remains unverified across broader hardware; Dolby Vision profile 5/7 compatibility is limited to what the platform decoder and display handle.

## Choosing and switching web sources

- **Fit to your connection.** While you watch, the core samples the download speed whenever the buffer is low (so the download is running flat out), and keeps a figure per device (`connection_speed`, never synced) of what sources have delivered. It uses a high recent sample, rises fast and falls slowly, so one slow server doesn't set the figure for all the others; it reflects the servers as much as your line. When ranking web sources it divides each file's size by the title's runtime to get the bitrate it needs. Above about 85% of your speed it loses 20 points ("close to the limit"); above 150% it loses 40 ("likely to buffer"). Both reasons show under "Why this order". Sources without a size, titles without a runtime, and torrents aren't adjusted.
- **Codec, HDR and bitrate preferences** (Settings → Playback, synced): a preferred codec adds 12 points to sources using it and takes 6 off other known codecs; "HDR" adds 15 to HDR/Dolby Vision sources and takes 8 off the rest, "SDR" takes 25 off HDR sources; a bitrate limit takes 50 off any source (web or torrent) whose estimated bitrate exceeds it, when its size and the title's runtime are known. Each shows under "Why this order".
- **Learned device compatibility** (`crates/application/src/compat.rs`, per device): the core never asks the GPU what it supports. About 20 s into playback it asks the player how it is really coping (`Player::stats`). HEVC or AV1 at full HD or larger decoded in software while hardware decoding is on, or more than ~8% of frames dropped, is remembered for that codec (`device_compat` preference, local only, expires after 90 days, shown in Settings → Advanced playback with a Forget button). Sources using a remembered codec lose 25 points with the reason under "Why this order". Hardware decoding that works with few drops clears the note. H.264 in software is normal and never flagged; codecs the ranking can't see (VP9, MPEG-2) aren't tracked.
- **Retry before switching**: if playback fails *after it had been going* (a dropped connection), the same source is tried once more after 1.5 s, from 2 s before where it stopped, and the user is told. A source that never started, or that fails again, goes straight to switching to another. Both are governed by "Switch source automatically".
- **Switch automatically** (Settings → Playback, per device, on by default). For both HTTP and torrent sources, the core uses a unified startup deadline (`start_deadline(network_timeout_secs)` = `network_timeout_secs + 10`, **40 s** by default) and switches to the next-best unplayed source for the same title when it fails to open (dead swarm, timeout, HTTP 404/5xx, insufficient disk space), hasn't started in time, or buffers 3 times within 45 s (not counting the first 6 s, or 8 s after a seek). After stalls it prefers a smaller file. It continues from where you were, at most twice per episode, then shows a notice and leaves it alone. Picking a source yourself resets the count.

## Torrent streaming (desktop and Android TV)

Extensions that return an info hash (plus `fileIdx` and a `sources` tracker list) can play. The desktop build includes the engine by default (`torrent` feature); build without it with `pnpm tauri build --no-default-features`. The Android TV FFI registers the same engine against the app's private `torrent-cache` directory. Settings → Torrents (under the Playback tab on desktop) has a switch (per device, never synced), a speed profile, and on desktop a **Bind torrents to a specific network adapter** VPN-pinning picker:

| Profile | Peers | Download cap |
|---|---|---|
| Soft | 30 | about 25 Mbit/s |
| Default | 80 | about 100 Mbit/s |
| Fast | 200 | none |
| Ultra fast | 500 | none |

```
cargo test -p nimbus-torrent --features engine
```

- **The engine starts on first use, not at launch.** The desktop and Android TV shells hand the core a factory; the engine (a lot of threads and memory) starts the first time a torrent source is listed or played with torrents turned on, once per run. Turning torrents off stops them being offered and closes the open torrent, while changing the desktop network adapter binding in Settings cleanly shuts down the running engine so the next torrent playback lazily re-initializes on the new adapter without restarting Nimbus.
- `crates/torrent` runs a BitTorrent session ([librqbit](https://crates.io/crates/librqbit), pure Rust, rustls) and serves **one file of one torrent** over HTTP on `127.0.0.1` with range requests, so mpv plays and seeks it like any URL. Seeking re-prioritizes the pieces being fetched.
- Without the feature the crate is only its HTTP helpers, nothing is linked, and torrent sources stay listed as "Torrent streams aren't supported". The core talks to the engine through `TorrentBackend` (`crates/application/src/torrent.rs`).
- The server answers only `GET`/`HEAD` to the exact `Host` it listens on, with a random 128-bit token in the path, and refuses requests that carry browser headers (`Origin`, `Sec-Fetch-*`), so a web page can't reach it. The network policy for extension URLs doesn't apply to it; it is our own address.
- Android runs the DHT **in memory**: librqbit's persistent DHT fails to initialize on the TV, so the FFI disables persistence while keeping peer discovery and tracker announces. Desktop keeps the persistent DHT. (The TCL still found no peers for the available Big Buck Bunny torrents, including the tracked Torrentio rows, so TV playback of a live swarm is not yet verified.)
- Only the chosen file is downloaded (the extension's `fileIdx`, else the biggest video file). The cache folder (`torrent-cache` in the app data folder) is emptied at start-up and whenever playback stops, so only the file being watched uses disk.
- **Bounded ring-buffer storage (`crates/torrent/src/ring_storage.rs`, `disk.rs`):** Large files no longer require full-file free disk space. Configure **Max torrent cache budget** (`torrent_cache_budget_mb`, device-local) in **Settings → Advanced playback**:
  - **Auto (default):** Uses a sliding-window ring buffer (default `1536 MiB` / `1.5 GiB` budget) automatically when free disk space is tight.
  - **Full file (`0`):** Disables bounded ring storage.
  - **Explicit budget (`512 MiB`–`64 GiB`):** Pins head/tail metadata pieces and keeps a rolling playhead window within the configured budget so the ring file never grows past it.
- Peers see your IP. `librqbit` v9 loads a peer IP blocklist (`file://`) filtering non-public IPv4/IPv6 ranges with LSD disabled. Upload is capped at 256 KiB/s while watching (`NIMBUS_TORRENT_UPLOAD_KBPS`) and stops when playback stops.
- **VPN / network adapter binding (Desktop: Windows, macOS, Linux):** Under **Settings → Playback → Torrents**, toggle **Bind torrents to a specific network adapter** (Off by default, stored per device and never synced) and choose an active interface (VPN interfaces such as `wgpia0`, `wg0`, `utun4`, `tun0`, `Mullvad`, `ProtonVPN`, `Tailscale` sort to the top with a `VPN` badge).
  - **Kernel-level socket pinning:** Uses `SO_BINDTODEVICE` on Linux, `IP_BOUND_IF` / `IPV6_BOUND_IF` on macOS, and a vendored `librqbit-dualstack-sockets` patch (`vendor/librqbit-dualstack-sockets/`) setting Winsock `IP_UNICAST_IF` (network byte order) and `IPV6_UNICAST_IF` (host byte order, plus `IP_UNICAST_IF` on dual-stack sockets) on Windows.
  - **Fail-closed behavior:** If the saved adapter disconnects, Nimbus keeps it selected with a `Disconnected — torrents blocked` warning instead of falling back to Ethernet/Wi-Fi, and torrent initialization fails fast until the VPN reconnects. UPnP port forwarding and LSD are disabled when bound.
  - **Windows HTTP/HTTPS trackers:** Upstream `librqbit` 9.1.0 binds its `reqwest` HTTP tracker client via `.interface()` on Linux and macOS, but skips interface binding on Windows. To prevent silent HTTP tracker IP leaks when VPN binding is active on Windows, Nimbus skips `http://`/`https://` trackers while bound and announces exclusively over bound `udp://` trackers and DHT.
  - **Environment override:** Setting a non-empty `NIMBUS_TORRENT_BIND` overrides and locks the saved UI adapter (`NIMBUS_TORRENT_BIND` > saved desktop setting > unbound). Android / Android TV hides this picker because Android routes VPN traffic through the OS `VpnService` API.
- Both desktop and Android TV support the device-local torrent switch, speed profile, and compatibility settings in **Settings**.

## Tests

`crates/playback-mpv/tests/headless.rs` runs real libmpv (no video or audio output) against the mock provider: resume position, audio-language preference, external subtitle selection, track switching, pause, a seek while paused (checks the event arrives), subtitle delay, end of file, failure reporting, and the HLS `file://` block. The tests skip themselves when libmpv isn't installed.

## Android TV: libmpv (`apps/android-tv/.../player/MpvNativePlayer.kt`)

On Android 8.0+ the TV app uses the same engine as desktop, through the libmpv Android library (`dev.jdtech.mpv.MPVLib`). `Players.create` picks it when the API level allows and the native libraries load, and falls back to Media3 otherwise (Android 7.x, or a load failure).

- Like the desktop adapter, every `prepare` creates a fresh mpv instance and `stop` destroys it. The option set mirrors `base_options` (no scripts, no youtube-dl, network-only protocol whitelist so a hostile HLS playlist can't read local files, `alang`/`slang`, `start`, headers), plus Android video/audio output: `vo=gpu`, `gpu-context=android`, `hwdec=mediacodec,mediacodec-copy`, `ao=audiotrack,opensles`.
- The wrapper's end-of-file event carries no reason, so the player runs with `keep-open=yes` and watches `eof-reached`: that is "ended". A close mpv didn't ask for is "failed", with the last error-level log line (URLs stripped) as the message.
- Track ids reported in `tracksChanged` are unique across audio/subtitle/video and map back to mpv's own ids. Subtitle delay is supported, unlike Media3.
- HTTPS: mpv's TLS can't read Android's certificate store, so `CaBundle` writes a PEM from the device's system roots (user-installed CAs excluded) and passes it as `tls-ca-file`.
- Video is a `SurfaceView` (`MpvSurface`); the Compose overlay (`MpvOverlay`) draws the progress bar and an audio/subtitle/timing panel and handles the remote: OK play/pause, ◀ ▶ seek 10 s, ▼ or Menu opens the panel, Back closes the panel, then the bar, then leaves.

## Android TV fallback: Media3 (`apps/android-tv/.../player/ExoNativePlayer.kt`)

ExoPlayer implements the same contract through the UniFFI `NativePlayer` callback interface. Rust hands it the `MediaSource` as JSON (final URL after redirect checks, headers, subtitles, start position, language preferences) and gets `PlayerEvent` JSON back, the same events libmpv produces.

- Headers go on a `DefaultHttpDataSource` built per source; `User-Agent` is set separately because Media3 treats it specially.
- URLs without an extension get an HLS/DASH MIME hint when they look like one; external subtitles default to SubRip unless the path says `.vtt`, `.ass`/`.ssa` or `.ttml`.
- Audio and subtitle language preferences become `TrackSelectionParameters`; an empty subtitle list means subtitles start off.
- Track ids reported in `tracksChanged` are indexes into Media3's track groups, so the core's `select_audio_track`/`select_subtitle_track` become track-selection overrides.
- Position is reported once a second while playing and on every seek or pause; the core throttles what it stores.
- `stop` releases the player so the TV's hardware decoder is free for the next source.
- Error messages are mapped from Media3 error codes and have any URL stripped, so tokens in stream links never reach the UI or the database.
- Media3 has no subtitle offset, so the TV UI doesn't offer one.

The player screen uses Media3's `PlayerView` controls (D-pad friendly, with the audio/subtitle picker), plus Nimbus's title bar, failure panel and the same "Up next" rules as desktop (20 s before the end for short clips, 10 s countdown, same binge group preferred), except that on TV the card appears 35 s before the end of an episode (desktop: 40 s). The libmpv player shares the same screen, so the rules apply to both.
