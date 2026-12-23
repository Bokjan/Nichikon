//! How long the battery will take to become empty or full. No database here, only arithmetic.

use std::time::Duration;

use nichikon_decoder::Metrics;
use serde::Serialize;
use utoipa::ToSchema;

use super::current::DeviceState;

/// Time over which the power of the battery is averaged.
pub const PERIOD: Duration = Duration::from_secs(15 * 60);

/// Readings that this time must have.
const MIN_READINGS: usize = 10;

/// Below this average, in W, the battery is about idle.
const MIN_POWER: f64 = 100.0;

/// If the power deviates by more than this part of its average, it is too unsteady to go by.
const MAX_DEVIATION: f64 = 0.5;

/// Farthest that charging is looked ahead. The sun may have set by then.
const MAX_MINUTES_TO_FULL: f64 = 3.0 * 60.0;
const MAX_MINUTES_TO_EMPTY: f64 = 24.0 * 60.0;

/// Age from which on a reading says nothing about the present.
const MAX_AGE: Duration = Duration::from_secs(3 * 60);

/// When the battery will be empty or full if it goes on as in the last 15 minutes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct Estimate {
    pub kind: EstimateKind,
    /// Time from now. Rounded to 5 minutes up to an hour, to 30 minutes up to 6 hours, and to hours
    /// above.
    #[schema(minimum = 5, maximum = 1440)]
    pub minutes: u32,
}

/// What the battery is on the way to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EstimateKind {
    Empty,
    Full,
}

/// What an estimate depends on.
#[derive(Debug, Clone, Copy)]
pub struct Situation<'a> {
    /// Whether a collector is connected.
    pub online: bool,
    pub device: DeviceState,
    /// The newest reading and its age.
    pub newest: &'a Metrics,
    pub age: Duration,
    /// Power of the battery in the stored readings of the last [`PERIOD`].
    pub powers: &'a [i32],
}

/// Estimates when the battery will be empty or full. `None` if nothing sensible can be said.
pub fn estimate(situation: Situation) -> Option<Estimate> {
    let Situation {
        online,
        device,
        newest,
        age,
        powers,
    } = situation;
    // A device about which nothing has been said yet may be there: only the readings tell.
    let is_missing = matches!(
        device,
        DeviceState::NotFound | DeviceState::OtherDeviceFound
    );
    if !online || is_missing || age > MAX_AGE || powers.len() < MIN_READINGS {
        return None;
    }
    let count = powers.len() as f64;
    let mean = powers.iter().copied().map(f64::from).sum::<f64>() / count;
    let squares = powers
        .iter()
        .map(|power| (f64::from(*power) - mean).powi(2));
    let deviation = (squares.sum::<f64>() / count).sqrt();
    if mean.abs() < MIN_POWER || deviation > mean.abs() * MAX_DEVIATION {
        return None;
    }
    let (kind, remaining, limit) = if mean > 0.0 {
        (
            EstimateKind::Full,
            newest.chargeable_wh?,
            MAX_MINUTES_TO_FULL,
        )
    } else {
        (
            EstimateKind::Empty,
            newest.dischargeable_wh?,
            MAX_MINUTES_TO_EMPTY,
        )
    };
    let minutes = f64::from(remaining) / mean.abs() * 60.0;
    // With nothing left, it is not on the way any more.
    (remaining > 0 && minutes <= limit).then(|| Estimate {
        kind,
        minutes: round(minutes),
    })
}

/// Rounds to what is worth saying about an estimate. Never to nothing.
fn round(minutes: f64) -> u32 {
    let step = match minutes {
        ..60.0 => 5.0,
        ..360.0 => 30.0,
        _ => 60.0,
    };
    ((minutes / step).round() * step).max(step) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Changes one thing about a battery that is being discharged with 1000 W.
    fn with(change: impl FnOnce(&mut Situation, &mut Metrics)) -> Option<Estimate> {
        let mut metrics = Metrics {
            chargeable_wh: Some(2000),
            dischargeable_wh: Some(4000),
            ..Metrics::default()
        };
        let nothing = Metrics::default();
        let mut situation = Situation {
            online: true,
            device: DeviceState::Found,
            newest: &nothing,
            age: Duration::from_secs(60),
            powers: &[-1000; 15],
        };
        change(&mut situation, &mut metrics);
        estimate(Situation {
            newest: &metrics,
            ..situation
        })
    }

    fn with_powers(powers: &[i32]) -> Option<Estimate> {
        // A copy with the lifetime that the closure needs.
        let powers = powers.to_vec().leak();
        with(|situation, _| situation.powers = powers)
    }

    fn some(kind: EstimateKind, minutes: u32) -> Option<Estimate> {
        Some(Estimate { kind, minutes })
    }

    use EstimateKind::{Empty, Full};

    #[test]
    fn the_sign_of_the_average_decides_where_it_goes() {
        assert_eq!(with_powers(&[-1000; 15]), some(Empty, 240));
        assert_eq!(with_powers(&[1000; 15]), some(Full, 120));
        let mostly_charging = [&[1000; 14][..], &[-100]].concat();
        assert_eq!(with_powers(&mostly_charging), some(Full, 120));
    }

    #[test]
    fn it_needs_a_present_reading_of_the_right_device() {
        assert_eq!(with(|s, _| s.online = false), None);
        for (device, is_shown) in [
            (DeviceState::Found, true),
            (DeviceState::Unknown, true),
            (DeviceState::NotFound, false),
            (DeviceState::OtherDeviceFound, false),
        ] {
            assert_eq!(with(|s, _| s.device = device).is_some(), is_shown);
        }
        assert!(with(|s, _| s.age = Duration::from_secs(180)).is_some());
        assert_eq!(with(|s, _| s.age = Duration::from_millis(180_001)), None);
    }

    #[test]
    fn it_needs_ten_readings() {
        assert_eq!(with_powers(&[-1000; 10]), some(Empty, 240));
        assert_eq!(with_powers(&[-1000; 9]), None);
        assert_eq!(with_powers(&[]), None);
    }

    #[test]
    fn it_needs_100_watts() {
        for (power, is_shown) in [(99, false), (100, true)] {
            let charge = |sign: i32| {
                let powers = vec![sign * power; 15].leak();
                with(|situation, metrics| {
                    situation.powers = powers;
                    metrics.chargeable_wh = Some(200);
                    metrics.dischargeable_wh = Some(200);
                })
            };
            assert_eq!(charge(1).is_some(), is_shown, "{power}");
            assert_eq!(charge(-1).is_some(), is_shown, "{power}");
        }
    }

    #[test]
    fn the_power_must_be_steady() {
        // An average of 1000 and a standard deviation of what is added and taken away.
        let varying = |by: i32| with_powers(&[-1000 - by, -1000 + by].repeat(6));
        assert_eq!(varying(500), some(Empty, 240));
        assert_eq!(varying(501), None);
    }

    #[test]
    fn charging_is_looked_ahead_for_3_hours_and_discharging_for_24() {
        let remaining = |power: i32, wh: u32| {
            let powers = vec![power; 15].leak();
            with(|situation, metrics| {
                situation.powers = powers;
                metrics.chargeable_wh = Some(wh);
                metrics.dischargeable_wh = Some(wh);
            })
        };
        assert_eq!(remaining(1000, 3000), some(Full, 180));
        assert_eq!(remaining(1000, 3001), None);
        assert_eq!(remaining(-200, 4800), some(Empty, 1440));
        assert_eq!(remaining(-200, 4801), None);
        for power in [1000, -1000] {
            assert_eq!(remaining(power, 0), None);
        }
    }

    #[test]
    fn it_needs_the_remaining_energy() {
        assert_eq!(with(|_, metrics| metrics.dischargeable_wh = None), None);
        assert!(with(|_, metrics| metrics.chargeable_wh = None).is_some());
    }

    #[test]
    fn times_are_rounded_the_more_the_longer_they_are() {
        for (minutes, rounded) in [
            (0.4, 5),
            (7.4, 5),
            (7.5, 10),
            (59.0, 60),
            (74.0, 60),
            (76.0, 90),
            (239.0, 240),
            (389.0, 360),
            (391.0, 420),
            (1440.0, 1440),
        ] {
            assert_eq!(round(minutes), rounded, "{minutes}");
        }
    }
}
