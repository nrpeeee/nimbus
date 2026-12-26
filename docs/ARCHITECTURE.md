# Architecture

```
React UI (apps/desktop/src)            Android TV/Phone (Kotlin/Compose, apps/android-tv)
        │ typed Tauri commands                 │ UniFFI facade (crates/ffi)
        ▼                                      ▼
            nimbus-application :: AppCore
   ┌──────────────┬──────────────┬───────────────┬──────────────┬───────────────┐
   │ providers    │ catalog      │ playback      │ settings     │ connect       │
   │ install/     │ home/search/ │ streams/play/ │ prefs/vault/ │ mDNS + pinned │
   │ detect/order │ details      │ progress pump │ network      │ Ed25519 mTLS  │
   └──────┬───────┴──────┬───────┴───────┬───────┴──────┬───────┴───────┬───────┘
          │              │               │              │               │
   provider-api    local-store     playback-contract  security     crates/torrent
   ├ stremio       (SQLite +       ├ playback-mpv     (policy,     (librqbit v9 +
   ├ custom v1      outbox, vault, ├ libmpv (And 8+)   SafeHttp,    bounded ring
   └ jellyfin       collections)   └ Media3 (And 7.x)  StreamProxy) storage)
          │
   stream-resolver (rank + explain)
```

## Rules the code follows

- **Stream IDs, header stripping, and `play_direct`.** `streams()` returns ranked sources with stable ids, and `StreamsView::sanitized_for_client()` strips auth headers and redacts URLs before crossing IPC. Normal UI playback calls `play(stream_id)`, which looks up the unredacted descriptor core-side. `play_direct(source)` exists for core-mediated direct URL/magnet handoff (validated through network policy and `StreamProxy`), and Chromecast casting relays remux FFmpeg inputs through `StreamProxy` (or validated loopback torrent URLs) with CRLF header rejection.
- **Adapters validate at the boundary.** Every provider response (`stremio-adapter`, `custom-provider`, `jellyfin-adapter`) is size-capped, parsed leniently (one bad item is skipped), and converted into domain types with bounded strings and lists. Image URLs that aren't http(s) are dropped. Provider headers go through an allowlist.
- **Platforms own UI and playback, the core owns logic.** `AppCore::start` takes a closure that builds the platform `Player` with the core's event sink. Desktop passes `libmpv` (plus `SleepInhibitor` on Windows/Linux/macOS); Android passes `libmpv` on Android 8.0+ with Media3 (`ExoPlayer`) fallback on Android 7.x.
- **Extension Vault, Collections & Ratings.** `local-store` and `sync-*` store a zero-knowledge PBKDF2 + AES-256-GCM encrypted extension vault (never syncing plaintext URLs or LAN approvals) plus per-profile collections, collection items, and 1–5 star ratings. Note: UI controls for creating collections/ratings are still incomplete (`userLists.ts` is unused on desktop; Android tabs are currently read-only).
- **Nimbus Connect (`crates/application/src/connect/`).** Offline LAN mDNS discovery with pinned Ed25519 mTLS certificates (`connect_paired_devices`) and ephemeral Sync presence fallback for ID-based playback handoff and PIN-gated remote control.
- **Playback never waits on storage.** Player events go through an unbounded channel to a pump task. The pump throttles saves (every 10 s, on seeks, on pause/stop/end) and writes on the blocking pool.
- **Local-first.** Catalog pages (30 min) and details (6 h) are cached. When a provider fails, a stale copy is served and marked `stale` or `offline`. Library titles open from their stored snapshot even with no provider.
- **Every user-visible write enqueues a sync operation in the same transaction** (favorites with tombstones, progress with revisions, preferences, provider installs). The sync engine sends the queued operations in `sync_outbox` to your server.

## Request flow: pressing Play

1. `DetailsPage` calls `streams({mediaType, id, videoId})`.
2. `AppCore::streams` asks every enabled provider with the `stream` resource in parallel (15 s timeout each), and subtitle providers too.
3. `stream-resolver` dedupes, parses quality labels, scores against preferences, and attaches the reasons.
4. The core re-checks each URL against the network policy and marks blocked ones unplayable with an explanation.
5. `play(stream_id)` follows redirects itself (validating each hop), filters subtitle URLs, works out the resume point, then calls `Player::prepare` with the final URL.
6. mpv events flow back as `PlayerEvent`s; the pump saves progress and forwards events to the UI as `nimbus://event`.

## Why separate playback engines

`libmpv` powers both desktop and **Android 8.0+**, while **Media3 (`ExoPlayer`)** serves as the fallback on **Android 7.x** (or if native `libmpv` fails to load). Each integrates with its platform's rendering, audio focus, and decoders, while the shared `Player` trait and `PlayerEvent` keep application logic identical across platforms.

## Android TV & Phone bridge (`crates/ffi`)

The Android app doesn't get a second API. `crates/application/src/commands.rs` maps command names to `AppCore` calls with JSON arguments; the desktop dev bridge and the FFI crate both use it. Over UniFFI the app sees three things:

- `NimbusCore(dataDir, player, listener)` with `call(command, argsJson)`, `playerEvent(json)` and `shutdown()`.
- `NativePlayer`, implemented in Kotlin by `MpvNativePlayer` (Android 8+) or `ExoNativePlayer` (Android 7.x fallback).
- `EventListener.onEvent(json)` for core events (player state, library and extension changes).

Errors cross as `FfiException.App(json)` carrying the same `AppError` (`code`, `message`, `host`) the desktop UI gets. `call` blocks, so Kotlin calls it on `Dispatchers.IO`; player methods hand their work to the main looper and return at once.

### Adding a command

1. Add the `AppCore` method, and an arm for it in `dispatch` (`crates/application/src/commands.rs`), which serves the dev bridge and Android.
2. Desktop: a `#[tauri::command]` in `apps/desktop/src-tauri/src/commands.rs`, an entry in `generate_handler!` in `src/lib.rs`, and `"allow-<name>"` in `capabilities/default.json`. The build stops with what to add if one is missing.
3. Call it from `api.ts` and, if the TV app needs it, `Core.kt`.

`crates/application/tests/command_surface.rs` checks that these lists agree: the frontend and the Android app only call commands that exist, and every desktop command is in `dispatch` too unless it's listed there as desktop-only.

## Sync (`sync-protocol`, `sync-client`, `apps/sync-server`)

```
AppCore ── outbox (SQLite, same transaction as the change)
   │  sync engine (application/src/sync.rs): push outbox → pull after cursor → merge
   ▼
sync-client ── OIDC (discovery, PKCE loopback / device flow, refresh) + typed API
   │ HTTPS, bearer token, X-Nimbus-Device
   ▼
sync-server (Axum) ── JWT validation against the provider's JWKS
   │ per-user lock → sequence numbers → change cursors
   ▼
PostgreSQL
```

`sync-protocol` holds the operation and record types and the conflict rule (`Stamp`: event time, then device id), so the server's merge and the client's local apply can't drift apart. The client never needs the server to be up: changes wait in the outbox. See [SYNC.md](SYNC.md).

