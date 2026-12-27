//! Summarizes the one-minute readings of one bucket. No database here, only arithmetic.
//!
//! A reading exactly between two buckets belongs to both, in different ways. What it says about
//! its moment, such as power, counts for the bucket that starts there. The energy that has been
//! counted since the reading before it flowed earlier, so that counts for the bucket that ends
//! there.

use std::{array, ops};

use jiff::{SignedDuration, Timestamp};
use nichikon_decoder::{EnergyDelta, OUTLIER_WINDOW, energy_delta, is_outlier};

use super::calendar::Span;
use crate::minutes::PowerRange;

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

/// Positions in [`COUNTERS`] of what makes up the energy used by the house: bought, sold, into the
/// PCS and out of it.
const HOUSE_COUNTERS: [usize; 4] = [1, 2, 5, 6];

/// Number of series of readings from which energy is calculated: one for each of [`COUNTERS`], and
/// as the last one that for the house. Readings that lack a counter of the series are skipped.
///
/// The house needs a series of its own. If its energy were calculated from the energy of the four
/// counters, and one of them were missing for a while, the four would cover different times.
pub const SERIES: usize = COUNTERS.len() + 1;

/// Whether a reading belongs to a series.
pub fn is_in_series(series: usize, counters: &PerCounter<u32>) -> bool {
    match counters.get(series) {
        Some(counter) => counter.is_some(),
        None => HOUSE_COUNTERS.iter().all(|c| counters[*c].is_some()),
    }
}

/// Shortest time in which one device can be replaced by another.
const REPLACEMENT_TIME: SignedDuration = SignedDuration::from_mins(10);

/// The site got a different device.
#[derive(Debug, Clone, Copy)]
pub struct DeviceChange {
    /// The last reading stored before the new device was known. Everything up to there is from the
    /// old one, also what arrived later.
    pub last_reading: Timestamp,
    /// When the server got to know the new device. Everything from there on is from that one.
    pub bound: Timestamp,
}

impl DeviceChange {
    /// Whether two readings, one after the other, may be from different devices.
    ///
    /// In between, readings do not tell which device they are from. Mostly they are from the new
    /// one, which the server has refused until the old one was released. But if the server could
    /// not be reached for some time, there can also be some of the old device before them. In such
    /// a time, only gaps that are too short for a replacement are trusted.
    fn separates(&self, from: Timestamp, to: Timestamp) -> bool {
        let in_doubt = from < self.bound && to.duration_since(from) >= REPLACEMENT_TIME;
        to > self.last_reading && (from <= self.last_reading || in_doubt)
    }
}

/// The time from which and up to which, both included, [`summarize`] needs the readings.
///
/// The last step can end with a reading that the next one shows to be wrong. The first step starts
/// up to two readings before the one at its end, and the reading before those decides whether they
/// are wrong. Readings that are further apart than the window do not judge each other.
pub fn context(bucket: Span) -> (Timestamp, Timestamp) {
    (
        bucket.start - 2 * OUTLIER_WINDOW,
        bucket.end + OUTLIER_WINDOW,
    )
}

/// What one reading contributes to a bucket.
#[derive(Debug, Clone, Default)]
pub struct Input {
    pub ts: Timestamp,
    pub soc: Option<i16>,
    pub battery_power: Option<PowerRange>,
    pub pv_power: Option<PowerRange>,
    pub grid_power: Option<PowerRange>,
    pub house_power: Option<PowerRange>,
    pub is_restrained: bool,
    pub is_faulty: bool,
    pub is_islanded: bool,
    /// Never 0.
    pub fault_code: Option<i32>,
    /// What the battery could still deliver, in Wh.
    pub dischargeable: Option<i32>,
    /// The code of the device.
    pub mode: Option<i16>,
    pub discharge_capacity: Option<i32>,
    pub health: Option<i16>,
    pub counters: PerCounter<u32>,
}

/// Average of the averages, and the true minimum and maximum. All are `None` if there were no values.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Range {
    pub avg: Option<f64>,
    pub min: Option<i32>,
    pub max: Option<i32>,
}

/// One row of `rollup_15m`, without its key.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub samples: i32,
    /// Readings in which the solar output was restrained.
    pub restrained: i32,
    /// Readings in which the device reported a fault.
    pub faulty: i32,
    /// Readings in which the home was supplied without the grid.
    pub islanded: i32,
    /// Readings in which the battery was empty.
    pub empty: i32,
    pub fault_code_last: Option<i32>,
    pub battery_power: Range,
    pub pv_power: Range,
    pub grid_power: Range,
    pub house_power: Range,
    pub soc_min: Option<i16>,
    pub soc_max: Option<i16>,
    pub soc_last: Option<i16>,
    pub dischargeable_last: Option<i32>,
    pub mode_last: Option<i16>,
    /// The highest one.
    pub discharge_capacity: Option<i32>,
    pub health_last: Option<i16>,
    pub counters_last: PerCounter<u32>,
    /// Energy in Wh. `None` if no step of the counter ended here with a known amount.
    pub energy: PerCounter<i64>,
    /// Energy used by the house in Wh. Can be slightly negative, because the four counters are
    /// rounded separately. It is not raised to zero here, since the sum over a day would then be
    /// too high.
    pub house: Option<i64>,
    pub resets: i32,
    pub implausible: i32,
    pub gap_from: Option<Timestamp>,
    /// End of the last step whose energy is counted here, for any of the counters.
    pub energy_until: Option<Timestamp>,
    /// Whether a step that ends here is not counted because it may be from one device to another.
    pub device_replaced: bool,
}

/// Summarizes a bucket. Returns `None` if the readings say nothing about it.
///
/// `readings` are those of the [`context`], in order of time. `before` has, for each series without
/// a reading from there up to the start of the bucket, the last one before. Between readings of
/// different devices, no energy is counted: their counters have nothing to do with each other.
pub fn summarize(
    bucket: Span,
    readings: &[Input],
    before: &[Option<Input>; SERIES],
    changes: &[DeviceChange],
) -> Option<Summary> {
    let first = readings.partition_point(|reading| reading.ts < bucket.start);
    let end = readings.partition_point(|reading| reading.ts < bucket.end);
    let moments = &readings[first..end];
    let count = |has: fn(&Input) -> bool| moments.iter().filter(|r| has(r)).count() as i32;

    let mut summary = Summary {
        samples: moments.len() as i32,
        restrained: count(|r| r.is_restrained),
        faulty: count(|r| r.is_faulty),
        islanded: count(|r| r.is_islanded),
        empty: count(|r| r.dischargeable == Some(0)),
        fault_code_last: moments.iter().rev().find_map(|r| r.fault_code),
        battery_power: range(moments.iter().filter_map(|r| r.battery_power)),
        pv_power: range(moments.iter().filter_map(|r| r.pv_power)),
        grid_power: range(moments.iter().filter_map(|r| r.grid_power)),
        house_power: range(moments.iter().filter_map(|r| r.house_power)),
        soc_min: moments.iter().filter_map(|r| r.soc).min(),
        soc_max: moments.iter().filter_map(|r| r.soc).max(),
        soc_last: moments.iter().rev().find_map(|r| r.soc),
        dischargeable_last: moments.iter().rev().find_map(|r| r.dischargeable),
        mode_last: moments.iter().rev().find_map(|r| r.mode),
        discharge_capacity: moments.iter().filter_map(|r| r.discharge_capacity).max(),
        health_last: moments.iter().rev().find_map(|r| r.health),
        // What the steps between the readings tell is added below.
        counters_last: PerCounter::default(),
        energy: PerCounter::default(),
        house: None,
        resets: 0,
        implausible: 0,
        gap_from: None,
        energy_until: None,
        device_replaced: false,
    };
    let (house_before, counters_before) = before.split_last().expect("SERIES is not 0");
    let mut has_steps = false;
    for (counter, before) in counters_before.iter().enumerate() {
        let series = Series::new(before.as_ref(), readings, [counter], changes);
        for index in series.ending_in(bucket) {
            if series.is_outlier(index) {
                summary.implausible += 1;
                continue;
            }
            summary.counters_last[counter] = Some(series.readings[index].wh[0]);
            if let Some(step) = series.step_to(index) {
                if summary.add_step(counter, &step) {
                    summary.note_end(series.readings[index].ts);
                }
                summary.note_gap(bucket, step.from);
                has_steps = true;
            } else if series.is_replaced_before(index) {
                summary.device_replaced = true;
            }
        }
    }
    let series = Series::new(house_before.as_ref(), readings, HOUSE_COUNTERS, changes);
    for index in series.ending_in(bucket) {
        if let Some(step) = series.step_to(index) {
            summary.add_house_step(&step);
            summary.note_gap(bucket, step.from);
        } else if series.is_replaced_before(index) {
            summary.device_replaced = true;
        }
    }
    (summary.samples > 0 || has_steps || summary.device_replaced).then_some(summary)
}

/// The readings that have all of `N` counters, in order of time.
struct Series<'a, const N: usize> {
    readings: Vec<CounterReading<N>>,
    changes: &'a [DeviceChange],
}

struct CounterReading<const N: usize> {
    ts: Timestamp,
    wh: [u32; N],
}

/// From one reading of a series to a later one.
struct Step<const N: usize> {
    from: Timestamp,
    deltas: [EnergyDelta; N],
}

impl<'a, const N: usize> Series<'a, N> {
    fn new(
        before: Option<&Input>,
        readings: &[Input],
        counters: [usize; N],
        changes: &'a [DeviceChange],
    ) -> Self {
        let complete = before.into_iter().chain(readings).filter_map(|reading| {
            let values = counters.map(|counter| reading.counters[counter]);
            values.iter().all(Option::is_some).then(|| CounterReading {
                ts: reading.ts,
                wh: values.map(Option::unwrap_or_default),
            })
        });
        Self {
            readings: complete.collect(),
            changes,
        }
    }

    fn is_same_device(&self, from: Timestamp, to: Timestamp) -> bool {
        !self.changes.iter().any(|change| change.separates(from, to))
    }

    /// The readings at which steps end that belong to the bucket.
    fn ending_in(&self, bucket: Span) -> ops::Range<usize> {
        let up_to = |ts| self.readings.partition_point(|reading| reading.ts <= ts);
        up_to(bucket.start)..up_to(bucket.end)
    }

    /// Whether a reading is wrong. If one of its counters is, none is used.
    fn is_outlier(&self, index: usize) -> bool {
        let before = index.checked_sub(1).map(|before| &self.readings[before]);
        let (Some(before), Some(after)) = (before, self.readings.get(index + 1)) else {
            return false;
        };
        let elapsed = after.ts.duration_since(before.ts).unsigned_abs();
        let wh = &self.readings[index].wh;
        self.is_same_device(before.ts, after.ts)
            && (0..N).any(|i| is_outlier(before.wh[i], wh[i], after.wh[i], elapsed))
    }

    /// The last reading before another one that is not wrong. `None` if there is none, or if the
    /// other one itself is wrong. Also if the two before it are wrong: it is not known then which
    /// readings can be trusted, and to go back further would have no limit.
    fn last_right_before(&self, index: usize) -> Option<&CounterReading<N>> {
        if self.is_outlier(index) {
            return None;
        }
        let mut candidates = (index.saturating_sub(2)..index).rev();
        let last = candidates.find(|candidate| !self.is_outlier(*candidate))?;
        Some(&self.readings[last])
    }

    /// Whether there is no step to a reading because the last one is from another device.
    fn is_replaced_before(&self, index: usize) -> bool {
        self.last_right_before(index)
            .is_some_and(|from| !self.is_same_device(from.ts, self.readings[index].ts))
    }

    /// The step to a reading from the last one that is not wrong, if both are from one device.
    fn step_to(&self, index: usize) -> Option<Step<N>> {
        let from = self.last_right_before(index)?;
        let to = &self.readings[index];
        let elapsed = to.ts.duration_since(from.ts).unsigned_abs();
        self.is_same_device(from.ts, to.ts).then(|| Step {
            from: from.ts,
            deltas: array::from_fn(|i| energy_delta(from.wh[i], to.wh[i], elapsed)),
        })
    }
}

impl Summary {
    /// Returns whether the energy of the step is known.
    fn add_step(&mut self, counter: usize, step: &Step<1>) -> bool {
        let [delta] = step.deltas;
        if let Some(wh) = delta.wh() {
            *self.energy[counter].get_or_insert(0) += i64::from(wh);
        }
        self.resets += i32::from(delta.is_reset());
        self.implausible += i32::from(matches!(delta, EnergyDelta::Implausible { .. }));
        delta.wh().is_some()
    }

    /// A reset does not count here: how much flowed before it is not known, and the balance would
    /// be wrong by that, in either direction.
    fn add_house_step(&mut self, step: &Step<{ HOUSE_COUNTERS.len() }>) {
        let wh = step.deltas.map(|delta| match delta {
            EnergyDelta::Normal(wh) => Some(i64::from(wh)),
            EnergyDelta::Reset(_) | EnergyDelta::Implausible { .. } => None,
        });
        if let [Some(bought), Some(sold), Some(pcs_in), Some(pcs_out)] = wh {
            *self.house.get_or_insert(0) += bought - sold + pcs_out - pcs_in;
        }
    }

    fn note_end(&mut self, end: Timestamp) {
        self.energy_until = self.energy_until.max(Some(end));
    }

    /// There is a reading for every full minute, and buckets start at one. If a step does not
    /// start in the bucket, at least the reading at its start is missing or wrong.
    fn note_gap(&mut self, bucket: Span, from: Timestamp) {
        if from < bucket.start {
            self.gap_from = Some(self.gap_from.map_or(from, |gap| gap.min(from)));
        }
    }
}

fn range(minutes: impl Iterator<Item = PowerRange> + Clone) -> Range {
    let count = minutes.clone().count();
    let sum: i64 = minutes.clone().map(|minute| i64::from(minute.avg)).sum();
    Range {
        avg: (count > 0).then(|| sum as f64 / count as f64),
        min: minutes.clone().map(|minute| minute.min).min(),
        max: minutes.map(|minute| minute.max).max(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minutes after an arbitrary start of a bucket.
    fn minute(minute: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + minute * 60).unwrap()
    }

    const NOTHING_BEFORE: [Option<Input>; SERIES] = [const { None }; SERIES];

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
        let mut last = NOTHING_BEFORE;
        // Not if it is also the first of the readings.
        let before = before.filter(|(at, _)| *at < readings[0].0);
        last[0] = before.and_then(|(at, wh)| pv(&[(at, Some(wh))]).pop());
        summarize(bucket(), &pv(readings), &last, &[]).unwrap()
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
        assert_eq!(summary.energy_until, Some(minute(15)));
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
        assert_eq!(summary.energy_until, None);
        assert_eq!(summary.counters_last[0], None);
    }

    #[test]
    fn a_reading_at_the_end_is_enough_for_energy() {
        let summary = summarize_pv(Some((-20, 100)), &[(15, Some(400))]);
        assert_eq!((summary.samples, summary.energy[0]), (0, Some(300)));
        assert_eq!(summary.gap_from, Some(minute(-20)));

        let first_ever = summarize(bucket(), &pv(&[(15, Some(400))]), &NOTHING_BEFORE, &[]);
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
    fn energy_is_known_up_to_the_last_step_that_counts() {
        let summary = summarize_pv(
            Some((-1, 100)),
            &[(3, Some(110)), (9, Some(120)), (12, None)],
        );
        assert_eq!(summary.energy_until, Some(minute(9)));
        // Far more than possible.
        let summary = summarize_pv(Some((-1, 100)), &[(3, Some(110)), (9, Some(9_000_000))]);
        assert_eq!((summary.energy[0], summary.implausible), (Some(10), 1));
        assert_eq!(summary.energy_until, Some(minute(3)));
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
        assert_eq!(summary.energy[0], Some(8 + 2 + 2));
        assert_eq!((summary.resets, summary.implausible), (0, 1));

        // Too much for a minute, but the reading after it does not contradict it.
        let summary = summarize_pv(
            Some((0, 500)),
            &[(1, Some(510)), (2, Some(90_000)), (3, Some(90_004))],
        );
        assert_eq!(summary.energy[0], Some(10 + 4));
        assert_eq!((summary.resets, summary.implausible), (0, 1));
    }

    #[test]
    fn a_wrong_reading_of_a_low_counter_adds_nothing() {
        for wrong in [0, 4899, 4903, 9000] {
            let readings: Vec<_> = (0..=15)
                .map(|at| (at, Some(if at == 7 { wrong } else { 4900 + at as u32 / 4 })))
                .collect();
            let summary = summarize_pv(None, &readings);
            assert_eq!(summary.energy[0], Some(3), "{wrong}");
            assert_eq!((summary.resets, summary.implausible), (0, 1), "{wrong}");
        }
    }

    #[test]
    fn a_wrong_reading_at_an_edge_is_recognised_from_the_other_bucket() {
        // At the end: the energy up to there is not known, and counts for the next bucket.
        let readings = [
            (13, Some(4900)),
            (14, Some(4901)),
            (15, Some(0)),
            (16, Some(4903)),
        ];
        let summary = summarize_pv(None, &readings);
        assert_eq!(summary.energy[0], Some(1));
        assert_eq!((summary.resets, summary.implausible), (0, 1));
        assert_eq!(summary.counters_last[0], Some(4901));

        // At the start.
        let readings = readings.map(|(at, wh)| (at - 15, wh));
        let summary = summarize_pv(None, &readings);
        assert_eq!(summary.energy[0], Some(2));
        assert_eq!((summary.resets, summary.implausible), (0, 0));
        assert_eq!(summary.gap_from, Some(minute(-1)));
    }

    /// The new device was read from minute 3 on, and refused until minute 8.
    #[test]
    fn nothing_is_counted_across_a_change_of_the_device() {
        let change = DeviceChange {
            last_reading: minute(2),
            bound: minute(8),
        };
        let energy = |readings: &[(i64, u32)]| {
            let readings: Vec<_> = readings.iter().map(|(at, wh)| (*at, Some(*wh))).collect();
            let summary = summarize(bucket(), &pv(&readings), &NOTHING_BEFORE, &[change]).unwrap();
            assert_eq!((summary.resets, summary.implausible), (0, 0));
            (summary.energy[0], summary.device_replaced)
        };
        for new in [50, 999, 1002, 1003, 4000] {
            let readings = [(1, 1000), (2, 1002), (3, new), (4, new + 5), (9, new + 9)];
            assert_eq!(energy(&readings), (Some(2 + 9), true), "{new}");
        }
        // The old device, late and with a gap. Both readings are from before the change.
        assert_eq!(energy(&[(-20, 1000), (2, 1002)]), (Some(2), false));
        // After the last reading that is known to be from the old device and before the new one is
        // known, a long gap can hide the change. A short one or a later one cannot.
        assert_eq!(energy(&[(4, 1000), (5, 1001), (15, 1090)]), (Some(1), true));
        assert_eq!(energy(&[(5, 1000), (14, 1090)]), (Some(90), false));
        assert_eq!(energy(&[(8, 1000), (15, 1090)]), (Some(90), false));
        // The bucket at whose end the new device begins says so, even if it has nothing else.
        assert_eq!(energy(&[(-20, 1000), (15, 50)]), (None, true));
        // The one after it is as any other.
        let readings = [(-20, 1000), (0, 50), (1, 60)].map(|(at, wh)| (at, Some(wh)));
        let change = DeviceChange {
            last_reading: minute(-20),
            bound: minute(-5),
        };
        let summary = summarize(bucket(), &pv(&readings), &NOTHING_BEFORE, &[change]).unwrap();
        assert_eq!(
            (summary.energy[0], summary.device_replaced),
            (Some(10), false)
        );
    }

    /// It cannot be told which of them are wrong, so the step after them is left out.
    #[test]
    fn nothing_is_counted_after_two_outliers() {
        let readings = [4900, 0, 4901, 0, 4902, 4905];
        let readings = [0, 1, 2, 3, 4, 5].map(|at| (at, Some(readings[at as usize])));
        let summary = summarize_pv(None, &readings);
        assert_eq!(summary.energy[0], Some(3));
        assert_eq!((summary.resets, summary.implausible), (0, 3));
    }

    /// Readings with the four counters bought, sold, into the PCS and out of it.
    fn house(readings: &[(i64, [Option<u32>; 4])]) -> Vec<Input> {
        let input = |(at, [bought, sold, pcs_in, pcs_out]): &(i64, [Option<u32>; 4])| Input {
            ts: minute(*at),
            counters: [None, *bought, *sold, None, None, *pcs_in, *pcs_out],
            ..Input::default()
        };
        readings.iter().map(input).collect()
    }

    #[test]
    fn household_energy_needs_all_four_counters_at_both_ends_of_a_step() {
        let at = |n: u32| [1000 + n, 1000 + 10 * n, 1000 + 2 * n, 1000 + 20 * n].map(Some);
        let mut incomplete = at(5);
        incomplete[3] = None;
        let readings = house(&[(0, at(0)), (4, at(4)), (5, incomplete), (6, at(6))]);
        let summary = summarize(bucket(), &readings, &NOTHING_BEFORE, &[]).unwrap();
        assert_eq!(summary.house, Some(6 * (1 - 10 + 20 - 2)));

        // The last reading is incomplete, so the four energies are not for the same time.
        let summary = summarize(bucket(), &readings[..3], &NOTHING_BEFORE, &[]).unwrap();
        assert_eq!(summary.energy[1], Some(5));
        assert_eq!(summary.house, Some(4 * (1 - 10 + 20 - 2)));

        // Each counter was there a minute before the start, but not all of them together.
        let mut before = NOTHING_BEFORE;
        let mut without_bought = at(0);
        without_bought[0] = None;
        let mut without_sold = at(0);
        without_sold[1] = None;
        before[1] = house(&[(-1, without_sold)]).pop();
        before[SERIES - 1] = house(&[(-9, at(0))]).pop();
        let readings = house(&[(0, without_bought), (1, at(10))]);
        let summary = summarize(bucket(), &readings, &before, &[]).unwrap();
        assert_eq!(summary.house, Some(10 * (1 - 10 + 20 - 2)));
        assert_eq!(summary.gap_from, Some(minute(-9)));
    }

    #[test]
    fn household_energy_leaves_out_steps_with_a_reset_or_a_wrong_value() {
        let normal = [2000, 2000, 2000, 2000];
        for (counter, value) in (0..4).flat_map(|c| [(c, 7), (c, 900_000)]) {
            let mut changed = normal;
            changed[counter] = value;
            let mut after = changed;
            after[0] += 3;
            let readings = [(0, normal), (1, changed), (2, after)];
            let readings = house(&readings.map(|(at, wh)| (at, wh.map(Some))));
            let summary = summarize(bucket(), &readings, &NOTHING_BEFORE, &[]).unwrap();
            assert_eq!(summary.house, Some(3), "{counter} {value}");
        }
    }

    #[test]
    fn household_energy_skips_a_reading_with_one_wrong_counter() {
        for counter in 0..4 {
            let mut readings = [(0, [2000; 4]), (1, [2001; 4]), (2, [2002; 4])];
            readings[1].1[counter] = 0;
            readings[2].1[0] += 5;
            let readings = house(&readings.map(|(at, wh)| (at, wh.map(Some))));
            let summary = summarize(bucket(), &readings, &NOTHING_BEFORE, &[]).unwrap();
            assert_eq!(summary.house, Some(5), "{counter}");
        }
    }

    #[test]
    fn power_and_charge_ignore_missing_values() {
        let reading = |at, power: Option<[i32; 3]>, soc| Input {
            ts: minute(at),
            battery_power: power.map(|[avg, min, max]| PowerRange { avg, min, max }),
            soc,
            ..Input::default()
        };
        let readings = [
            reading(0, Some([-300, -800, 40]), Some(50)),
            reading(1, None, Some(48)),
            reading(2, Some([100, -20, 2600]), None),
            reading(15, Some([9000, -9000, 9000]), Some(99)),
        ];
        let summary = summarize(bucket(), &readings, &NOTHING_BEFORE, &[]).unwrap();
        assert_eq!(
            summary.battery_power,
            Range {
                avg: Some(-100.0),
                min: Some(-800),
                max: Some(2600)
            }
        );
        assert_eq!(summary.pv_power, Range::default());
        assert_eq!(
            (summary.soc_min, summary.soc_max, summary.soc_last),
            (Some(48), Some(50), Some(48))
        );
    }

    #[test]
    fn restraint_and_capacity_are_taken_from_the_same_readings_as_power() {
        let reading = |at, is_restrained, discharge_capacity| Input {
            ts: minute(at),
            is_restrained,
            discharge_capacity,
            ..Input::default()
        };
        let readings = [
            reading(-1, true, Some(9000)),
            reading(0, true, Some(500)),
            reading(1, false, Some(600)),
            reading(2, true, None),
            reading(3, false, Some(550)),
            reading(15, true, Some(9000)),
        ];
        let summary = summarize(bucket(), &readings, &NOTHING_BEFORE, &[]).unwrap();
        assert_eq!(summary.restrained, 2);
        assert_eq!(summary.discharge_capacity, Some(600));

        let summary = summarize(bucket(), &readings[3..4], &NOTHING_BEFORE, &[]).unwrap();
        assert_eq!(summary.discharge_capacity, None);
    }
}
