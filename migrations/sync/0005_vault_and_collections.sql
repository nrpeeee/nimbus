-- Schema 5: zero-knowledge client-encrypted extension vault and first-class per-profile collections & ratings.

CREATE TABLE extension_vaults (
    user_id         uuid PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    ciphertext_b64  text NOT NULL CHECK (length(ciphertext_b64) BETWEEN 1 AND 87384),
    nonce_b64       text NOT NULL CHECK (length(nonce_b64) BETWEEN 1 AND 64),
    salt_b64        text NOT NULL CHECK (length(salt_b64) BETWEEN 1 AND 64),
    kdf_iters       integer NOT NULL CHECK (kdf_iters BETWEEN 100000 AND 1000000),
    at              timestamptz NOT NULL,
    device_id       uuid NOT NULL,
    revision        bigint NOT NULL,
    seq             bigint NOT NULL,
    updated_at      timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX extension_vaults_seq ON extension_vaults (user_id, seq);

CREATE TABLE collections (
    user_id        uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    profile_id     text NOT NULL DEFAULT 'default' CHECK (length(profile_id) BETWEEN 1 AND 64),
    collection_id  text NOT NULL CHECK (length(collection_id) BETWEEN 1 AND 64),
    name           text NOT NULL CHECK (length(name) BETWEEN 0 AND 120),
    deleted        boolean NOT NULL,
    at             timestamptz NOT NULL,
    device_id      uuid NOT NULL,
    revision       bigint NOT NULL,
    seq            bigint NOT NULL,
    updated_at     timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, profile_id, collection_id)
);
CREATE INDEX collections_seq ON collections (user_id, seq);

CREATE TABLE collection_items (
    user_id        uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    profile_id     text NOT NULL DEFAULT 'default' CHECK (length(profile_id) BETWEEN 1 AND 64),
    collection_id  text NOT NULL CHECK (length(collection_id) BETWEEN 1 AND 64),
    media_id       text NOT NULL,
    media          jsonb NOT NULL,
    removed        boolean NOT NULL,
    at             timestamptz NOT NULL,
    device_id      uuid NOT NULL,
    revision       bigint NOT NULL,
    seq            bigint NOT NULL,
    updated_at     timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, profile_id, collection_id, media_id)
);
CREATE INDEX collection_items_seq ON collection_items (user_id, seq);

CREATE TABLE ratings (
    user_id     uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    profile_id  text NOT NULL DEFAULT 'default' CHECK (length(profile_id) BETWEEN 1 AND 64),
    media_id    text NOT NULL,
    media       jsonb NOT NULL,
    stars       smallint CHECK (stars IS NULL OR (stars BETWEEN 1 AND 5)),
    at          timestamptz NOT NULL,
    device_id   uuid NOT NULL,
    revision    bigint NOT NULL,
    seq         bigint NOT NULL,
    updated_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, profile_id, media_id)
);
CREATE INDEX ratings_seq ON ratings (user_id, seq);
