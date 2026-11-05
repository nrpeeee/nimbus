# ADR 0002: The UI refers to sources by id, never by URL

**Status:** accepted

## Context
The webview renders provider-controlled text and images. If it could pass a URL to `play`, any webview compromise would become "make the native player open this address".

## Decision
`streams()` caches ranked sources in the core under a stable FNV-1a id (provider + source). `play(stream_id)` looks the source up there, re-checks it against the network policy, resolves redirects, and only then calls the player.

## Consequences
- After a restart the cache is empty, so the UI must reload sources (it does, from the details page).
- Expiring URLs are never stored; they live only in memory for the session.
