-- Where a browser gets its notifications. It belongs to a login: whatever ends the session, a logout, a new
-- password, too long a time without use or a user who is deleted, ends this as well.
CREATE TABLE push_subscriptions (
    id             bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    session_hash   bytea NOT NULL UNIQUE REFERENCES sessions ON DELETE CASCADE,
    -- At the push service. Whoever knows it can bother that with it, so it must not get into a log or an answer.
    address        text NOT NULL UNIQUE CHECK (octet_length(address) <= 2048),
    -- SHA-256 of the address exactly as the browser has written it, for the browser to compare.
    address_hash   bytea NOT NULL CHECK (octet_length(address_hash) = 32),
    -- With these, messages are encrypted for the browser. The second one is a secret of both sides.
    browser_key    bytea NOT NULL CHECK (octet_length(browser_key) = 65),
    browser_secret bytea NOT NULL CHECK (octet_length(browser_secret) = 16),
    -- Of the page in this browser, such as https://battery.example.com. For links that only this browser gets.
    origin         text NOT NULL,
    -- The public key of this server that the browser accepts messages from.
    server_key     text NOT NULL,
    -- Since when this login gets notifications with this key. Not touched when the same is registered again.
    registered_at  timestamptz NOT NULL
);

-- Those to which something may be sent right now. Everything that sends has to ask here:
--   of_server_key  the public key that the server has. A browser refuses messages signed with another one.
--   used_after     the last use of a session that is still valid has to be later. One that has expired stays
--                  in the table until the next clean-up.
CREATE FUNCTION usable_push_subscriptions(of_server_key text, used_after timestamptz)
RETURNS TABLE (
    id             bigint,
    session_hash   bytea,
    user_id        bigint,
    address        text,
    address_hash   bytea,
    browser_key    bytea,
    browser_secret bytea,
    origin         text,
    registered_at  timestamptz
)
LANGUAGE sql STABLE
AS $$
    SELECT p.id, p.session_hash, s.user_id, p.address, p.address_hash, p.browser_key, p.browser_secret,
           p.origin, p.registered_at
    FROM push_subscriptions p JOIN sessions s ON s.token_hash = p.session_hash
    WHERE p.server_key = of_server_key AND s.last_used_at > used_after
$$;

-- Of what in the home a member wants to be notified, on all devices. Each kind has a column, so another one
-- can be added later with its own value for those who are there already.
ALTER TABLE site_members
    ADD COLUMN notify_fault boolean NOT NULL DEFAULT false,
    ADD COLUMN notify_islanded boolean NOT NULL DEFAULT false,
    ADD COLUMN notify_collector_offline boolean NOT NULL DEFAULT false,
    ADD COLUMN notify_device_not_found boolean NOT NULL DEFAULT false;

-- Owners have to look after the home. The others decide for themselves.
UPDATE site_members
SET notify_fault = true, notify_islanded = true, notify_collector_offline = true,
    notify_device_not_found = true
WHERE role = 'owner';
