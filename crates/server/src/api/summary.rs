//! What can be said about a period as a whole.

use axum::{Json, extract::State};
use jiff::{Timestamp, ToSpan as _, tz::TimeZone};
use jiff_sqlx::ToSqlx as _;
use serde::Serialize;
use sqlx::PgConnection;
use utoipa::ToSchema;

use super::{
    access::SiteAccess,
    energy::EnergyItem,
    error::{ApiError, ErrorBody, ErrorCode},
    period::{Dates, MAX_YEARS, last_full_minute},
    tier::Tier,
};
use crate::{
    SiteId, energy,
    rollup::calendar::{self, Span},
    server::AppState,
};

/// With less than this share of all readings, in percent, a period counts as partly missing.
const MIN_COVERAGE_PERCENT: i64 = 95;

/// The efficiency is given only if so many times the capacity of the battery has been charged. The
/// charge is known to a percent only, which would weigh too much otherwise.
const MIN_FULL_CHARGES: i64 = 5;

/// What can be said about a period as a whole. If it is not over, this is about the time so far.
#[derive(Debug, Serialize, ToSchema)]
pub struct Summary {
    /// The energy and what is to be known about it, as for a single day. `soc_last` is `null`.
    energy: EnergyItem,
    /// Whether some of the energy that has flowed in this period counts for a later one, because readings
    /// were missing at its end. If they were missing all the time, this tells whether the energy is known
    /// at all.
    energy_counted_later: bool,
    /// Number of readings if none were missing: from the first one of the site on, and up to the
    /// present if the period is not over.
    expected_samples: i64,
    /// Whether so many readings are missing that the charge, the time without charge and the highest
    /// power may be wrong. The energy does not suffer from that.
    is_partial: bool,
    /// Lowest charge of the battery in percent.
    #[schema(required, minimum = 0, maximum = 100)]
    soc_min: Option<i16>,
    /// Highest charge of the battery in percent.
    #[schema(required, minimum = 0, maximum = 100)]
    soc_max: Option<i16>,
    /// Minutes in which the battery was empty, not counting those without a reading.
    empty_minutes: i64,
    /// Highest power of the solar panels. 0 W, at the first reading, if there was no generation at all.
    #[schema(required)]
    pv_power_max: Option<Peak>,
    /// Highest power that the house has used.
    #[schema(required)]
    house_power_max: Option<Peak>,
    /// Share of the charged energy that came out of the battery again or is still in it. Only to see
    /// how it changes. `null` if that cannot be told.
    #[schema(required)]
    efficiency_percent: Option<f64>,
    /// Why there is no efficiency. `null` if there is one.
    #[schema(required)]
    no_efficiency: Option<NoEfficiency>,
}

/// `too_little_charged`: the charge is only known to a percent, which would weigh too much. `disturbed`: a
/// counter started again or had an impossible value, or the device was replaced. `unknown`: there are no
/// readings from which it could be calculated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
enum NoEfficiency {
    TooLittleCharged,
    Disturbed,
    Unknown,
}

/// The highest power that was read, mostly every second. Of times for which there is only one reading a
/// minute, what happened in between is not known.
#[derive(Debug, Serialize, ToSchema)]
pub struct Peak {
    power_w: i32,
    /// It was measured within `step_s` seconds from here on, for the first time if it was more often.
    #[schema(value_type = String, format = DateTime)]
    at: Timestamp,
    /// 60 if the minute is still known, otherwise 900 or 3600.
    step_s: i64,
}

/// Totals and extremes of a period
///
/// For up to 100 years. The shares of the energy, such as how much of what was used was not bought, can
/// be calculated from the amounts.
#[utoipa::path(
    get,
    path = "/sites/{id}/summary",
    params(("id" = i64, Path, description = "Number of the site"), Dates),
    responses(
        (status = 200, description = "The summary", body = Summary),
        (status = 400, description = "`invalid_request`, also if the period is too long", body = ErrorBody),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if the user may not see the site", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn get_summary(
    State(app): State<AppState>,
    access: SiteAccess,
    dates: Dates,
) -> Result<Json<Summary>, ApiError> {
    if dates.is_longer_than(MAX_YEARS.years()) {
        return Err(ErrorCode::InvalidRequest.into());
    }
    let (pool, site) = (&app.pool, access.site);
    let zone = calendar::zone_of(site, &access.details(&app).await?.timezone);
    let period = dates.period(&zone)?;
    let span = period.span;

    // All from one moment, even if rollups are being calculated.
    let mut tx = pool
        .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .await?;
    let (energy, energy_counted_later) = energy::total(&mut tx, site, &period).await?;
    let states = sqlx::query!(
        r#"SELECT min(soc_min) AS soc_min, max(soc_max) AS soc_max,
                  coalesce(sum(empty), 0) AS "empty!"
           FROM rollup_1d WHERE site_id = $1 AND day >= $2 AND day < $3"#,
        site.0,
        dates.from.to_sqlx(),
        dates.to.to_sqlx()
    )
    .fetch_one(&mut *tx)
    .await?;
    let first = read_first_hour(&mut tx, site, &zone).await?;
    let expected_samples = expected_samples(span, first, app.clock.now());
    let battery = read_battery(&mut tx, site, span).await?;
    let pv_power_max = read_peak(&mut tx, site, span, "pv").await?;
    let house_power_max = read_peak(&mut tx, site, span, "house").await?;
    tx.commit().await?;
    let efficiency = battery
        .zip(energy.readings.discharge_capacity_wh)
        .ok_or(NoEfficiency::Unknown)
        .and_then(|(battery, capacity)| battery.efficiency_percent(capacity.into()));
    Ok(Json(Summary {
        expected_samples,
        is_partial: is_partial(energy.readings.samples, expected_samples),
        soc_min: states.soc_min,
        soc_max: states.soc_max,
        empty_minutes: states.empty,
        pv_power_max,
        house_power_max,
        efficiency_percent: efficiency.ok(),
        no_efficiency: efficiency.err(),
        energy: energy.into(),
        energy_counted_later,
    }))
}

/// The first hour of a site that has readings, and how many.
#[derive(Debug, Clone, Copy)]
struct FirstHour {
    span: Span,
    samples: i64,
}

/// The hours are never dropped, so the answer stays the same for ever.
async fn read_first_hour(
    connection: &mut PgConnection,
    site: SiteId,
    zone: &TimeZone,
) -> sqlx::Result<Option<FirstHour>> {
    let row = sqlx::query!(
        "SELECT bucket_start, samples FROM rollup_1h WHERE site_id = $1 AND samples > 0
         ORDER BY bucket_start LIMIT 1",
        site.0
    )
    .fetch_optional(connection)
    .await?;
    Ok(row.map(|row| FirstHour {
        span: calendar::hour(row.bucket_start.to_jiff(), zone),
        samples: row.samples.into(),
    }))
}

/// One for every full minute that is over, but none before the first reading of the site: otherwise,
/// its first day, month and year would be partial for ever. In its first hour, exactly those are
/// expected that are there, because later nobody knows any more in which minute it began.
fn expected_samples(period: Span, first: Option<FirstHour>, now: Timestamp) -> i64 {
    let Some(first) = first.filter(|first| first.span.start < period.end) else {
        return 0;
    };
    let (from, samples) = if first.span.start < period.start {
        (period.start, 0)
    } else {
        (first.span.end, first.samples)
    };
    let until = period.end.min(last_full_minute(now));
    samples + (until.duration_since(from).as_secs() / 60).max(0)
}

fn is_partial(samples: i64, expected: i64) -> bool {
    samples * 100 < expected * MIN_COVERAGE_PERCENT
}

/// Finds the highest power of a period, and when that was.
///
/// The hours are never dropped, so they know the power itself, whatever is left of the finer tiers.
/// Those are only asked for the time within that hour.
async fn read_peak(
    connection: &mut PgConnection,
    site: SiteId,
    period: Span,
    what: &str,
) -> sqlx::Result<Option<Peak>> {
    let row = sqlx::query!(
        r#"WITH highest AS (
               SELECT bucket_start, power FROM (
                   SELECT bucket_start,
                          CASE $4 WHEN 'pv' THEN pv_power_max ELSE house_power_max END AS power
                   FROM rollup_1h
                   WHERE site_id = $1 AND bucket_start >= $2 AND bucket_start < $3
               ) hours
               WHERE power IS NOT NULL ORDER BY power DESC, bucket_start LIMIT 1
           )
           SELECT power AS "power!", bucket_start AS "hour!",
                  (SELECT min(q.bucket_start) FROM rollup_15m q
                   WHERE q.site_id = $1 AND q.bucket_start >= highest.bucket_start
                     AND q.bucket_start < highest.bucket_start + interval '1 hour'
                     AND CASE $4 WHEN 'pv' THEN q.pv_power_max ELSE q.house_power_max END = power
                  ) AS quarter,
                  (SELECT min(s.ts) FROM samples_1m s
                   WHERE s.site_id = $1 AND s.ts >= highest.bucket_start
                     AND s.ts < highest.bucket_start + interval '1 hour'
                     AND CASE $4 WHEN 'pv' THEN coalesce(s.pv_power_max, s.pv_power_w)
                                 ELSE coalesce(s.house_power_max, s.house_power_w) END = power
                  ) AS minute
           FROM highest"#,
        site.0,
        period.start.to_sqlx(),
        period.end.to_sqlx(),
        what
    )
    .fetch_optional(connection)
    .await?;
    Ok(row.map(|row| {
        let (at, tier) = match (row.minute, row.quarter) {
            (Some(minute), _) => (minute, Tier::Minute),
            (None, Some(quarter)) => (quarter, Tier::Quarter),
            (None, None) => (row.hour, Tier::Hour),
        };
        Peak {
            power_w: row.power,
            at: at.to_jiff(),
            step_s: tier.step().as_secs(),
        }
    }))
}

/// What went into the battery and came out of it between two moments at which its charge is known.
#[derive(Debug, Clone, Copy)]
struct Battery {
    soc_before: i16,
    soc_after: i16,
    charged_wh: i64,
    discharged_wh: i64,
    /// Whether a counter has not simply gone up, or the device was replaced.
    is_disturbed: bool,
}

/// The charge at the start is the last one before it, from which on the energy counts. If there is
/// none, the site is new, and the time begins with the end of its first hour instead.
async fn read_battery(
    connection: &mut PgConnection,
    site: SiteId,
    period: Span,
) -> sqlx::Result<Option<Battery>> {
    sqlx::query_as!(
        Battery,
        r#"WITH first AS (
               SELECT bucket_start, soc_last FROM (
                   (SELECT bucket_start, soc_last FROM rollup_1h
                    WHERE site_id = $1 AND bucket_start < $2 AND soc_last IS NOT NULL
                    ORDER BY bucket_start DESC LIMIT 1)
                   UNION ALL
                   (SELECT bucket_start, soc_last FROM rollup_1h
                    WHERE site_id = $1 AND bucket_start >= $2 AND bucket_start < $3
                      AND soc_last IS NOT NULL
                    ORDER BY bucket_start LIMIT 1)
               ) known ORDER BY bucket_start LIMIT 1
           ), last AS (
               SELECT soc_last FROM rollup_1h
               WHERE site_id = $1 AND bucket_start >= $2 AND bucket_start < $3
                 AND soc_last IS NOT NULL
               ORDER BY bucket_start DESC LIMIT 1
           )
           SELECT first.soc_last AS "soc_before!", last.soc_last AS "soc_after!",
                  coalesce(sum(h.charged_wh), 0)::bigint AS "charged_wh!",
                  coalesce(sum(h.discharged_wh), 0)::bigint AS "discharged_wh!",
                  sum(h.resets + h.implausible) > 0 OR EXISTS (
                      SELECT FROM devices WHERE site_id = $1
                        AND previous_until >= first.bucket_start AND previous_until < $3
                  ) AS "is_disturbed!"
           FROM first CROSS JOIN last
           JOIN rollup_1h h ON h.site_id = $1 AND h.bucket_start > first.bucket_start
               AND h.bucket_start >= $2 AND h.bucket_start < $3
           GROUP BY first.bucket_start, first.soc_last, last.soc_last"#,
        site.0,
        period.start.to_sqlx(),
        period.end.to_sqlx()
    )
    .fetch_optional(connection)
    .await
}

impl Battery {
    /// To a tenth of a percent.
    fn efficiency_percent(&self, capacity_wh: i64) -> Result<f64, NoEfficiency> {
        if self.is_disturbed {
            return Err(NoEfficiency::Disturbed);
        }
        if capacity_wh <= 0 {
            return Err(NoEfficiency::Unknown);
        }
        if self.charged_wh < MIN_FULL_CHARGES * capacity_wh {
            return Err(NoEfficiency::TooLittleCharged);
        }
        let gained_wh = f64::from(self.soc_after - self.soc_before) / 100.0 * capacity_wh as f64;
        let share = (self.discharged_wh as f64 + gained_wh) / self.charged_wh as f64;
        Ok((share * 1000.0).round() / 10.0)
    }
}

#[cfg(test)]
mod tests {
    use jiff::SignedDuration;

    use super::*;

    #[test]
    fn the_present_minute_is_not_expected_yet() {
        let start = Timestamp::from_second(1_800_000_000).unwrap();
        let period = Span {
            start,
            end: start + SignedDuration::from_hours(24),
        };
        let long_ago = first_hour(start - SignedDuration::from_hours(1000), 5);
        for (seconds, expected) in [
            (-3600, 0),
            (0, 0),
            (59, 0),
            (60, 1),
            (12 * 3600 + 30, 720),
            (24 * 3600, 1440),
            (100 * 3600, 1440),
        ] {
            let now = start + SignedDuration::from_secs(seconds);
            assert_eq!(
                expected_samples(period, long_ago, now),
                expected,
                "{seconds}"
            );
        }
    }

    fn first_hour(start: Timestamp, samples: i64) -> Option<FirstHour> {
        let end = start + SignedDuration::from_hours(1);
        let span = Span { start, end };
        Some(FirstHour { span, samples })
    }

    #[test]
    fn readings_are_expected_from_the_first_one_on() {
        let start = Timestamp::from_second(1_800_000_000).unwrap();
        let hours = SignedDuration::from_hours;
        let period = Span {
            start,
            end: start + hours(24),
        };
        let now = start + hours(12);
        for (first, expected) in [
            (None, 0),
            (first_hour(start - hours(1), 7), 720),
            (first_hour(start, 7), 7 + 660),
            (first_hour(start + hours(10), 7), 7 + 60),
            // The present hour, with the reading of the present minute.
            (first_hour(start + hours(12), 1), 1),
            (first_hour(start + hours(24), 7), 0),
        ] {
            assert_eq!(expected_samples(period, first, now), expected, "{first:?}");
        }
    }

    #[test]
    fn a_period_is_partial_below_95_percent() {
        assert!(!is_partial(1368, 1440));
        assert!(is_partial(1367, 1440));
        assert!(is_partial(0, 1));
        assert!(!is_partial(0, 0), "nothing can be missing yet");
        assert!(!is_partial(1, 0));
    }

    #[test]
    fn the_efficiency_counts_what_is_still_in_the_battery() {
        let battery = Battery {
            soc_before: 20,
            soc_after: 70,
            charged_wh: 50_000,
            discharged_wh: 40_000,
            is_disturbed: false,
        };
        assert_eq!(battery.efficiency_percent(10_000), Ok(90.0));
        let less = Battery {
            soc_before: 70,
            soc_after: 20,
            ..battery
        };
        assert_eq!(less.efficiency_percent(10_000), Ok(70.0));
        let uneven = Battery {
            soc_after: 20,
            charged_wh: 60_000,
            discharged_wh: 40_004,
            ..battery
        };
        assert_eq!(uneven.efficiency_percent(10_000), Ok(66.7));

        let none = |battery: Battery, capacity| battery.efficiency_percent(capacity).unwrap_err();
        assert_eq!(none(battery, 10_001), NoEfficiency::TooLittleCharged);
        assert_eq!(none(battery, 0), NoEfficiency::Unknown);
        let disturbed = Battery {
            is_disturbed: true,
            ..battery
        };
        assert_eq!(none(disturbed, 10_000), NoEfficiency::Disturbed);
        // Nothing would change that, however much is charged.
        assert_eq!(none(disturbed, 10_001), NoEfficiency::Disturbed);
    }
}
