-- Two browsers can have the same login: Safari on a Mac hands its cookies to the web app that is added to the Dock.
-- Each has an address of its own, and what was told is known for each. The hash is how a browser names its own.
ALTER TABLE push_subscriptions
    DROP CONSTRAINT push_subscriptions_session_hash_key,
    ADD CONSTRAINT push_subscriptions_session_address UNIQUE (session_hash, address_hash);
