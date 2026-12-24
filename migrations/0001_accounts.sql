CREATE TABLE users (
    id            bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- Lower case only, so that two accounts cannot differ in case alone.
    username      text NOT NULL UNIQUE CHECK (username = lower(username)),
    password_hash text NOT NULL,
    -- May invite new users to the server, and issue links for a new password. Gives no access to
    -- other people's sites.
    is_admin      boolean NOT NULL DEFAULT false,
    created_at    timestamptz NOT NULL DEFAULT now(),
    -- Who issued the invitation with which this account was created. NULL for those of the command.
    invited_by    bigint REFERENCES users ON DELETE SET NULL,
    -- When the present password was set, and whether that was done with a link of an administrator, who
    -- could have used it as well. For the user only.
    password_set_at        timestamptz NOT NULL DEFAULT now(),
    password_set_with_link boolean NOT NULL DEFAULT false
);

CREATE INDEX users_invited_by ON users (invited_by);

-- Logins of browsers.
CREATE TABLE sessions (
    -- SHA-256 of the cookie. A slow hash would add nothing, because the cookie is 256 random bits.
    token_hash   bytea PRIMARY KEY CHECK (octet_length(token_hash) = 32),
    user_id      bigint NOT NULL REFERENCES users ON DELETE CASCADE,
    created_at   timestamptz NOT NULL,
    -- Up to an hour old while the session is in use, so that not every request has to write.
    last_used_at timestamptz NOT NULL
);

CREATE INDEX sessions_user_id ON sessions (user_id);

-- Links with which a user who has forgotten the password sets a new one. One for each user, so that a
-- new link replaces the former one. Used up or not needed any more, a link is deleted.
CREATE TABLE password_resets (
    user_id    bigint PRIMARY KEY REFERENCES users ON DELETE CASCADE,
    -- SHA-256 of what follows the # in the link, which is 256 random bits.
    token_hash bytea NOT NULL UNIQUE CHECK (octet_length(token_hash) = 32),
    expires_at timestamptz NOT NULL,
    -- NULL if it was issued with a command. The others only work as long as this is an administrator, so they
    -- go together with the user instead of becoming one of the command.
    issued_by  bigint REFERENCES users ON DELETE CASCADE
);

CREATE TABLE sites (
    id             bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name           text NOT NULL,
    -- IANA name. The hourly and daily rollups are cut by it, so changing it means rebuilding them.
    timezone       text NOT NULL DEFAULT 'Asia/Tokyo',
    -- Identification number of the last device that was refused, until one is accepted. Lets the
    -- operator see which other site has it.
    refused_device bytea,
    created_at     timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE site_members (
    site_id    bigint NOT NULL REFERENCES sites ON DELETE CASCADE,
    user_id    bigint NOT NULL REFERENCES users ON DELETE CASCADE,
    role       text NOT NULL CHECK (role IN ('owner', 'viewer')),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (site_id, user_id)
);

CREATE INDEX site_members_user_id ON site_members (user_id);

-- Links that let somebody see a home or have an account. Used up or withdrawn, an invitation is deleted.
CREATE TABLE invitations (
    id         bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- The home to be seen. NULL for an invitation that is only for the server.
    site_id    bigint REFERENCES sites ON DELETE CASCADE,
    -- It counts only as long as this user owns the home, or is an administrator.
    issued_by  bigint NOT NULL REFERENCES users ON DELETE CASCADE,
    -- For the side that has issued it, never for the one that is invited.
    note       text,
    -- SHA-256 of what follows the # in the link, which is 256 random bits.
    token_hash bytea NOT NULL UNIQUE CHECK (octet_length(token_hash) = 32),
    created_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL
);

CREATE INDEX invitations_site_id ON invitations (site_id);
CREATE INDEX invitations_issued_by ON invitations (issued_by);

-- Those whose issuer still owns the home or is still an administrator. Nothing else may be shown, counted
-- or accepted. That they expire has to be checked as well, by the clock of the server.
CREATE VIEW valid_invitations AS
SELECT i.id, i.site_id, i.issued_by, i.note, i.token_hash, i.created_at, i.expires_at
FROM invitations i
WHERE CASE WHEN i.site_id IS NULL
    THEN EXISTS (SELECT FROM users u WHERE u.id = i.issued_by AND u.is_admin)
    ELSE EXISTS (SELECT FROM site_members m
                 WHERE m.site_id = i.site_id AND m.user_id = i.issued_by AND m.role = 'owner')
END;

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

-- The devices that a site has and has had. Those that were released stay, so that a new device can
-- be told from the same one coming back.
CREATE TABLE devices (
    id             bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    site_id        bigint NOT NULL REFERENCES sites ON DELETE CASCADE,
    unique_id      bytea NOT NULL,
    product_code   text,
    -- For the owner of the site only. Must not get into a log.
    serial_number  text,
    bound_at       timestamptz NOT NULL,
    released_at    timestamptz,
    -- Set if the site had a different device before: time of the last reading stored until this
    -- one was bound. Everything up to there is from the old device.
    previous_until timestamptz
);

-- One device per site, and one site per device.
CREATE UNIQUE INDEX devices_site_id ON devices (site_id) WHERE released_at IS NULL;
CREATE UNIQUE INDEX devices_unique_id ON devices (unique_id) WHERE released_at IS NULL;
CREATE INDEX devices_history ON devices (site_id, id);
