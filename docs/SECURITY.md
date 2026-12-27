# Security

Provider manifests, responses, stream URLs, subtitle URLs and (later) sync payloads are all untrusted.

## Network policy (`crates/security`)

Every outbound request from the core goes through `SafeHttpClient`, which applies `NetworkPolicy` three times:

1. **The URL as written.** Only `http`/`https`; no credentials in the URL; length-capped. IP literals are classified (including IPv4-mapped IPv6, NAT64, and integer/hex forms normalized by the URL parser). `localhost`, `*.localhost` and metadata host names are refused.
2. **Every DNS answer.** A custom resolver filters the addresses a name resolves to, so the address checked is the address connected to. A public name that resolves to `127.0.0.1` (DNS rebinding) fails.
3. **Every redirect hop.** Redirects are followed manually (max 5) and each `Location` is checked like a new URL.

Blocked by default: loopback, private (RFC 1918, ULA), link-local, carrier-grade NAT, reserved, multicast, unspecified. **Cloud metadata addresses (`169.254.169.254`, `fd00:ec2::254`, …) are blocked even if approved.**

Local servers the user runs (a NAS, a self-hosted extension) are allowed per host, optionally per port, under **Settings → Advanced**, or through the one-click prompt when adding an extension. Approvals are device-local and never synced. A domain approved for one port is refused on other ports.

The client ignores proxy environment variables, because a proxy would resolve names itself and bypass the DNS check.

Responses are size-capped while streaming (manifest 512 KB, catalog 4 MB, meta 8 MB). Requests time out.

**Torrent trackers** are contacted by the torrent engine, not by `SafeHttpClient`, so before a torrent opens the core keeps only the trackers the policy allows: each tracker's address is checked like a URL (`http`, `https` and `udp` trackers), a tracker given by name must resolve only to allowed addresses, and addresses not written in the standard form are dropped so the engine can't read them differently. The info hash is checked again in the engine before it goes into a magnet link.

### What the policy can't see

- **Tracker DNS later on.** `crates/torrent` filters trackers before opening a torrent and loads a `librqbit` v9 peer IP blocklist (`file://` P2P plaintext list blocking non-public IPv4 and IPv6 ranges: loopback, private, link-local, metadata, multicast, and reserved) with Local Service Discovery (LSD) disabled and magnet trackers passed via `&tr=`. However, the engine resolves tracker hostnames again when it announces; a name that answered with a public address at check time could answer with a private one later.
- **Peers.** BitTorrent peers come from trackers, the DHT, and other peers. The blocklist filters non-public IP ranges, but peers still see your IP address; turn torrents off or pin torrents to a VPN adapter (**Settings → Playback → Torrents**, desktop Windows/macOS/Linux, fail-closed if the adapter drops, or `NIMBUS_TORRENT_BIND`). On Windows, because upstream `librqbit` v9 does not bind its `reqwest` HTTP client to an interface, Nimbus strips `http://`/`https://` trackers whenever VPN adapter binding is active so announces stay strictly on bound UDP trackers and DHT.

## Loopback HTTP/HLS policy proxy (`crates/security/src/proxy.rs`)

`StreamSource::Url` playback on both desktop (`libmpv`) and Android (`libmpv` / Media3 `ExoPlayer`)—plus Chromecast FFmpeg remuxing and Media3 external subtitles—is routed through `StreamProxy`:

- Listens strictly on `127.0.0.1:<ephemeral>` and verifies `peer.is_loopback()`.
- Uses 128-bit cryptographic capability tokens (`/s/<token>/...`) with `getrandom` error propagation (never silently falls back to weak randomness).
- Rejects browser headers (`Origin`, `Sec-Fetch-*`) and non-loopback `Host` headers with `403 Forbidden`.
- Forwards `HEAD` as upstream `HEAD` and disables gzip on the stream client so byte-range requests and lengths stay exact.
- Fetches every upstream resource through `SafeHttpClient`, pinning DNS on every connection and redirect hop.
- **Magic-byte sniffing:** Peeks up to 1,024 leading bytes to detect `#EXTM3U` (HLS) and `<MPD` (DASH, including after `<?xml ...?>` prologs/comments) even on extensionless URLs.
- **HLS rewriting:** Playlists (`.m3u8`, max 2 MiB) have variant, segment, `#EXT-X-KEY`, `#EXT-X-MAP`, `#EXT-X-PREFETCH:`, and other `URI="..."` attributes rewritten into scoped loopback capability URLs so hostile playlists cannot probe local or metadata addresses.
- **DASH fail-closed:** Unproxied DASH manifests are blocked with `403 Forbidden` (both by URL/`Content-Type` and by `<MPD` magic bytes) so raw MPD XML never reaches `libmpv` or `ExoPlayer` unproxied.

## Playback & Casting

- The UI references sources by id; the core looks up the URL. `StreamsView::sanitized_for_client()` strips auth headers and redacts URLs (via `redact_url`) before sending stream or subtitle views across IPC to the webview or Android UI. `play_direct` accepts validated direct URL/magnet strings for core-mediated handoff/testing while still enforcing network policy and `StreamProxy`.
- Before playback, the core resolves redirects itself (validating each hop) and strips `Authorization` and `Cookie` headers when a redirect leaves the provider's origin.
- `crates/playback-contract/src/mpv_options.rs` enforces `config=no`, `load-scripts=no`, `ytdl=no`, `tls-verify=yes` across desktop and Android, no auto-loading of local subtitle/audio files, and an FFmpeg `protocol_whitelist` of network protocols only (`httpproxy` removed). A test proves an HTTP-served HLS playlist pointing at `file://` can't play.
- Provider-requested headers pass an allowlist (`User-Agent`, `Referer`, `Origin`, `Cookie`, `Authorization`, `Accept-Language`) and reject CRLF / control characters.
- `$` is stripped from titles passed to mpv's window title (property expansion).
- **Chromecast (`apps/desktop/src-tauri/src/casting/media_bridge.rs`):** The bridge listens only after a cast starts, on the LAN address facing that TV, and refuses every other peer. Remux FFmpeg `-i` inputs are routed through `StreamProxy` (except the torrent engine's validated loopback URL). CRLF and control characters are rejected in all remux header keys and values before touching FFmpeg or the proxy, and `MediaBridge` shuts down on app exit.

## Native Jellyfin (`crates/jellyfin-adapter`)

- Authenticates using the `Authorization: MediaBrowser ...` header instead of `?api_key=` URL query strings so tokens don't leak into URLs or logs.
- Derives `DeviceId` from a sanitized per-install UUID to prevent session collisions across installs.
- Restricts subtitle auth headers strictly to **same-origin** URLs matching the configured Jellyfin server (`same_origin`), never leaking tokens to third-party subtitle hosts.
- Stores Jellyfin tokens in the OS credential store / Android Keystore (never synced), and routes every API request through `SafeHttpClient` with per-host LAN approval enforcement.

## Desktop shell

- Each command is registered in `generate_handler!` (`src/lib.rs`) and granted to the `main` window only via `capabilities/default.json`; `build.rs` fails the build if the two (or the `#[tauri::command]` functions) disagree, so a new command can't be callable without a grant and a removed one can't stay granted. No filesystem, shell or HTTP plugins are enabled.
- CSP: scripts from the app only; images load strictly via the core's custom artwork protocol (`img-src 'self' data: nimbus-art: http://nimbus-art.localhost https://nimbus-art.localhost`, not arbitrary remote `http:`/`https:`); `connect-src` is IPC only (`object-src 'none'`, `frame-ancestors 'none'`).
- Command arguments deserialize into validated domain types (`MediaId`, `MediaType`, …).
- **Fallback secret storage (`apps/desktop/src-tauri/src/secrets.rs`):** When no OS keyring is available (e.g., headless Linux / bare WSL), secrets are stored in a fallback file encrypted with **AES-256-GCM** using a machine-bound **HKDF-SHA256** key (bound to persistent `/etc/machine-id` on Linux / Nimbus OS) and written atomically with `0700` directory / `0600` file permissions. Legacy plaintext fallback files migrate transparently on read/write.

## Android TV

- Extension, catalog, metadata and stream requests all go through the Rust core, so the network policy (blocked metadata addresses, private and loopback addresses only after approval, redirect checks) is the same as desktop.
- Cleartext HTTP is allowed in `network_security_config.xml` because home-server extensions and streams are often plain HTTP. Which hosts are reachable is the core's decision, not Android's.
- Like desktop, poster images (Coil) load outside `SafeHttpClient`. Video streams and Media3 external subtitles go through `StreamProxy`, and `ExoNativePlayer` enforces loopback-only external subtitle URLs.
- `KeystoreSecrets` encrypts secrets with an AES-256-GCM key held in the Android Keystore, uses `.commit()` on delete/forget so removals persist immediately, and refuses to regenerate the shared Keystore alias on non-invalidation errors when other secrets already exist in preferences.
- Player error messages are built from Media3 error codes with any URL removed, so stream tokens don't reach the screen or the database.
- `allowBackup="false"`: the library database isn't copied into Android cloud backups.

## Logging

`redact_url` strips query strings, fragments and credentials before URLs are logged. Signed and expiring URLs carry their secrets in the query.

## Account sync

- The apps are OAuth public clients: authorization code + PKCE (S256) with a one-shot loopback redirect on desktop, the device authorization grant on TV. No client secret exists.
- Tokens are sent only over https, or plain http to loopback/private addresses. The sync HTTP client doesn't follow redirects, so a bearer token can't be bounced elsewhere.
- `SyncClient::discover()` enforces `matches_idp_origin` and blocks HTTPS → HTTP downgrades on `token`, `authorization`, `device_authorization`, and `revocation` endpoints.
- Refresh tokens live in the OS credential store (Linux headless fallback: AES-256-GCM encrypted file; Android: Keystore-encrypted); access tokens only in memory.
- The server accepts only asymmetrically signed JWTs from the configured issuer with the expected audience, checks expiry, and takes the user id from the token. Unknown key ids trigger at most one JWKS refetch a minute.
- Synced data is deliberately small: no extension URLs, stream links, network approvals, or poster URLs that could carry a secret. Every operation is validated (sizes, ranges, key allowlist) and future timestamps are clamped.
- Revoked device ids are never accepted again; "Delete cloud data" removes the account's rows in one transaction.
- Signing out revokes that device only, and hands its refresh token back to the identity provider if it supports that (RFC 7009); otherwise a stolen copy works until it expires. Removing *another* device also ends its identity-provider session (`sid`), so its tokens can't register a new device id without a fresh password entry (ID token `auth_time`). Reading or deleting the account needs a registered, unrevoked device. See [SYNC.md](SYNC.md#devices).
- The test identity provider in `test-fixtures` has its signing key in the repository. It's for tests and local trials only.

## Crash reports

Panics (Rust) and uncaught exceptions (Kotlin) are written to a local `crash-reports/` folder only. Reports are redacted before they touch disk: URLs reduced the same way as logs, JWTs, bearer tokens, `token=`/`api_key=`/`password=`-style values, long key-like strings and the home folder path replaced. Tests feed real-looking extension URLs and tokens through both redactors.

## Extension Vault

- Client-side zero-knowledge encryption using **PBKDF2** (100,000–1,000,000 iterations) + **AES-256-GCM** before leaving the device.
- The sync server stores only opaque ciphertext, nonce, salt, and iteration count (`extension_vaults`)—never plaintext extension URLs, API keys, or tokens.
- A new vault needs a passphrase of at least 12 characters. Existing vaults open with the passphrase they were made with.
- Per-device LAN host approvals are never included in the vault and never synced.
- Nothing is uploaded until the device has read the account since signing in, and each upload is merged with the account's newest copy.
- Extensions a device couldn't install stay in the vault. A removal is recorded inside the encrypted data as a hash of the link; a link that is merely missing removes nothing. Older app versions drop these records when they upload, so update every device.

## Nimbus Connect

- Discovers screens on the local network via mDNS and authenticates peers with **pinned Ed25519 mutual TLS** certificates (`connect_paired_devices`), with ephemeral Sync presence as fallback.
- Pairing runs OPAQUE (`opaque-ke`, `nimbus-connect/2`) with the 6-digit code as the password and both certificate fingerprints, as each side sees them in TLS, as the identities. The code never crosses the network, and someone relaying between two devices fails. A code lasts 5 minutes, allows 5 attempts and pairs one device. Code generation propagates `getrandom` errors.
- Versions that pair with `nimbus-connect/1` can't pair with this one; update both. Upgrading clears earlier pairings, since their codes could have been intercepted.
- Playback handoff sends media/source identifiers—never raw stream URLs or auth tokens—and enforces receiver PIN lock gates before accepting commands.

## Nimbus OS & Kiosk Mode

- The unprivileged `nimbus` kiosk user has a locked password (`passwd -l`) and no `sudo` group membership. Passwordless autologin is restricted strictly to `tty1` via PAM (`pam_succeed_if.so`).
- System controls run under a scoped Polkit rule (`50-nimbus-kiosk.rules`) restricted to local active sessions of user `nimbus` (NetworkManager Wi-Fi, `login1` idle/sleep inhibit, suspend/reboot/power-off, and starting `nimbus-rauc-update.service`). Read-only RAUC D-Bus status queries use `50-nimbus-rauc-readonly.conf`.
- Kiosk Settings and Extensions PIN locks are enforced in the desktop backend (`src-tauri/src/kiosk.rs`), not just hidden in React.

## Not yet covered

- Script-based providers — deliberately unsupported; would need a sandboxed runtime.
