# Architecture

```
React UI (apps/desktop/src)            Android TV (Kotlin/Compose, apps/android-tv)
        │ typed Tauri commands                 │ UniFFI facade (crates/ffi)
        ▼                                      ▼
            nimbus-application :: AppCore
   ┌──────────────┬──────────────┬───────────────┬──────────────┐
   │ providers    │ catalog      │ playback      │ settings     │
   │ install/     │ home/search/ │ streams/play/ │ prefs +      │
   │ detect/order │ details      │ progress pump │ network      │
   └──────┬───────┴──────┬───────┴───────┬───────┴──────┬───────┘
          │              │               │              │
   provider-api    local-store     playback-contract  security
   ├ stremio       (SQLite +       ├ playback-mpv     (policy, safe
   └ custom v1      outbox)        └ Media3 (Kotlin)   HTTP client)
          │
   stream-resolver (rank + explain)
```

## Rules the code follows

- **The UI never handles URLs it could hand to the player.** `streams()` returns ranked sources with stable ids. `play(stream_id)` looks the source up in the core's cache, so a compromised webview can't make the player open an arbitrary address.
- **Adapters validate at the boundary.** Every provider response is size-capped, parsed leniently (one bad item is skipped) and converted into domain types with bounded strings and lists. Image URLs that aren't http(s) are dropped. Provider headers go through an allowlist.
- **Platforms own UI and playback, the core owns logic.** `AppCore::start` takes a closure that builds the platform `Player` with the core's event sink. Desktop passes libmpv; Android passes a Media3 bridge.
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

libmpv on desktop and Media3 on Android TV each integrate with their platform's rendering, audio focus and codecs. The shared `Player` trait plus `PlayerEvent` keeps the application logic identical on both.

## Android TV bridge (`crates/ffi`)

The Android app doesn't get a second API. `crates/application/src/commands.rs` maps command names to `AppCore` calls with JSON arguments; the desktop dev bridge and the FFI crate both use it. Over UniFFI the app sees three things:

- `NimbusCore(dataDir, player, listener)` with `call(command, argsJson)`, `playerEvent(json)` and `shutdown()`.
- `NativePlayer`, implemented in Kotlin with Media3 ExoPlayer (`prepare(sourceJson)`, `play`, `seek`, track selection, `stop`).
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

