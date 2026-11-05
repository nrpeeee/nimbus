-- Schema 2: what the sync engine needs to merge remote changes.

-- When a favorite last changed on this device (event time), to compare with remote changes.
ALTER TABLE favorites ADD COLUMN updated_at TEXT;
UPDATE favorites SET updated_at = COALESCE(deleted_at, created_at);

-- When the title was hidden from Continue Watching (NULL = never).
ALTER TABLE playback_progress ADD COLUMN hidden_at TEXT;
UPDATE playback_progress SET hidden_at = updated_at WHERE hidden = 1;

-- Per-field change times for synced settings (`settings.theme`, ...).
CREATE TABLE pref_clock (
    key  TEXT PRIMARY KEY,
    at   TEXT NOT NULL
);
