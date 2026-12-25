//! Stores the samples of a report.

use std::borrow::Cow;

use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx as _;
use nichikon_decoder::{OUTLIER_WINDOW, Problem, decode};
use nichikon_protocol::{
    Epc, MAX_BACKFILL, MAX_CLOCK_SKEW, MAX_RAW_BYTES, NORMAL_INTERVAL, RawValues, RejectCode,
    Sample, properties::IDENTIFYING, raw_size,
};
use sqlx::{PgConnection, PgPool, types::Json};
use tracing::{debug, warn};

use crate::{CollectorId, Reading, SiteId, db, partitions};

/// What has become of a report.
#[derive(Debug, Default)]
pub struct Stored {
    /// The readings that were new, in order of time. Repeated ones are not listed.
    pub new: Vec<Reading>,
    /// Why some or all samples were refused, if any. The others have been stored. If a clock can be
    /// the reason for one, that is the one given, whatever is wrong with the others.
    pub refused: Option<Refusal>,
}

/// Why a sample was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// The reason to send to the collector.
    pub code: RejectCode,
    /// An explanation for its log.
    pub detail: &'static str,
    /// Whether the time of the sample is out of range. If the clocks of the collector and the
    /// server have not just been compared, one of them may be wrong instead of the sample.
    pub clock_in_doubt: bool,
}

/// Why nothing could be stored.
#[derive(Debug)]
pub enum StoreError {
    /// The token has been revoked in the meantime.
    Revoked,
    /// The database failed. The same report can be sent again.
    Database(sqlx::Error),
}

impl From<sqlx::Error> for StoreError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

/// Stores samples for good. When this returns `Ok`, they are committed and can be acked.
///
/// Samples that the site already has are skipped. The rollups are only marked, not calculated.
/// `clock_ahead` is how far the clock of the collector is ahead of that of the server.
pub async fn store(
    pool: &PgPool,
    now: Timestamp,
    site: SiteId,
    collector: CollectorId,
    clock_ahead: SignedDuration,
    samples: &[Sample],
) -> Result<Stored, StoreError> {
    let mut stored = Stored::default();
    let mut accepted = Vec::with_capacity(samples.len());
    for sample in samples {
        match check(sample, now) {
            Ok(()) => accepted.push(sample),
            Err(refusal) => {
                // The caller may want to spare the report if a clock is to blame.
                if stored.refused.is_none() || refusal.clock_in_doubt {
                    stored.refused = Some(refusal);
                }
            }
        }
    }
    accepted.sort_by_key(|sample| sample.ts);

    // A reading at the very start of a month also changes the last bucket of the month before.
    let mut months: Vec<Timestamp> = accepted
        .iter()
        .flat_map(|sample| [sample.ts - SignedDuration::from_nanos(1), sample.ts])
        .map(partitions::month_start)
        .collect();
    // Not in the transaction below, so that its locks on the parent tables are held only briefly.
    months.dedup();
    for month in months {
        partitions::ensure_month(pool, month).await?;
    }

    let mut tx = pool.begin().await?;
    lock_site(&mut tx, site).await?;
    let valid = sqlx::query!(
        "UPDATE collectors SET last_seen_at = $2 WHERE id = $1 AND revoked_at IS NULL",
        collector.0,
        now.to_sqlx()
    )
    .execute(&mut *tx)
    .await?;
    if valid.rows_affected() == 0 {
        return Err(StoreError::Revoked);
    }
    let mut unused = None;
    for sample in accepted {
        let decoded = decode(&sample.raw);
        for problem in &decoded.problems {
            debug!(site = site.0, ts = %sample.ts, %problem, "incomplete sample");
            if matches!(problem, Problem::UnusedInstances { .. }) {
                unused = Some(*problem);
            }
        }
        let reading = Reading {
            ts: sample.ts,
            metrics: decoded.metrics,
        };
        if db::insert_reading(&mut tx, site, &reading).await? {
            insert_raw(&mut tx, site, sample.ts, &sample.raw).await?;
            stored.new.push(reading);
        }
    }
    if let Some(newest) = stored.new.last() {
        mark_dirty(&mut tx, site, &stored.new).await?;
        update_latest(&mut tx, site, newest.ts, newest.ts - clock_ahead).await?;
    }
    tx.commit().await?;
    // Other problems pass, but this one means that a part of the system is never recorded.
    if let Some(problem) = unused {
        warn!(site = site.0, %problem, "the device is only partly supported");
    }
    Ok(stored)
}

/// Whether a time is further ahead than clocks may differ.
pub(crate) fn is_future(ts: Timestamp, now: Timestamp) -> bool {
    ts.duration_since(now) > signed(MAX_CLOCK_SKEW)
}

fn check(sample: &Sample, now: Timestamp) -> Result<(), Refusal> {
    let out_of_range = |code, detail| {
        Err(Refusal {
            code,
            detail,
            clock_in_doubt: true,
        })
    };
    if is_future(sample.ts, now) {
        return out_of_range(
            RejectCode::InvalidMessage,
            "the time of a sample is in the future, although the clocks agree",
        );
    }
    if now.duration_since(sample.ts) > signed(MAX_BACKFILL) {
        return out_of_range(RejectCode::SampleTooOld, "a sample is too old");
    }
    let refuse = |code, detail| {
        Err(Refusal {
            code,
            detail,
            clock_in_doubt: false,
        })
    };
    let nanoseconds = NORMAL_INTERVAL.as_nanos() as i128;
    if sample.ts.as_nanosecond().rem_euclid(nanoseconds) != 0 {
        return refuse(
            RejectCode::InvalidMessage,
            "the time of a stored sample is not a full minute",
        );
    }
    if raw_size(&sample.raw) > MAX_RAW_BYTES {
        return refuse(RejectCode::InvalidMessage, "a sample is too large");
    }
    Ok(())
}

fn signed(duration: std::time::Duration) -> SignedDuration {
    SignedDuration::from_secs(duration.as_secs().cast_signed())
}

/// The values that belong in the time series: all of them, whatever they mean, but not what
/// identifies the device. A collector does not send that, but this must not depend on it.
fn storable(raw: &RawValues) -> Cow<'_, RawValues> {
    let is_identifying = |epc: &Epc| IDENTIFYING.contains(epc);
    let mut raw = Cow::Borrowed(raw);
    if raw.values().any(|values| values.keys().any(is_identifying)) {
        for values in raw.to_mut().values_mut() {
            values.retain(|epc, _| !is_identifying(epc));
        }
    }
    raw
}

/// Lets transactions that store samples for the same site run one after the other.
///
/// Otherwise two of them could each insert one of two neighbouring readings without seeing the
/// other one, and `mark_dirty` would miss a bucket. Binding a device to the site waits as well.
pub(crate) async fn lock_site(connection: &mut PgConnection, site: SiteId) -> sqlx::Result<()> {
    // NO KEY, because inserting rows that refer to the site takes a KEY SHARE lock.
    sqlx::query_scalar!(
        "SELECT id FROM sites WHERE id = $1 FOR NO KEY UPDATE",
        site.0
    )
    .fetch_one(connection)
    .await?;
    Ok(())
}

async fn insert_raw(
    connection: &mut PgConnection,
    site: SiteId,
    ts: Timestamp,
    raw: &RawValues,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO samples_raw (site_id, ts, raw) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
        site.0,
        ts.to_sqlx(),
        Json(storable(raw)) as _
    )
    .execute(connection)
    .await?;
    Ok(())
}

/// Marks the 15-minute buckets that new readings affect.
///
/// That is the bucket that has its power and state, the bucket that has the energy counted up to
/// it, and the one that has the energy counted from it to the reading that follows. The first two
/// differ if the reading lies exactly between them; see [`rollup`](crate::rollup).
///
/// A reading also decides whether the ones next to it are wrong, and with that it affects the steps
/// that end at them or go past them. The one before it lies at most [`OUTLIER_WINDOW`] back. The
/// one after it can lie as far ahead, and so can the one after that, up to which the step can then
/// reach. All steps that end in this time are taken, because this is simpler than to find out
/// which ones are affected, and calculating a bucket again does no harm.
///
/// Farther ahead there is only the step to the reading that follows. That one is found for each
/// counter separately, since readings without a value for a counter are skipped when energy is
/// calculated. For the energy of the house, all those are skipped that lack one of its four
/// counters.
async fn mark_dirty(
    connection: &mut PgConnection,
    site: SiteId,
    new: &[Reading],
) -> sqlx::Result<()> {
    let times = |moved: fn(Timestamp) -> Timestamp| -> Vec<jiff_sqlx::Timestamp> {
        let times = new.iter().map(|reading| moved(reading.ts).to_sqlx());
        times.collect()
    };
    // Sorted, so that all transactions lock the marks in the same order.
    sqlx::query!(
        "INSERT INTO rollup_dirty (tier, site_id, bucket_start)
         SELECT DISTINCT '15m', $1::bigint, date_bin('15 minutes', affected.moment, 'epoch')
         FROM unnest($2::timestamptz[], $3::timestamptz[], $4::timestamptz[]) near (ts, first, last)
         JOIN samples_1m new ON new.site_id = $1 AND new.ts = near.ts
         CROSS JOIN LATERAL (
             SELECT new.ts AS moment
             UNION ALL
             SELECT step.ends_at - interval '1 microsecond' FROM (
                 SELECT ts AS ends_at FROM samples_1m
                 WHERE site_id = $1 AND ts BETWEEN near.first AND near.last
                 UNION ALL
                 (SELECT ts FROM samples_1m
                  WHERE site_id = $1 AND ts > new.ts
                    AND new.pv_total_wh IS NOT NULL AND pv_total_wh IS NOT NULL
                  ORDER BY ts LIMIT 1)
                 UNION ALL
                 (SELECT ts FROM samples_1m
                  WHERE site_id = $1 AND ts > new.ts
                    AND new.bought_total_wh IS NOT NULL AND bought_total_wh IS NOT NULL
                  ORDER BY ts LIMIT 1)
                 UNION ALL
                 (SELECT ts FROM samples_1m
                  WHERE site_id = $1 AND ts > new.ts
                    AND new.sold_total_wh IS NOT NULL AND sold_total_wh IS NOT NULL
                  ORDER BY ts LIMIT 1)
                 UNION ALL
                 (SELECT ts FROM samples_1m
                  WHERE site_id = $1 AND ts > new.ts
                    AND new.charged_total_wh IS NOT NULL AND charged_total_wh IS NOT NULL
                  ORDER BY ts LIMIT 1)
                 UNION ALL
                 (SELECT ts FROM samples_1m
                  WHERE site_id = $1 AND ts > new.ts
                    AND new.discharged_total_wh IS NOT NULL AND discharged_total_wh IS NOT NULL
                  ORDER BY ts LIMIT 1)
                 UNION ALL
                 (SELECT ts FROM samples_1m
                  WHERE site_id = $1 AND ts > new.ts
                    AND new.pcs_in_total_wh IS NOT NULL AND pcs_in_total_wh IS NOT NULL
                  ORDER BY ts LIMIT 1)
                 UNION ALL
                 (SELECT ts FROM samples_1m
                  WHERE site_id = $1 AND ts > new.ts
                    AND new.pcs_out_total_wh IS NOT NULL AND pcs_out_total_wh IS NOT NULL
                  ORDER BY ts LIMIT 1)
                 UNION ALL
                 (SELECT ts FROM samples_1m
                  WHERE site_id = $1 AND ts > new.ts
                    AND num_nulls(new.bought_total_wh, new.sold_total_wh, new.pcs_in_total_wh,
                                  new.pcs_out_total_wh) = 0
                    AND num_nulls(bought_total_wh, sold_total_wh, pcs_in_total_wh,
                                  pcs_out_total_wh) = 0
                  ORDER BY ts LIMIT 1)
             ) step
         ) affected
         ORDER BY 3
         ON CONFLICT (tier, site_id, bucket_start) DO UPDATE SET marked_at = now()",
        site.0,
        &times(|ts| ts) as _,
        &times(|ts| ts - OUTLIER_WINDOW) as _,
        &times(|ts| ts + 2 * OUTLIER_WINDOW) as _
    )
    .execute(connection)
    .await?;
    Ok(())
}

async fn update_latest(
    connection: &mut PgConnection,
    site: SiteId,
    ts: Timestamp,
    taken_at: Timestamp,
) -> sqlx::Result<()> {
    sqlx::query!(
        "DELETE FROM site_latest WHERE site_id = $1 AND ts < $2",
        site.0,
        ts.to_sqlx()
    )
    .execute(&mut *connection)
    .await?;
    // Does nothing if a newer reading is still there.
    sqlx::query!(
        "INSERT INTO site_latest (
             site_id, ts, taken_at, soc_percent, battery_power_w, pv_power_w, grid_power_w, house_power_w,
             pv_total_wh, charged_total_wh, discharged_total_wh, bought_total_wh, sold_total_wh,
             operating_state, fault, fault_code, charged_dc_total_wh,
             discharged_dc_total_wh, pcs_in_total_wh, pcs_out_total_wh,
             pcs_power_w, pv_sold_total_wh, discharge_capacity_wh, chargeable_wh,
             dischargeable_wh, operation_mode, mode_schedule, output_restraint,
             health_percent, grid_connection
         )
         SELECT
             site_id, ts, $3, soc_percent, battery_power_w, pv_power_w, grid_power_w, house_power_w,
             pv_total_wh, charged_total_wh, discharged_total_wh, bought_total_wh, sold_total_wh,
             operating_state, fault, fault_code, charged_dc_total_wh,
             discharged_dc_total_wh, pcs_in_total_wh, pcs_out_total_wh,
             pcs_power_w, pv_sold_total_wh, discharge_capacity_wh, chargeable_wh,
             dischargeable_wh, operation_mode, mode_schedule, output_restraint,
             health_percent, grid_connection
         FROM samples_1m WHERE site_id = $1 AND ts = $2
         ON CONFLICT DO NOTHING",
        site.0,
        ts.to_sqlx(),
        taken_at.to_sqlx()
    )
    .execute(connection)
    .await?;
    Ok(())
}
