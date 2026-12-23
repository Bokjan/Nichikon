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
fn a_single_wrong_reading_is_an_outlier() {
    for (before, after) in [(345_694, 345_700), (4900, 4900), (5, 5), (0, 3)] {
        for wrong in [0, 4, 4899, 4901, 345_600, 345_701, 900_000] {
            let expected = !(before..=after).contains(&wrong);
            assert_eq!(
                is_outlier(before, wrong, after, MINUTE * 2),
                expected,
                "{before} {wrong} {after}"
            );
        }
    }
}

#[test]
fn a_reading_is_no_outlier_if_its_neighbours_do_not_agree() {
    // A reset, seen from the readings before, at and after it.
    assert!(!is_outlier(4890, 4900, 0, MINUTE * 2));
    assert!(!is_outlier(4900, 0, 3, MINUTE * 2));
    assert!(!is_outlier(0, 3, 6, MINUTE * 2));
    // More than can have flowed.
    assert!(!is_outlier(100, 0, 50_000, MINUTE * 2));
    // The neighbours of a wrong reading are judged by it, and must not be condemned.
    assert!(!is_outlier(4900, 4901, 0, MINUTE * 2));
    assert!(!is_outlier(0, 4901, 4902, MINUTE * 2));
}

#[test]
fn distant_neighbours_do_not_decide() {
    assert!(is_outlier(100, 0, 200, OUTLIER_WINDOW));
    assert!(!is_outlier(100, 0, 200, OUTLIER_WINDOW + MINUTE));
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
