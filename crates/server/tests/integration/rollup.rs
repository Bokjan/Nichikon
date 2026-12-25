use std::{cell::Cell, time::Duration};

use jiff::Timestamp;
use nichikon_protocol::Sample;
use tokio::time::timeout;

use crate::common::{Bucket, Storage, Values, at, count, minutes, with_database};

/// Readings every 15 minutes, each counter growing by 10 Wh per step.
fn quarter_hourly(from: Timestamp, to: Timestamp) -> Vec<Sample> {
    (0..)
        .map(|n| (n, from + minutes(15 * i64::from(n))))
        .take_while(|(_, ts)| *ts < to)
        .map(|(n, ts)| Values::counters(1000 + 10 * n).at(ts))
        .collect()
}

#[tokio::test]
async fn a_late_reading_changes_the_next_bucket() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let start = at("2026-12-10T10:00:00Z");
        storage.store_counters(start + minutes(5), 100).await;
        storage.store_counters(start + minutes(16), 160).await;
        storage.roll_up().await;
        let next = start + minutes(15);
        assert_eq!(
            storage.quarter(next).await,
            Some(Bucket {
                samples: 1,
                pv: Some(60),
                resets: 0,
                implausible: 0,
                gap_from: Some(start + minutes(5)),
            })
        );

        storage.store_counters(start + minutes(14), 150).await;
        storage.roll_up().await;
        let first = storage.quarter(start).await.unwrap();
        assert_eq!((first.samples, first.pv), (2, Some(50)));
        let second = storage.quarter(next).await.unwrap();
        assert_eq!(second.pv, Some(10));
        assert_eq!(second.gap_from, Some(start + minutes(14)));

        storage.store_counters(start + minutes(15), 155).await;
        storage.roll_up().await;
        assert_eq!(storage.quarter(start).await, Bucket::plain(2, 55));
        assert_eq!(storage.quarter(next).await, Bucket::plain(2, 5));
        assert_eq!(storage.hour(start).await, Bucket::plain(4, 60));
    })
    .await;
}

/// The reading in between lacks one counter, so for that counter the one after it is affected.
#[tokio::test]
async fn a_late_reading_is_followed_per_counter() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let start = at("2026-12-10T10:00:00Z");
        let without_pv = Values {
            pv: None,
            ..Values::counters(0)
        };
        storage.store_counters(start, 100).await;
        storage.store(&[without_pv.at(start + minutes(20))]).await;
        storage.store_counters(start + minutes(35), 200).await;
        storage.roll_up().await;
        let third = start + minutes(30);
        assert_eq!(storage.quarter(third).await.unwrap().pv, Some(100));

        storage.store_counters(start + minutes(10), 140).await;
        storage.roll_up().await;
        assert_eq!(storage.quarter(start).await.unwrap().pv, Some(40));
        assert_eq!(storage.quarter(third).await.unwrap().pv, Some(60));
    })
    .await;
}

/// The counters of the real device before and after 12 minutes of charging from solar power, in
/// which the household power it reported added up to 61.7 Wh.
#[tokio::test]
async fn household_energy_matches_a_measurement_on_the_device() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let start = at("2026-12-23T00:15:00Z");
        let before = Values {
            pv: Some(15_815),
            bought: 347_150,
            sold: 5,
            charged: 20_484,
            discharged: 20_992,
            pcs_in: Some(9_949),
            pcs_out: Some(25_635),
            ..Values::default()
        };
        let after = Values {
            pv: Some(16_072),
            charged: 20_688,
            pcs_out: Some(25_696),
            ..before
        };
        let samples = [before.at(start), after.at(start + minutes(12))];
        storage.store(&samples).await;
        storage.roll_up().await;
        assert_eq!(storage.house().await, [[Some(61)], [Some(61)], [Some(61)]]);
    })
    .await;
}

/// The energy of the house appears once the missing counter is back. The larger buckets, in which
/// it was missing only for a while, are right again.
#[tokio::test]
async fn household_energy_recovers_from_a_missing_counter() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let samples = [0, 1, 2, 3, 4, 5, 6].map(|n: u32| {
            let values = Values {
                bought: 1000 + 30 * n,
                sold: 1000 + 5 * n,
                pcs_in: Some(1000 + 2 * n),
                pcs_out: (n != 5).then_some(1000 + 100 * n),
                ..Values::default()
            };
            values.at(at("2026-12-10T10:00:00Z") + minutes(15 * i64::from(n)))
        });
        storage.store(&samples).await;
        storage.roll_up().await;
        let step = 30 - 5 + 100 - 2;
        let [quarters, hours, days] = storage.house().await;
        let whole = Some(step);
        let late = Some(2 * step);
        assert_eq!(quarters, [whole, whole, whole, whole, None, late, None]);
        assert_eq!(hours, [Some(4 * step), Some(2 * step)]);
        assert_eq!(days, [Some(6 * step)]);
    })
    .await;
}

/// One counter is missing around midnight in Tokyo. The energies of the four counters then cover
/// different times on both days, and their balance would be wrong without any sign of it.
#[tokio::test]
async fn household_energy_is_right_when_a_counter_is_missing_across_midnight() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let start = at("2026-12-10T10:00:00Z");
        let last_complete = start + minutes(209);
        let samples: Vec<Sample> = (0..=480u32)
            .map(|n| {
                let values = Values {
                    bought: 1000 + n,
                    sold: 1000 + 10 * n,
                    pcs_out: (!(210..390).contains(&n)).then_some(1000 + 20 * n),
                    ..Values::default()
                };
                values.at(start + minutes(n.into()))
            })
            .collect();
        for report in samples.chunks(120) {
            storage.store(report).await;
        }
        storage.roll_up().await;
        let step = 1 - 10 + 20;
        let [_, hours, days] = storage.house().await;
        let whole = Some(60 * step);
        assert_eq!(
            hours,
            [
                whole,
                whole,
                whole,
                Some(29 * step),
                None,
                None,
                Some((480 - 60 - 209) * step),
                whole,
                None
            ]
        );
        assert_eq!(days, [Some(209 * step), Some((480 - 209) * step)]);
        assert_eq!(storage.day("2026-12-10").await.unwrap().gap_from, None);
        let second = storage.day("2026-12-11").await.unwrap();
        assert_eq!(second.gap_from, Some(last_complete));
    })
    .await;
}

/// For each counter alone, the reading after the late one is near. Only the next reading that has
/// all four lies in another bucket.
#[tokio::test]
async fn a_late_reading_is_followed_for_the_household() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let start = at("2026-12-10T10:00:00Z");
        let values = |n: u32| Values {
            bought: 1000 + n,
            ..Values::counters(1000)
        };
        let without_in = Values {
            pcs_in: None,
            ..values(4)
        };
        let without_out = Values {
            pcs_out: None,
            ..values(5)
        };
        storage
            .store(&[
                values(0).at(start),
                without_in.at(start + minutes(4)),
                without_out.at(start + minutes(5)),
                values(50).at(start + minutes(50)),
            ])
            .await;
        storage.roll_up().await;
        assert_eq!(storage.house().await[0], [None, Some(50)]);

        storage.store(&[values(3).at(start + minutes(3))]).await;
        storage.roll_up().await;
        assert_eq!(storage.house().await[0], [Some(3), Some(47)]);
    })
    .await;
}

#[tokio::test]
async fn resets_and_implausible_readings_are_flagged_in_all_tiers() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let start = at("2026-12-10T10:00:00Z");
        let readings = [
            // Counts on from 4 after a reset.
            (0, 5000),
            (1, 5010),
            (2, 4),
            (3, 10),
            // Closes the bucket. The next one has a single wrong reading.
            (15, 20),
            (16, 900_000),
            (17, 22),
            (18, 25),
        ];
        for (minute, wh) in readings {
            let values = Values {
                pv: Some(wh),
                ..Values::default()
            };
            storage.store(&[values.at(start + minutes(minute))]).await;
        }
        storage.roll_up().await;

        let first = storage.quarter(start).await.unwrap();
        assert_eq!(first.pv, Some(10 + 4 + 6 + 10));
        assert_eq!((first.resets, first.implausible), (1, 0));
        let second = storage.quarter(start + minutes(15)).await.unwrap();
        assert_eq!(second.pv, Some(2 + 3));
        assert_eq!((second.resets, second.implausible), (0, 1));
        for total in [storage.hour(start).await, storage.day("2026-12-10").await] {
            let total = total.unwrap();
            assert_eq!(total.pv, Some(30 + 5));
            assert_eq!((total.resets, total.implausible), (1, 1));
            assert_eq!(total.gap_from, None, "the gap lies within this bucket");
        }
    })
    .await;
}

/// A wrong reading is counted as a reset until the next one contradicts it. That one lies in another
/// bucket, and the one that arrives last of all does not follow it directly.
#[tokio::test]
async fn a_wrong_reading_is_corrected_by_the_next_one() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let start = at("2026-12-10T10:00:00Z");
        let next = start + minutes(15);
        for (minute, wh) in [(0, 4900), (14, 4903), (15, 2)] {
            storage.store_counters(start + minutes(minute), wh).await;
        }
        storage.roll_up().await;
        let first = storage.quarter(start).await.unwrap();
        // Seven counters, all wrong.
        assert_eq!((first.pv, first.resets, first.implausible), (Some(5), 7, 0));

        storage.store_counters(start + minutes(17), 4910).await;
        storage.roll_up().await;
        let first = storage.quarter(start).await.unwrap();
        assert_eq!((first.pv, first.resets, first.implausible), (Some(3), 0, 7));
        assert_eq!(
            storage.quarter(next).await,
            Some(Bucket {
                gap_from: Some(start + minutes(14)),
                ..Bucket::plain(2, 7).unwrap()
            })
        );
        assert_eq!(storage.house().await[0], [Some(0), Some(0)]);

        // Now the low reading has a neighbour that agrees with it, and is a reset after all.
        storage.store_counters(start + minutes(16), 3).await;
        storage.roll_up().await;
        let first = storage.quarter(start).await.unwrap();
        assert_eq!((first.pv, first.resets, first.implausible), (Some(5), 7, 0));
        let second = storage.quarter(next).await.unwrap();
        assert_eq!((second.pv, second.gap_from), (Some(1 + 4907), None));
    })
    .await;
}

/// The late reading shows that the one after it is wrong. The next one is wrong as well, so this
/// changes the step to the third one, which is more than 15 minutes ahead.
#[tokio::test]
async fn a_late_reading_reaches_past_two_wrong_ones() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let start = at("2026-12-10T10:00:00Z");
        for (minute, wh) in [(24, 50), (25, 110), (39, 105)] {
            storage.store_counters(start + minutes(minute), wh).await;
        }
        storage.roll_up().await;
        let third = start + minutes(30);
        assert_eq!(storage.quarter(third).await.unwrap().pv, Some(55));

        storage.store_counters(start + minutes(10), 100).await;
        storage.roll_up().await;
        assert_eq!(storage.quarter(third).await.unwrap().pv, None);
    })
    .await;
}

#[tokio::test]
async fn energy_after_a_gap_goes_to_the_bucket_in_which_it_ends() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        // The gap crosses midnight in Tokyo.
        let before = at("2026-12-10T14:20:00Z");
        let after = at("2026-12-10T15:40:00Z");
        storage.store_counters(before - minutes(1), 990).await;
        storage.store_counters(before, 1000).await;
        storage.store_counters(after, 1800).await;
        storage.store_counters(after + minutes(1), 1810).await;
        storage.roll_up().await;

        assert_eq!(
            storage.day("2026-12-10").await.unwrap(),
            Bucket::plain(2, 10).unwrap()
        );
        let marked = Some(Bucket {
            gap_from: Some(before),
            ..Bucket::plain(2, 810).unwrap()
        });
        assert_eq!(storage.quarter(at("2026-12-10T15:30:00Z")).await, marked);
        assert_eq!(storage.hour(at("2026-12-10T15:00:00Z")).await, marked);
        assert_eq!(storage.day("2026-12-11").await, marked);
        assert_eq!(storage.quarter(at("2026-12-10T15:00:00Z")).await, None);
    })
    .await;
}

/// The reading at midnight in Tokyo lies between two buckets of every tier.
#[tokio::test]
async fn a_boundary_reading_closes_the_buckets_before_it() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let midnight = at("2026-12-10T15:00:00Z");
        storage.store_counters(midnight - minutes(1), 1000).await;
        storage.store_counters(midnight, 1007).await;
        storage.roll_up().await;

        let closed = Bucket::plain(1, 7);
        let quarter_before = midnight - minutes(15);
        let hour_before = midnight - minutes(60);
        assert_eq!(storage.quarter(quarter_before).await, closed);
        assert_eq!(storage.hour(hour_before).await, closed);
        assert_eq!(storage.day("2026-12-10").await, closed);
        let opened = Some(Bucket {
            pv: None,
            ..Bucket::plain(1, 0).unwrap()
        });
        assert_eq!(storage.quarter(midnight).await, opened);
        assert_eq!(storage.hour(midnight).await, opened);
        assert_eq!(storage.day("2026-12-11").await, opened);

        storage.store_counters(midnight + minutes(1), 1010).await;
        storage.roll_up().await;
        assert_eq!(storage.day("2026-12-10").await, closed);
        assert_eq!(storage.quarter(midnight).await, Bucket::plain(2, 3));
        assert_eq!(storage.hour(midnight).await, Bucket::plain(2, 3));
        assert_eq!(storage.day("2026-12-11").await, Bucket::plain(2, 3));
    })
    .await;
}

/// Midnight in Tokyo lies between two buckets of every tier. Unlike for energy, the reading at that
/// moment counts only for the later ones.
#[tokio::test]
async fn restraint_and_capacity_belong_to_the_bucket_that_a_reading_starts() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let midnight = at("2026-12-10T15:00:00Z");
        let store = async |minute, restraint, discharge_capacity| {
            let values = Values {
                restraint,
                discharge_capacity,
                ..Values::default()
            };
            storage
                .store(&[values.at(midnight + minutes(minute))])
                .await;
            storage.roll_up().await;
            storage.restraint_and_capacity().await
        };
        let all_tiers = |buckets: &[(i32, Option<i32>)]| [(); 3].map(|()| buckets.to_vec());

        let before = store(-1, Some(0x44), Some(500)).await;
        assert_eq!(before, all_tiers(&[(0, Some(500))]));
        let closed = store(0, Some(0x41), Some(600)).await;
        assert_eq!(closed, all_tiers(&[(0, Some(500)), (1, Some(600))]));

        // Late ones, with the other reasons.
        store(-2, Some(0x42), Some(700)).await;
        let late = store(-3, Some(0x43), Some(400)).await;
        assert_eq!(late, all_tiers(&[(2, Some(700)), (1, Some(600))]));
        // Nothing is known from these.
        store(1, None, None).await;
        let unknown = store(-4, Some(0x45), Some(1_000_001)).await;
        assert_eq!(unknown, late);
    })
    .await;
}

#[tokio::test]
async fn restraint_and_capacity_add_up_over_smaller_buckets() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let samples = [
            (0, Some(0x41), Some(500)),
            (1, Some(0x41), Some(500)),
            (20, None, None),
            (40, Some(0x42), Some(700)),
            (60, Some(0x44), Some(600)),
            (75, Some(0x43), None),
        ]
        .map(|(minute, restraint, discharge_capacity)| {
            let values = Values {
                restraint,
                discharge_capacity,
                ..Values::default()
            };
            values.at(at("2026-12-10T10:00:00Z") + minutes(minute))
        });
        storage.store(&samples).await;
        storage.roll_up().await;
        let [quarters, hours, days] = storage.restraint_and_capacity().await;
        assert_eq!(
            quarters,
            [
                (2, Some(500)),
                (0, None),
                (1, Some(700)),
                // Exists only because of the energy up to the reading at its end.
                (0, None),
                (0, Some(600)),
                (1, None)
            ]
        );
        assert_eq!(hours, [(3, Some(700)), (1, Some(600))]);
        assert_eq!(days, [(4, Some(700))]);
    })
    .await;
}

/// As for restraint, the reading at midnight in Tokyo counts for the later buckets only.
#[tokio::test]
async fn faults_and_empty_belong_to_the_bucket_that_a_reading_starts() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let midnight = at("2026-12-10T15:00:00Z");
        let store = async |minute, fault, fault_code, dischargeable| {
            let values = Values {
                fault,
                fault_code,
                dischargeable,
                ..Values::default()
            };
            storage
                .store(&[values.at(midnight + minutes(minute))])
                .await;
            storage.roll_up().await;
            storage.faults_and_empty().await
        };
        let all_tiers = |buckets: &[(i32, i32, Option<i32>)]| [(); 3].map(|()| buckets.to_vec());

        let before = store(-3, Some(true), Some(7), Some(0)).await;
        assert_eq!(before, all_tiers(&[(1, 1, Some(7))]));
        let closed = store(0, Some(true), Some(9), Some(0)).await;
        assert_eq!(closed, all_tiers(&[(1, 1, Some(7)), (1, 1, Some(9))]));

        // A little is left, and there is no fault any more. The code stays the last one.
        let later = store(-1, Some(false), Some(0), Some(1)).await;
        assert_eq!(later, closed);
        // Late ones: one before the last code, and one after it.
        store(-4, Some(true), Some(5), None).await;
        let late = store(-2, None, Some(8), Some(0)).await;
        assert_eq!(late, all_tiers(&[(2, 2, Some(8)), (1, 1, Some(9))]));
    })
    .await;
}

#[tokio::test]
async fn faults_and_empty_add_up_over_smaller_buckets() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let samples = [
            (0, true, 3, 0),
            (1, true, 4, 0),
            (20, false, 0, 0),
            // The highest code is not the last one.
            (40, true, 9, 100),
            (45, true, 6, 100),
            (60, true, 0, 0),
            (75, false, 0, 100),
        ]
        .map(|(minute, fault, fault_code, dischargeable)| {
            let values = Values {
                fault: Some(fault),
                fault_code: Some(fault_code),
                dischargeable: Some(dischargeable),
                ..Values::default()
            };
            values.at(at("2026-12-10T10:00:00Z") + minutes(minute))
        });
        storage.store(&samples).await;
        storage.roll_up().await;
        let [quarters, hours, days] = storage.faults_and_empty().await;
        assert_eq!(
            quarters,
            [
                (2, 2, Some(4)),
                (0, 1, None),
                (1, 0, Some(9)),
                (1, 0, Some(6)),
                (1, 1, None),
                (0, 0, None)
            ]
        );
        assert_eq!(hours, [(4, 3, Some(6)), (1, 1, None)]);
        // The last hour has no code.
        assert_eq!(days, [(5, 4, Some(6))]);
    })
    .await;
}

/// As for restraint, the reading at midnight in Tokyo counts for the later buckets only.
#[tokio::test]
async fn times_without_the_grid_and_health_belong_to_the_bucket_that_a_reading_starts() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let midnight = at("2026-12-10T15:00:00Z");
        let store = async |minute, grid_connection, health| {
            let values = Values {
                grid_connection,
                health,
                ..Values::default()
            };
            storage
                .store(&[values.at(midnight + minutes(minute))])
                .await;
            storage.roll_up().await;
            storage.islanded_and_health().await
        };
        let all_tiers = |buckets: &[(i32, Option<i16>)]| [(); 3].map(|()| buckets.to_vec());

        let before = store(-3, Some(1), Some(98)).await;
        assert_eq!(before, all_tiers(&[(1, Some(98))]));
        let closed = store(0, Some(1), Some(97)).await;
        assert_eq!(closed, all_tiers(&[(1, Some(98)), (1, Some(97))]));

        // Late ones: both ways of being connected, before and after the last state of health.
        assert_eq!(store(-4, Some(0), Some(99)).await, closed);
        let late = store(-2, Some(2), Some(96)).await;
        assert_eq!(late, all_tiers(&[(1, Some(96)), (1, Some(97))]));
        // Nothing is known from these.
        assert_eq!(store(-1, None, None).await, late);
        assert_eq!(store(1, Some(3), Some(101)).await, late);
    })
    .await;
}

#[tokio::test]
async fn times_without_the_grid_and_health_add_up_over_smaller_buckets() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let samples = [
            (0, Some(1), Some(95)),
            (1, Some(1), Some(94)),
            // The last one is neither the highest nor the lowest.
            (20, Some(0), Some(96)),
            (40, Some(1), None),
            (60, Some(1), Some(93)),
            (75, None, None),
            (120, Some(0), None),
        ]
        .map(|(minute, grid_connection, health)| {
            let values = Values {
                grid_connection,
                health,
                ..Values::default()
            };
            values.at(at("2026-12-10T10:00:00Z") + minutes(minute))
        });
        storage.store(&samples).await;
        storage.roll_up().await;
        let [quarters, hours, days] = storage.islanded_and_health().await;
        let quarters: Vec<_> = quarters.into_iter().filter(|q| *q != (0, None)).collect();
        assert_eq!(
            quarters,
            [(2, Some(94)), (0, Some(96)), (1, None), (1, Some(93))]
        );
        assert_eq!(hours, [(3, Some(96)), (1, Some(93)), (0, None)]);
        // The last hour has no state of health.
        assert_eq!(days, [(4, Some(93))]);
    })
    .await;
}

#[tokio::test]
async fn an_hour_has_its_last_mode_and_its_highest_power() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let start = at("2026-12-10T10:00:00Z");
        let after = async |minute, mode, pv_power, house_power| {
            let values = Values {
                mode,
                pv_power,
                house_power,
                ..Values::default()
            };
            storage.store(&[values.at(start + minutes(minute))]).await;
            storage.roll_up().await;
            storage.hour_mode_and_peaks(start).await
        };
        assert_eq!(after(5, None, 0, 100).await, (None, Some(0), Some(100)));
        assert_eq!(
            after(20, Some(3), 700, 90).await,
            (Some(3), Some(700), Some(100))
        );
        assert_eq!(
            after(35, Some(1), 600, 900).await,
            (Some(1), Some(700), Some(900))
        );
        // The last quarter has readings, but no mode.
        assert_eq!(after(50, None, 1, 2).await, (Some(1), Some(700), Some(900)));
        // Belongs to the next hour.
        assert_eq!(
            after(60, Some(2), 5000, 5000).await,
            (Some(1), Some(700), Some(900))
        );
        // Late ones: before the last mode, and after it.
        assert_eq!(
            after(34, Some(2), 1000, 1).await,
            (Some(1), Some(1000), Some(900))
        );
        assert_eq!(
            after(36, Some(2), 1, 1000).await,
            (Some(2), Some(1000), Some(1000))
        );
    })
    .await;
}

/// The values go up and down, so that the last one is neither the highest nor the lowest.
#[tokio::test]
async fn the_last_charge_of_an_hour_comes_from_the_last_quarter_that_has_one() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let start = at("2026-12-10T10:00:00Z");
        let last_after = async |minute, soc: Option<u8>| {
            let values = Values {
                soc,
                // Another number, to tell them apart.
                dischargeable: soc.map(|percent| 100 * u32::from(percent)),
                ..Values::default()
            };
            storage.store(&[values.at(start + minutes(minute))]).await;
            storage.roll_up().await;
            let (percent, wh) = storage.hour_charge_last(start).await;
            assert_eq!(wh, percent.map(|percent| 100 * i32::from(percent)));
            percent
        };
        assert_eq!(last_after(5, None).await, None);
        assert_eq!(last_after(2, Some(40)).await, Some(40));
        assert_eq!(last_after(20, Some(70)).await, Some(70));
        assert_eq!(last_after(35, Some(60)).await, Some(60));
        // The last quarter gets readings, but none with a charge.
        assert_eq!(last_after(50, None).await, Some(60));
        // Belongs to the next hour, although its energy belongs to this one.
        assert_eq!(last_after(60, Some(90)).await, Some(60));

        // Late ones: the first changes nothing, the others the last value.
        assert_eq!(last_after(31, Some(80)).await, Some(60));
        assert_eq!(last_after(40, Some(65)).await, Some(65));
        assert_eq!(last_after(48, Some(55)).await, Some(55));
        assert_eq!(last_after(59, Some(58)).await, Some(58));
    })
    .await;
}

/// The last quarter exists only because of the energy up to the reading at its end.
#[tokio::test]
async fn a_quarter_without_readings_does_not_hide_the_last_charge() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let start = at("2026-12-10T10:00:00Z");
        let samples = [(0, 30), (20, 45), (40, 35), (60, 50)].map(|(minute, soc)| {
            let values = Values {
                soc: Some(soc),
                ..Values::default()
            };
            values.at(start + minutes(minute))
        });
        storage.store(&samples).await;
        storage.roll_up().await;
        let last = storage.quarter(start + minutes(45)).await.unwrap();
        assert_eq!(last.samples, 0);
        assert_eq!(storage.hour_charge_last(start).await.0, Some(35));
    })
    .await;
}

#[tokio::test]
async fn a_closing_reading_that_arrives_late_moves_the_energy_back() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let midnight = at("2026-12-10T15:00:00Z");
        storage.store_counters(midnight - minutes(1), 1000).await;
        storage.store_counters(midnight + minutes(1), 1010).await;
        storage.roll_up().await;
        let day_before = storage.day("2026-12-10").await.unwrap();
        assert_eq!((day_before.samples, day_before.pv), (1, None));
        assert_eq!(
            storage.day("2026-12-11").await,
            Some(Bucket {
                gap_from: Some(midnight - minutes(1)),
                ..Bucket::plain(1, 10).unwrap()
            })
        );

        storage.store_counters(midnight, 1007).await;
        // Sent again, which must neither fail nor change anything.
        storage.store_counters(midnight, 1007).await;
        storage.roll_up().await;
        assert_eq!(storage.day("2026-12-10").await, Bucket::plain(1, 7));
        assert_eq!(storage.day("2026-12-11").await, Bucket::plain(2, 3));
        assert_eq!(storage.roll_up().await, 0);
    })
    .await;
}

/// The bucket has energy although there is no reading from its start up to its end.
#[tokio::test]
async fn a_gap_can_end_with_a_closing_reading() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let start = at("2026-12-10T10:00:00Z");
        storage.store_counters(start, 1000).await;
        storage.store_counters(start + minutes(60), 1600).await;
        storage.roll_up().await;
        assert_eq!(
            storage.quarter(start + minutes(45)).await,
            Some(Bucket {
                gap_from: Some(start),
                ..Bucket::plain(0, 600).unwrap()
            })
        );
        let hour = storage.hour(start).await;
        assert_eq!(hour, Bucket::plain(1, 600), "the gap lies within the hour");
    })
    .await;
}

#[tokio::test]
async fn the_energy_of_a_day_is_the_difference_between_its_midnights() {
    // Start and end of two local days, and for each the date, the readings and the energy.
    let cases = [
        (
            "Asia/Tokyo",
            "2026-12-09T15:00:00Z",
            "2026-12-11T15:00:00Z",
            [("2026-12-10", 96, 960), ("2026-12-11", 96, 960)],
        ),
        (
            "Asia/Kathmandu",
            "2026-12-09T18:15:00Z",
            "2026-12-11T18:15:00Z",
            [("2026-12-10", 96, 960), ("2026-12-11", 96, 960)],
        ),
        (
            "Europe/Berlin",
            "2026-03-27T23:00:00Z",
            "2026-03-29T22:00:00Z",
            [("2026-03-28", 96, 960), ("2026-03-29", 92, 920)],
        ),
        (
            "Europe/Berlin",
            "2026-10-23T22:00:00Z",
            "2026-10-25T23:00:00Z",
            [("2026-10-24", 96, 960), ("2026-10-25", 100, 1000)],
        ),
        (
            "Australia/Lord_Howe",
            "2026-10-02T13:30:00Z",
            "2026-10-04T13:00:00Z",
            [("2026-10-03", 96, 960), ("2026-10-04", 94, 940)],
        ),
    ];
    with_database(async |pool| {
        for (zone, from, to, days) in cases {
            let storage = Storage::new(pool.clone(), zone).await;
            // Includes the reading at the last midnight.
            let samples = quarter_hourly(at(from), at(to) + minutes(1));
            storage.store(&samples).await;
            storage.roll_up().await;
            for (day, samples, energy) in days {
                let expected = Bucket::plain(samples, energy);
                assert_eq!(storage.day(day).await, expected, "{zone} {day}");
            }
            // The third day has only the reading at its start.
            assert_eq!(count(&pool, "rollup_1d", storage.site).await, 3, "{zone}");
            let from_counters: Vec<i32> = sqlx::query_scalar(
                "SELECT b.pv_total_wh - a.pv_total_wh FROM rollup_1d d
                 JOIN samples_1m a ON a.site_id = d.site_id AND a.ts = d.day_start
                 JOIN samples_1m b ON b.site_id = d.site_id AND b.ts = d.day_end
                 WHERE d.site_id = $1 ORDER BY d.day",
            )
            .bind(storage.site.0)
            .fetch_all(&pool)
            .await
            .unwrap();
            assert_eq!(from_counters, days.map(|(_, _, energy)| energy as i32));
        }
    })
    .await;
}

#[tokio::test]
async fn calculating_again_changes_nothing() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let from = at("2026-12-10T10:00:00Z");
        storage
            .store(&quarter_hourly(from, from + minutes(300)))
            .await;
        // 20 quarters, 5 hours and one day. The first reading also marks the quarter that it
        // closes, and with it another hour.
        assert_eq!(storage.roll_up().await, 28);
        assert_eq!(storage.roll_up().await, 0);
        let contents = async || -> Vec<String> {
            sqlx::query_scalar(
                "SELECT r::text FROM rollup_15m r UNION ALL SELECT r::text FROM rollup_1h r
                 UNION ALL SELECT r::text FROM rollup_1d r ORDER BY 1",
            )
            .fetch_all(&storage.pool)
            .await
            .unwrap()
        };
        let before = contents().await;
        sqlx::query(
            "INSERT INTO rollup_dirty (tier, site_id, bucket_start)
             SELECT '15m', site_id, bucket_start FROM rollup_15m",
        )
        .execute(&storage.pool)
        .await
        .unwrap();
        assert_eq!(storage.roll_up().await, 26);
        assert_eq!(contents().await, before);
    })
    .await;
}

/// Two collectors store the readings of one site in a mixed order while rollups are running. If a
/// mark were lost, a bucket would keep an outdated amount.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_mark_is_lost_when_readings_arrive_during_a_rollup() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let start = at("2026-12-10T10:00:00Z");
        let store = async |parts: [i64; 2]| {
            for step in 0..60 {
                for part in parts {
                    // Goes through all minutes, but jumps back and forth between buckets.
                    let minute = (step * 23 % 60) * 4 + part;
                    storage
                        .store_counters(start + minutes(minute), 1000 + minute as u32 * 7)
                        .await;
                }
            }
        };
        let is_stored = Cell::new(false);
        let store_all = async {
            tokio::join!(store([0, 2]), store([3, 1]));
            is_stored.set(true);
        };
        // A run must not be given up halfway: its marks would stay locked for a moment, and the last
        // run would leave them out.
        let roll_up = async {
            while !is_stored.get() {
                storage.roll_up().await;
                tokio::task::yield_now().await;
            }
        };
        tokio::join!(store_all, roll_up);
        storage.roll_up().await;

        for quarter in 0..15 {
            let bucket = storage.quarter(start + minutes(quarter * 15)).await;
            assert_eq!(bucket, Bucket::plain(15, 15 * 7), "quarter {quarter}");
        }
        let last = storage.quarter(start + minutes(15 * 15)).await;
        assert_eq!(last, Bucket::plain(15, 14 * 7), "not closed yet");
        assert_eq!(storage.day("2026-12-10").await, Bucket::plain(240, 239 * 7));
    })
    .await;
}

/// The mark of a transaction that has not been committed must survive a rollup that runs now.
#[tokio::test]
async fn a_rollup_leaves_marks_it_cannot_see_yet() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let start = at("2026-12-10T10:00:00Z");
        storage.store_counters(start + minutes(1), 100).await;

        let mut uncommitted = storage.pool.begin().await.unwrap();
        sqlx::query(
            "INSERT INTO samples_1m (site_id, ts, pv_total_wh) VALUES ($1, '2026-12-10 10:02Z', 130)",
        )
        .bind(storage.site.0)
        .execute(&mut *uncommitted)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO rollup_dirty (tier, site_id, bucket_start)
             VALUES ('15m', $1, '2026-12-10 10:00Z')
             ON CONFLICT (tier, site_id, bucket_start) DO UPDATE SET marked_at = now()",
        )
        .bind(storage.site.0)
        .execute(&mut *uncommitted)
        .await
        .unwrap();
        assert_eq!(storage.roll_up().await, 0, "the mark is locked");
        uncommitted.commit().await.unwrap();
        storage.roll_up().await;
        assert_eq!(storage.quarter(start).await, Bucket::plain(2, 30));
    })
    .await;
}

/// Two transactions that store neighbouring readings at the same time could not see each other,
/// and the bucket of the later reading would not be marked. So one has to wait for the other.
#[tokio::test]
async fn neighbouring_readings_are_stored_one_after_the_other() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let start = at("2026-12-10T10:00:00Z");
        let mut other = storage.pool.begin().await.unwrap();
        for statement in [
            "SELECT FROM sites WHERE id = $1 FOR NO KEY UPDATE",
            "INSERT INTO samples_1m (site_id, ts, pv_total_wh) VALUES ($1, '2026-12-10 10:16Z', 130)",
        ] {
            sqlx::query(statement)
                .bind(storage.site.0)
                .execute(&mut *other)
                .await
                .unwrap();
        }

        let store = storage.store_counters(start + minutes(14), 100);
        tokio::pin!(store);
        assert!(timeout(Duration::from_millis(300), &mut store).await.is_err());
        other.commit().await.unwrap();
        store.await;
        storage.roll_up().await;
        assert_eq!(
            storage.quarter(start + minutes(15)).await,
            Some(Bucket {
                gap_from: Some(start + minutes(14)),
                ..Bucket::plain(1, 30).unwrap()
            })
        );
    })
    .await;
}
