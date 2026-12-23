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
    /// Energy used by the house in Wh. Can be slightly negative, because the four counters are
    /// rounded separately. It is not raised to zero here, since the sum over a day would then be
    /// too high.
    pub house: Option<i64>,
    pub resets: i32,
    pub implausible: i32,
    pub gap_from: Option<Timestamp>,
}

/// Summarizes a bucket. Returns `None` if the readings say nothing about it.
///
/// `readings` are those from the start to the end of the bucket, both included, in order of time.
/// `before` has, for each series, its last reading up to the start, included.
pub fn summarize(
    bucket: Span,
    readings: &[Input],
    before: &[Option<Input>; SERIES],
) -> Option<Summary> {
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
    let (house_before, counters_before) = before.split_last().expect("SERIES is not 0");
    let mut has_steps = false;
    for (counter, before) in counters_before.iter().enumerate() {
        let series = series(before.as_ref(), readings, [counter]);
        for step in steps(&series, bucket) {
            summary.add_step(counter, &step);
            summary.note_gap(bucket, step.from);
            has_steps = true;
        }
        let last = series.last().filter(|reading| reading.ts > bucket.start);
        summary.counters_last[counter] = last.map(|reading| reading.wh[0]);
    }
    let series = series(house_before.as_ref(), readings, HOUSE_COUNTERS);
    for step in steps(&series, bucket) {
        summary.add_house_step(&step);
        summary.note_gap(bucket, step.from);
    }
    (summary.samples > 0 || has_steps).then_some(summary)
}

/// What one reading says about the counters of a series.
struct CounterReading<const N: usize> {
    ts: Timestamp,
    wh: [u32; N],
}

/// From one reading of a series to the next.
struct Step<const N: usize> {
    from: Timestamp,
    deltas: [EnergyDelta; N],
}

/// The readings that have all the given counters, in order of time.
fn series<const N: usize>(
    before: Option<&Input>,
    readings: &[Input],
    counters: [usize; N],
) -> Vec<CounterReading<N>> {
    // It can be the reading at the start, which is in both.
    let after_before = readings
        .iter()
        .filter(|reading| before.is_none_or(|before| reading.ts > before.ts));
    before
        .into_iter()
        .chain(after_before)
        .filter_map(|reading| {
            let values = counters.map(|counter| reading.counters[counter]);
            values.iter().all(Option::is_some).then(|| CounterReading {
                ts: reading.ts,
                wh: values.map(Option::unwrap_or_default),
            })
        })
        .collect()
}

/// The steps that end in the bucket.
fn steps<const N: usize>(
    series: &[CounterReading<N>],
    bucket: Span,
) -> impl Iterator<Item = Step<N>> {
    series
        .windows(2)
        .map(|pair| (&pair[0], &pair[1]))
        .filter(move |(_, to)| to.ts > bucket.start)
        .map(|(from, to)| {
            let elapsed = to.ts.duration_since(from.ts).unsigned_abs();
            Step {
                from: from.ts,
                deltas: std::array::from_fn(|i| energy_delta(from.wh[i], to.wh[i], elapsed)),
            }
        })
}

impl Summary {
    fn add_step(&mut self, counter: usize, step: &Step<1>) {
        let [delta] = step.deltas;
        if let Some(wh) = delta.wh() {
            *self.energy[counter].get_or_insert(0) += i64::from(wh);
        }
        self.resets += i32::from(delta.is_reset());
        self.implausible += i32::from(matches!(delta, EnergyDelta::Implausible { .. }));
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

    /// There is a reading for every full minute, and buckets start at one. If a step does not
    /// start in the bucket, at least the reading at its start is missing.
    fn note_gap(&mut self, bucket: Span, from: Timestamp) {
        if from < bucket.start {
            self.gap_from = Some(self.gap_from.map_or(from, |gap| gap.min(from)));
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
        last[0] = before.and_then(|(at, wh)| pv(&[(at, Some(wh))]).pop());
        summarize(bucket(), &pv(readings), &last).unwrap()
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

        let first_ever = summarize(bucket(), &pv(&[(15, Some(400))]), &NOTHING_BEFORE);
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
        let summary = summarize(bucket(), &readings, &NOTHING_BEFORE).unwrap();
        assert_eq!(summary.house, Some(6 * (1 - 10 + 20 - 2)));

        // The last reading is incomplete, so the four energies are not for the same time.
        let summary = summarize(bucket(), &readings[..3], &NOTHING_BEFORE).unwrap();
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
        let summary = summarize(bucket(), &readings, &before).unwrap();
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
            let summary = summarize(bucket(), &readings, &NOTHING_BEFORE).unwrap();
            assert_eq!(summary.house, Some(3), "{counter} {value}");
        }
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
        let summary = summarize(bucket(), &readings, &NOTHING_BEFORE).unwrap();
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
