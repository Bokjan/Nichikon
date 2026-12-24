-- In all three tables, except where noted:
--   samples      number of one-minute readings from the start up to, but not including, the end.
--                Power and charge are taken from the same readings.
--   restrained   number of those readings in which the output of the solar panels was restrained,
--                for whatever reason. A reading that does not tell is not counted.
--   faulty       number of those readings in which any part of the device reported a fault.
--   empty        number of those readings in which nothing could be discharged from the battery.
--   fault_code_last
--                code in the last of those readings that has one other than 0; NULL if none has.
--   soc_last     charge in the last of those readings that has one; NULL if none has. Days do not
--                have this column: the last hour of the day that has a value tells the same.
--   mode_last    operation mode in the last of those readings that has one, as for soc_last.
--   *_power_avg, *_power_min, *_power_max
--                average of the averages of those minutes, and the lowest and highest power within
--                them. Of a minute without them, the momentary power counts. Hours have only the
--                highest of what is generated and used, and days nothing: the hour with the highest
--                one tells when that was.
--   discharge_capacity_wh
--                highest capacity of the battery in those readings; NULL if none has it.
--                Not an amount that has flowed, so what follows does not apply to it.
--   *_wh         energy counted by the steps from one reading to the next that end after the
--                start and up to the end, including the end; NULL if there was none. So with
--                readings at both ends, this is the difference between them. A step from one
--                device to the one that replaced it does not count.
--   resets       number of steps in which a counter went down.
--   implausible  number of readings of a counter left out because those before and after agree with
--                each other but not with it, plus number of steps left out because more energy
--                than possible would have flowed.
--   gap_from     set if the reading at the start is missing or wrong: time of the last one before
--                it. The energy since then is all in this bucket, although part of it belongs to
--                earlier ones.
--   energy_until end of the last step whose energy is in the row, for any of the counters; NULL if
--                there is none. Up to there, the row tells what has flowed.
--   device_replaced
--                whether a step that ends in the row is not counted because it is, or may be, from
--                one device to the one that replaced it. What has flowed meanwhile is in no row.
--   house_wh     what the house used, for which the device has no counter: bought - sold +
--                pcs_out - pcs_in. Balanced on the AC side of the PCS, where nothing is lost in
--                between. The counters of the battery would not do: with them, about 5 % of the
--                charged energy is missing. Calculated from steps between readings that have all
--                four counters, and so not always the balance of the four columns, which can
--                cover different times. A step in which one of the four was reset or is
--                implausible is left out. The counters are rounded separately, so the result can
--                be off by a few Wh and even be negative.
-- A bucket can have energy but no samples, if the only reading is the one at its end. If that is the
-- first one of a new device, it has neither.

CREATE TABLE rollup_15m (
    site_id               bigint NOT NULL REFERENCES sites ON DELETE CASCADE,
    bucket_start          timestamptz NOT NULL,
    samples               integer NOT NULL,
    restrained            integer NOT NULL,
    faulty                integer NOT NULL,
    empty                 integer NOT NULL,
    fault_code_last       integer,
    battery_power_avg     double precision,
    battery_power_min     integer,
    battery_power_max     integer,
    pv_power_avg          double precision,
    pv_power_min          integer,
    pv_power_max          integer,
    grid_power_avg        double precision,
    grid_power_min        integer,
    grid_power_max        integer,
    house_power_avg       double precision,
    house_power_min       integer,
    house_power_max       integer,
    soc_min               smallint,
    soc_max               smallint,
    soc_last              smallint,
    mode_last             smallint,
    discharge_capacity_wh integer,
    -- Last values of the counters after the start and up to the end, like the energy.
    pv_total_wh           integer,
    bought_total_wh       integer,
    sold_total_wh         integer,
    charged_total_wh      integer,
    discharged_total_wh   integer,
    pcs_in_total_wh       integer,
    pcs_out_total_wh      integer,
    pv_wh                 bigint,
    bought_wh             bigint,
    sold_wh               bigint,
    charged_wh            bigint,
    discharged_wh         bigint,
    pcs_in_wh             bigint,
    pcs_out_wh            bigint,
    house_wh              bigint,
    resets                integer NOT NULL,
    implausible           integer NOT NULL,
    gap_from              timestamptz,
    energy_until          timestamptz,
    device_replaced       boolean NOT NULL,
    PRIMARY KEY (site_id, bucket_start)
) PARTITION BY RANGE (bucket_start);

-- Hours of the site's local time, so they start at half past in UTC for a zone such as +05:30.
CREATE TABLE rollup_1h (
    site_id               bigint NOT NULL REFERENCES sites ON DELETE CASCADE,
    bucket_start          timestamptz NOT NULL,
    samples               integer NOT NULL,
    restrained            integer NOT NULL,
    faulty                integer NOT NULL,
    empty                 integer NOT NULL,
    fault_code_last       integer,
    pv_power_max          integer,
    house_power_max       integer,
    soc_min               smallint,
    soc_max               smallint,
    soc_last              smallint,
    mode_last             smallint,
    discharge_capacity_wh integer,
    pv_wh                 bigint,
    bought_wh             bigint,
    sold_wh               bigint,
    charged_wh            bigint,
    discharged_wh         bigint,
    pcs_in_wh             bigint,
    pcs_out_wh            bigint,
    house_wh              bigint,
    resets                integer NOT NULL,
    implausible           integer NOT NULL,
    gap_from              timestamptz,
    energy_until          timestamptz,
    device_replaced       boolean NOT NULL,
    PRIMARY KEY (site_id, bucket_start)
);

CREATE TABLE rollup_1d (
    site_id               bigint NOT NULL REFERENCES sites ON DELETE CASCADE,
    -- Date in the site's time zone, and the moments at which that day starts and ends.
    day                   date NOT NULL,
    day_start             timestamptz NOT NULL,
    day_end               timestamptz NOT NULL,
    samples               integer NOT NULL,
    restrained            integer NOT NULL,
    faulty                integer NOT NULL,
    empty                 integer NOT NULL,
    fault_code_last       integer,
    soc_min               smallint,
    soc_max               smallint,
    discharge_capacity_wh integer,
    pv_wh                 bigint,
    bought_wh             bigint,
    sold_wh               bigint,
    charged_wh            bigint,
    discharged_wh         bigint,
    pcs_in_wh             bigint,
    pcs_out_wh            bigint,
    house_wh              bigint,
    resets                integer NOT NULL,
    implausible           integer NOT NULL,
    gap_from              timestamptz,
    energy_until          timestamptz,
    device_replaced       boolean NOT NULL,
    PRIMARY KEY (site_id, day)
);

-- Buckets to calculate again. Always mark with ON CONFLICT DO UPDATE, never DO NOTHING: only the
-- update waits for a rollup that has already taken the mark but cannot see the new sample yet.
CREATE TABLE rollup_dirty (
    tier         text NOT NULL CHECK (tier IN ('15m', '1h', '1d')),
    site_id      bigint NOT NULL REFERENCES sites ON DELETE CASCADE,
    bucket_start timestamptz NOT NULL,
    marked_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (tier, site_id, bucket_start)
);

-- For retention, which asks for the oldest mark of any tier and site.
CREATE INDEX rollup_dirty_bucket_start ON rollup_dirty (bucket_start);

-- The last readings in the partitions of samples_1m that have been dropped: for each counter the
-- last one that has it, and for 'house' the last one that has all four counters of the household
-- balance. Without them, the energy counted while a collector was away for months would be lost.
CREATE TABLE energy_baselines (
    site_id             bigint NOT NULL REFERENCES sites ON DELETE CASCADE,
    series              text NOT NULL CHECK (series IN (
        'pv', 'bought', 'sold', 'charged', 'discharged', 'pcs_in', 'pcs_out', 'house'
    )),
    ts                  timestamptz NOT NULL,
    pv_total_wh         integer,
    bought_total_wh     integer,
    sold_total_wh       integer,
    charged_total_wh    integer,
    discharged_total_wh integer,
    pcs_in_total_wh     integer,
    pcs_out_total_wh    integer,
    PRIMARY KEY (site_id, series)
);
