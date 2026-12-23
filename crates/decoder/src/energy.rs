use std::time::Duration;

/// Highest average power, in W, that a counter is believed to have measured between two readings.
///
/// About twice what a large house can draw from the grid or this class of device can generate.
pub const MAX_PLAUSIBLE_POWER_W: u32 = 30_000;

/// Energy, in Wh, accepted on top of [`MAX_PLAUSIBLE_POWER_W`], however short the time.
///
/// Some devices are said to stop updating counters in standby and to catch up later, which looks
/// like a jump between two readings a minute apart.
pub const PLAUSIBLE_ALLOWANCE_WH: u32 = 5_000;

/// A reading is judged by its neighbours only if they are at most this far apart.
///
/// Over a longer time they say little: a counter that was reset can have reached its old value
/// again. The limit also decides how far the effect of a late reading reaches.
pub const OUTLIER_WINDOW: Duration = Duration::from_secs(15 * 60);

/// Energy counted between two readings of a cumulative counter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnergyDelta {
    /// The counter went up or stayed the same; this is the difference in Wh.
    Normal(u32),
    /// The counter went down, so it was reset, replaced or wrapped around. This is the new
    /// reading in Wh: what was counted since the reset.
    Reset(u32),
    /// The amount is more than could have flowed in the time, so one of the readings is wrong or
    /// the counter was replaced by a used one. Nothing is known about the energy.
    Implausible {
        /// The amount in Wh that was refused.
        refused_wh: u32,
        /// Whether the counter went down.
        reset: bool,
    },
}

impl EnergyDelta {
    /// The energy in Wh, or `None` if it is not known.
    pub const fn wh(self) -> Option<u32> {
        match self {
            Self::Normal(wh) | Self::Reset(wh) => Some(wh),
            Self::Implausible { .. } => None,
        }
    }

    /// Whether the counter went down.
    pub const fn is_reset(self) -> bool {
        matches!(self, Self::Reset(_) | Self::Implausible { reset: true, .. })
    }
}

/// Energy counted between two consecutive readings of the same counter, `elapsed` apart.
///
/// A lower reading is a reset, and counting starts again from the new value. Without a cap, that
/// rule turns a single wrong reading into a large error: after 345698, 0, 345700 the last step
/// alone would add 345.7 kWh. Checking only resets would not help, because that step goes up.
/// So every amount is compared with what could have flowed in the time ([`MAX_PLAUSIBLE_POWER_W`]
/// and [`PLAUSIBLE_ALLOWANCE_WH`]), and is refused rather than cut down to the cap if it is more:
/// a gap that is marked is better than invented energy.
///
/// The cap cannot recognise a wrong reading of a counter that is still low: after 4900, 0, 4900 the
/// last step would add 4.9 kWh. So the caller leaves out readings that are an [outlier](is_outlier)
/// and compares those around them. It goes on from `current_wh`, also after a refused amount, so
/// that a counter which has really changed is followed from its second reading.
///
/// Apart from outliers, both readings must be consecutive stored ones. Across a longer span with a
/// reset inside, the energy before the reset would be lost, so longer periods are sums of these
/// deltas.
pub fn energy_delta(previous_wh: u32, current_wh: u32, elapsed: Duration) -> EnergyDelta {
    let (wh, reset) = match current_wh.checked_sub(previous_wh) {
        Some(difference) => (difference, false),
        None => (current_wh, true),
    };
    let flow_wh = u128::from(MAX_PLAUSIBLE_POWER_W) * elapsed.as_millis() / 3_600_000;
    if u128::from(wh) > flow_wh + u128::from(PLAUSIBLE_ALLOWANCE_WH) {
        EnergyDelta::Implausible {
            refused_wh: wh,
            reset,
        }
    } else if reset {
        EnergyDelta::Reset(wh)
    } else {
        EnergyDelta::Normal(wh)
    }
}

/// Whether a reading is wrong because the ones directly before and after it, `elapsed` apart, agree
/// with each other but not with it.
///
/// They agree if the counter can have gone from the one to the other, and then a true reading lies
/// between them. After a real reset the counter does not come back, so the reading after it does
/// not agree with the one before. Two wrong readings in succession are not recognised if they
/// agree with each other: they look like a reset, and only the cap of [`energy_delta`] is left.
pub fn is_outlier(before_wh: u32, wh: u32, after_wh: u32, elapsed: Duration) -> bool {
    elapsed <= OUTLIER_WINDOW
        && matches!(
            energy_delta(before_wh, after_wh, elapsed),
            EnergyDelta::Normal(_)
        )
        && !(before_wh..=after_wh).contains(&wh)
}
