# Database

Local SQLite, schema in [`migrations/local/`](../migrations/local/) (`0001_init.sql` through `0006_nimbus_connect.sql`). The version is tracked in `PRAGMA user_version`. Migrations run in order, each in its own transaction. A database from a newer app version is refused instead of being modified.

| Table | Purpose |
|---|---|
| `media_items` | Summary snapshot of every title touched (library works offline) |
| `provider_installs` | Validated manifest, URL, enabled flag, priority order |
| `favorites` | Revisioned; removal sets `deleted_at` (tombstone) so sync can't resurrect it; `updated_at` is the event time sync compares |
| `playback_progress` | One row per movie or episode: ms position/duration, completed, revision, hidden flag and `hidden_at` |
| `user_preferences` | Revisioned key/value (JSON) |
| `sync_outbox` | Pending operations with unique `operation_id` (the idempotency key) |
| `sync_state` | Sync device id (replaced if the device is revoked), server cursor, last success |
| `pref_clock` | When each synced settings field last changed, for per-field merging |
| `metadata_cache` | Catalog and details cache with expiry; stale rows serve as an offline fallback |
| `extension_vault` | Single-row (`id = 1`) zero-knowledge PBKDF2 + AES-256-GCM encrypted extension vault blob (`0005`) |
| `collections` | Per-profile named collections with revision and `deleted_at` tombstone (`0005`) |
| `collection_items` | Membership rows joining `collections` and `media_items` with `deleted_at` tombstone (`0005`) |
| `ratings` | Per-profile 1–5 star ratings per `media_id` with `deleted_at` tombstone (`0005`) |
| `connect_paired_devices` | Nimbus Connect paired peer Ed25519 certificate fingerprints (`0006`) |

Writes that change user data insert their outbox entry **in the same transaction**. `local-store` tests force the outbox insert to fail and check that the progress row rolled back too.

WAL mode, `foreign_keys=ON`, `synchronous=NORMAL`, 5 s busy timeout.

- Schema 2 (`0002_sync.sql`) adds what the sync engine needs to merge remote changes.
- Schema 3 (`0003_indexes.sql`) adds query indexes.
- Schema 4 (`0004_constraints_and_indexes.sql`) adds indexes and keeps `favorites.updated_at` filled in. Since then a new outbox entry replaces a pending one for the same record as it is written, so the outbox can't outgrow the library, signed in or not. `metadata_cache` rows are deleted 30 days after they expire.
- Schema 5 (`0005_vault_and_collections.sql`) adds `extension_vault`, `collections`, `collection_items`, and `ratings` (with `kdf_iters BETWEEN 100000 AND 1000000` and `stars BETWEEN 1 AND 5`).
- Schema 6 (`0006_nimbus_connect.sql`) adds `connect_paired_devices`.

## Sync server (PostgreSQL)

Schema in [`migrations/sync/`](../migrations/sync/) (`0001_init.sql`, `0002_session_revocation.sql`, `0003_profiles.sql`, `0004_revocations_outlive_accounts.sql`, `0005_vault_and_collections.sql`, `0006_nimbus_connect.sql`), applied by the server on start (sqlx migrations). `0006_nimbus_connect.sql` is intentionally a `SELECT 1;` no-op because Nimbus Connect presence and command relay are ephemeral and in-memory.

| Table | Purpose |
|---|---|
| `users` | One row per (issuer, subject) from the identity provider; `change_seq` is the user's change counter |
| `devices` | Registered devices; `revoked_at` retires an id for good; `session_id` is the identity-provider session (`sid`) it last used |
| `ended_sessions` | Identity-provider sessions ended by removing a device, and when, under a hash of issuer, subject and session; registering under one needs a newer password entry. Not removed with the account; expires a year after it was last tried |
| `favorites`, `playback_progress`, `user_preferences` | Current state per record: event time, device, revision and the `seq` it last changed at |
| `progress_hides` | "Removed from Continue Watching" per title, so it also covers progress that arrives late |
| `extension_vaults` | Per-user zero-knowledge encrypted extension vault ciphertext, nonce, salt, and `kdf_iters` (`0005`) |
| `collections`, `collection_items`, `ratings` | Per-`(user_id, profile_id)` collections, memberships, and 1–5 star ratings with tombstones (`0005`) |
| `sync_operations` | Operation ids seen (idempotency), pruned after 30 days |
| `device_cursors` | Where each device last read up to (actively updated and cleaned up in `apps/sync-server/src/db.rs`) |
| `account_deletion_jobs` | Record that a deletion ran, with no identifying data (actively inserted on account deletion in `apps/sync-server/src/db.rs`) |

Every row is owned by a user and every query filters on the user id from the verified token. Writes lock the user's row, so sequence numbers are gap-free and in commit order.
