-- What goes on in a home and has been told to its users. The row is there from when the start is told until the
-- end is. It is there also if nobody wanted to know: whoever comes later is not told of what had begun before.
--   fault, islanded                      found in the readings.
--   collector_offline, device_not_found  recorded in site_events.
CREATE TABLE told_events (
    site_id   bigint NOT NULL REFERENCES sites ON DELETE CASCADE,
    kind      text NOT NULL
        CHECK (kind IN ('fault', 'islanded', 'collector_offline', 'device_not_found')),
    -- The device that it is about. If the home has another one or none, nobody will see the end, and the row
    -- goes without a word. No reference, because the server has to notice that and remove the messages as well.
    device_id bigint,
    told_at   timestamptz NOT NULL,
    PRIMARY KEY (site_id, kind),
    CHECK ((device_id IS NULL) = (kind = 'collector_offline'))
);

-- One row for each browser that is told of one of these, which has at most one message at a time: first that of
-- the start, then that of the end in its place, which can stay longer than the row above. Once the start is
-- sent, the row stays to say who was told. Once the end is sent, it goes. It also goes with the login of the
-- browser and with the membership in the home.
CREATE TABLE push_messages (
    -- A new one when the end takes the place of the start, so that what became of the start cannot be taken
    -- for the end.
    id               bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    site_id          bigint NOT NULL,
    kind             text NOT NULL
        CHECK (kind IN ('fault', 'islanded', 'collector_offline', 'device_not_found')),
    subscription_id  bigint NOT NULL REFERENCES push_subscriptions ON DELETE CASCADE,
    user_id          bigint NOT NULL,
    is_end           boolean NOT NULL DEFAULT false,
    -- What the text says besides the kind: since when it is the case, or when it was first seen to be over, and
    -- the code of a fault. The text itself is not stored.
    event_at         timestamptz NOT NULL,
    fault_code       integer,
    decided_at       timestamptz NOT NULL,
    -- NULL if there is nothing to be sent: the start was told, and the end has not come yet.
    next_attempt_at  timestamptz,
    first_attempt_at timestamptz,
    attempts         integer NOT NULL DEFAULT 0,
    -- Whether the push service can have it. Set before each attempt, and only taken back if it has certainly
    -- refused it. So it is still set after a crash.
    may_have_arrived boolean NOT NULL DEFAULT false,
    UNIQUE (subscription_id, site_id, kind),
    FOREIGN KEY (site_id, user_id) REFERENCES site_members ON DELETE CASCADE
);

CREATE INDEX push_messages_event ON push_messages (site_id, kind);
CREATE INDEX push_messages_member ON push_messages (site_id, user_id);
CREATE INDEX push_messages_due ON push_messages (next_attempt_at) WHERE next_attempt_at IS NOT NULL;

-- Whether a member of a home wants to be notified of a kind.
CREATE FUNCTION wants_notification(member site_members, kind text) RETURNS boolean
LANGUAGE sql IMMUTABLE
AS $$
    SELECT CASE kind
        WHEN 'fault' THEN member.notify_fault
        WHEN 'islanded' THEN member.notify_islanded
        WHEN 'collector_offline' THEN member.notify_collector_offline
        WHEN 'device_not_found' THEN member.notify_device_not_found
        ELSE false
    END
$$;
