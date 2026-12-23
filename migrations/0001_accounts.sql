CREATE TABLE users (
    id            bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- Lower case only, so that two accounts cannot differ in case alone.
    username      text NOT NULL UNIQUE CHECK (username = lower(username)),
    password_hash text NOT NULL,
    -- May invite new users to the server. Gives no access to other people's sites.
    is_admin      boolean NOT NULL DEFAULT false,
    created_at    timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE sites (
    id         bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name       text NOT NULL,
    -- IANA name. The hourly and daily rollups are cut by it, so changing it means rebuilding them.
    timezone   text NOT NULL DEFAULT 'Asia/Tokyo',
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE site_members (
    site_id    bigint NOT NULL REFERENCES sites ON DELETE CASCADE,
    user_id    bigint NOT NULL REFERENCES users ON DELETE CASCADE,
    role       text NOT NULL CHECK (role IN ('owner', 'viewer')),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (site_id, user_id)
);

CREATE INDEX site_members_user_id ON site_members (user_id);

CREATE TABLE collectors (
    id              bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    site_id         bigint NOT NULL REFERENCES sites ON DELETE CASCADE,
    name            text NOT NULL,
    -- SHA-256 of the token. A slow hash would add nothing, because the token is 256 random bits.
    token_hash      bytea NOT NULL UNIQUE CHECK (octet_length(token_hash) = 32),
    created_at      timestamptz NOT NULL DEFAULT now(),
    revoked_at      timestamptz,
    last_seen_at    timestamptz,
    version         text,
    device_state    text,
    device_state_at timestamptz
);

CREATE INDEX collectors_site_id ON collectors (site_id);

CREATE TABLE devices (
    id            bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- One device per site, and one site per device.
    site_id       bigint NOT NULL UNIQUE REFERENCES sites ON DELETE CASCADE,
    unique_id     bytea NOT NULL UNIQUE,
    product_code  text,
    first_seen_at timestamptz NOT NULL DEFAULT now()
);
