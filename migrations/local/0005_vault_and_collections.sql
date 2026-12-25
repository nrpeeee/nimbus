-- Schema 5: zero-knowledge encrypted extension vault and first-class per-profile collections & ratings.

CREATE TABLE extension_vault (
    id              INTEGER PRIMARY KEY CHECK (id = 1),
    ciphertext_b64  TEXT NOT NULL,
    nonce_b64       TEXT NOT NULL,
    salt_b64        TEXT NOT NULL,
    kdf_iters       INTEGER NOT NULL CHECK (kdf_iters BETWEEN 100000 AND 1000000),
    updated_at      TEXT NOT NULL,
    revision        INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE collections (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL,
    revision    INTEGER NOT NULL DEFAULT 1,
    deleted_at  TEXT                        -- tombstone so sync can't resurrect deleted collections
);

CREATE TABLE collection_items (
    collection_id  TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    media_id       TEXT NOT NULL REFERENCES media_items(id),
    added_at       TEXT NOT NULL,
    updated_at     TEXT NOT NULL,
    revision       INTEGER NOT NULL DEFAULT 1,
    deleted_at     TEXT,                    -- tombstone so sync can't resurrect removed items
    PRIMARY KEY (collection_id, media_id)
);
CREATE INDEX collection_items_media_idx ON collection_items(media_id);

CREATE TABLE ratings (
    media_id    TEXT PRIMARY KEY REFERENCES media_items(id),
    stars       INTEGER CHECK (stars IS NULL OR (stars >= 1 AND stars <= 5)),
    updated_at  TEXT NOT NULL,
    revision    INTEGER NOT NULL DEFAULT 1,
    deleted_at  TEXT                        -- tombstone when a rating is cleared
);
