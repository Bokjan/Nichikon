//! Power and charge over time, for curves.

use axum::{Json, extract::State};
use jiff::{SignedDuration, Timestamp, tz::TimeZone};
use jiff_sqlx::ToSqlx as _;
use serde::Serialize;
use sqlx::PgPool;
use utoipa::ToSchema;

use super::{
    access::SiteAccess,
    error::{ApiError, ErrorBody, ErrorCode},
    period::Dates,
};
use crate::{
    SiteId,
    partitions::{self, ROLLUP_15M, SAMPLES_1M},
    rollup::calendar::{self, Span},
    server::AppState,
};

const MAX_DAYS: i32 = 31;

/// Up to here, every minute is shown.
const MAX_DAYS_BY_MINUTE: i32 = 2;

/// Power and charge at regular steps. The value at index `i` of each array belongs to the time
/// from `start` + `i` × `step_s` on. It is `null` if nothing was measured.
#[derive(Debug, Serialize, ToSchema)]
pub struct Power {
    /// First moment of the period.
    #[schema(value_type = String, format = DateTime)]
    start: Timestamp,
    /// End of the period. If that is in the future, the arrays end earlier, at the present.
    #[schema(value_type = String, format = DateTime)]
    end: Timestamp,
    /// Seconds from one value to the next: 60 for single readings, 900 or 3600 for averages.
    step_s: i64,
    pv_power_w: Vec<Option<i32>>,
    house_power_w: Vec<Option<i32>>,
    /// Negative when buying, positive when selling.
    grid_power_w: Vec<Option<i32>>,
    /// Positive when charging, negative when discharging.
    battery_power_w: Vec<Option<i32>>,
    /// If a step has several readings, the charge at its last one.
    soc_percent: Vec<Option<i32>>,
}

/// Power and charge over time
///
/// For 1 to 31 days. Up to 2 days there is a value for each minute, and otherwise the average of
/// each 15 minutes. Of days so long ago that these values have been deleted, there are coarser ones:
/// averages of 15 minutes or of an hour. All values of an answer have the same step.
///
/// An average is there only once its time is over. That of an hour is `null` if more than about 3
/// minutes of it are missing. The last minute can be `null` because its reading is still on the way.
#[utoipa::path(
    get,
    path = "/sites/{id}/power",
    params(("id" = i64, Path, description = "Number of the site"), Dates),
    responses(
        (status = 200, description = "The values", body = Power),
        (status = 400, description = "`invalid_request`, also if the period is too long", body = ErrorBody),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if the user may not see the site", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn get_power(
    State(app): State<AppState>,
    access: SiteAccess,
    dates: Dates,
) -> Result<Json<Power>, ApiError> {
    if dates.days() > MAX_DAYS {
        return Err(ErrorCode::InvalidRequest.into());
    }
    let site = access.site;
    let zone = calendar::zone_of(site, &access.details(&app).await?.timezone);
    let (start, end) = dates.bounds(&zone)?;
    let tier = choose_tier(&app.pool, site, dates.days(), start, end).await?;
    let mut power = Power::new(tier, start, end, app.clock.now());
    match tier {
        Tier::Minute => power.read_minutes(&app.pool, site).await?,
        Tier::Quarter => power.read_quarters(&app.pool, site).await?,
        Tier::Hour => power.read_hours(&app.pool, site, &zone).await?,
    }
    Ok(Json(power))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tier {
    Minute,
    Quarter,
    Hour,
}

impl Tier {
    fn step(self) -> SignedDuration {
        SignedDuration::from_mins(match self {
            Self::Minute => 1,
            Self::Quarter => 15,
            Self::Hour => 60,
        })
    }
}

/// The finest tier that suits the length of the period and has lost none of its data.
async fn choose_tier(
    pool: &PgPool,
    site: SiteId,
    days: i32,
    start: Timestamp,
    end: Timestamp,
) -> sqlx::Result<Tier> {
    if days <= MAX_DAYS_BY_MINUTE && !has_lost_data(pool, SAMPLES_1M, site, start, end).await? {
        return Ok(Tier::Minute);
    }
    if !has_lost_data(pool, ROLLUP_15M, site, start, end).await? {
        return Ok(Tier::Quarter);
    }
    Ok(Tier::Hour)
}

/// Whether the table had data of the site in this period that has been dropped.
///
/// The retention settings alone cannot tell. Data stays up to a month longer, since whole months
/// are dropped, or even longer while rollups are pending. And if the settings have been raised,
/// what was dropped before does not come back. So this looks at the partitions: they are dropped
/// from the oldest one on, and what is before the oldest one that is left is gone.
///
/// But there may also have never been anything, if the server was set up later. A coarser tier would
/// show nothing more then. The hourly rollups are never dropped, so they know.
async fn has_lost_data(
    pool: &PgPool,
    table: &str,
    site: SiteId,
    start: Timestamp,
    end: Timestamp,
) -> sqlx::Result<bool> {
    let oldest = partitions::oldest(pool, table).await?;
    let end = oldest.map_or(end, |oldest| oldest.min(end));
    if end <= start {
        return Ok(false);
    }
    sqlx::query_scalar!(
        r#"SELECT EXISTS (
               SELECT FROM rollup_1h
               WHERE site_id = $1 AND bucket_start >= $2 AND bucket_start < $3 AND samples > 0
           ) AS "had_data!""#,
        site.0,
        start.to_sqlx(),
        end.to_sqlx()
    )
    .fetch_one(pool)
    .await
}

/// Up to this much of an hour may be missing, and as much may be added from before it. It is enough for
/// the readings that are lost when a collector is started again or the network fails for a moment.
/// What is measured in the rest speaks for the hour, and the power is wrong by a twentieth at most,
/// because it is not known which readings are missing.
const TOLERANCE: SignedDuration = SignedDuration::from_mins(3);

/// The time in which the energy of a bucket has flowed. `None` if that is so different from the time
/// of the bucket that its average would say something about another time.
///
/// Energy is known up to the last reading, and from the first one on, or from the last one before the
/// bucket if the one at its start is missing. The number of readings, of which there is one a
/// minute, tells about how long that is. If some are missing in the middle, the energy covers their
/// time all the same, but nothing distinguishes that from missing ones at the end.
fn covered_time(bucket: Span, samples: i32, gap_from: Option<Timestamp>) -> Option<SignedDuration> {
    let length = bucket.end.duration_since(bucket.start);
    let before = gap_from.map_or(SignedDuration::ZERO, |from| {
        bucket.start.duration_since(from)
    });
    // The energy of the first minute is there, although the reading at its start is not.
    let steps = i64::from(samples) + i64::from(gap_from.is_some());
    let within = SignedDuration::from_mins(steps).min(length);
    // Not only the sum has to be right: half an hour from before does not make up for half an hour
    // that is missing.
    (before + (length - within) <= TOLERANCE).then_some(before + within)
}

/// The values for one step.
#[derive(Debug, Clone, Copy, Default)]
struct Values {
    pv: Option<i32>,
    house: Option<i32>,
    grid: Option<i32>,
    battery: Option<i32>,
    soc: Option<i32>,
}

impl Power {
    /// The answer without any values yet, but with a place for each.
    ///
    /// A reading belongs to its moment, so those up to `now` are there. An average is misleading
    /// before its time is over, since it still changes.
    fn new(tier: Tier, start: Timestamp, end: Timestamp, now: Timestamp) -> Self {
        let step = tier.step().as_secs();
        let passed = now.duration_since(start).as_secs();
        let length = match tier {
            _ if now < start => 0,
            Tier::Minute => passed / step + 1,
            Tier::Quarter | Tier::Hour => passed / step,
        };
        let whole = end.duration_since(start).as_secs();
        // Rounded up: where the clocks change by half an hour, as on Lord Howe Island, a day does not
        // consist of whole hours. The hours after the change are then shown up to half an hour early.
        let length = length.min((whole + step - 1) / step) as usize;
        Self {
            start,
            end,
            step_s: step,
            pv_power_w: vec![None; length],
            house_power_w: vec![None; length],
            grid_power_w: vec![None; length],
            battery_power_w: vec![None; length],
            soc_percent: vec![None; length],
        }
    }

    /// The moment up to which there are places for values.
    fn until(&self) -> Timestamp {
        self.start + SignedDuration::from_secs(self.step_s) * self.pv_power_w.len() as i32
    }

    /// The step that contains a moment, which may not be before the start.
    fn index(&self, ts: Timestamp) -> usize {
        (ts.duration_since(self.start).as_secs() / self.step_s) as usize
    }

    fn set(&mut self, index: usize, values: Values) {
        self.pv_power_w[index] = values.pv;
        self.house_power_w[index] = values.house;
        self.grid_power_w[index] = values.grid;
        self.battery_power_w[index] = values.battery;
        self.soc_percent[index] = values.soc;
    }

    async fn read_minutes(&mut self, pool: &PgPool, site: SiteId) -> sqlx::Result<()> {
        let rows = sqlx::query!(
            "SELECT ts, pv_power_w, house_power_w, grid_power_w, battery_power_w, soc_percent
             FROM samples_1m WHERE site_id = $1 AND ts >= $2 AND ts < $3",
            site.0,
            self.start.to_sqlx(),
            self.until().to_sqlx()
        )
        .fetch_all(pool)
        .await?;
        for row in rows {
            let values = Values {
                pv: row.pv_power_w,
                house: row.house_power_w,
                grid: row.grid_power_w,
                battery: row.battery_power_w,
                soc: row.soc_percent.map(i32::from),
            };
            self.set(self.index(row.ts.to_jiff()), values);
        }
        Ok(())
    }

    async fn read_quarters(&mut self, pool: &PgPool, site: SiteId) -> sqlx::Result<()> {
        let rows = sqlx::query!(
            "SELECT bucket_start, pv_power_avg, house_power_avg, grid_power_avg,
                    battery_power_avg, soc_last
             FROM rollup_15m WHERE site_id = $1 AND bucket_start >= $2 AND bucket_start < $3",
            site.0,
            self.start.to_sqlx(),
            self.until().to_sqlx()
        )
        .fetch_all(pool)
        .await?;
        let whole = |average: Option<f64>| average.map(|average| average.round() as i32);
        for row in rows {
            let values = Values {
                pv: whole(row.pv_power_avg),
                house: whole(row.house_power_avg),
                grid: whole(row.grid_power_avg),
                battery: whole(row.battery_power_avg),
                soc: row.soc_last.map(i32::from),
            };
            self.set(self.index(row.bucket_start.to_jiff()), values);
        }
        Ok(())
    }

    /// There are no averages for hours, so they are calculated from the energy.
    async fn read_hours(
        &mut self,
        pool: &PgPool,
        site: SiteId,
        zone: &TimeZone,
    ) -> sqlx::Result<()> {
        let rows = sqlx::query!(
            "SELECT bucket_start, samples, pv_wh, house_wh, bought_wh, sold_wh, charged_wh,
                    discharged_wh, soc_last, gap_from
             FROM rollup_1h WHERE site_id = $1 AND bucket_start >= $2 AND bucket_start < $3
             ORDER BY bucket_start",
            site.0,
            self.start.to_sqlx(),
            self.until().to_sqlx()
        )
        .fetch_all(pool)
        .await?;
        for row in rows {
            let bucket = calendar::hour(row.bucket_start.to_jiff(), zone);
            let gap_from = row.gap_from.map(|ts| ts.to_jiff());
            let time = covered_time(bucket, row.samples, gap_from);
            let power =
                |wh: Option<i64>| Some((wh? as f64 * 3600.0 / time?.as_secs_f64()).round() as i32);
            let between = |to: Option<i64>, from: Option<i64>| power(Some(to? - from?));
            let values = Values {
                pv: power(row.pv_wh),
                house: power(row.house_wh),
                grid: between(row.sold_wh, row.bought_wh),
                battery: between(row.charged_wh, row.discharged_wh),
                soc: row.soc_last.map(i32::from),
            };
            self.set(self.index(bucket.start), values);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn energy_of_an_hour_covers_about_an_hour_or_says_nothing_about_it() {
        let start = Timestamp::from_second(1_800_000_000).unwrap();
        let minutes = SignedDuration::from_mins;
        // Length of the bucket, readings in it, and minutes from the last one before to its start.
        for (length, samples, before, covered) in [
            (60, 60, None, Some(60)),
            (60, 57, None, Some(57)),
            (60, 56, None, None),
            (60, 20, None, None),
            (60, 0, None, None),
            // The reading at the start is missing, and only that.
            (60, 59, Some(1), Some(61)),
            (60, 57, Some(1), Some(59)),
            (60, 56, Some(1), None),
            (60, 59, Some(3), Some(63)),
            (60, 59, Some(4), None),
            // Together it is an hour, but half of it is the one before.
            (60, 29, Some(30), None),
            // The reading at the start is there, but lacks one of the counters.
            (60, 60, Some(1), Some(61)),
            // The clocks change by half an hour.
            (30, 30, None, Some(30)),
            (30, 20, None, None),
            (30, 29, Some(1), Some(31)),
        ] {
            let bucket = Span {
                start,
                end: start + minutes(length),
            };
            let gap_from = before.map(|before| start - minutes(before));
            assert_eq!(
                covered_time(bucket, samples, gap_from),
                covered.map(minutes),
                "{length} {samples} {before:?}"
            );
        }
    }
}
