-- For quarters and hours:
--   dischargeable_last
--                energy in Wh that the battery could still deliver, in the last of the readings that has it;
--                NULL if none has. As for soc_last, which the device gives on its own: neither can be
--                calculated from the other. Days do not have this column either.
ALTER TABLE rollup_15m ADD COLUMN dischargeable_last integer;
ALTER TABLE rollup_1h ADD COLUMN dischargeable_last integer;

-- For what has been measured up to now. Quarters whose minutes have been dropped stay without it.
UPDATE rollup_15m AS quarter SET dischargeable_last = (
    SELECT dischargeable_wh FROM samples_1m
    WHERE site_id = quarter.site_id AND ts >= quarter.bucket_start
      AND ts < quarter.bucket_start + interval '15 minutes' AND dischargeable_wh IS NOT NULL
    ORDER BY ts DESC LIMIT 1
);

-- An hour ends where the next one starts, which is earlier than usual where the clocks change by half an hour.
UPDATE rollup_1h AS hour SET dischargeable_last = (
    SELECT dischargeable_last FROM rollup_15m
    WHERE site_id = hour.site_id AND bucket_start >= hour.bucket_start
      AND bucket_start < hour.bucket_start + interval '1 hour'
      AND bucket_start < coalesce(
          (SELECT min(next.bucket_start) FROM rollup_1h AS next
           WHERE next.site_id = hour.site_id AND next.bucket_start > hour.bucket_start),
          'infinity'
      )
      AND dischargeable_last IS NOT NULL
    ORDER BY bucket_start DESC LIMIT 1
);
