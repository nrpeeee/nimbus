# ADR 0003: Self-hosted sync, last-writer-wins by event time

## Context

Phase 7 adds optional account sync. Requirements from the plan: no account needed for local use, standard OIDC instead of our own password handling, a durable client outbox, tombstones, a deterministic conflict policy that an old offline event can't defeat, device revocation and account deletion.

## Decision

- **Self-hosted** service (Axum + PostgreSQL) behind any OIDC provider the user runs. Clients discover everything from the server URL (`/v1/client-config` → issuer discovery).
- **Per-record state, not an event log.** The server keeps the current state of each favorite, progress row and settings field. Operations carry the device's event time; the record with the greater `(event time, device id)` wins. The same comparison (`nimbus_sync_protocol::Stamp`) runs on the server and when the client applies pulled records.
- **Per-field settings** so concurrent edits of different settings both survive.
- **Cursors are per-user sequence numbers** assigned under a row lock on the user and read in a repeatable-read snapshot, so cursor-following can't skip changes.
- **Outbox compaction**: only the newest pending change per record is sent, which bounds traffic after long offline periods.

## Consequences

- Correct for this data: each record has a single natural owner value, and "most recent action wins" is what users expect for favorites, progress and preferences.
- Device clocks matter. Future timestamps are clamped to the server's clock (+5 min); a device with a slow clock can lose to older actions from others. Acceptable for media-library data.
- No history is kept server-side beyond the current state; that keeps storage and the deletion story simple.
- The TV needs a provider with the device authorization grant (authentik, ZITADEL, Keycloak and the hosted ones support it).
