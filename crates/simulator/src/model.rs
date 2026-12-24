use std::time::Duration;

use nichikon_echonet::{Eoj, Epc};

use crate::{BATTERY, PCS, SOLAR};

/// Energy unit of the internal counters: one watt for one microsecond. Integers keep the balance
/// between the counters exact however time is divided.
const WH: u128 = 3_600_000_000;
/// Range of the cumulative counters before they start again from zero.
const COUNTER_LIMIT: u128 = 1_000_000_000;

// Readings of the real device. The three battery levels are not exact multiples of each other, so
// each one moves relative to its own starting point.
const CHARGEABLE_WH: u128 = 14_442;
const DISCHARGEABLE_WH: u128 = 13_034;
const RATED_WH: i64 = 14_960;
const SEED_DISCHARGEABLE_WH: i64 = 4_301;
const SEED_CHARGEABLE_WH: i64 = 9_676;
const SEED_REMAINING_WH: i64 = 4_200;
const SEED_PERCENT: i64 = 34;
/// AC energy that is left of the DC energy after the conversion, or the other way round.
const CONVERSION_PERCENT: u128 = 95;

/// Power flows chosen by the user. The grid makes up the difference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Power {
    /// Solar generation in watts.
    pub pv_w: u16,
    /// Battery power in watts: positive while charging, negative while discharging.
    pub battery_w: i16,
    /// Household consumption in watts.
    pub house_w: u16,
}

impl Power {
    /// Grid power in watts: positive while selling, negative while buying.
    pub fn grid_w(&self) -> i32 {
        i32::from(self.pv_w) - i32::from(self.battery_w) - i32::from(self.house_w)
    }

    /// Power flowing into the PCS from its AC side.
    fn pcs_w(&self) -> i32 {
        i32::from(self.battery_w) - i32::from(self.pv_w)
    }
}

/// Cumulative energy in watt-hours.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counters {
    /// Solar generation, `027901` EPC `E1`.
    pub generated_wh: u32,
    /// Battery charge, `027D01` EPC `D8`.
    pub charged_wh: u32,
    /// Battery discharge, `027D01` EPC `D6`.
    pub discharged_wh: u32,
    /// Energy bought, first value of `02A501` EPC `F6`.
    pub bought_wh: u32,
    /// Energy sold, second value of `02A501` EPC `F6`, also `027901` EPC `E3`.
    pub sold_wh: u32,
    /// Energy into the PCS from its AC side, `02A501` EPC `E0`.
    pub pcs_in_wh: u32,
    /// Energy out of the PCS on its AC side, `02A501` EPC `E3`.
    pub pcs_out_wh: u32,
    /// Household consumption. The device has no such counter; this is the value to expect from
    /// the balance of `bought_wh`, `sold_wh`, `pcs_in_wh` and `pcs_out_wh`. It starts at zero.
    pub consumed_wh: u32,
}

#[derive(Debug)]
pub(crate) struct EnergyModel {
    pub(crate) power: Power,
    generated: u128,
    charged: u128,
    discharged: u128,
    ac_charged: u128,
    ac_discharged: u128,
    bought: u128,
    sold: u128,
    consumed: u128,
    pcs_in: u128,
    pcs_out: u128,
    /// Energy that can still be discharged.
    stored: u128,
    /// Watts that the house uses for a short time on top of `power`, and the microseconds left.
    load: Option<(u16, u128)>,
}

impl EnergyModel {
    pub(crate) fn new() -> Self {
        Self {
            power: Power {
                pv_w: 0,
                battery_w: -232,
                house_w: 265,
            },
            generated: 14_459 * WH,
            charged: 18_698 * WH,
            discharged: 17_443 * WH,
            ac_charged: 19_683 * WH,
            ac_discharged: 16_571 * WH,
            bought: 345_698 * WH,
            sold: 4 * WH,
            consumed: 0,
            pcs_in: 9_900 * WH,
            pcs_out: 20_642 * WH,
            stored: SEED_DISCHARGEABLE_WH as u128 * WH,
            load: None,
        }
    }

    /// The power flows of this moment. What is used for a short time comes from the grid.
    pub(crate) fn present(&self) -> Power {
        let load = self.load.map_or(0, |(watts, _)| watts);
        Power {
            house_w: self.power.house_w.saturating_add(load),
            ..self.power
        }
    }

    pub(crate) fn switch_on(&mut self, watts: u16, time: Duration) {
        self.load = Some((watts, time.as_micros())).filter(|(_, left)| *left > 0);
    }

    pub(crate) fn counters(&self) -> Counters {
        Counters {
            generated_wh: counter(self.generated),
            charged_wh: counter(self.charged),
            discharged_wh: counter(self.discharged),
            bought_wh: counter(self.bought),
            sold_wh: counter(self.sold),
            pcs_in_wh: counter(self.pcs_in),
            pcs_out_wh: counter(self.pcs_out),
            consumed_wh: counter(self.consumed),
        }
    }

    pub(crate) fn set_counters(&mut self, counters: Counters) {
        self.generated = u128::from(counters.generated_wh) * WH;
        self.charged = u128::from(counters.charged_wh) * WH;
        self.discharged = u128::from(counters.discharged_wh) * WH;
        self.bought = u128::from(counters.bought_wh) * WH;
        self.sold = u128::from(counters.sold_wh) * WH;
        self.pcs_in = u128::from(counters.pcs_in_wh) * WH;
        self.pcs_out = u128::from(counters.pcs_out_wh) * WH;
        self.consumed = u128::from(counters.consumed_wh) * WH;
    }

    pub(crate) fn set_charge_percent(&mut self, percent: u8) {
        let change = (i64::from(percent) - SEED_PERCENT) * DISCHARGEABLE_WH as i64 / 100;
        let stored = (SEED_DISCHARGEABLE_WH + change).clamp(0, DISCHARGEABLE_WH as i64);
        self.stored = stored as u128 * WH;
    }

    pub(crate) fn advance(&mut self, time: Duration) {
        let mut left = time.as_micros();
        while left > 0 {
            let until_off = self.load.map_or(u128::MAX, |(_, left)| left);
            let step = left.min(self.battery_time()).min(until_off);
            if step == 0 {
                // Full or empty: the battery stops and the grid takes over.
                self.power.battery_w = 0;
                continue;
            }
            self.integrate(step);
            left -= step;
            let load = self.load.map(|(watts, left)| (watts, left - step));
            self.load = load.filter(|(_, left)| *left > 0);
        }
    }

    /// Microseconds until the battery is full or empty at the present power.
    fn battery_time(&self) -> u128 {
        let power = u128::from(self.power.battery_w.unsigned_abs());
        match self.power.battery_w {
            0 => u128::MAX,
            1.. => {
                let room = DISCHARGEABLE_WH * WH - self.stored;
                (room * CHARGEABLE_WH).div_ceil(power * DISCHARGEABLE_WH)
            }
            _ => self.stored.div_ceil(power),
        }
    }

    fn integrate(&mut self, micros: u128) {
        let split = |watts: i32| {
            let energy = u128::from(watts.unsigned_abs()) * micros;
            if watts > 0 { (energy, 0) } else { (0, energy) }
        };
        let present = self.present();
        let (charge, discharge) = split(self.power.battery_w.into());
        let (sold, bought) = split(present.grid_w());
        let (pcs_in, pcs_out) = split(self.power.pcs_w());
        self.generated += u128::from(self.power.pv_w) * micros;
        self.consumed += u128::from(present.house_w) * micros;
        // As measured on the real device: the battery power is what is counted on the DC side when
        // charging and on the AC side when discharging. The other counter runs faster.
        self.charged += charge;
        self.ac_charged += charge * 100 / CONVERSION_PERCENT;
        self.discharged += discharge * 100 / CONVERSION_PERCENT;
        self.ac_discharged += discharge;
        self.sold += sold;
        self.bought += bought;
        self.pcs_in += pcs_in;
        self.pcs_out += pcs_out;
        let stored = self.stored + charge * DISCHARGEABLE_WH / CHARGEABLE_WH;
        self.stored = stored.saturating_sub(discharge).min(DISCHARGEABLE_WH * WH);
    }

    /// Value of a property that depends on the model, or `None` for all others.
    pub(crate) fn value(&self, eoj: Eoj, epc: Epc) -> Option<Vec<u8>> {
        let battery_w = i32::from(self.power.battery_w);
        let change = (self.stored / WH) as i64 - SEED_DISCHARGEABLE_WH;
        let level = |value: i64, max: i64| word(value.clamp(0, max) as u32);
        Some(match (eoj, epc.0) {
            (BATTERY, 0xA4) => level(
                SEED_CHARGEABLE_WH - scale(change, CHARGEABLE_WH, DISCHARGEABLE_WH),
                CHARGEABLE_WH as i64,
            ),
            (BATTERY, 0xA5) => level(SEED_DISCHARGEABLE_WH + change, DISCHARGEABLE_WH as i64),
            (BATTERY, 0xE2) => level(SEED_REMAINING_WH + change, RATED_WH),
            (BATTERY, 0xE4) => {
                let percent = SEED_PERCENT + scale(change, 100, DISCHARGEABLE_WH);
                vec![percent.clamp(0, 100) as u8]
            }
            (BATTERY, 0xA8) => word(counter(self.ac_charged)),
            (BATTERY, 0xA9) => word(counter(self.ac_discharged)),
            (BATTERY, 0xCF) => vec![match battery_w {
                1.. => 0x42,
                0 => 0x44,
                _ => 0x43,
            }],
            (BATTERY, 0xD3) => word(battery_w as u32),
            (BATTERY, 0xD6) => word(counter(self.discharged)),
            (BATTERY, 0xD8) => word(counter(self.charged)),
            (SOLAR, 0xE0) => self.power.pv_w.to_be_bytes().to_vec(),
            (SOLAR, 0xE1) => word(counter(self.generated)),
            (SOLAR, 0xE3) => word(counter(self.sold)),
            (PCS, 0xE0) => word(counter(self.pcs_in)),
            (PCS, 0xE3) => word(counter(self.pcs_out)),
            (PCS, 0xE7) => word(self.power.pcs_w() as u32),
            (PCS, 0xF6) => {
                let mut value = [word(counter(self.bought)), word(counter(self.sold))].concat();
                value.resize(32, 0xFF);
                value
            }
            (BATTERY | SOLAR | PCS, 0xF5) => [
                word(self.present().grid_w() as u32),
                word(self.present().house_w.into()),
                word(0),
                word(0x7FFF_FFFF),
            ]
            .concat(),
            _ => return None,
        })
    }
}

fn counter(energy: u128) -> u32 {
    (energy / WH % COUNTER_LIMIT) as u32
}

fn word(value: u32) -> Vec<u8> {
    value.to_be_bytes().to_vec()
}

/// `value * numerator / denominator`, rounded to the nearest integer.
fn scale(value: i64, numerator: u128, denominator: u128) -> i64 {
    (value as f64 * numerator as f64 / denominator as f64).round() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn int(model: &EnergyModel, eoj: Eoj, epc: u8) -> i64 {
        let value = model.value(eoj, Epc(epc)).unwrap();
        i64::from(i32::from_be_bytes(value[..4].try_into().unwrap()))
    }

    fn assert_balanced(model: &EnergyModel, before: Counters) {
        let now = model.counters();
        let consumed = i64::from(now.bought_wh - before.bought_wh)
            - i64::from(now.sold_wh - before.sold_wh)
            + i64::from(now.pcs_out_wh - before.pcs_out_wh)
            - i64::from(now.pcs_in_wh - before.pcs_in_wh);
        let expected = i64::from(now.consumed_wh - before.consumed_wh);
        // Each of the four counters is rounded down separately.
        assert!((consumed - expected).abs() <= 4, "{consumed} != {expected}");
    }

    #[test]
    fn counters_follow_power_in_every_direction() {
        let mut model = EnergyModel::new();
        for (pv_w, battery_w, house_w) in [
            (0, -232, 265),
            (4_000, 1_500, 600),
            (2_000, -500, 300),
            (300, 1_000, 900),
            (0, 0, 0),
        ] {
            model.power = Power {
                pv_w,
                battery_w,
                house_w,
            };
            let before = model.counters();
            // Uneven steps must not lose energy to rounding.
            for _ in 0..1_000 {
                model.advance(Duration::from_micros(3_600_001));
            }
            let after = model.counters();
            assert!(
                (i64::from(after.generated_wh - before.generated_wh) - i64::from(pv_w)).abs() <= 1
            );
            assert!(
                (i64::from(after.consumed_wh - before.consumed_wh) - i64::from(house_w)).abs() <= 1
            );
            assert_balanced(&model, before);
            let charged = f64::from(after.charged_wh - before.charged_wh);
            let discharged = f64::from(after.discharged_wh - before.discharged_wh);
            assert!((charged - f64::from(battery_w.max(0))).abs() <= 1.0);
            assert!((discharged * 0.95 - f64::from(-battery_w.min(0))).abs() <= 1.0);

            let grid = int(&model, PCS, 0xF5);
            let house = i64::from(pv_w) - int(&model, BATTERY, 0xD3) - grid;
            assert_eq!(house, i64::from(house_w));
            assert_eq!(grid < 0, after.bought_wh > before.bought_wh);
            assert_eq!(grid > 0, after.sold_wh > before.sold_wh);
        }
    }

    #[test]
    fn energy_left_to_charge_and_discharge_follows_the_state_of_charge() {
        let mut model = EnergyModel::new();
        for percent in 0..=100 {
            model.set_charge_percent(percent);
            let shown = i64::from(model.value(BATTERY, Epc(0xE4)).unwrap()[0]) * 100;
            // The recorded percentage is about one point above the recorded energy.
            let near = |part: i64, full: u128| (part * 10_000 / full as i64 - shown).abs() <= 160;
            let discharged = DISCHARGEABLE_WH as i64 - int(&model, BATTERY, 0xA5);
            assert!(
                near(int(&model, BATTERY, 0xA5), DISCHARGEABLE_WH),
                "{percent}"
            );
            assert!(
                near(
                    CHARGEABLE_WH as i64 - int(&model, BATTERY, 0xA4),
                    CHARGEABLE_WH
                ),
                "{percent}"
            );
            // Both amounts are the same share of what is possible.
            let to_charge = scale(discharged, CHARGEABLE_WH, DISCHARGEABLE_WH);
            assert!(
                (int(&model, BATTERY, 0xA4) - to_charge).abs() <= 1,
                "{percent}"
            );
        }
    }

    #[test]
    fn a_short_load_is_counted_and_ends_by_itself() {
        let mut model = EnergyModel::new();
        model.power.pv_w = 1_000;
        let shown = |model: &EnergyModel| {
            let value = model.value(PCS, Epc(0xF5)).unwrap();
            [0, 4].map(|at| i32::from_be_bytes(value[at..at + 4].try_into().unwrap()))
        };
        assert_eq!(shown(&model), [967, 265]);
        let before = model.counters();
        model.switch_on(3_600, Duration::from_secs(40));
        assert_eq!(shown(&model), [-2_633, 3_865]);
        model.advance(Duration::from_secs(39));
        assert_eq!(shown(&model), [-2_633, 3_865]);
        model.advance(Duration::from_secs(1));
        assert_eq!(shown(&model), [967, 265]);

        // It does not matter where it ends within a step.
        model.switch_on(3_600, Duration::from_secs(40));
        model.advance(Duration::from_secs(3_600 - 40));
        let after = model.counters();
        assert_eq!(after.consumed_wh - before.consumed_wh, 265 + 2 * 40);
        assert_balanced(&model, before);
        model.switch_on(3_600, Duration::ZERO);
        assert_eq!(shown(&model), [967, 265]);
    }

    #[test]
    fn battery_stops_when_empty_or_full() {
        let mut model = EnergyModel::new();
        let before = model.counters();
        model.advance(Duration::from_secs(48 * 3600));
        assert_eq!(model.power.battery_w, 0);
        assert_eq!(model.value(BATTERY, Epc(0xCF)), Some(vec![0x44]));
        assert_eq!(int(&model, BATTERY, 0xA5), 0);
        // 4,301 Wh on the AC side.
        let discharged = model.counters().discharged_wh - before.discharged_wh;
        assert!((4_527..=4_529).contains(&discharged), "{discharged}");
        assert_eq!(model.power.grid_w(), -265);
        assert_balanced(&model, before);

        let before = model.counters();
        model.power.battery_w = 3_000;
        model.advance(Duration::from_secs(48 * 3600));
        assert_eq!(model.power.battery_w, 0);
        assert_eq!(model.value(BATTERY, Epc(0xE4)), Some(vec![100]));
        assert_eq!(int(&model, BATTERY, 0xA4), 0);
        let charged = model.counters().charged_wh - before.charged_wh;
        assert!((14_442..=14_443).contains(&charged), "{charged}");
        assert_balanced(&model, before);
    }
}
