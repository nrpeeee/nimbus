# Security

Provider manifests, responses, stream URLs, subtitle URLs and (later) sync payloads are all untrusted.

## Network policy (`crates/security`)

Every outbound request from the core goes through `SafeHttpClient`, which applies `NetworkPolicy` three times:

1. **The URL as written.** Only `http`/`https`; no credentials in the URL; length-capped. IP literals are classified (including IPv4-mapped IPv6, NAT64, and integer/hex forms normalized by the URL parser). `localhost`, `*.localhost` and metadata host names are refused.
2. **Every DNS answer.** A custom resolver filters the addresses a name resolves to, so the address checked is the address connected to. A public name that resolves to `127.0.0.1` (DNS rebinding) fails.
3. **Every redirect hop.** Redirects are followed manually (max 5) and each `Location` is checked like a new URL.

Blocked by default: loopback, private (RFC 1918, ULA), link-local, carrier-grade NAT, reserved, multicast, unspecified. **Cloud metadata addresses (`169.254.169.254`, `fd00:ec2::254`, …) are blocked even if approved.**

Local servers the user runs (a NAS, a self-hosted add-on) are allowed per host, optionally per port, under **Settings → Network**, or through the one-click prompt when adding an add-on. Approvals are device-local and never synced. A domain approved for one port is refused on other ports.

The client ignores proxy environment variables, because a proxy would resolve names itself and bypass the DNS check.

Responses are size-capped while streaming (manifest 512 KB, catalog 4 MB, meta 8 MB). Requests time out.

## Playback

- The UI references sources by id; the core looks up the URL. The webview never supplies a URL to the player.
- Before playback the core resolves redirects itself (validating each hop) and gives mpv the final URL.
- mpv is started with `config=no`, `load-scripts=no`, `ytdl=no` (no yt-dlp execution), no auto-loading of local subtitle/audio files, and an FFmpeg `protocol_whitelist` of network protocols only. A test proves an HTTP-served HLS playlist pointing at `file://` can't play.
- Provider-requested headers pass an allowlist (`User-Agent`, `Referer`, `Origin`, `Cookie`, `Authorization`, `Accept-Language`) and reject control characters.
- `$` is stripped from titles passed to mpv's window title (property expansion).

## Desktop shell

- Each command is declared in `build.rs` and granted to the `main` window only via `capabilities/default.json`. No filesystem, shell or HTTP plugins are enabled.
- CSP: scripts from the app only; images may load from http(s) (posters); `connect-src` is IPC only.
- Command arguments deserialize into validated domain types (`MediaId`, `MediaType`, …).

## Android TV

- Add-on, catalog, metadata and stream requests all go through the Rust core, so the network policy (blocked metadata addresses, private and loopback addresses only after approval, redirect checks) is the same as desktop.
- Cleartext HTTP is allowed in `network_security_config.xml` because home-server add-ons and streams are often plain HTTP. Which hosts are reachable is the core's decision, not Android's.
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
- Synced data is deliberately small: no add-on URLs, stream links, network approvals, or poster URLs that could carry a secret. Every operation is validated (sizes, ranges, key allowlist) and future timestamps are clamped.
- Revoked device ids are never accepted again; "Delete cloud data" removes the account's rows in one transaction.
- The test identity provider in `test-fixtures` has its signing key in the repository. It's for tests and local trials only.

## Crash reports

Panics (Rust) and uncaught exceptions (Kotlin) are written to a local `crash-reports/` folder only. Reports are redacted before they touch disk: URLs reduced the same way as logs, JWTs, bearer tokens, `token=`/`api_key=`/`password=`-style values, long key-like strings and the home folder path replaced. Tests feed real-looking add-on URLs and tokens through both redactors.

## Not yet covered

- Credential storage for add-ons that need configuration — will use the same OS credential store as sync.
- Script-based providers — deliberately unsupported; would need a sandboxed runtime.
