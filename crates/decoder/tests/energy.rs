//! Energy from cumulative counters.

use std::time::Duration;

use nichikon_decoder::*;

const MINUTE: Duration = Duration::from_secs(60);

#[test]
fn normal_steps() {
    assert_eq!(
        energy_delta(345_698, 345_702, MINUTE),
        EnergyDelta::Normal(4)
    );
    assert_eq!(energy_delta(4, 4, MINUTE), EnergyDelta::Normal(0));
    assert_eq!(energy_delta(0, 0, Duration::ZERO), EnergyDelta::Normal(0));
}

#[test]
fn a_reset_counts_from_the_new_value() {
    let delta = energy_delta(345_698, 3, MINUTE);
    assert_eq!(delta, EnergyDelta::Reset(3));
    assert_eq!(delta.wh(), Some(3));
    assert!(delta.is_reset());
    assert_eq!(energy_delta(345_698, 0, MINUTE), EnergyDelta::Reset(0));
    // The standard lets a counter start again after 999,999,999 Wh.
    assert_eq!(energy_delta(999_999_998, 2, MINUTE), EnergyDelta::Reset(2));
}

#[test]
fn a_single_wrong_reading_adds_no_energy() {
    for wrong in [0, 200_000, 345_600, 900_000] {
        let readings = [345_690, 345_694, wrong, 345_700, 345_704];
        let total: u32 = readings
            .windows(2)
            .filter_map(|pair| energy_delta(pair[0], pair[1], MINUTE).wh())
            .sum();
        // The true amount is 14. A wrong reading close to the true one cannot be recognised, so
        // the 100 Wh by which 345600 is too low are counted.
        assert!(total <= 14 + 100, "{wrong}: {total}");
    }
}

#[test]
fn implausible_amounts_are_refused() {
    let delta = energy_delta(0, 345_700, MINUTE);
    assert_eq!(
        delta,
        EnergyDelta::Implausible {
            refused_wh: 345_700,
            reset: false
        }
    );
    assert_eq!(delta.wh(), None);
    assert!(!delta.is_reset());

    // A replacement device that has been used before.
    let delta = energy_delta(345_698, 50_000, MINUTE);
    assert_eq!(
        delta,
        EnergyDelta::Implausible {
            refused_wh: 50_000,
            reset: true
        }
    );
    assert!(delta.is_reset());
}

#[test]
fn the_cap_grows_with_time() {
    let cap = PLAUSIBLE_ALLOWANCE_WH + MAX_PLAUSIBLE_POWER_W / 60;
    assert_eq!(energy_delta(0, cap, MINUTE), EnergyDelta::Normal(cap));
    assert_eq!(energy_delta(0, cap + 1, MINUTE).wh(), None);
    // A gap of half a day with 20 kWh is fine, a minute is not.
    assert_eq!(energy_delta(0, 20_000, MINUTE * 720).wh(), Some(20_000));
    assert_eq!(energy_delta(0, 20_000, MINUTE).wh(), None);
    assert_eq!(
        energy_delta(0, u32::MAX, Duration::MAX).wh(),
        Some(u32::MAX)
    );
}

#[test]
fn house_consumption() {
    let flows = EnergyFlows {
        pv: 14_459,
        bought: 345_698,
        sold: 4,
        charged: 19_683,
        discharged: 16_571,
    };
    assert_eq!(flows.house(), 357_041);
    assert_eq!(EnergyFlows::default().house(), 0);
    let charging = EnergyFlows {
        pv: 9,
        charged: 10,
        ..EnergyFlows::default()
    };
    assert_eq!(charging.house(), -1);
    let extreme = EnergyFlows {
        pv: u64::MAX,
        bought: u64::MAX,
        ..EnergyFlows::default()
    };
    assert_eq!(extreme.house(), i64::MAX);
}
