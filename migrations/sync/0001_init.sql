-- Nimbus sync service (PostgreSQL), schema 1.
-- Every user-owned row carries user_id; every query filters on it.
-- Changes get a per-user sequence number (users.change_seq, advanced while
-- the user row is locked), which is what change cursors point into.

CREATE TABLE users (
    id            uuid PRIMARY KEY,
    issuer        text NOT NULL,
    subject       text NOT NULL,
    display_name  text,
    created_at    timestamptz NOT NULL DEFAULT now(),
    change_seq    bigint NOT NULL DEFAULT 0,
    UNIQUE (issuer, subject)
);

CREATE TABLE devices (
    user_id       uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    id            uuid NOT NULL,
    name          text NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    platform      text NOT NULL CHECK (length(platform) BETWEEN 1 AND 40),
    created_at    timestamptz NOT NULL DEFAULT now(),
    last_seen_at  timestamptz NOT NULL DEFAULT now(),
    revoked_at    timestamptz,               -- a revoked id is never accepted again
    PRIMARY KEY (user_id, id)
);

CREATE TABLE favorites (
    user_id       uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    media_id      text NOT NULL,
    media         jsonb NOT NULL,            -- SyncMedia
    favorite      boolean NOT NULL,          -- false = tombstone
    at            timestamptz NOT NULL,      -- when it happened on the device
    device_id     uuid NOT NULL,
    revision      bigint NOT NULL,
    seq           bigint NOT NULL,
    updated_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, media_id)
);
CREATE INDEX favorites_seq ON favorites (user_id, seq);

CREATE TABLE playback_progress (
    user_id       uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    media_id      text NOT NULL,
    video_id      text NOT NULL,             -- '' for movies
    media         jsonb NOT NULL,
    video_title   text,
    position_ms   bigint NOT NULL CHECK (position_ms >= 0),
    duration_ms   bigint NOT NULL CHECK (duration_ms >= 0),
    completed     boolean NOT NULL,
    at            timestamptz NOT NULL,
    device_id     uuid NOT NULL,
    hidden_at     timestamptz,               -- hidden from Continue Watching
    revision      bigint NOT NULL,
    seq           bigint NOT NULL,
    updated_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, media_id, video_id)
);
CREATE INDEX playback_progress_seq ON playback_progress (user_id, seq);

-- "Remove from Continue Watching" per title, kept so it also covers progress
-- for that title that arrives later but happened earlier.
CREATE TABLE progress_hides (
    user_id       uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    media_id      text NOT NULL,
    at            timestamptz NOT NULL,
    device_id     uuid NOT NULL,
    PRIMARY KEY (user_id, media_id)
);

CREATE TABLE user_preferences (
    user_id       uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    key           text NOT NULL,
    value         jsonb NOT NULL,
    at            timestamptz NOT NULL,
    device_id     uuid NOT NULL,
    revision      bigint NOT NULL,
    seq           bigint NOT NULL,
    updated_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, key)
);
CREATE INDEX user_preferences_seq ON user_preferences (user_id, seq);

-- Idempotency: one row per operation id the user has sent.
CREATE TABLE sync_operations (
    user_id       uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    operation_id  uuid NOT NULL,
    device_id     uuid NOT NULL,
    status        text NOT NULL,
    revision      bigint,
    received_at   timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, operation_id)
);
CREATE INDEX sync_operations_received ON sync_operations (received_at);

CREATE TABLE device_cursors (
    user_id       uuid NOT NULL,
    device_id     uuid NOT NULL,
    cursor        bigint NOT NULL,
    updated_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, device_id),
    FOREIGN KEY (user_id, device_id) REFERENCES devices (user_id, id) ON DELETE CASCADE
);

-- Audit trail for "delete my cloud data". Holds no identifying data.
CREATE TABLE account_deletion_jobs (
    id              uuid PRIMARY KEY,
    requested_at    timestamptz NOT NULL,
    completed_at    timestamptz,
    records_deleted bigint NOT NULL DEFAULT 0
);
