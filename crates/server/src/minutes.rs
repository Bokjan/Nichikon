//! Power within each minute: average, minimum and maximum of the readings of every second.
//!
//! These readings are not stored. [`Minutes`] collects them in memory, and when a minute is over,
//! [`store`] adds the result to the stored reading of that minute.
//!
//! A minute has the readings from its start up to, but not including, the next one. What counts is
//! the time by the clock of the server, as when readings are put in order for viewers, so a wrong
//! clock of a collector does not matter, and neither do two collectors with different ones. The
//! stored reading has its time by the clock of the collector instead. If that is wrong, the powers
//! next to it are from a little earlier or later, by a minute at most.
//!
//! Everything about it may fail or be missing: if the server is restarted, if the connection is lost,
//! or if the collector is only asked for one reading a minute. The momentary power of the stored
//! reading then takes the place of the average and of the extremes.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx as _;
use nichikon_decoder::Metrics;
use sqlx::{PgConnection, PgPool};

use crate::SiteId;

const MINUTE: SignedDuration = SignedDuration::from_mins(1);

/// Time after the end of a minute for its last readings to arrive.
pub(crate) const DELAY: SignedDuration = SignedDuration::from_secs(3);

/// Time after its start for which a minute is kept, and with it the time for what is late: some of
/// its readings, the stored one, or the database.
const KEPT: SignedDuration = SignedDuration::from_mins(5);

/// Seconds of a minute that have to be known. With less, the average and the extremes would mostly
/// be those of another time than the minute they are shown for.
const COVERED_SECONDS: i64 = 30;

/// Seconds for which a reading speaks at most, unless the interval is longer. A device that answers
/// slowly is read less often than it should be, and a lost packet costs some seconds.
const LONGEST_GAP: i64 = 5;

/// Average, minimum and maximum of a power in W.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PowerRange {
    pub avg: i32,
    pub min: i32,
    pub max: i32,
}

impl PowerRange {
    /// Of a power that is only known for one moment.
    pub fn of_moment(watts: i32) -> Self {
        Self {
            avg: watts,
            min: watts,
            max: watts,
        }
    }
}

/// The powers within one minute, each with the sign that it has in [`Metrics`]. One of which too
/// little is known is `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MinutePower {
    /// Number of readings they come from.
    pub readings: i32,
    pub battery: Option<PowerRange>,
    pub pv: Option<PowerRange>,
    pub grid: Option<PowerRange>,
    pub house: Option<PowerRange>,
}

/// The powers of a site within the minute that starts at this time.
pub type Finished = (SiteId, Timestamp, MinutePower);

/// Collects the readings of all sites.
#[derive(Debug, Default)]
pub(crate) struct Minutes {
    /// Time between two readings of a collector.
    interval: Duration,
    collected: Mutex<HashMap<(SiteId, Timestamp), Collected>>,
}

/// The readings of one minute so far.
#[derive(Debug, Default)]
struct Collected {
    readings: i32,
    /// In the order of the fields of [`MinutePower`].
    powers: [Values; 4],
    /// Number of readings of which the result has been stored.
    stored: i32,
}

/// The values of one power so far: the sum and the number of those in each second that has any. There
/// can be several, such as those of two collectors.
#[derive(Debug, Default)]
struct Values {
    seconds: BTreeMap<i64, (i64, i64)>,
    min: i32,
    max: i32,
}

impl Minutes {
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            collected: Mutex::default(),
        }
    }

    /// Adds a reading that was taken at this time by the clock of the server.
    pub fn add(&self, site: SiteId, taken_at: Timestamp, metrics: &Metrics) {
        let second = taken_at.as_second().rem_euclid(60);
        let Ok(start) = Timestamp::from_second(taken_at.as_second() - second) else {
            return;
        };
        let mut collected = self.collected();
        let minute = collected.entry((site, start)).or_default();
        minute.readings = minute.readings.saturating_add(1);
        let powers = [
            metrics.battery_power_w,
            metrics.pv_power_w,
            metrics.grid_power_w,
            metrics.house_power_w,
        ];
        for (values, watts) in minute.powers.iter_mut().zip(powers) {
            if let Some(watts) = watts {
                values.add(second, watts);
            }
        }
    }

    /// The minutes that are over and still have to be stored, or stored again because of readings
    /// that were late. Forgets those that are too old.
    pub fn finished(&self, now: Timestamp) -> Vec<Finished> {
        let mut collected = self.collected();
        // Also those of the future, which there are if the clock of the server has been set back.
        collected.retain(|(_, start), _| now.duration_since(*start).abs() < KEPT);
        let is_over = |start: Timestamp| now.duration_since(start) >= MINUTE + DELAY;
        self.unstored(&collected, is_over)
    }

    /// Everything that still has to be stored when the server stops, with the minute that has begun.
    pub fn remaining(&self) -> Vec<Finished> {
        self.unstored(&self.collected(), |_| true)
    }

    /// Notes what has been stored.
    pub fn stored(&self, stored: &[Finished]) {
        let mut collected = self.collected();
        for (site, start, power) in stored {
            if let Some(minute) = collected.get_mut(&(*site, *start)) {
                minute.stored = power.readings;
            }
        }
    }

    fn unstored(
        &self,
        collected: &HashMap<(SiteId, Timestamp), Collected>,
        is_wanted: impl Fn(Timestamp) -> bool,
    ) -> Vec<Finished> {
        let unstored = collected.iter().filter_map(|((site, start), minute)| {
            let is_new = minute.readings > minute.stored;
            let power = (is_new && is_wanted(*start)).then(|| minute.power(self.interval))??;
            Some((*site, *start, power))
        });
        unstored.collect()
    }

    fn collected(&self) -> MutexGuard<'_, HashMap<(SiteId, Timestamp), Collected>> {
        // Nothing that is done under the lock leaves the content half changed.
        self.collected
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

impl Collected {
    /// `None` if too little is known of every power.
    fn power(&self, interval: Duration) -> Option<MinutePower> {
        let [battery, pv, grid, house] =
            self.powers.each_ref().map(|values| values.range(interval));
        let is_known = [battery, pv, grid, house].iter().any(Option::is_some);
        is_known.then_some(MinutePower {
            readings: self.readings,
            battery,
            pv,
            grid,
            house,
        })
    }
}

impl Values {
    fn add(&mut self, second: i64, watts: i32) {
        let is_first = self.seconds.is_empty();
        self.min = if is_first { watts } else { self.min.min(watts) };
        self.max = if is_first { watts } else { self.max.max(watts) };
        let (sum, count) = self.seconds.entry(second).or_default();
        *sum += i64::from(watts);
        *count += 1;
    }

    /// `None` if too little of the minute is known. A single second is no average, however long the
    /// interval is.
    fn range(&self, interval: Duration) -> Option<PowerRange> {
        let is_enough = self.seconds.len() > 1 && self.covered(interval) >= COVERED_SECONDS;
        is_enough.then(|| {
            // Every second counts the same. Otherwise, the part of the minute in which there were two
            // collectors would count twice.
            let averages = self.seconds.values();
            let sum: f64 = averages
                .map(|(sum, count)| *sum as f64 / *count as f64)
                .sum();
            PowerRange {
                avg: (sum / self.seconds.len() as f64).round() as i32,
                min: self.min,
                max: self.max,
            }
        })
    }

    /// Seconds of the minute that are known. A reading speaks for the time until the next one, but
    /// not for longer than until that was due, or than [`LONGEST_GAP`].
    fn covered(&self, interval: Duration) -> i64 {
        let longest = (interval.as_secs() as i64).max(LONGEST_GAP);
        let ends = self.seconds.keys().skip(1).copied().chain([60]);
        let gaps = self.seconds.keys().zip(ends).map(|(from, to)| to - from);
        gaps.map(|gap| gap.min(longest)).sum()
    }
}

/// Adds the powers to the stored readings of their minutes and marks the rollups. Returns those that
/// have been added.
///
/// The others are not there yet, or have powers from as many readings or more: after a restart within
/// a minute, both parts of it can be enough, and the longer one is to stay.
pub async fn store(pool: &PgPool, finished: &[Finished]) -> sqlx::Result<Vec<Finished>> {
    if finished.is_empty() {
        return Ok(Vec::new());
    }
    let mut tx = pool.begin().await?;
    let stored = add(&mut tx, finished).await?;
    let sites: Vec<i64> = stored.iter().map(|(site, ..)| site.0).collect();
    let starts: Vec<_> = stored.iter().map(|(_, start, _)| start.to_sqlx()).collect();
    // Only the bucket with the reading: power has nothing to do with the steps of the energy. Sorted,
    // so that all transactions lock the marks in the same order.
    sqlx::query!(
        "INSERT INTO rollup_dirty (tier, site_id, bucket_start)
         SELECT DISTINCT '15m', site_id, date_bin('15 minutes', ts, 'epoch')
         FROM unnest($1::bigint[], $2::timestamptz[]) minute (site_id, ts)
         ORDER BY 2, 3
         ON CONFLICT (tier, site_id, bucket_start) DO UPDATE SET marked_at = now()",
        &sites,
        &starts as _
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(stored)
}

/// Like [`store`], without marking anything.
pub(crate) async fn add(
    connection: &mut PgConnection,
    finished: &[Finished],
) -> sqlx::Result<Vec<Finished>> {
    let sites: Vec<i64> = finished.iter().map(|(site, ..)| site.0).collect();
    let starts: Vec<_> = finished
        .iter()
        .map(|(_, start, _)| start.to_sqlx())
        .collect();
    let readings: Vec<i32> = finished.iter().map(|(.., power)| power.readings).collect();
    let values = |power: fn(&MinutePower) -> Option<PowerRange>, value: fn(PowerRange) -> i32| {
        let values = finished.iter().map(|(.., minute)| power(minute).map(value));
        values.collect::<Vec<Option<i32>>>()
    };
    let (avg, min, max) = (
        |range: PowerRange| range.avg,
        |range: PowerRange| range.min,
        |range: PowerRange| range.max,
    );
    let rows = sqlx::query!(
        r#"UPDATE samples_1m sample SET
             power_readings = minute.readings,
             battery_power_avg = minute.battery_avg, battery_power_min = minute.battery_min,
             battery_power_max = minute.battery_max,
             pv_power_avg = minute.pv_avg, pv_power_min = minute.pv_min,
             pv_power_max = minute.pv_max,
             grid_power_avg = minute.grid_avg, grid_power_min = minute.grid_min,
             grid_power_max = minute.grid_max,
             house_power_avg = minute.house_avg, house_power_min = minute.house_min,
             house_power_max = minute.house_max
         FROM unnest(
             $1::bigint[], $2::timestamptz[], $3::integer[],
             $4::integer[], $5::integer[], $6::integer[],
             $7::integer[], $8::integer[], $9::integer[],
             $10::integer[], $11::integer[], $12::integer[],
             $13::integer[], $14::integer[], $15::integer[]
         ) WITH ORDINALITY minute (
             site_id, ts, readings, battery_avg, battery_min, battery_max, pv_avg, pv_min, pv_max,
             grid_avg, grid_min, grid_max, house_avg, house_min, house_max, number
         )
         WHERE sample.site_id = minute.site_id AND sample.ts = minute.ts
           AND coalesce(sample.power_readings, 0) < minute.readings
         RETURNING minute.number AS "number!""#,
        &sites,
        &starts as _,
        &readings,
        &values(|minute| minute.battery, avg) as _,
        &values(|minute| minute.battery, min) as _,
        &values(|minute| minute.battery, max) as _,
        &values(|minute| minute.pv, avg) as _,
        &values(|minute| minute.pv, min) as _,
        &values(|minute| minute.pv, max) as _,
        &values(|minute| minute.grid, avg) as _,
        &values(|minute| minute.grid, min) as _,
        &values(|minute| minute.grid, max) as _,
        &values(|minute| minute.house, avg) as _,
        &values(|minute| minute.house, min) as _,
        &values(|minute| minute.house, max) as _,
    )
    .fetch_all(connection)
    .await?;
    let stored = rows.iter().map(|row| finished[row.number as usize - 1]);
    Ok(stored.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: SiteId = SiteId(1);
    const B: SiteId = SiteId(2);
    /// A full minute.
    const START: i64 = 1_800_000_000;

    fn at(second: i64) -> Timestamp {
        Timestamp::from_second(START + second).unwrap()
    }

    fn every_second() -> Minutes {
        Minutes::new(Duration::from_secs(1))
    }

    fn house(watts: i32) -> Metrics {
        Metrics {
            house_power_w: Some(watts),
            ..Metrics::default()
        }
    }

    fn range(avg: i32, min: i32, max: i32) -> Option<PowerRange> {
        Some(PowerRange { avg, min, max })
    }

    /// The minutes that are ready at this second: site, start, number of readings, and the house.
    fn ready(minutes: &Minutes, now: i64) -> Vec<(i64, i64, i32, Option<PowerRange>)> {
        summary(minutes.finished(at(now)))
    }

    fn summary(finished: Vec<Finished>) -> Vec<(i64, i64, i32, Option<PowerRange>)> {
        let mut ready: Vec<_> = finished
            .into_iter()
            .map(|(site, start, power)| {
                let start = start.as_second() - START;
                (site.0, start, power.readings, power.house)
            })
            .collect();
        ready.sort_by_key(|(site, start, ..)| (*site, *start));
        ready
    }

    #[test]
    fn a_minute_goes_from_its_start_up_to_the_next_one() {
        let minutes = every_second();
        let nanosecond = SignedDuration::from_nanos(1);
        for second in 0..60 {
            minutes.add(A, at(second), &house(100));
        }
        minutes.add(A, at(0) - nanosecond, &house(-9000));
        minutes.add(A, at(60) - nanosecond, &house(700));
        minutes.add(A, at(60), &house(9000));
        // The last second has two of them, and their average is 400.
        assert_eq!(ready(&minutes, 63), [(1, 0, 61, range(105, 100, 700))]);
    }

    #[test]
    fn a_minute_is_ready_once_and_a_little_after_its_end() {
        let minutes = every_second();
        for second in 0..120 {
            minutes.add(A, at(second), &house(100));
        }
        assert_eq!(ready(&minutes, 60), []);
        assert_eq!(ready(&minutes, 62), []);
        let finished = minutes.finished(at(63));
        assert_eq!(finished.len(), 1);
        // The stored reading may still be on the way, or the database may have failed.
        assert_eq!(minutes.finished(at(68)), finished);
        minutes.stored(&finished);
        assert_eq!(ready(&minutes, 73), []);
        assert_eq!(
            ready(&minutes, 123),
            [(1, 60, 60, range(100, 100, 100))],
            "the next one"
        );
    }

    #[test]
    fn the_order_does_not_matter_and_late_readings_count_too() {
        let minutes = every_second();
        for second in (0..60).rev().filter(|second| second % 3 != 0) {
            minutes.add(A, at(second), &house(second as i32));
        }
        let finished = minutes.finished(at(63));
        assert_eq!(summary(finished.clone()), [(1, 0, 40, range(30, 1, 59))]);
        minutes.stored(&finished);
        // After the connection was stuck for a while.
        minutes.add(A, at(30), &house(2430));
        assert_eq!(ready(&minutes, 100), [(1, 0, 41, range(89, 1, 2430))]);
    }

    /// Two collectors, or a report that comes twice, do not make up for a time without readings.
    #[test]
    fn half_of_a_minute_has_to_be_known() {
        let half = |from: i64, seconds: i64| {
            let minutes = every_second();
            for second in from..from + seconds {
                for _ in 0..3 {
                    minutes.add(A, at(second), &house(500));
                }
            }
            ready(&minutes, 63)
        };
        // The last one speaks for 5 seconds.
        assert_eq!(half(0, 25), []);
        assert_eq!(half(0, 26), [(1, 0, 78, range(500, 500, 500))]);
        // But not beyond the end of the minute.
        assert_eq!(half(31, 29), []);
        assert_eq!(half(30, 30), [(1, 0, 90, range(500, 500, 500))]);
    }

    /// A slow device is read less often than every second, and some readings get lost.
    #[test]
    fn a_reading_speaks_for_the_seconds_until_the_next_one() {
        let of = |seconds: &[i64]| {
            let minutes = every_second();
            for second in seconds {
                minutes.add(A, at(*second), &house(500));
            }
            !minutes.finished(at(63)).is_empty()
        };
        let every = |step: usize| (0..60).step_by(step).collect::<Vec<i64>>();
        assert!(of(&every(2)));
        assert!(of(&every(3)));
        assert!(of(&every(5)));
        // Farther apart, each still speaks for 5 seconds.
        assert!(of(&every(10)));
        assert!(!of(&every(13)), "5 readings, 25 seconds");
        assert!(of(&[0, 1, 2, 3, 4, 5, 20, 30, 40, 50]), "30 seconds");
        assert!(!of(&[0, 1, 2, 3, 4, 20, 30, 40, 50]), "one less");
    }

    #[test]
    fn every_second_counts_the_same() {
        let minutes = every_second();
        for second in 0..60 {
            let watts = if second < 30 { 2000 } else { 1000 };
            minutes.add(A, at(second), &house(watts));
            // Another collector, which is gone after half of the minute.
            if second < 30 {
                minutes.add(A, at(second), &house(watts + 100));
            }
        }
        assert_eq!(ready(&minutes, 63), [(1, 0, 90, range(1525, 1000, 2100))]);
    }

    /// Seconds between the readings, and how many of the first ones make an average.
    #[test]
    fn with_a_longer_interval_fewer_readings_are_enough() {
        for (interval, enough) in [(1, 26), (2, 14), (5, 6), (7, 5), (10, 3), (20, 2), (30, 2)] {
            for count in 1..=enough {
                let minutes = Minutes::new(Duration::from_secs(interval));
                for number in 0..count {
                    minutes.add(A, at(number * interval as i64), &house(500));
                }
                let is_ready = !minutes.finished(at(63)).is_empty();
                assert_eq!(is_ready, count == enough, "{interval} {count}");
            }
        }
    }

    #[test]
    fn each_power_is_calculated_for_itself_and_keeps_its_sign() {
        let minutes = every_second();
        for second in 0..60 {
            let is_buying = second % 2 == 0;
            minutes.add(
                A,
                at(second),
                &Metrics {
                    // Only once, like that of an object that mostly does not answer.
                    pv_power_w: (second == 5).then_some(4000),
                    battery_power_w: Some(-3 - 2 * (second as i32 % 2)),
                    grid_power_w: Some(if is_buying { -2000 } else { 1000 }),
                    house_power_w: (second < 40).then_some(second as i32 / 39 * -20),
                    ..Metrics::default()
                },
            );
        }
        let [(_, _, power)] = minutes.finished(at(63))[..] else {
            panic!("one minute");
        };
        assert_eq!(
            power,
            MinutePower {
                readings: 60,
                battery: range(-4, -5, -3),
                pv: None,
                grid: range(-500, -2000, 1000),
                house: range(-1, -20, 0),
            }
        );
    }

    #[test]
    fn averages_are_rounded() {
        for (low, avg) in [(9, 1), (30, 1), (31, 2), (-9, 0), (-29, 0), (-31, -1)] {
            let minutes = every_second();
            for second in 0..60 {
                let watts = if second == 0 { low } else { i32::from(low > 0) };
                minutes.add(A, at(second), &house(watts));
            }
            let expected = range(
                avg,
                low.min(i32::from(low > 0)),
                low.max(i32::from(low > 0)),
            );
            assert_eq!(ready(&minutes, 63)[0].3, expected, "{low}");
        }
    }

    #[test]
    fn a_minute_without_any_power_is_never_ready() {
        let minutes = every_second();
        for second in 0..60 {
            minutes.add(A, at(second), &Metrics::default());
        }
        assert_eq!(minutes.finished(at(63)), []);
        assert_eq!(minutes.remaining(), []);
    }

    #[test]
    fn sites_do_not_mix() {
        let minutes = every_second();
        for second in 0..60 {
            minutes.add(A, at(second), &house(100));
            minutes.add(B, at(second), &house(200));
        }
        let expected = [
            (1, 0, 60, range(100, 100, 100)),
            (2, 0, 60, range(200, 200, 200)),
        ];
        assert_eq!(ready(&minutes, 63), expected);
    }

    /// The part before the restart is stored when the server stops, if it is long enough.
    #[test]
    fn when_the_server_stops_the_minute_that_has_begun_is_taken_too() {
        for (seconds, expected) in [(25, vec![]), (40, vec![(1, 60, 40, range(7, 7, 7))])] {
            let minutes = every_second();
            for second in 60..60 + seconds {
                minutes.add(A, at(second), &house(7));
            }
            assert_eq!(ready(&minutes, 60 + seconds), []);
            assert_eq!(summary(minutes.remaining()), expected);
            minutes.stored(&minutes.remaining());
            assert_eq!(minutes.remaining(), []);
        }
    }

    #[test]
    fn what_cannot_be_stored_is_forgotten_after_a_while() {
        let minutes = every_second();
        for second in 0..60 {
            minutes.add(A, at(second), &house(100));
        }
        assert_eq!(ready(&minutes, 299).len(), 1);
        assert_eq!(ready(&minutes, 300), []);
        assert!(minutes.collected().is_empty());

        // The clock of the server was an hour fast and is set back.
        for second in 3600..3660 {
            minutes.add(A, at(second), &house(100));
        }
        assert_eq!(ready(&minutes, 63), []);
        assert!(minutes.collected().is_empty());
    }
}
