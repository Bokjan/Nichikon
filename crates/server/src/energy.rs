//! The energy of a home by the hour, by days and by longer times, and how far it can be trusted.
//!
//! It is read from the hourly and daily [rollups](crate::rollup), where it is counted by the steps from one
//! reading to the next. If readings were missing, the energy of the whole gap is in the bucket in which they
//! start again. That one knows since when, and the one in which the gap begins has to be told that it lacks
//! something at its end: this is what is added here.

use std::collections::HashMap;

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use jiff_sqlx::ToSqlx as _;
use sqlx::{PgConnection, PgExecutor, PgPool};

use crate::{
    SiteId,
    rollup::calendar::{self, Span},
};

/// Some whole days: a single one, a month, a year, or all that somebody asks for.
#[derive(Debug, Clone, Copy)]
pub struct Days {
    pub first: Date,
    /// The day after the last one.
    pub next: Date,
    pub span: Span,
}

/// What is known about the energy of some time.
#[derive(Debug, Clone)]
pub struct Bucket {
    pub span: Span,
    pub amounts: Amounts,
    pub marks: Marks,
    pub readings: Readings,
}

/// Energy in Wh. `None` if nothing is known about it.
#[derive(Debug, Clone, Default)]
pub struct Amounts {
    pub pv_wh: Option<i64>,
    /// Can be negative by a few Wh, because the counters are rounded separately.
    pub house_wh: Option<i64>,
    pub bought_wh: Option<i64>,
    pub sold_wh: Option<i64>,
    pub charged_wh: Option<i64>,
    pub discharged_wh: Option<i64>,
}

/// What is to be known about the amounts.
#[derive(Debug, Clone, Default)]
pub struct Marks {
    /// Set if they include energy from before the start: the time of the last reading before.
    pub gap_from: Option<Timestamp>,
    /// Up to when all of the energy is known. What has flowed since then counts for a later bucket, or for
    /// none if the device was replaced. `None` if no amount is known.
    pub energy_until: Option<Timestamp>,
    /// Whether the energy between two devices is missing.
    pub device_replaced: bool,
    /// How often a counter started again from a lower value.
    pub resets: i64,
    /// How many values were left out because they are impossible.
    pub implausible: i64,
}

/// What the readings of the time say besides the energy.
#[derive(Debug, Clone, Default)]
pub struct Readings {
    /// How many there are.
    pub samples: i64,
    /// How many of them have the output restrained, a fault, or no grid.
    pub restrained: i64,
    pub faulty: i64,
    pub islanded: i64,
    /// The last one. `None` without a fault, even if the device gave a code.
    pub fault_code: Option<i32>,
    /// Only for hours.
    pub soc_last: Option<i16>,
    /// The highest one.
    pub discharge_capacity_wh: Option<i32>,
    pub health_last: Option<i16>,
}

/// The energy of each hour of a period that has begun by `now`, in order of time and without gaps.
pub async fn by_hour(
    pool: &PgPool,
    site: SiteId,
    period: &Days,
    now: Timestamp,
    zone: &TimeZone,
) -> sqlx::Result<Vec<Bucket>> {
    let later_gaps = read_later_gaps(pool, site, period).await?;
    let Span { start, end } = period.span;
    let rows = read_hours(pool, site, start, end).await?;
    Ok(combine(hours(start, end, now, zone), rows, &later_gaps))
}

/// The same for each day, month or year, whichever is as long as `step`. The period has to start and end with
/// one.
pub async fn by_days(
    pool: &PgPool,
    site: SiteId,
    period: &Days,
    step: jiff::Span,
    now: Timestamp,
    zone: &TimeZone,
) -> sqlx::Result<Vec<Bucket>> {
    let later_gaps = read_later_gaps(pool, site, period).await?;
    let parts = parts(period, step, now, zone);
    let rows = read_days(pool, site, &parts).await?;
    let spans = parts.into_iter().map(|part| part.span);
    Ok(combine(spans, rows, &later_gaps))
}

/// The energy of a period as a single bucket, however long it is. Also returns whether some of what has
/// flowed in it counts for a later day.
pub async fn total(
    connection: &mut PgConnection,
    site: SiteId,
    period: &Days,
) -> sqlx::Result<(Bucket, bool)> {
    let row = read_days(&mut *connection, site, &[*period]).await?.pop();
    let mut bucket = Bucket::new(period.span, row);
    let later_gaps = read_later_gaps(connection, site, period).await?;
    for gap in &later_gaps {
        bucket.end_before(*gap);
    }
    Ok((bucket, !later_gaps.is_empty()))
}

/// The hours from `start` to `end` that have begun.
fn hours(
    start: Timestamp,
    end: Timestamp,
    now: Timestamp,
    zone: &TimeZone,
) -> impl Iterator<Item = Span> {
    let first = (start < end).then(|| calendar::hour(start, zone));
    std::iter::successors(first, move |hour| {
        (hour.end < end).then(|| calendar::hour(hour.end, zone))
    })
    .take_while(move |hour| hour.start <= now)
}

/// The days, months or years of a period that have begun.
fn parts(period: &Days, step: jiff::Span, now: Timestamp, zone: &TimeZone) -> Vec<Days> {
    let after = |date: Date| date.saturating_add(step);
    let first_days = std::iter::successors(Some(period.first), |date| Some(after(*date)));
    first_days
        .take_while(|date| *date < period.next)
        .map_while(|first| {
            let next = after(first);
            let span = Span {
                start: calendar::start_of_day(first, zone)?,
                end: calendar::start_of_day(next, zone)?,
            };
            Some(Days { first, next, span })
        })
        .take_while(|part| part.span.start <= now)
        .collect()
}

/// What the rollups know about a bucket. The names mean the same as there.
struct Row {
    start: jiff_sqlx::Timestamp,
    samples: i64,
    restrained: i64,
    faulty: i64,
    islanded: i64,
    fault_code: Option<i32>,
    pv_wh: Option<i64>,
    house_wh: Option<i64>,
    bought_wh: Option<i64>,
    sold_wh: Option<i64>,
    charged_wh: Option<i64>,
    discharged_wh: Option<i64>,
    soc_last: Option<i16>,
    resets: i64,
    implausible: i64,
    gap_from: Option<jiff_sqlx::Timestamp>,
    energy_until: Option<jiff_sqlx::Timestamp>,
    device_replaced: bool,
    discharge_capacity_wh: Option<i32>,
    health_last: Option<i16>,
}

async fn read_hours(
    pool: &PgPool,
    site: SiteId,
    start: Timestamp,
    end: Timestamp,
) -> sqlx::Result<Vec<Row>> {
    sqlx::query_as!(
        Row,
        r#"SELECT bucket_start AS start, samples::bigint AS "samples!",
                  restrained::bigint AS "restrained!", faulty::bigint AS "faulty!",
                  islanded::bigint AS "islanded!", fault_code_last AS fault_code, pv_wh, house_wh, bought_wh,
                  sold_wh, charged_wh, discharged_wh, soc_last, resets::bigint AS "resets!",
                  implausible::bigint AS "implausible!", gap_from, energy_until, device_replaced,
                  discharge_capacity_wh, health_last
           FROM rollup_1h WHERE site_id = $1 AND bucket_start >= $2 AND bucket_start < $3"#,
        site.0,
        start.to_sqlx(),
        end.to_sqlx()
    )
    .fetch_all(pool)
    .await
}

/// Adds up days. As for the days themselves, a gap that starts within a month does not count for
/// the month: the energy is in the right one.
async fn read_days(
    executor: impl PgExecutor<'_>,
    site: SiteId,
    buckets: &[Days],
) -> sqlx::Result<Vec<Row>> {
    let dates = |date: fn(&Days) -> Date| -> Vec<jiff_sqlx::Date> {
        buckets
            .iter()
            .map(|bucket| date(bucket).to_sqlx())
            .collect()
    };
    let starts = buckets.iter().map(|bucket| bucket.span.start.to_sqlx());
    let starts: Vec<jiff_sqlx::Timestamp> = starts.collect();
    sqlx::query_as!(
        Row,
        r#"SELECT b.start AS "start!", sum(d.samples)::bigint AS "samples!",
                  sum(d.restrained)::bigint AS "restrained!", sum(d.faulty)::bigint AS "faulty!",
                  sum(d.islanded)::bigint AS "islanded!",
                  (array_agg(d.fault_code_last ORDER BY d.day DESC)
                      FILTER (WHERE d.fault_code_last IS NOT NULL AND d.faulty > 0))[1] AS fault_code,
                  sum(d.pv_wh)::bigint AS pv_wh, sum(d.house_wh)::bigint AS house_wh,
                  sum(d.bought_wh)::bigint AS bought_wh, sum(d.sold_wh)::bigint AS sold_wh,
                  sum(d.charged_wh)::bigint AS charged_wh,
                  sum(d.discharged_wh)::bigint AS discharged_wh, NULL::smallint AS soc_last,
                  sum(d.resets)::bigint AS "resets!", sum(d.implausible)::bigint AS "implausible!",
                  min(d.gap_from) FILTER (WHERE d.gap_from < b.start) AS gap_from,
                  max(d.energy_until) AS energy_until,
                  bool_or(d.device_replaced) AS "device_replaced!",
                  max(d.discharge_capacity_wh) AS discharge_capacity_wh,
                  (array_agg(d.health_last ORDER BY d.day DESC)
                      FILTER (WHERE d.health_last IS NOT NULL))[1] AS health_last
           FROM unnest($2::date[], $3::date[], $4::timestamptz[]) b (first, next, start)
           JOIN rollup_1d d ON d.site_id = $1 AND d.day >= b.first AND d.day < b.next
           GROUP BY b.start"#,
        site.0,
        &dates(|bucket| bucket.first) as _,
        &dates(|bucket| bucket.next) as _,
        &starts as _
    )
    .fetch_all(executor)
    .await
}

/// The gaps that begin before the end of a period and are over only in a later day: the energy since then is
/// counted there. There is more than one if the counters were missing at different times.
async fn read_later_gaps(
    executor: impl PgExecutor<'_>,
    site: SiteId,
    period: &Days,
) -> sqlx::Result<Vec<Timestamp>> {
    let gaps = sqlx::query_scalar!(
        r#"SELECT DISTINCT gap_from AS "gap_from!" FROM rollup_1d
           WHERE site_id = $1 AND day >= $2 AND gap_from < $3"#,
        site.0,
        period.next.to_sqlx(),
        period.span.end.to_sqlx()
    )
    .fetch_all(executor)
    .await?;
    Ok(gaps.into_iter().map(|gap| gap.to_jiff()).collect())
}

/// One bucket for each span, whether or not there is a row for it.
///
/// A gap is known from the bucket in which it is over. It is the one in which it begins that lacks some
/// energy at its end, however many there are in between.
fn combine(
    spans: impl Iterator<Item = Span>,
    rows: Vec<Row>,
    later_gaps: &[Timestamp],
) -> Vec<Bucket> {
    let mut rows: HashMap<Timestamp, Row> = rows
        .into_iter()
        .map(|row| (row.start.to_jiff(), row))
        .collect();
    let mut buckets: Vec<_> = spans
        .map(|span| Bucket::new(span, rows.remove(&span.start)))
        .collect();
    let gaps: Vec<_> = buckets
        .iter()
        .filter_map(|bucket| bucket.marks.gap_from)
        .collect();
    for gap in gaps.iter().chain(later_gaps) {
        // The last one that starts before it. Before the first one, it does not matter here.
        let index = buckets.partition_point(|bucket| bucket.span.start <= *gap);
        if let Some(bucket) = index.checked_sub(1).map(|index| &mut buckets[index]) {
            bucket.end_before(*gap);
        }
    }
    buckets
}

impl Amounts {
    fn is_any_known(&self) -> bool {
        let amounts = [self.pv_wh, self.house_wh, self.bought_wh, self.sold_wh];
        let battery = [self.charged_wh, self.discharged_wh];
        amounts.iter().chain(&battery).any(Option::is_some)
    }
}

impl Bucket {
    /// Whether anything is known about this time. Without readings there can still be energy, if there is a
    /// reading exactly at the end.
    pub fn has_data(&self) -> bool {
        self.readings.samples > 0 || self.amounts.is_any_known()
    }

    /// From here on, the energy of some counter is counted later, whatever is known from the others. This
    /// is the end of what is known only in the bucket in which it happens: those after it lack that counter
    /// altogether.
    fn end_before(&mut self, gap: Timestamp) {
        if self.span.start <= gap {
            let until = &mut self.marks.energy_until;
            *until = until.map(|until| until.min(gap));
        }
    }

    fn new(span: Span, row: Option<Row>) -> Self {
        let Some(row) = row else {
            return Self {
                span,
                amounts: Amounts::default(),
                marks: Marks::default(),
                readings: Readings::default(),
            };
        };
        let amounts = Amounts {
            pv_wh: row.pv_wh,
            house_wh: row.house_wh,
            bought_wh: row.bought_wh,
            sold_wh: row.sold_wh,
            charged_wh: row.charged_wh,
            discharged_wh: row.discharged_wh,
        };
        // Counters of which only the balance matters can go on when those shown here do not.
        let energy_until = row.energy_until.filter(|_| amounts.is_any_known());
        Self {
            span,
            amounts,
            marks: Marks {
                gap_from: row.gap_from.map(|ts| ts.to_jiff()),
                energy_until: energy_until.map(|ts| ts.to_jiff()),
                device_replaced: row.device_replaced,
                resets: row.resets,
                implausible: row.implausible,
            },
            readings: Readings {
                samples: row.samples,
                restrained: row.restrained,
                faulty: row.faulty,
                islanded: row.islanded,
                fault_code: row.fault_code.filter(|_| row.faulty > 0),
                soc_last: row.soc_last,
                discharge_capacity_wh: row.discharge_capacity_wh,
                health_last: row.health_last,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use jiff::ToSpan as _;

    use super::*;

    fn zone(name: &str) -> TimeZone {
        TimeZone::get(name).unwrap()
    }

    fn days(first: &str, next: &str, zone: &TimeZone) -> Days {
        let (first, next) = (first.parse().unwrap(), next.parse().unwrap());
        let start_of = |date| calendar::start_of_day(date, zone).unwrap();
        let span = Span {
            start: start_of(first),
            end: start_of(next),
        };
        Days { first, next, span }
    }

    const LATER: &str = "2100-01-01T00:00:00Z";

    #[test]
    fn a_day_has_the_hours_that_it_has() {
        for (name, date, next, count) in [
            ("Asia/Tokyo", "2026-12-24", "2026-12-25", 24),
            ("Asia/Kolkata", "2026-12-24", "2026-12-25", 24),
            ("Europe/Berlin", "2026-03-29", "2026-03-30", 23),
            ("Europe/Berlin", "2026-10-25", "2026-10-26", 25),
            // The hour in which the clocks change by 30 minutes consists of two.
            ("Australia/Lord_Howe", "2026-04-05", "2026-04-06", 25),
            // Midnight does not exist.
            ("America/Santiago", "2026-09-06", "2026-09-07", 23),
        ] {
            let zone = zone(name);
            let Span { start, end } = days(date, next, &zone).span;
            let hours: Vec<_> = hours(start, end, LATER.parse().unwrap(), &zone).collect();
            assert_eq!(hours.len(), count, "{name}");
            assert_eq!((hours[0].start, hours[count - 1].end), (start, end));
            assert!(hours.windows(2).all(|pair| pair[0].end == pair[1].start));
        }
    }

    #[test]
    fn what_has_not_begun_is_left_out() {
        let zone = zone("Asia/Tokyo");
        let period = days("2026-01-01", "2028-01-01", &zone);
        let Span { start, end } = period.span;
        let count = |now: &str| {
            let now = now.parse().unwrap();
            let hours = hours(start, end, now, &zone).count();
            let parts = |step| parts(&period, step, now, &zone).len();
            [hours, parts(1.day()), parts(1.month()), parts(1.year())]
        };
        assert_eq!(count("2025-12-31T14:59:59Z"), [0; 4]);
        assert_eq!(count("2025-12-31T15:00:00Z"), [1; 4]);
        assert_eq!(count("2026-01-31T15:30:00Z"), [31 * 24 + 1, 32, 2, 1]);
        assert_eq!(count(LATER), [730 * 24, 730, 24, 2]);
    }
}
