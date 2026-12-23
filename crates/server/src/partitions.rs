//! Monthly partitions: creates them ahead of time and drops them when they have expired.

use jiff::{SignedDuration, Span, Timestamp, civil::Date, tz::TimeZone};
use jiff_sqlx::ToSqlx as _;
use nichikon_decoder::OUTLIER_WINDOW;
use sqlx::{AssertSqlSafe, PgPool};
use tracing::{info, warn};

use crate::Retention;

pub(crate) const SAMPLES_1M: &str = "samples_1m";
const SAMPLES_RAW: &str = "samples_raw";
pub(crate) const ROLLUP_15M: &str = "rollup_15m";

/// Start of the UTC month that contains `ts`.
pub(crate) fn month_start(ts: Timestamp) -> Timestamp {
    to_timestamp(TimeZone::UTC.to_datetime(ts).date().first_of_month())
}

/// Creates the partitions that readings from the month of `ts` need, unless they exist.
pub(crate) async fn ensure_month(pool: &PgPool, ts: Timestamp) -> sqlx::Result<()> {
    sqlx::query!(
        "SELECT count(create_month_partition(parent, $2)) FROM unnest($1::text[]) parent",
        &[SAMPLES_1M, SAMPLES_RAW, ROLLUP_15M].map(str::to_owned) as &[String],
        ts.to_sqlx()
    )
    .fetch_one(pool)
    .await?;
    Ok(())
}

/// Creates the partitions for this month and the next one.
pub async fn create_upcoming(pool: &PgPool, now: Timestamp) -> sqlx::Result<()> {
    let this_month = month_start(now);
    ensure_month(pool, this_month).await?;
    ensure_month(pool, next_month(this_month)).await
}

/// Drops the partitions that hold only expired data. Returns their names.
///
/// A partition stays as long as any rollup up to its end is still to be calculated. That includes
/// its last bucket, which the reading at the first moment of the next month closes: storing that
/// reading marks the bucket, and it cannot arrive any more once the month has expired. The first
/// buckets of the next month count too, since they need several readings before them, to tell
/// whether the last one is wrong. All later buckets need only the last reading of each counter.
/// That is kept in `energy_baselines`, from where the next reading counts on.
pub async fn drop_expired(
    pool: &PgPool,
    now: Timestamp,
    retention: Retention,
) -> sqlx::Result<Vec<String>> {
    let mut dropped = Vec::new();
    for (parent, days) in [
        (SAMPLES_1M, retention.samples_1m_days),
        (SAMPLES_RAW, retention.samples_raw_days),
        (ROLLUP_15M, retention.rollup_15m_days),
    ] {
        let oldest_kept = now - SignedDuration::from_hours(24 * i64::from(days));
        for month in existing_months(pool, parent).await? {
            let start = to_timestamp(month);
            let end = next_month(start);
            if end > oldest_kept {
                break;
            }
            let name = partition_name(parent, month);
            if !drop_partition(pool, parent, &name, start, end).await? {
                warn!(partition = name, "kept, because rollups are still pending");
                break;
            }
            info!(partition = name, "dropped expired partition");
            dropped.push(name);
        }
    }
    Ok(dropped)
}

/// Returns `false`, and drops nothing, if rollups are pending.
async fn drop_partition(
    pool: &PgPool,
    parent: &str,
    name: &str,
    start: Timestamp,
    end: Timestamp,
) -> sqlx::Result<bool> {
    let mut tx = pool.begin().await?;
    // Dropping needs an exclusive lock on the parent, and everybody who comes later has to wait
    // behind it. If a long query is running, give up and let the next run try again.
    sqlx::query("SET LOCAL lock_timeout = '5s'")
        .execute(&mut *tx)
        .await?;
    let pending = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT FROM rollup_dirty WHERE bucket_start < $1) AS "pending!""#,
        (end + 2 * OUTLIER_WINDOW).to_sqlx()
    )
    .fetch_one(&mut *tx)
    .await?;
    if pending {
        return Ok(false);
    }
    if parent == SAMPLES_1M {
        sqlx::query!(
            "INSERT INTO energy_baselines (
                 site_id, series, ts, pv_total_wh, bought_total_wh, sold_total_wh,
                 charged_total_wh, discharged_total_wh, pcs_in_total_wh, pcs_out_total_wh
             )
             SELECT DISTINCT ON (s.site_id, v.series)
                 s.site_id, v.series, s.ts, s.pv_total_wh, s.bought_total_wh, s.sold_total_wh,
                 s.charged_total_wh, s.discharged_total_wh, s.pcs_in_total_wh, s.pcs_out_total_wh
             FROM samples_1m s
             CROSS JOIN LATERAL (VALUES
                 ('pv', s.pv_total_wh IS NOT NULL),
                 ('bought', s.bought_total_wh IS NOT NULL),
                 ('sold', s.sold_total_wh IS NOT NULL),
                 ('charged', s.charged_total_wh IS NOT NULL),
                 ('discharged', s.discharged_total_wh IS NOT NULL),
                 ('pcs_in', s.pcs_in_total_wh IS NOT NULL),
                 ('pcs_out', s.pcs_out_total_wh IS NOT NULL),
                 ('house', num_nulls(s.bought_total_wh, s.sold_total_wh, s.pcs_in_total_wh,
                                     s.pcs_out_total_wh) = 0)
             ) v (series, present)
             WHERE s.ts >= $1 AND s.ts < $2 AND v.present
             ORDER BY s.site_id, v.series, s.ts DESC
             ON CONFLICT (site_id, series) DO UPDATE SET
                 ts = excluded.ts, pv_total_wh = excluded.pv_total_wh,
                 bought_total_wh = excluded.bought_total_wh,
                 sold_total_wh = excluded.sold_total_wh,
                 charged_total_wh = excluded.charged_total_wh,
                 discharged_total_wh = excluded.discharged_total_wh,
                 pcs_in_total_wh = excluded.pcs_in_total_wh,
                 pcs_out_total_wh = excluded.pcs_out_total_wh
             WHERE excluded.ts > energy_baselines.ts",
            start.to_sqlx(),
            end.to_sqlx()
        )
        .execute(&mut *tx)
        .await?;
    }
    // The name consists of a constant and two numbers.
    sqlx::query(AssertSqlSafe(format!("DROP TABLE {name}")))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(true)
}

/// Start of the oldest partition of a table. Partitions are dropped from the oldest one on, so
/// everything from there on that has ever been stored is still there. `None` if there is none.
pub(crate) async fn oldest(pool: &PgPool, parent: &str) -> sqlx::Result<Option<Timestamp>> {
    let months = existing_months(pool, parent).await?;
    Ok(months.first().copied().map(to_timestamp))
}

/// First days of the months for which a table has partitions, oldest first.
async fn existing_months(pool: &PgPool, parent: &str) -> sqlx::Result<Vec<Date>> {
    let names = sqlx::query_scalar!(
        r#"SELECT c.relname::text AS "name!" FROM pg_inherits i JOIN pg_class c ON c.oid = i.inhrelid
           WHERE i.inhparent = $1::text::regclass"#,
        parent
    )
    .fetch_all(pool)
    .await?;
    let mut months: Vec<Date> = names
        .iter()
        .filter_map(|name| {
            let month = name.strip_prefix(parent)?.strip_prefix('_')?;
            let (year, month) = month.split_once('_')?;
            Date::new(year.parse().ok()?, month.parse().ok()?, 1).ok()
        })
        .collect();
    months.sort();
    Ok(months)
}

fn partition_name(parent: &str, month: Date) -> String {
    format!("{parent}_{:04}_{:02}", month.year(), month.month())
}

fn next_month(month_start: Timestamp) -> Timestamp {
    let date = TimeZone::UTC.to_datetime(month_start).date();
    to_timestamp(date.saturating_add(Span::new().months(1)))
}

fn to_timestamp(date: Date) -> Timestamp {
    TimeZone::UTC
        .to_timestamp(date.to_datetime(jiff::civil::Time::midnight()))
        .expect("UTC has every date in the range of Timestamp")
}
