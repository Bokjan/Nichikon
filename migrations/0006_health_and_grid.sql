-- What the device calculates for the health of the battery, and whether it is connected to the grid. It is
-- asked for both only once a minute, so a reading can lack them although it has the rest.
--   health_percent
--                state of health of the battery in percent, 0 to 100 (027D01 E5).
--   grid_connection
--                as the device gives it (02A501 D0): 0 connected, 1 independent of the grid, 2 connected
--                without being allowed to feed into it. NULL for any other code, also for 3, "unknown".
ALTER TABLE samples_1m
    ADD COLUMN health_percent smallint,
    ADD COLUMN grid_connection smallint;
ALTER TABLE site_latest
    ADD COLUMN health_percent smallint,
    ADD COLUMN grid_connection smallint;

-- For quarters, hours and days:
--   health_last  state of health in the last of the readings that has one; NULL if none has. Days have it
--                as well, because years are made of days.
--   islanded     number of readings in which the home was supplied without the grid. A reading that does
--                not tell is not counted, as for restrained.
-- The default is only for the rows that are there: whoever writes a new one has to say it.
ALTER TABLE rollup_15m
    ADD COLUMN health_last smallint,
    ADD COLUMN islanded integer NOT NULL DEFAULT 0;
ALTER TABLE rollup_15m ALTER COLUMN islanded DROP DEFAULT;
ALTER TABLE rollup_1h
    ADD COLUMN health_last smallint,
    ADD COLUMN islanded integer NOT NULL DEFAULT 0;
ALTER TABLE rollup_1h ALTER COLUMN islanded DROP DEFAULT;
ALTER TABLE rollup_1d
    ADD COLUMN health_last smallint,
    ADD COLUMN islanded integer NOT NULL DEFAULT 0;
ALTER TABLE rollup_1d ALTER COLUMN islanded DROP DEFAULT;

-- For what has been measured up to now, as far as the values are still there as they were received. What
-- the decoder would leave out stays NULL: a value that is missing, that is not a single byte, or that is
-- not one of the above. The cast is reached only by two hexadecimal digits, so it cannot fail.
UPDATE samples_1m AS sample
SET health_percent = CASE WHEN decoded.health <= 100 THEN decoded.health END,
    grid_connection = decoded.connection
FROM (
    SELECT site_id, ts,
           CASE WHEN raw -> '027D01' ->> 'E5' ~ '^[0-9A-Fa-f]{2}$'
                THEN ('x' || (raw -> '027D01' ->> 'E5'))::bit(8)::integer END AS health,
           CASE raw -> '02A501' ->> 'D0' WHEN '00' THEN 0 WHEN '01' THEN 1 WHEN '02' THEN 2 END
               AS connection
    FROM samples_raw
) AS decoded
WHERE sample.site_id = decoded.site_id AND sample.ts = decoded.ts
  AND (decoded.health <= 100 OR decoded.connection IS NOT NULL);

-- The newest reading is a copy of one of them.
UPDATE site_latest AS latest
SET health_percent = sample.health_percent, grid_connection = sample.grid_connection
FROM samples_1m AS sample
WHERE sample.site_id = latest.site_id AND sample.ts = latest.ts;

-- A bucket that is still waiting in rollup_dirty is calculated again anyway, and so are those above it.
UPDATE rollup_15m AS quarter
SET health_last = known.health_last, islanded = known.islanded
FROM (
    SELECT site_id, date_bin('15 minutes', ts, 'epoch') AS bucket_start,
           (array_agg(health_percent ORDER BY ts DESC) FILTER (WHERE health_percent IS NOT NULL))[1]
               AS health_last,
           count(*) FILTER (WHERE grid_connection = 1) AS islanded
    FROM samples_1m
    WHERE health_percent IS NOT NULL OR grid_connection IS NOT NULL
    GROUP BY 1, 2
) AS known
WHERE quarter.site_id = known.site_id AND quarter.bucket_start = known.bucket_start;

-- Each quarter counts for the last hour that starts before or with it. Hours do not all start at a full
-- hour, and one is shorter where the clocks change by half an hour.
UPDATE rollup_1h AS hour
SET health_last = known.health_last, islanded = known.islanded
FROM (
    SELECT quarter.site_id, own.bucket_start,
           (array_agg(quarter.health_last ORDER BY quarter.bucket_start DESC)
               FILTER (WHERE quarter.health_last IS NOT NULL))[1] AS health_last,
           sum(quarter.islanded) AS islanded
    FROM rollup_15m AS quarter
    CROSS JOIN LATERAL (
        SELECT bucket_start FROM rollup_1h
        WHERE site_id = quarter.site_id AND bucket_start <= quarter.bucket_start
          AND bucket_start > quarter.bucket_start - interval '1 hour'
        ORDER BY bucket_start DESC LIMIT 1
    ) AS own
    WHERE quarter.health_last IS NOT NULL OR quarter.islanded > 0
    GROUP BY 1, 2
) AS known
WHERE hour.site_id = known.site_id AND hour.bucket_start = known.bucket_start;

UPDATE rollup_1d AS day
SET health_last = known.health_last, islanded = known.islanded
FROM (
    SELECT own.site_id, own.day,
           (array_agg(hour.health_last ORDER BY hour.bucket_start DESC)
               FILTER (WHERE hour.health_last IS NOT NULL))[1] AS health_last,
           sum(hour.islanded) AS islanded
    FROM rollup_1d AS own
    JOIN rollup_1h AS hour ON hour.site_id = own.site_id AND hour.bucket_start >= own.day_start
        AND hour.bucket_start < own.day_end
    WHERE hour.health_last IS NOT NULL OR hour.islanded > 0
    GROUP BY 1, 2
) AS known
WHERE day.site_id = known.site_id AND day.day = known.day;
