-- Schema 4: enforce sync invariants and add missing query/cleanup indexes.

-- Backfill any rows where favorites.updated_at was left NULL after 0002_sync.sql.
UPDATE favorites
SET updated_at = COALESCE(deleted_at, created_at)
WHERE updated_at IS NULL;

-- A row hidden without a time gets one. The reverse (hidden = 0 with a hidden_at) is normal: the title was hidden and
-- then watched again, and sync still needs to know when it was hidden.
UPDATE playback_progress
SET hidden_at = updated_at
WHERE hidden = 1 AND hidden_at IS NULL;

-- Ensure favorites.updated_at is never stored as NULL on future inserts/updates.
CREATE TRIGGER IF NOT EXISTS favorites_require_updated_at_insert
AFTER INSERT ON favorites
FOR EACH ROW
WHEN NEW.updated_at IS NULL
BEGIN
    UPDATE favorites
    SET updated_at = COALESCE(NEW.deleted_at, NEW.created_at)
    WHERE media_id = NEW.media_id;
END;

CREATE TRIGGER IF NOT EXISTS favorites_require_updated_at_update
AFTER UPDATE ON favorites
FOR EACH ROW
WHEN NEW.updated_at IS NULL
BEGIN
    UPDATE favorites
    SET updated_at = COALESCE(NEW.deleted_at, NEW.created_at)
    WHERE media_id = NEW.media_id;
END;

-- Fast expired-entry cleanup for metadata_cache.
CREATE INDEX IF NOT EXISTS metadata_cache_expires
    ON metadata_cache (expires_at);

-- Active favorites lookup without scanning deleted tombstones.
CREATE INDEX IF NOT EXISTS favorites_active_created
    ON favorites (created_at DESC)
    WHERE deleted_at IS NULL;

-- Continue Watching index excluding hidden, completed, and unstarted rows.
CREATE INDEX IF NOT EXISTS playback_progress_continue_watching
    ON playback_progress (updated_at DESC, media_id)
    WHERE hidden = 0 AND completed = 0 AND position_ms > 0;

-- Only the newest unsent change to a record matters. From this version on, a new one replaces the older ones as it is
-- queued; this clears out what earlier versions piled up.
DELETE FROM sync_outbox
WHERE status = 'pending' AND rowid NOT IN (
    SELECT MAX(rowid) FROM sync_outbox WHERE status = 'pending' GROUP BY entity_type, entity_id
);
CREATE INDEX IF NOT EXISTS sync_outbox_entity_status
    ON sync_outbox (entity_type, entity_id, status);

-- Deterministic provider ordering.
CREATE INDEX IF NOT EXISTS provider_installs_position
    ON provider_installs (position);
