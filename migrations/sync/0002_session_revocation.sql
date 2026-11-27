-- Signing a device out also ends the identity-provider session it signed in with, so that whoever holds that
-- device's tokens can't just register a new device id and carry on. (Only for providers whose access tokens name
-- the session in a `sid` claim, such as Keycloak; without one, signing out works per device id as before.)

ALTER TABLE devices ADD COLUMN session_id text CHECK (length(session_id) BETWEEN 1 AND 255);
CREATE INDEX devices_session ON devices (user_id, session_id) WHERE session_id IS NOT NULL;

CREATE TABLE revoked_sessions (
    user_id       uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    session_id    text NOT NULL CHECK (length(session_id) BETWEEN 1 AND 255),
    revoked_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, session_id)
);
