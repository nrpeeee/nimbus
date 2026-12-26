# Account sync

Sync is optional. Without it, Nimbus keeps everything on the device. With it, favorites, watch progress, "removed from Continue Watching" and settings follow you between the desktop app and the TV through **your own** sync server.

```
Desktop app ─┐                         ┌─ your identity provider (OIDC)
             ├─ HTTPS ─ nimbus-sync ───┤     signs you in, issues tokens
Android TV ──┘          (Axum)         └─ PostgreSQL
```

## What syncs

| Synced | Never leaves the device |
|---|---|
| Favorites (and removals) | Plaintext installed extension URLs and API keys (use the encrypted Extension Vault instead) |
| Watch progress per movie/episode, completed flag | Stream links, subtitles, anything from a provider |
| "Remove from Continue Watching", marking watched / not watched, removing from history (these are ordinary progress changes) | Approved local hosts (they describe *this* network) |
| Settings: quality, codec / HDR / bitrate preferences, languages, quick play, autoplay next, theme | Hardware decoding, buffering, subtitle appearance, torrent cache budget, and remembered subtitle delays (they describe *this* machine) |
| Profiles (name, color, deletions; PINs never sync) | Profile PINs and Jellyfin tokens |
| Extension Vault (client-side PBKDF2 + AES-256-GCM ciphertext only) | Vault passphrase and plaintext extension backup |
| Collections, collection items, and 1–5 star ratings (per profile; *backend complete, UI controls partial*) | Poster URLs that might carry a secret (query strings, long or key-like path segments) |
| A small summary per title (name, type, year, poster) so other devices can show it before fetching anything | |

## Profiles and sync

Every profile syncs. Each extra profile (Settings → Profiles) keeps its saved titles, history and settings in its own database file under `profiles/` in the data folder and its own queue of changes; the sync engine sends each queue tagged with the profile's id, so the server keeps each profile's library apart. The profile list itself (id, name, color, and deletions) syncs too, so a profile made on one device appears on the others.

- **PINs never leave the device.** A profile that arrives from another device has no PIN until you set one here.
- **Deleting a profile deletes it everywhere**, including its library on the server. A device that was offline and still sends changes for it has them refused (`superseded`); a device that was using it moves to the main profile.
- **Renames and colors** merge like everything else: the newest change wins.
- **Limits:** 32 profiles per account on the server, and the app's own limit per device; a profile beyond this device's limit stays on the server and isn't shown here.
- Extensions, network approvals and the sync account belong to the device, not to a profile. "Delete cloud data" removes every profile's data.

**Compatibility.** A server advertises profile support with `"features": ["profiles"]` in `/v1/client-config`, and the app re-reads that once per run. Against an older server, only the main profile syncs and other profiles' changes wait in their queues. Old apps keep working against a new server: without `?profiles=1` the server sends only the main profile's records, exactly as before. The first time a device syncs with profile support, it queues every profile's whole library and reads the account from the start once.

## How changes merge

Every local change is written together with an outbox entry in one SQLite transaction. A sync cycle pushes the outbox (which holds only the newest change per record), then pulls everything after its cursor.

The server and the apps apply the same rule (`crates/sync-protocol`):

- **Last writer wins by event time**: the time the change happened on the device, not when it reached the server. A change that sat offline for a day loses to anything done since. Ties go to the higher device id, so every server agrees.
- **Tombstones**: removing a favorite is stored as a removal, so an old copy of "add" can't bring it back.
- **Progress** follows the same rule, so a delayed position update from an old session can't move you backwards, while deliberately starting over (a newer event) does.
- **Hiding** from Continue Watching covers progress recorded *before* the hide, including progress for that title that arrives later; watching again afterwards brings the title back.
- **Settings merge per field**: changing the theme on the TV and the audio language on the desktop at the same time keeps both.
- **Clock skew**: events stamped more than 5 minutes in the future are clamped to the server's clock, so a device with a fast clock can't win every conflict.
- **Idempotency**: every operation carries a unique id; sending it again (after a timeout, say) is answered with the original result.

Signing in on a device uploads its whole local library into the account (the merge rules make that safe to repeat), then downloads the account. Local settings that were never changed are uploaded with the oldest possible time, so a fresh install doesn't overwrite your account's settings with defaults.

Cycles run about 2 seconds after a local change, every minute while signed in, and with exponential backoff and jitter after network errors. Offline changes simply wait in the outbox.

## Signing in

Both apps are OAuth public clients: there is no client secret to steal.

- **Desktop**: authorization code + PKCE (S256). The app opens your browser and receives the result on a one-time `http://127.0.0.1:<random port>/callback` listener (RFC 8252), checking the `state` parameter.
- **Android TV**: the device authorization grant (RFC 8628). The TV shows a code and a QR code; you approve on your phone and the TV notices on its own.

The refresh token is stored in the OS credential store: Windows Credential Manager, the macOS Keychain, the Secret Service on Linux (falls back to an AES-256-GCM encrypted file with machine-bound HKDF-SHA256 key and `0700`/`0600` permissions if there is none, e.g. bare WSL), or on Android encrypted with a key held in the Android Keystore. Access tokens stay in memory. Refresh tokens are rotated when the provider rotates them.

`SyncClient::discover()` enforces `matches_idp_origin` and blocks HTTPS → HTTP downgrades on `token`, `authorization`, `device_authorization`, and `revocation` endpoints returned by the identity provider's discovery document.

The server validates every access token's signature (keys from the provider's JWKS, refetched when a new key id appears), issuer, audience and expiry, and only accepts asymmetric algorithms. The user id comes from the token, never from the request.

## Devices

Each install registers a device (name and platform). **Settings → Sync → Devices** lists them; removing one signs it out. Its "last seen" time is updated at most every 5 minutes, so the server isn't writing to the database on every request. A removed device id is never accepted again: that device keeps its library and can sign in again as a new device.

Signing out on a device retires only that device, and hands its refresh token back to the identity provider if the provider supports that (`revocation_endpoint`, RFC 7009). The next sign-in from the same browser works as usual.

Removing *another* device also ends the identity-provider session it signed in with, when the provider names sessions in its access tokens (the `sid` claim; Keycloak does). Otherwise whoever holds that device's refresh token could register a fresh device id and carry on. After a removal:

- Other devices of the account that signed in through the same session are signed out too. That happens when two desktop apps signed in through the same browser while it was still logged in to the provider.
- Registering a device with that session's tokens needs an ID token showing the password was entered again since (`auth_time`). The desktop app asks the provider for the password (`prompt=login`) on the next browser sign-in after it was signed out, so for the person at that computer it's just one password entry. A TV code approved in a browser that's still logged in carries the old session; sign out of the provider in that browser first.
- Without a `sid` claim (for example Auth0 access tokens), removal works per device id only, as before. Ending the session at the provider is then the way to cut a device off completely.

Reading the account or deleting its data needs a registered device that is still signed in, so a removed device can do neither.

**Delete cloud data** removes everything the server holds for the account (an `account_deletion_jobs` row records that it happened, with no identifying data) and signs every device out. Devices keep their own libraries. Which sessions were ended by removing a device is kept, as hashes that name nobody, so deleting data doesn't give a removed device its access back.

## Running a server

You need a host with Docker, a domain for the sync server (e.g. `sync.example.com`) with TLS in front, and an OpenID Connect provider.

### 1. Identity provider

Any OIDC provider that issues **JWT access tokens** and **refresh tokens** works. For the TV, it must also support the **device authorization grant**. Self-hosted options that do: [authentik](https://docs.goauthentik.io/add-secure-apps/providers/oauth2/device_code/), [ZITADEL](https://zitadel.com/docs/guides/integrate/login/oidc/device-authorization) and Keycloak.

authentik, for example:

1. **Applications → Providers → Create → OAuth2/OpenID Provider**
   - Client type: **Public**
   - Redirect URIs (regex): `http://127\.0\.0\.1:\d+/callback`
   - Scopes: include `openid`, `profile`, `email`, `offline_access`
2. Create an **Application** for it with slug `nimbus`. The issuer is then `https://auth.example.com/application/o/nimbus/`.
3. For TV sign-in: create a flow (designation *Stage Configuration*, authentication *Require authentication*) and set it as **System → Brands → default brand → Default code flow**.

authentik access tokens carry the client id as `aud`, which is the server's default.

Keycloak:

1. Create a realm (e.g. `nimbus`). The issuer is then `https://auth.example.com/realms/nimbus`.
2. **Clients → Create client**, Client ID `nimbus`:
   - **Client authentication: Off** (public client).
   - Tick **Standard flow** and, for the TV, **OAuth 2.0 Device Authorization Grant**. Direct access grants aren't needed.
   - **Valid redirect URIs:** `http://127.0.0.1/callback`. Keycloak ignores the port for loopback addresses, which is what the desktop app's random port needs.
3. **Put the client id in the access token's audience.** Keycloak doesn't by default, and the server then rejects every token (`auth: token rejected: InvalidAudience` in its log). Either open **Clients → nimbus → Client scopes → nimbus-dedicated → Configure a new mapper → Audience**, or create a client scope with that mapper; then set *Included Client Audience* to `nimbus` and *Add to access token* on. A separate scope must be attached to the client (**Clients → nimbus → Client scopes → Add client scope**) as **Default**: a realm-level "Default" type only applies to clients created afterwards, and an *Optional* scope isn't included because the apps don't ask for it.
4. Check before signing in: **Clients → nimbus → Client scopes → Evaluate**, pick a user, **Generated access token**: `aud` must contain `nimbus`.

### 2. The server

```bash
cd deploy/sync
cp .env.example .env     # set POSTGRES_PASSWORD, OIDC_ISSUER, OIDC_CLIENT_ID
docker compose up -d --build
docker compose logs -f sync
```

The server listens on `127.0.0.1:8787`. Put your reverse proxy in front of it:

```caddy
sync.example.com {
    reverse_proxy 127.0.0.1:8787
}
```

```nginx
server {
    listen 443 ssl http2;
    server_name sync.example.com;
    # ssl_certificate ... (certbot)
    location / {
        proxy_pass http://127.0.0.1:8787;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        client_max_body_size 2m;
    }
}
```

Check it: `curl https://sync.example.com/v1/client-config` should show your issuer and client id.

| Variable | Default | |
|---|---|---|
| `DATABASE_URL` | (required) | PostgreSQL connection string |
| `OIDC_ISSUER` | (required) | Must match the provider's discovery document |
| `OIDC_CLIENT_ID` | (required) | The public client the apps use |
| `OIDC_AUDIENCE` | client id | Expected `aud` in access tokens |
| `OIDC_REQUEST_AUDIENCE` | none | `audience` parameter the apps send (Auth0) |
| `OIDC_SCOPES` | `openid profile offline_access` | |
| `OIDC_ALLOW_HTTP` | off | Allow an `http://` issuer. Local testing only |
| `NIMBUS_SYNC_BIND` | `0.0.0.0:8080` | |

Migrations run on start. Operation ids older than 30 days are pruned daily.

### 3. The apps

**Settings → Sync**: enter `https://sync.example.com`, **Connect**, then **Sign in** (desktop) or **Sign in** and scan the code (TV). Plain `http://` is accepted only for loopback and private-network addresses, for a server at home.

### Backups

```bash
docker compose exec db pg_dump -U nimbus -Fc nimbus > nimbus-$(date +%F).dump
# restore: docker compose exec -T db pg_restore -U nimbus -d nimbus --clean < nimbus-YYYY-MM-DD.dump
```

## Trying it locally

```bash
eval "$(scripts/test-postgres.sh)"                       # throwaway PostgreSQL on :55432
psql "$NIMBUS_TEST_DATABASE_URL" -c 'CREATE DATABASE nimbus_dev'
cargo run -p nimbus-test-fixtures -- --idp 7879          # mock extension + TEST identity provider
OIDC_ISSUER=http://127.0.0.1:7879 OIDC_ALLOW_HTTP=1 OIDC_CLIENT_ID=nimbus-app \
  OIDC_AUDIENCE=nimbus-sync OIDC_REQUEST_AUDIENCE=nimbus-sync NIMBUS_SYNC_BIND=127.0.0.1:8787 \
  DATABASE_URL=postgres://nimbus@127.0.0.1:55432/nimbus_dev cargo run -p nimbus-sync-server
```

Then use `http://127.0.0.1:8787` as the sync server. The test provider signs you in without a password; approve TV codes at `http://127.0.0.1:7879/device?user_code=CODE`. Add `--lan` to the mock to reach it from a TV. Its signing key is published in this repository: never point a real server at it.

### Locally with Docker and Keycloak

`deploy/sync/compose.local-keycloak.yaml` runs the real server image against a Keycloak on the same machine over plain http, for trying the whole setup before deploying it:

```bash
docker run -d --name keycloak -p 8081:8080 \
  -e KC_BOOTSTRAP_ADMIN_USERNAME=admin -e KC_BOOTSTRAP_ADMIN_PASSWORD=admin \
  quay.io/keycloak/keycloak:latest start-dev
# set up the realm and client as above, plus a user, at http://127.0.0.1:8081
cd deploy/sync
cp .env.example .env    # POSTGRES_PASSWORD, OIDC_ISSUER=http://127.0.0.1:8081/realms/nimbus, OIDC_CLIENT_ID=nimbus
docker compose -f compose.yaml -f compose.local-keycloak.yaml up -d --build
```

Then use `http://127.0.0.1:8787` as the sync server. Notes from running it under WSL2 with the app on Windows:

- Use `127.0.0.1` everywhere, not `localhost`: Windows resolves `localhost` to IPv6 first, which WSL doesn't forward to every service, and the issuer must be spelled the same way for the app, the browser and the server.
- If the image build fails with "Temporary failure in name resolution", Docker inside WSL can't reach WSL's DNS forwarder: put `{"dns":["1.1.1.1","8.8.8.8"]}` in `/etc/docker/daemon.json` and restart Docker (which also stops other containers, Keycloak included: `docker start keycloak`).
- The override shares the host's network with the server so that `127.0.0.1:8081` means the same Keycloak inside the container as on the computer; that's also why it binds `0.0.0.0:8787`. Don't use it for a real deployment.

## Tests

```bash
eval "$(scripts/test-postgres.sh)"
cargo test -p nimbus-sync-server     # API: auth, merging, cursors under concurrent pushes, revocation, deletion, profiles
cargo test -p nimbus-application --test sync_e2e   # two app instances syncing end to end, extra profiles included
```

Without `NIMBUS_TEST_DATABASE_URL` these tests skip themselves.

## API

`nimbus-sync/1`, JSON, described in [sync-api.yaml](sync-api.yaml). All endpoints except `/healthz` and `/v1/client-config` need `Authorization: Bearer <access token>`; sync endpoints also need `X-Nimbus-Device: <registered device id>`.

| | |
|---|---|
| `GET /v1/client-config` | Issuer, client id, scopes, features (`profiles`) |
| `POST /v1/devices/register` | Register or rename this device |
| `GET /v1/devices` | This account's devices |
| `DELETE /v1/devices/{id}` | Revoke a device |
| `POST /v1/sync/changes` | Push up to 500 operations (each may name a `profile`) |
| `GET /v1/sync/changes?cursor=` | Records changed after the cursor (pages of up to 500); supports `&profiles=1`, `&vault=1`, and `&collections=1` |
| `GET /v1/sync/snapshot` | Same, from the beginning |
| `GET /v1/account` | Display name and counts (needs a signed-in device) |
| `DELETE /v1/account/data` | Delete everything for this account (needs a signed-in device) |

Change cursors are per-user sequence numbers assigned while the user's row is locked, and reads happen in one repeatable-read snapshot, so a client following cursors can't skip a change, even with several devices pushing at once (tested).
