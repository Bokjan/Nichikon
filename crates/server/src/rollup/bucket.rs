//! Summarizes the one-minute readings of one bucket. No database here, only arithmetic.
//!
//! A reading exactly between two buckets belongs to both, in different ways. What it says about
//! its moment, such as power, counts for the bucket that starts there. The energy that has been
//! counted since the reading before it flowed earlier, so that counts for the bucket that ends
//! there.

use jiff::Timestamp;
use nichikon_decoder::{EnergyDelta, energy_delta};

use super::calendar::Span;

/// Names of the counters in the database, in the order used by all arrays in this module.
pub const COUNTERS: [&str; 7] = [
    "pv",
    "bought",
    "sold",
    "charged",
    "discharged",
    "pcs_in",
    "pcs_out",
];

/// One value for each of [`COUNTERS`].
pub type PerCounter<T> = [Option<T>; COUNTERS.len()];

/// A counter value and when it was read.
pub type CounterReading = (Timestamp, u32);

/// What one reading contributes to a bucket.
#[derive(Debug, Clone, Default)]
pub struct Input {
    pub ts: Timestamp,
    pub soc: Option<i16>,
    pub battery_power: Option<i32>,
    pub pv_power: Option<i32>,
    pub grid_power: Option<i32>,
    pub house_power: Option<i32>,
    pub counters: PerCounter<u32>,
}

/// Average, minimum and maximum. All are `None` if there were no values.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Range {
    pub avg: Option<f64>,
    pub min: Option<i32>,
    pub max: Option<i32>,
}

/// One row of `rollup_15m`, without its key.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Summary {
    pub samples: i32,
    pub battery_power: Range,
    pub pv_power: Range,
    pub grid_power: Range,
    pub house_power: Range,
    pub soc_min: Option<i16>,
    pub soc_max: Option<i16>,
    pub soc_last: Option<i16>,
    pub counters_last: PerCounter<u32>,
    /// Energy in Wh. `None` if no step of the counter ended here with a known amount.
    pub energy: PerCounter<i64>,
    pub resets: i32,
    pub implausible: i32,
    pub gap_from: Option<Timestamp>,
}

/// Summarizes a bucket. Returns `None` if the readings say nothing about it.
///
/// `readings` are those from the start to the end of the bucket, both included, in order of time.
/// `before` has, for each counter, the last reading with a value up to the start, included.
pub fn summarize(
    bucket: Span,
    readings: &[Input],
    before: PerCounter<CounterReading>,
) -> Option<Summary> {
    let after_start = readings.partition_point(|reading| reading.ts <= bucket.start);
    let steps = &readings[after_start..];
    let before_end = readings.partition_point(|reading| reading.ts < bucket.end);
    let moments = &readings[..before_end];

    let mut summary = Summary {
        samples: moments.len() as i32,
        battery_power: range(moments.iter().filter_map(|r| r.battery_power)),
        pv_power: range(moments.iter().filter_map(|r| r.pv_power)),
        grid_power: range(moments.iter().filter_map(|r| r.grid_power)),
        house_power: range(moments.iter().filter_map(|r| r.house_power)),
        soc_min: moments.iter().filter_map(|r| r.soc).min(),
        soc_max: moments.iter().filter_map(|r| r.soc).max(),
        soc_last: moments.iter().rev().find_map(|r| r.soc),
        ..Summary::default()
    };
    let mut has_steps = false;
    for (counter, before) in before.into_iter().enumerate() {
        let mut last = before;
        for reading in steps {
            let Some(wh) = reading.counters[counter] else {
                continue;
            };
            if let Some(last) = last {
                summary.add_step(bucket.start, counter, last, (reading.ts, wh));
                has_steps = true;
            }
            last = Some((reading.ts, wh));
            summary.counters_last[counter] = Some(wh);
        }
    }
    (summary.samples > 0 || has_steps).then_some(summary)
}

impl Summary {
    fn add_step(
        &mut self,
        bucket_start: Timestamp,
        counter: usize,
        (from_ts, from_wh): CounterReading,
        (to_ts, to_wh): CounterReading,
    ) {
        let elapsed = to_ts.duration_since(from_ts);
        let delta = energy_delta(from_wh, to_wh, elapsed.unsigned_abs());
        if let Some(wh) = delta.wh() {
            *self.energy[counter].get_or_insert(0) += i64::from(wh);
        }
        self.resets += i32::from(delta.is_reset());
        self.implausible += i32::from(matches!(delta, EnergyDelta::Implausible { .. }));

        // There is a reading for every full minute, and buckets start at one. If this step does
        // not start in the bucket, at least the reading at its start is missing.
        if from_ts < bucket_start {
            self.gap_from = Some(self.gap_from.map_or(from_ts, |gap| gap.min(from_ts)));
        }
    }
}

fn range(values: impl Iterator<Item = i32> + Clone) -> Range {
    let count = values.clone().count();
    let sum: i64 = values.clone().map(i64::from).sum();
    Range {
        avg: (count > 0).then(|| sum as f64 / count as f64),
        min: values.clone().min(),
        max: values.max(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minutes after an arbitrary start of a bucket.
    fn minute(minute: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + minute * 60).unwrap()
    }

    fn only_pv<T>(value: Option<T>) -> PerCounter<T> {
        [value, None, None, None, None, None, None]
    }

    fn pv(readings: &[(i64, Option<u32>)]) -> Vec<Input> {
        readings
            .iter()
            .map(|(at, wh)| Input {
                ts: minute(*at),
                counters: only_pv(*wh),
                ..Input::default()
            })
            .collect()
    }

    fn bucket() -> Span {
        Span {
            start: minute(0),
            end: minute(15),
        }
    }

    fn summarize_pv(before: Option<(i64, u32)>, readings: &[(i64, Option<u32>)]) -> Summary {
        let before = before.map(|(at, wh)| (minute(at), wh));
        summarize(bucket(), &pv(readings), only_pv(before)).unwrap()
    }

    #[test]
    fn energy_is_the_difference_between_the_readings_at_both_ends() {
        let readings = [
            (0, Some(110)),
            (1, Some(125)),
            (14, Some(180)),
            (15, Some(200)),
        ];
        let summary = summarize_pv(Some((0, 110)), &readings);
        assert_eq!(summary.energy, only_pv(Some(90)));
        assert_eq!(summary.counters_last[0], Some(200));
        assert_eq!(
            summary.samples, 3,
            "the last one counts for the next bucket"
        );
        assert_eq!(summary.gap_from, None);
    }

    #[test]
    fn a_reading_at_the_start_ends_no_step_here() {
        let summary = summarize_pv(Some((0, 110)), &[(0, Some(110))]);
        assert_eq!((summary.samples, summary.energy[0]), (1, None));
        assert_eq!(summary.counters_last[0], None);
    }

    #[test]
    fn a_reading_at_the_end_is_enough_for_energy() {
        let summary = summarize_pv(Some((-20, 100)), &[(15, Some(400))]);
        assert_eq!((summary.samples, summary.energy[0]), (0, Some(300)));
        assert_eq!(summary.gap_from, Some(minute(-20)));

        let first_ever = summarize(bucket(), &pv(&[(15, Some(400))]), [None; 7]);
        assert_eq!(first_ever, None);
    }

    #[test]
    fn a_gap_is_marked_only_if_it_starts_before_the_bucket() {
        let summary = summarize_pv(Some((-20, 100)), &[(5, Some(400)), (6, Some(410))]);
        assert_eq!(summary.energy[0], Some(310));
        assert_eq!(summary.gap_from, Some(minute(-20)));

        let summary = summarize_pv(Some((0, 100)), &[(0, Some(100)), (14, Some(200))]);
        assert_eq!(summary.energy[0], Some(100));
        assert_eq!(summary.gap_from, None);
    }

    #[test]
    fn a_reading_without_the_counter_is_skipped() {
        let summary = summarize_pv(Some((-1, 100)), &[(0, None), (1, Some(120))]);
        assert_eq!(summary.samples, 2);
        assert_eq!(summary.energy[0], Some(20));
        assert_eq!(summary.gap_from, Some(minute(-1)));
    }

    #[test]
    fn resets_and_wrong_readings_are_counted() {
        let summary = summarize_pv(
            Some((0, 500)),
            &[(1, Some(510)), (2, Some(3)), (15, Some(8))],
        );
        assert_eq!(summary.energy[0], Some(10 + 3 + 5));
        assert_eq!((summary.resets, summary.implausible), (1, 0));

        let summary = summarize_pv(
            Some((0, 345_690)),
            &[
                (1, Some(345_698)),
                (2, Some(0)),
                (3, Some(345_700)),
                (4, Some(345_702)),
            ],
        );
        assert_eq!(summary.energy[0], Some(8 + 2));
        assert_eq!((summary.resets, summary.implausible), (1, 1));
    }

    #[test]
    fn power_and_charge_ignore_missing_values() {
        let reading = |at, power, soc| Input {
            ts: minute(at),
            battery_power: power,
            soc,
            ..Input::default()
        };
        let readings = [
            reading(0, Some(-300), Some(50)),
            reading(1, None, Some(48)),
            reading(2, Some(100), None),
            reading(15, Some(9000), Some(99)),
        ];
        let summary = summarize(bucket(), &readings, [None; 7]).unwrap();
        assert_eq!(
            summary.battery_power,
            Range {
                avg: Some(-100.0),
                min: Some(-300),
                max: Some(100)
            }
        );
        assert_eq!(summary.pv_power, Range::default());
        assert_eq!(
            (summary.soc_min, summary.soc_max, summary.soc_last),
            (Some(48), Some(50), Some(48))
        );
    }
}
