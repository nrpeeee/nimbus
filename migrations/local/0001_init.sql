-- Nimbus local database, schema version 1.
-- Timestamps are RFC 3339 UTC strings; positions and durations are integer milliseconds.

CREATE TABLE media_items (
    id            TEXT PRIMARY KEY,          -- canonical MediaId, e.g. imdb:tt0111161
    media_type    TEXT NOT NULL,
    title         TEXT NOT NULL,
    summary_json  TEXT NOT NULL,             -- MediaSummary snapshot for offline library views
    cached_at     TEXT NOT NULL
);

CREATE TABLE provider_installs (
    provider_id   TEXT PRIMARY KEY,
    protocol      TEXT NOT NULL,             -- stremio | nimbusV1
    manifest_url  TEXT NOT NULL,
    manifest_json TEXT NOT NULL,             -- validated ProviderManifest
    enabled       INTEGER NOT NULL DEFAULT 1,
    position      INTEGER NOT NULL,
    config_json   TEXT NOT NULL DEFAULT '{}',
    installed_at  TEXT NOT NULL
);

CREATE TABLE favorites (
    media_id      TEXT PRIMARY KEY REFERENCES media_items(id),
    created_at    TEXT NOT NULL,
    revision      INTEGER NOT NULL,
    deleted_at    TEXT                       -- tombstone: removed favorites stay so sync can't resurrect them
);

CREATE TABLE playback_progress (
    media_id      TEXT NOT NULL REFERENCES media_items(id),
    video_id      TEXT NOT NULL DEFAULT '',  -- '' for movies, episode id for series
    video_title   TEXT,
    position_ms   INTEGER NOT NULL CHECK (position_ms >= 0),
    duration_ms   INTEGER NOT NULL CHECK (duration_ms >= 0),
    completed     INTEGER NOT NULL DEFAULT 0,
    updated_at    TEXT NOT NULL,
    revision      INTEGER NOT NULL,
    hidden        INTEGER NOT NULL DEFAULT 0, -- removed from Continue Watching
    PRIMARY KEY (media_id, video_id)
);
CREATE INDEX playback_progress_updated ON playback_progress(updated_at DESC);

CREATE TABLE user_preferences (
    key           TEXT PRIMARY KEY,
    value_json    TEXT NOT NULL,
    revision      INTEGER NOT NULL,
    updated_at    TEXT NOT NULL
);

CREATE TABLE sync_outbox (
    operation_id  TEXT PRIMARY KEY,          -- idempotency key sent to the server
    entity_type   TEXT NOT NULL,             -- favorite | progress | preference
    entity_id     TEXT NOT NULL,
    payload       TEXT NOT NULL,
    status        TEXT NOT NULL DEFAULT 'pending',
    attempts      INTEGER NOT NULL DEFAULT 0,
    created_at    TEXT NOT NULL
);
CREATE INDEX sync_outbox_status ON sync_outbox(status, created_at);

CREATE TABLE sync_state (
    id              INTEGER PRIMARY KEY CHECK (id = 1),
    device_id       TEXT NOT NULL,
    server_cursor   TEXT,
    last_success_at TEXT
);

CREATE TABLE metadata_cache (
    cache_key     TEXT PRIMARY KEY,
    payload       TEXT NOT NULL,
    expires_at    TEXT NOT NULL
);
