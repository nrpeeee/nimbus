# Security

Provider manifests, responses, stream URLs, subtitle URLs and (later) sync payloads are all untrusted.

## Network policy (`crates/security`)

Every outbound request from the core goes through `SafeHttpClient`, which applies `NetworkPolicy` three times:

1. **The URL as written.** Only `http`/`https`; no credentials in the URL; length-capped. IP literals are classified (including IPv4-mapped IPv6, NAT64, and integer/hex forms normalized by the URL parser). `localhost`, `*.localhost` and metadata host names are refused.
2. **Every DNS answer.** A custom resolver filters the addresses a name resolves to, so the address checked is the address connected to. A public name that resolves to `127.0.0.1` (DNS rebinding) fails.
3. **Every redirect hop.** Redirects are followed manually (max 5) and each `Location` is checked like a new URL.

Blocked by default: loopback, private (RFC 1918, ULA), link-local, carrier-grade NAT, reserved, multicast, unspecified. **Cloud metadata addresses (`169.254.169.254`, `fd00:ec2::254`, …) are blocked even if approved.**

Local servers the user runs (a NAS, a self-hosted extension) are allowed per host, optionally per port, under **Settings → Network**, or through the one-click prompt when adding an extension. Approvals are device-local and never synced. A domain approved for one port is refused on other ports.

The client ignores proxy environment variables, because a proxy would resolve names itself and bypass the DNS check.

Responses are size-capped while streaming (manifest 512 KB, catalog 4 MB, meta 8 MB). Requests time out.

**Torrent trackers** are contacted by the torrent engine, not by `SafeHttpClient`, so before a torrent opens the core keeps only the trackers the policy allows: each tracker's address is checked like a URL (`http`, `https` and `udp` trackers), a tracker given by name must resolve only to allowed addresses, and addresses not written in the standard form are dropped so the engine can't read them differently. The info hash is checked again in the engine before it goes into a magnet link.

### What the policy can't see

- **HTTP/HLS playback proxy.** `StreamSource::Url` playback on both desktop (`libmpv`) and Android TV (`ExoPlayer`) is routed through a loopback policy proxy (`127.0.0.1:<ephemeral>`, 128-bit capability token, rejecting `Origin` / `Sec-Fetch-*` / non-loopback `Host`). Upstream fetches go through `SafeHttpClient`, pinning DNS on every connection and redirect hop. HLS playlists (`.m3u8`, max 2 MiB) have variant, segment, `#EXT-X-KEY`, and `#EXT-X-MAP` URIs rewritten into scoped loopback capability URLs so hostile playlists cannot probe local or metadata addresses.
- **Tracker DNS later on.** The engine resolves tracker names again when it announces; a name that answered with a public address at check time could answer with a private one then.
- **The cast bridge.** Casting hands the TV either the checked URL itself or, when headers or remuxing are needed, a loopback-resolved relay that fetches through the checked client. The relay listens only after a cast starts, on the LAN address facing that TV, and refuses every other peer. FFmpeg is limited to http(s) and HLS protocols, but an HLS playlist's segments can still name other hosts, and FFmpeg resolves those names itself: the same gap as the player's own requests above.
- **Peers.** BitTorrent peers come from trackers, the DHT and other peers, and can be any address, including on the local network. That is how BitTorrent works; turn torrents off (Settings) if that matters on your network.

## Playback

- The UI references sources by id; the core looks up the URL. The webview never supplies a URL to the player.
- Before playback the core resolves redirects itself (validating each hop) and gives mpv the final URL, with only the headers that may go there: when a redirect leaves the provider's origin, `Authorization` and `Cookie` are dropped for the player too, not just for the check.
- mpv is started with `config=no`, `load-scripts=no`, `ytdl=no` (no yt-dlp execution), no auto-loading of local subtitle/audio files, and an FFmpeg `protocol_whitelist` of network protocols only. A test proves an HTTP-served HLS playlist pointing at `file://` can't play.
- Provider-requested headers pass an allowlist (`User-Agent`, `Referer`, `Origin`, `Cookie`, `Authorization`, `Accept-Language`) and reject control characters.
- `$` is stripped from titles passed to mpv's window title (property expansion).

## Desktop shell

- Each command is registered in `generate_handler!` (`src/lib.rs`) and granted to the `main` window only via `capabilities/default.json`; `build.rs` fails the build if the two (or the `#[tauri::command]` functions) disagree, so a new command can't be callable without a grant and a removed one can't stay granted. No filesystem, shell or HTTP plugins are enabled.
- CSP: scripts from the app only; images may load from http(s) (posters); `connect-src` is IPC only.
- Command arguments deserialize into validated domain types (`MediaId`, `MediaType`, …).

## Android TV

- Extension, catalog, metadata and stream requests all go through the Rust core, so the network policy (blocked metadata addresses, private and loopback addresses only after approval, redirect checks) is the same as desktop.
- Cleartext HTTP is allowed in `network_security_config.xml` because home-server extensions and streams are often plain HTTP. Which hosts are reachable is the core's decision, not Android's.
- Like desktop, two things fetch directly rather than through the core: poster images (Coil) and the media player itself, which follows HLS/DASH segment URLs inside a stream it was given.
- Player error messages are built from Media3 error codes with any URL removed, so stream tokens don't reach the screen or the database.
- `allowBackup="false"`: the library database isn't copied into Android cloud backups.

## Logging

`redact_url` strips query strings, fragments and credentials before URLs are logged. Signed and expiring URLs carry their secrets in the query.

## Account sync

- The apps are OAuth public clients: authorization code + PKCE (S256) with a one-shot loopback redirect on desktop, the device authorization grant on TV. No client secret exists.
- Tokens are sent only over https, or plain http to loopback/private addresses. The sync HTTP client doesn't follow redirects, so a bearer token can't be bounced elsewhere.
- Refresh tokens live in the OS credential store (Android: Keystore-encrypted); access tokens only in memory.
- The server accepts only asymmetrically signed JWTs from the configured issuer with the expected audience, checks expiry, and takes the user id from the token. Unknown key ids trigger at most one JWKS refetch a minute.
- Synced data is deliberately small: no extension URLs, stream links, network approvals, or poster URLs that could carry a secret. Every operation is validated (sizes, ranges, key allowlist) and future timestamps are clamped.
- Revoked device ids are never accepted again; "Delete cloud data" removes the account's rows in one transaction.
- Signing out revokes that device only, and hands its refresh token back to the identity provider if it supports that (RFC 7009); otherwise a stolen copy works until it expires. Removing *another* device also ends its identity-provider session (`sid`), so its tokens can't register a new device id without a fresh password entry (ID token `auth_time`). Reading or deleting the account needs a registered, unrevoked device. See [SYNC.md](SYNC.md#devices).
- The test identity provider in `test-fixtures` has its signing key in the repository. It's for tests and local trials only.

## Crash reports

Panics (Rust) and uncaught exceptions (Kotlin) are written to a local `crash-reports/` folder only. Reports are redacted before they touch disk: URLs reduced the same way as logs, JWTs, bearer tokens, `token=`/`api_key=`/`password=`-style values, long key-like strings and the home folder path replaced. Tests feed real-looking extension URLs and tokens through both redactors.

## Not yet covered

- Credential storage for extensions that need configuration — will use the same OS credential store as sync.
- Script-based providers — deliberately unsupported; would need a sandboxed runtime.
