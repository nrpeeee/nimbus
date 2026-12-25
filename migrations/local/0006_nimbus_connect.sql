-- Schema 6: Nimbus Connect paired device Ed25519 certificate pins.

CREATE TABLE connect_paired_devices (
    device_id        TEXT PRIMARY KEY,
    device_name      TEXT NOT NULL,
    platform         TEXT NOT NULL,
    cert_fingerprint TEXT NOT NULL,
    paired_at        TEXT NOT NULL,
    last_seen_at     TEXT NOT NULL
);
