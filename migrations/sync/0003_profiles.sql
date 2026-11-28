-- Schema 3: every profile syncs on its own.
--
-- Each library row gains the profile it belongs to. Everything stored before this migration was the main profile's
-- ('default', the only one older apps sync), so the default value is also the correct value for existing rows.
-- Primary keys grow by profile_id, so two profiles can hold the same title or settings key independently.

ALTER TABLE favorites ADD COLUMN profile_id text NOT NULL DEFAULT 'default' CHECK (length(profile_id) BETWEEN 1 AND 64);
ALTER TABLE favorites DROP CONSTRAINT favorites_pkey, ADD PRIMARY KEY (user_id, profile_id, media_id);

ALTER TABLE playback_progress ADD COLUMN profile_id text NOT NULL DEFAULT 'default' CHECK (length(profile_id) BETWEEN 1 AND 64);
ALTER TABLE playback_progress DROP CONSTRAINT playback_progress_pkey, ADD PRIMARY KEY (user_id, profile_id, media_id, video_id);

ALTER TABLE progress_hides ADD COLUMN profile_id text NOT NULL DEFAULT 'default' CHECK (length(profile_id) BETWEEN 1 AND 64);
ALTER TABLE progress_hides DROP CONSTRAINT progress_hides_pkey, ADD PRIMARY KEY (user_id, profile_id, media_id);

ALTER TABLE user_preferences ADD COLUMN profile_id text NOT NULL DEFAULT 'default' CHECK (length(profile_id) BETWEEN 1 AND 64);
ALTER TABLE user_preferences DROP CONSTRAINT user_preferences_pkey, ADD PRIMARY KEY (user_id, profile_id, key);

-- The account's profiles other than 'default': name and color (never PINs), or a tombstone once removed. A removed
-- profile's library rows are deleted with it, and later changes for it are refused, so it can't come back by itself.
CREATE TABLE profiles (
    user_id       uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    profile_id    text NOT NULL CHECK (length(profile_id) BETWEEN 1 AND 64 AND profile_id <> 'default'),
    name          text NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    color         text NOT NULL CHECK (length(color) = 7),
    deleted       boolean NOT NULL,
    at            timestamptz NOT NULL,
    device_id     uuid NOT NULL,
    revision      bigint NOT NULL,
    seq           bigint NOT NULL,
    updated_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, profile_id)
);
CREATE INDEX profiles_seq ON profiles (user_id, seq);
