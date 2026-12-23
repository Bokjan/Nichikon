//! Calculates the 15-minute, hourly and daily rollups.
//!
//! Storing a sample marks the 15-minute buckets it affects in `rollup_dirty`. A run takes the
//! marks tier by tier, calculates each bucket from the tier below, and marks the bucket of the
//! next tier that contains it. A bucket is always calculated as a whole, so doing it again does
//! no harm.
//!
//! Removing the mark and writing the result happen in one transaction, and the mark is removed
//! before the readings are looked at. A sample that is stored meanwhile is either seen, or its
//! transaction waits for this one and then marks the bucket again.
//!
//! A bucket has the power, the charge, the capacity and the restraint of the readings from its
//! start up to, but not including, its end. Energy is different: what is counted between two
//! readings has flowed before the second one, so the reading exactly at the end of a bucket still
//! belongs to it, and the one at its start does not. The energy of a day is therefore the
//! difference between the counters at the midnights around it.

mod bucket;
mod calendar;

use std::collections::HashMap;

use jiff::{Timestamp, tz::TimeZone};
use jiff_sqlx::ToSqlx as _;
use nichikon_decoder::OutputRestraint;
use sqlx::{PgConnection, PgPool};
use tracing::error;

use bucket::{COUNTERS, DeviceChange, Input, SERIES, Summary, context, is_in_series, summarize};

use crate::{SiteId, db::column};

/// Buckets calculated in one transaction. Collectors that send samples for one of these buckets
/// have to wait for it, so it must not take long.
const BATCH: i64 = 20;

/// Calculates all buckets that are marked. Returns how many there were.
pub async fn run_pending(pool: &PgPool) -> sqlx::Result<usize> {
    let mut total = 0;
    for tier in [Tier::Quarter, Tier::Hour, Tier::Day] {
        loop {
            let done = run_batch(pool, tier).await?;
            total += done;
            if done < BATCH as usize {
                break;
            }
        }
    }
    Ok(total)
}

#[derive(Debug, Clone, Copy)]
enum Tier {
    Quarter,
    Hour,
    Day,
}

impl Tier {
    fn name(self) -> &'static str {
        match self {
            Self::Quarter => "15m",
            Self::Hour => "1h",
            Self::Day => "1d",
        }
    }
}

async fn run_batch(pool: &PgPool, tier: Tier) -> sqlx::Result<usize> {
    let mut tx = pool.begin().await?;
    // SKIP LOCKED leaves out marks that a collector's transaction is just setting. They are taken
    // in the next run, when its samples can be seen.
    let marks = sqlx::query!(
        "DELETE FROM rollup_dirty d USING (
             SELECT site_id, bucket_start FROM rollup_dirty WHERE tier = $1
             ORDER BY bucket_start, site_id LIMIT $2 FOR UPDATE SKIP LOCKED
         ) taken
         WHERE d.tier = $1 AND d.site_id = taken.site_id AND d.bucket_start = taken.bucket_start
         RETURNING d.site_id, d.bucket_start",
        tier.name(),
        BATCH
    )
    .fetch_all(&mut *tx)
    .await?;

    let sites: Vec<i64> = marks.iter().map(|mark| mark.site_id).collect();
    let zones = time_zones(&mut tx, &sites).await?;
    let utc = TimeZone::UTC;
    for mark in &marks {
        let site = SiteId(mark.site_id);
        let start = mark.bucket_start.to_jiff();
        let zone = zones.get(&site).unwrap_or(&utc);
        match tier {
            Tier::Quarter => {
                calculate_quarter(&mut tx, site, start).await?;
                let hour = calendar::hour(start, zone);
                mark_dirty(&mut tx, site, Tier::Hour, hour.start).await?;
            }
            Tier::Hour => {
                calculate_hour(&mut tx, site, calendar::hour(start, zone)).await?;
                let (_, day) = calendar::day(start, zone);
                mark_dirty(&mut tx, site, Tier::Day, day.start).await?;
            }
            Tier::Day => {
                let (date, span) = calendar::day(start, zone);
                calculate_day(&mut tx, site, date, span).await?;
            }
        }
    }
    tx.commit().await?;
    Ok(marks.len())
}

async fn time_zones(
    connection: &mut PgConnection,
    sites: &[i64],
) -> sqlx::Result<HashMap<SiteId, TimeZone>> {
    let rows = sqlx::query!("SELECT id, timezone FROM sites WHERE id = ANY($1)", sites)
        .fetch_all(connection)
        .await?;
    let zone = |id, name: &str| {
        // Names are checked when a site is created. If one is wrong all the same, the rollups of
        // the other sites have to go on.
        TimeZone::get(name).unwrap_or_else(|error| {
            error!(site = id, %error, "unusable time zone, using UTC");
            TimeZone::UTC
        })
    };
    Ok(rows
        .into_iter()
        .map(|row| (SiteId(row.id), zone(row.id, &row.timezone)))
        .collect())
}

async fn mark_dirty(
    connection: &mut PgConnection,
    site: SiteId,
    tier: Tier,
    start: Timestamp,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO rollup_dirty (tier, site_id, bucket_start) VALUES ($1, $2, $3)
         ON CONFLICT (tier, site_id, bucket_start) DO UPDATE SET marked_at = now()",
        tier.name(),
        site.0,
        start.to_sqlx()
    )
    .execute(connection)
    .await?;
    Ok(())
}

async fn calculate_quarter(
    connection: &mut PgConnection,
    site: SiteId,
    start: Timestamp,
) -> sqlx::Result<()> {
    let span = calendar::quarter(start);
    let (from, to) = context(span);
    let readings: Vec<Input> = sqlx::query!(
        "SELECT ts, soc_percent, battery_power_w, pv_power_w, grid_power_w, house_power_w,
                pv_total_wh, bought_total_wh, sold_total_wh, charged_total_wh, discharged_total_wh,
                pcs_in_total_wh, pcs_out_total_wh, discharge_capacity_wh, output_restraint
         FROM samples_1m WHERE site_id = $1 AND ts >= $2 AND ts <= $3 ORDER BY ts",
        site.0,
        from.to_sqlx(),
        to.to_sqlx()
    )
    .map(|row| Input {
        ts: row.ts.to_jiff(),
        soc: row.soc_percent,
        battery_power: row.battery_power_w,
        pv_power: row.pv_power_w,
        grid_power: row.grid_power_w,
        house_power: row.house_power_w,
        is_restrained: row
            .output_restraint
            .and_then(column::to_restraint)
            .is_some_and(OutputRestraint::is_restrained),
        discharge_capacity: row.discharge_capacity_wh,
        counters: [
            counter(row.pv_total_wh),
            counter(row.bought_total_wh),
            counter(row.sold_total_wh),
            counter(row.charged_total_wh),
            counter(row.discharged_total_wh),
            counter(row.pcs_in_total_wh),
            counter(row.pcs_out_total_wh),
        ],
    })
    .fetch_all(&mut *connection)
    .await?;
    let before = readings_before(connection, site, span, &readings).await?;
    let changes = device_changes(connection, site).await?;
    match summarize(span, &readings, &before, &changes) {
        Some(summary) => write_quarter(connection, site, start, &summary).await,
        // Marked only because the first reading ever lies at its end.
        None => Ok(()),
    }
}

async fn device_changes(
    connection: &mut PgConnection,
    site: SiteId,
) -> sqlx::Result<Vec<DeviceChange>> {
    sqlx::query!(
        r#"SELECT previous_until AS "previous_until!", bound_at FROM devices
           WHERE site_id = $1 AND previous_until IS NOT NULL"#,
        site.0
    )
    .map(|row| DeviceChange {
        last_reading: row.previous_until.to_jiff(),
        bound: row.bound_at.to_jiff(),
    })
    .fetch_all(connection)
    .await
}

/// Counters are never negative; PostgreSQL just has no unsigned type.
fn counter(value: Option<i32>) -> Option<u32> {
    value.map(i32::cast_unsigned)
}

/// Name of a series in the database.
fn series_name(series: usize) -> &'static str {
    COUNTERS.get(series).copied().unwrap_or("house")
}

/// The last reading up to the start of the bucket for each series that needs one: those that have a
/// reading in the bucket, and none of the given ones before it.
async fn readings_before(
    connection: &mut PgConnection,
    site: SiteId,
    bucket: calendar::Span,
    readings: &[Input],
) -> sqlx::Result<[Option<Input>; SERIES]> {
    // The others are left out not only because they are not needed. For a site without solar
    // panels, say, the search would go through all its readings each time and find nothing.
    // Mostly there is a reading just before the bucket, and then nothing has to be searched.
    let wanted: Vec<String> = (0..SERIES)
        .filter(|series| {
            let mut series = readings
                .iter()
                .filter(|r| is_in_series(*series, &r.counters));
            series
                .next()
                .is_some_and(|first| bucket.start < first.ts && first.ts <= bucket.end)
        })
        .map(|series| series_name(series).to_owned())
        .collect();
    if wanted.is_empty() {
        return Ok([const { None }; SERIES]);
    }
    let rows = sqlx::query!(
        r#"SELECT wanted.series AS "series!", before.ts AS "ts!",
                  before.pv_total_wh, before.bought_total_wh, before.sold_total_wh,
                  before.charged_total_wh, before.discharged_total_wh,
                  before.pcs_in_total_wh, before.pcs_out_total_wh
           FROM unnest($3::text[]) wanted (series)
           CROSS JOIN LATERAL (
               (SELECT ts, pv_total_wh, bought_total_wh, sold_total_wh, charged_total_wh,
                       discharged_total_wh, pcs_in_total_wh, pcs_out_total_wh
                FROM samples_1m
                WHERE site_id = $1 AND ts <= $2 AND CASE wanted.series
                    WHEN 'pv' THEN pv_total_wh IS NOT NULL
                    WHEN 'bought' THEN bought_total_wh IS NOT NULL
                    WHEN 'sold' THEN sold_total_wh IS NOT NULL
                    WHEN 'charged' THEN charged_total_wh IS NOT NULL
                    WHEN 'discharged' THEN discharged_total_wh IS NOT NULL
                    WHEN 'pcs_in' THEN pcs_in_total_wh IS NOT NULL
                    WHEN 'pcs_out' THEN pcs_out_total_wh IS NOT NULL
                    WHEN 'house' THEN num_nulls(bought_total_wh, sold_total_wh, pcs_in_total_wh,
                                                pcs_out_total_wh) = 0
                END
                ORDER BY ts DESC LIMIT 1)
               UNION ALL
               SELECT ts, pv_total_wh, bought_total_wh, sold_total_wh, charged_total_wh,
                      discharged_total_wh, pcs_in_total_wh, pcs_out_total_wh
               FROM energy_baselines
               WHERE site_id = $1 AND ts <= $2 AND series = wanted.series
               ORDER BY ts DESC LIMIT 1
           ) before"#,
        site.0,
        bucket.start.to_sqlx(),
        &wanted
    )
    .fetch_all(connection)
    .await?;
    Ok(std::array::from_fn(|series| {
        let mut rows = rows.iter();
        let row = rows.find(|row| row.series == series_name(series))?;
        Some(Input {
            ts: row.ts.to_jiff(),
            counters: [
                counter(row.pv_total_wh),
                counter(row.bought_total_wh),
                counter(row.sold_total_wh),
                counter(row.charged_total_wh),
                counter(row.discharged_total_wh),
                counter(row.pcs_in_total_wh),
                counter(row.pcs_out_total_wh),
            ],
            ..Input::default()
        })
    }))
}

async fn write_quarter(
    connection: &mut PgConnection,
    site: SiteId,
    start: Timestamp,
    s: &Summary,
) -> sqlx::Result<()> {
    let last = s.counters_last.map(|wh| wh.map(u32::cast_signed));
    // All columns but the key are replaced, which deleting the row first says more briefly than
    // a list of all the assignments.
    sqlx::query!(
        "DELETE FROM rollup_15m WHERE site_id = $1 AND bucket_start = $2",
        site.0,
        start.to_sqlx()
    )
    .execute(&mut *connection)
    .await?;
    sqlx::query!(
        "INSERT INTO rollup_15m (
             site_id, bucket_start, samples, restrained,
             battery_power_avg, battery_power_min, battery_power_max,
             pv_power_avg, pv_power_min, pv_power_max,
             grid_power_avg, grid_power_min, grid_power_max,
             house_power_avg, house_power_min, house_power_max,
             soc_min, soc_max, soc_last, discharge_capacity_wh,
             pv_total_wh, bought_total_wh, sold_total_wh, charged_total_wh, discharged_total_wh,
             pcs_in_total_wh, pcs_out_total_wh,
             pv_wh, bought_wh, sold_wh, charged_wh, discharged_wh, pcs_in_wh, pcs_out_wh,
             house_wh, resets, implausible, gap_from
         )
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18,
                 $19, $20, $21, $22, $23, $24, $25, $26, $27, $28, $29, $30, $31, $32, $33, $34,
                 $35, $36, $37, $38)",
        site.0,
        start.to_sqlx(),
        s.samples,
        s.restrained,
        s.battery_power.avg,
        s.battery_power.min,
        s.battery_power.max,
        s.pv_power.avg,
        s.pv_power.min,
        s.pv_power.max,
        s.grid_power.avg,
        s.grid_power.min,
        s.grid_power.max,
        s.house_power.avg,
        s.house_power.min,
        s.house_power.max,
        s.soc_min,
        s.soc_max,
        s.soc_last,
        s.discharge_capacity,
        last[0],
        last[1],
        last[2],
        last[3],
        last[4],
        last[5],
        last[6],
        s.energy[0],
        s.energy[1],
        s.energy[2],
        s.energy[3],
        s.energy[4],
        s.energy[5],
        s.energy[6],
        s.house,
        s.resets,
        s.implausible,
        s.gap_from.map(|ts| ts.to_sqlx()),
    )
    .execute(connection)
    .await?;
    Ok(())
}

/// A gap that a smaller bucket has marked counts for the larger one only if it starts before it.
/// Otherwise the energy is in the right place.
///
/// The last quarter can lack a charge, or lack readings altogether. Then the last charge of the
/// hour is that of an earlier one.
async fn calculate_hour(
    connection: &mut PgConnection,
    site: SiteId,
    span: calendar::Span,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO rollup_1h (
             site_id, bucket_start, samples, restrained, soc_min, soc_max, soc_last,
             discharge_capacity_wh,
             pv_wh, bought_wh, sold_wh, charged_wh, discharged_wh, pcs_in_wh, pcs_out_wh,
             house_wh, resets, implausible, gap_from
         )
         SELECT $1, $2, sum(samples), sum(restrained), min(soc_min), max(soc_max),
                (array_agg(soc_last ORDER BY bucket_start DESC)
                    FILTER (WHERE soc_last IS NOT NULL))[1],
                max(discharge_capacity_wh),
                sum(pv_wh)::bigint, sum(bought_wh)::bigint, sum(sold_wh)::bigint,
                sum(charged_wh)::bigint, sum(discharged_wh)::bigint,
                sum(pcs_in_wh)::bigint, sum(pcs_out_wh)::bigint, sum(house_wh)::bigint,
                sum(resets), sum(implausible), min(gap_from) FILTER (WHERE gap_from < $2)
         FROM rollup_15m WHERE site_id = $1 AND bucket_start >= $2 AND bucket_start < $3
         HAVING count(*) > 0
         ON CONFLICT (site_id, bucket_start) DO UPDATE SET
             samples = excluded.samples, restrained = excluded.restrained,
             soc_min = excluded.soc_min, soc_max = excluded.soc_max,
             soc_last = excluded.soc_last,
             discharge_capacity_wh = excluded.discharge_capacity_wh,
             pv_wh = excluded.pv_wh, bought_wh = excluded.bought_wh, sold_wh = excluded.sold_wh,
             charged_wh = excluded.charged_wh, discharged_wh = excluded.discharged_wh,
             pcs_in_wh = excluded.pcs_in_wh, pcs_out_wh = excluded.pcs_out_wh,
             house_wh = excluded.house_wh,
             resets = excluded.resets, implausible = excluded.implausible,
             gap_from = excluded.gap_from",
        site.0,
        span.start.to_sqlx(),
        span.end.to_sqlx()
    )
    .execute(connection)
    .await?;
    Ok(())
}

async fn calculate_day(
    connection: &mut PgConnection,
    site: SiteId,
    date: jiff::civil::Date,
    span: calendar::Span,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO rollup_1d (
             site_id, day, day_start, day_end, samples, restrained, soc_min, soc_max,
             discharge_capacity_wh,
             pv_wh, bought_wh, sold_wh, charged_wh, discharged_wh, pcs_in_wh, pcs_out_wh,
             house_wh, resets, implausible, gap_from
         )
         SELECT $1, $4, $2, $3, sum(samples), sum(restrained), min(soc_min), max(soc_max),
                max(discharge_capacity_wh),
                sum(pv_wh)::bigint, sum(bought_wh)::bigint, sum(sold_wh)::bigint,
                sum(charged_wh)::bigint, sum(discharged_wh)::bigint,
                sum(pcs_in_wh)::bigint, sum(pcs_out_wh)::bigint, sum(house_wh)::bigint,
                sum(resets), sum(implausible), min(gap_from) FILTER (WHERE gap_from < $2)
         FROM rollup_1h WHERE site_id = $1 AND bucket_start >= $2 AND bucket_start < $3
         HAVING count(*) > 0
         ON CONFLICT (site_id, day) DO UPDATE SET
             day_start = excluded.day_start, day_end = excluded.day_end,
             samples = excluded.samples, restrained = excluded.restrained,
             soc_min = excluded.soc_min, soc_max = excluded.soc_max,
             discharge_capacity_wh = excluded.discharge_capacity_wh,
             pv_wh = excluded.pv_wh, bought_wh = excluded.bought_wh, sold_wh = excluded.sold_wh,
             charged_wh = excluded.charged_wh, discharged_wh = excluded.discharged_wh,
             pcs_in_wh = excluded.pcs_in_wh, pcs_out_wh = excluded.pcs_out_wh,
             house_wh = excluded.house_wh,
             resets = excluded.resets, implausible = excluded.implausible,
             gap_from = excluded.gap_from",
        site.0,
        span.start.to_sqlx(),
        span.end.to_sqlx(),
        date.to_sqlx()
    )
    .execute(connection)
    .await?;
    Ok(())
}
