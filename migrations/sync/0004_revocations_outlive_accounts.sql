-- "Delete cloud data" removes the account row, and `revoked_sessions` went with it, so a device that had been signed out
-- could register again with the tokens it still held. Ended sessions are now kept on their own, under a hash of who
-- and which session (nothing in them identifies anyone), until they haven't been tried for a year.

CREATE FUNCTION session_key(issuer text, subject text, session_id text) RETURNS bytea
    LANGUAGE sql STABLE
    -- A JSON array keeps the three apart, whatever characters they hold.
    AS $$ SELECT sha256(convert_to(jsonb_build_array(issuer, subject, session_id)::text, 'UTF8')) $$;

CREATE TABLE ended_sessions (
    session_key   bytea PRIMARY KEY,
    revoked_at    timestamptz NOT NULL DEFAULT now(),
    expires_at    timestamptz NOT NULL DEFAULT now() + interval '1 year'
);

INSERT INTO ended_sessions (session_key, revoked_at)
SELECT session_key(u.issuer, u.subject, r.session_id), r.revoked_at
FROM revoked_sessions r JOIN users u ON u.id = r.user_id;

DROP TABLE revoked_sessions;
