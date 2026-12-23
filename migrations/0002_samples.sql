-- Decoded readings, one per minute. Units are W, Wh and percent; the columns are the fields of
-- `nichikon_decoder::Metrics`.
CREATE TABLE samples_1m (
    site_id                           bigint NOT NULL REFERENCES sites ON DELETE CASCADE,
    ts                                timestamptz NOT NULL,
    soc_percent                       smallint,
    battery_power_w                   integer,
    pv_power_w                        integer,
    grid_power_w                      integer,
    house_power_w                     integer,
    pv_total_wh                       integer,
    charged_total_wh                  integer,
    discharged_total_wh               integer,
    bought_total_wh                   integer,
    sold_total_wh                     integer,
    operating_state                   smallint,
    fault                             boolean,
    charged_dc_total_wh               integer,
    discharged_dc_total_wh            integer,
    pcs_in_total_wh                   integer,
    pcs_out_total_wh                  integer,
    pcs_power_w                       integer,
    pv_sold_total_wh                  integer,
    PRIMARY KEY (site_id, ts)
) PARTITION BY RANGE (ts);

-- The values as received, to decode them again after a correction.
CREATE TABLE samples_raw (
    site_id bigint NOT NULL REFERENCES sites ON DELETE CASCADE,
    ts      timestamptz NOT NULL,
    raw     jsonb NOT NULL,
    PRIMARY KEY (site_id, ts)
) PARTITION BY RANGE (ts);

-- A copy instead of a reference, because it has to outlive the reading in samples_1m.
CREATE TABLE site_latest (
    site_id                           bigint PRIMARY KEY REFERENCES sites ON DELETE CASCADE,
    ts                                timestamptz NOT NULL,
    soc_percent                       smallint,
    battery_power_w                   integer,
    pv_power_w                        integer,
    grid_power_w                      integer,
    house_power_w                     integer,
    pv_total_wh                       integer,
    charged_total_wh                  integer,
    discharged_total_wh               integer,
    bought_total_wh                   integer,
    sold_total_wh                     integer,
    operating_state                   smallint,
    fault                             boolean,
    charged_dc_total_wh               integer,
    discharged_dc_total_wh            integer,
    pcs_in_total_wh                   integer,
    pcs_out_total_wh                  integer,
    pcs_power_w                       integer,
    pv_sold_total_wh                  integer
);

-- Creates the partition for the UTC month that contains `at`, unless it exists.
CREATE FUNCTION create_month_partition(parent text, at timestamptz) RETURNS void
LANGUAGE plpgsql AS $$
DECLARE
    -- Calculated without a time zone, since adding a month depends on the session's otherwise.
    month     timestamp := date_trunc('month', at AT TIME ZONE 'UTC');
    partition text := format('%s_%s', parent, to_char(month, 'YYYY_MM'));
BEGIN
    IF to_regclass(quote_ident(partition)) IS NOT NULL THEN
        RETURN;
    END IF;
    -- The lock that attaching takes anyway. An advisory lock would not do: only a lock on a table
    -- makes the session notice a partition that another one has just created.
    EXECUTE format('LOCK TABLE %I IN SHARE UPDATE EXCLUSIVE MODE', parent);
    IF to_regclass(quote_ident(partition)) IS NOT NULL THEN
        RETURN;
    END IF;
    -- CREATE TABLE ... PARTITION OF would lock out every reader and writer of the parent.
    EXECUTE format('CREATE TABLE %I (LIKE %I INCLUDING DEFAULTS INCLUDING CONSTRAINTS '
                   'INCLUDING GENERATED)',
                   partition, parent);
    EXECUTE format('ALTER TABLE %I ATTACH PARTITION %I FOR VALUES FROM (%L) TO (%L)',
                   parent, partition,
                   month AT TIME ZONE 'UTC',
                   (month + interval '1 month') AT TIME ZONE 'UTC');
END
$$;
