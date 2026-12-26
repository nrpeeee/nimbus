# Provider protocols

Nimbus speaks three provider protocols. The UI treats results from all three uniformly.

## Stremio add-ons

Implemented per <https://stremio.github.io/stremio-addon-sdk/protocol.html>:

- Install from `…/manifest.json` (also accepts pasted `stremio://` links; OS-level 1-click `stremio://` browser handlers are not registered yet).
- Resources: `catalog`, `meta`, `stream`, `subtitles` (string or object form, with `types` and `idPrefixes`). `addon_catalog` is ignored.
- Catalog extras: `search`, `genre`, `skip`, including `extraRequired`.
- Requests: `{base}/{resource}/{type}/{id}[/{extra}].json`, components encoded like `encodeURIComponent`, so an id can't escape its path segment.
- Streams: `url` (playable), `infoHash` (playable with the bundled torrent engine; listed but unplayable in builds built without it), `ytId` (listed, not playable), `externalUrl` (listed with a copy-link action). `behaviorHints.proxyHeaders.request` headers pass through the header allowlist.
- `behaviorHints.configurationRequired` shows as **Needs configuration**.

## Nimbus provider API v1

Declarative, versioned and testable. JSON schema: [`schemas/custom-provider-v1.json`](../schemas/custom-provider-v1.json).

```
GET /v1/manifest
GET /v1/catalogs/{catalog_id}/items?type=movie&skip=0[&search=…][&genre=…]
GET /v1/media/{media_id}?type=movie
GET /v1/media/{media_id}/streams?type=series[&video={video_id}]
GET /v1/media/{media_id}/subtitles?type=series[&video={video_id}]
```

`media_id` is the canonical `namespace:value` form, percent-encoded (`imdb%3Att0111161`).

### Manifest

```json
{
  "protocol": "nimbus-provider/1",
  "id": "com.example.films",
  "name": "Example Films",
  "version": "1.2.0",
  "description": "…",
  "logo": "https://…/logo.png",
  "types": ["movie", "series"],
  "resources": ["catalog", "meta", "stream", "subtitles"],
  "idNamespaces": ["imdb"],
  "catalogs": [
    { "id": "new", "type": "movie", "name": "New releases", "search": true, "genres": ["Drama"], "genreRequired": false }
  ],
  "auth": { "required": false },
  "streams": { "expiringUrls": true }
}
```

- `idNamespaces` limits which ids Nimbus asks about. Omit it to be asked about everything.
- `streams.expiringUrls: true` tells Nimbus never to persist your URLs (they're never synced anyway) and to show **Expiring link**.

### Responses

```json
// /v1/catalogs/{id}/items
{ "items": [ { "id": "imdb:tt0111161", "type": "movie", "name": "…", "poster": "https://…", "releaseInfo": "1994", "rating": 9.3, "genres": ["Drama"], "description": "…" } ],
  "hasMore": true }

// /v1/media/{id}  (null when unknown)
{ "media": { "id": "imdb:tt123", "type": "series", "name": "…", "posterShape": "poster", "background": "https://…/still.jpg",
             "logo": "https://…/logo.png", "runtime": "50m", "cast": [], "directors": [],
             "videos": [ { "id": "imdb:tt123:1:1", "title": "Pilot", "season": 1, "episode": 1, "released": "2022-01-01", "overview": "…" } ] } }

// /v1/media/{id}/streams
{ "streams": [ { "url": "https://cdn/…", "name": "1080p", "description": "Film.1080p.WEB-DL", "filename": "…", "sizeBytes": 1500000000,
                 "bingeGroup": "example-1080", "headers": { "Referer": "https://…" },
                 "subtitles": [ { "id": "en", "url": "https://…/en.vtt", "lang": "eng", "label": "English" } ] } ] }
```

Malformed list items are skipped. Strings, lists and bodies are bounded (see `crates/domain/src/limits.rs`). Only `http`/`https` URLs are accepted anywhere.

## Native Jellyfin adapter (`crates/jellyfin-adapter`)

Connects directly to self-hosted Jellyfin servers over `SafeHttpClient` (enforcing the same per-host LAN approval rules as extensions):

- **Authentication:** Username/password sign-in or API key, sent strictly via the `Authorization: MediaBrowser Client="Nimbus", Device="Nimbus", DeviceId="<uuid>", Version="...", Token="..."` header (never `?api_key=` query strings). `DeviceId` is derived from a sanitized per-install UUID to prevent session collisions.
- **Secret isolation:** Access tokens are stored in the OS credential store (desktop) or Android Keystore—never synced and never leaked across IPC (`StreamsView::sanitized_for_client()`).
- **Subtitles:** Subtitle auth headers are attached **only** when the subtitle URL shares the exact origin (`same_origin`) of the configured Jellyfin server.
- **Catalog & ranking integration:** Exposes Jellyfin libraries as catalogs, supports cross-ID stream merging across IMDb/TMDB/TVDB IDs, and boosts local personal-server direct-play streams in ranking.

## Testing your provider

`crates/test-fixtures` serves the same catalog over both protocols and is a working reference. `crates/application/tests/provider_contract.rs` shows how to assert two adapters agree.
