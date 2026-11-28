-- Schema 4: enforce sync invariants and add missing query/cleanup indexes.

-- Backfill any rows where favorites.updated_at was left NULL after 0002_sync.sql.
UPDATE favorites
SET updated_at = COALESCE(deleted_at, created_at)
WHERE updated_at IS NULL;

-- Reconcile any drift between playback_progress.hidden and hidden_at.
UPDATE playback_progress
SET hidden_at = updated_at
WHERE hidden = 1 AND hidden_at IS NULL;

UPDATE playback_progress
SET hidden_at = NULL
WHERE hidden = 0 AND hidden_at IS NOT NULL;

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

-- Keep playback_progress.hidden and hidden_at synchronized in both directions.
CREATE TRIGGER IF NOT EXISTS playback_progress_sync_hidden_insert
AFTER INSERT ON playback_progress
FOR EACH ROW
WHEN (NEW.hidden = 1 AND NEW.hidden_at IS NULL) OR (NEW.hidden = 0 AND NEW.hidden_at IS NOT NULL)
BEGIN
    UPDATE playback_progress
    SET hidden_at = CASE WHEN NEW.hidden = 1 THEN NEW.updated_at ELSE NULL END
    WHERE media_id = NEW.media_id AND video_id = NEW.video_id;
END;

CREATE TRIGGER IF NOT EXISTS playback_progress_sync_hidden_update
AFTER UPDATE OF hidden, hidden_at ON playback_progress
FOR EACH ROW
WHEN (NEW.hidden = 1 AND NEW.hidden_at IS NULL) OR (NEW.hidden = 0 AND NEW.hidden_at IS NOT NULL)
BEGIN
    UPDATE playback_progress
    SET hidden_at = CASE WHEN NEW.hidden = 1 THEN NEW.updated_at ELSE NULL END
    WHERE media_id = NEW.media_id AND video_id = NEW.video_id;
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

-- Outbox deduplication/coalescing by entity and status.
CREATE INDEX IF NOT EXISTS sync_outbox_entity_status
    ON sync_outbox (entity_type, entity_id, status);

-- Deterministic provider ordering.
CREATE INDEX IF NOT EXISTS provider_installs_position
    ON provider_installs (position);