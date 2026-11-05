-- Schema 3: find each title's latest row without scanning that title's history.

-- Continue Watching and history pick the newest row per media id.
CREATE INDEX IF NOT EXISTS playback_progress_media_updated ON playback_progress (media_id, updated_at DESC);
