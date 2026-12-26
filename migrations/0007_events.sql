-- What happens to a home and cannot be found in its readings, because those are sent later:
--   collector_offline  no collector was connected.
--   device_not_found   a collector was, but the device did not answer. Goes on while the collector is away.
-- Only what has lasted for some minutes is here. Faults and times without the grid are in the readings.
CREATE TABLE site_events (
    id          bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    site_id     bigint NOT NULL REFERENCES sites ON DELETE CASCADE,
    kind        text NOT NULL CHECK (kind IN ('collector_offline', 'device_not_found')),
    started_at  timestamptz NOT NULL,
    -- NULL while it goes on.
    ended_at    timestamptz CHECK (ended_at >= started_at),
    -- When this row was written, some minutes or more after the start. Tells who has not seen it yet.
    recorded_at timestamptz NOT NULL
);

CREATE UNIQUE INDEX site_events_open ON site_events (site_id, kind) WHERE ended_at IS NULL;
CREATE INDEX site_events_site_id ON site_events (site_id, started_at);

-- One row for the whole server.
CREATE TABLE event_recording (
    is_only_row boolean PRIMARY KEY DEFAULT true CHECK (is_only_row),
    -- Nothing is known about the time before.
    since       timestamptz NOT NULL,
    -- When the server last looked at all homes. After a stop or a crash, this is up to when it knew what it
    -- had written. At first the same as since.
    checked_at  timestamptz NOT NULL
);

INSERT INTO event_recording (since, checked_at) VALUES (now(), now());

-- What a member has seen of the home. Whoever is there now or comes later begins at that moment, so that
-- nothing old is new to them.
--   events_seen_at    compared with site_events.recorded_at.
--   readings_seen_at  compared with the start of what is found in the readings.
ALTER TABLE site_members
    ADD COLUMN events_seen_at timestamptz NOT NULL DEFAULT now(),
    ADD COLUMN readings_seen_at timestamptz NOT NULL DEFAULT now();
