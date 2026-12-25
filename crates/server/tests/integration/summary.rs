//! What is said about a period as a whole.

use jiff::Timestamp;
use nichikon_protocol::{
    Sample,
    properties::{
        BATTERY_CHARGED_AC, BATTERY_DISCHARGED_AC, PCS, PCS_ENERGY_IN, PCS_ENERGY_OUT,
        PCS_GRID_ENERGY, SOLAR_GENERATED,
    },
};
use nichikon_server::{Retention, partitions};
use serde_json::{Value, json};

use crate::{
    common::{Storage, Values, at, minutes},
    data::{ask, with_home},
};

/// Midnight in Tokyo, at which 24 December begins.
const START: &str = "2026-12-23T15:00:00Z";
const DAY: &str = "summary?from=2026-12-24&to=2026-12-25";

fn every_minute(from: i64, to: i64, values: impl Fn(i64) -> Values) -> Vec<Sample> {
    (from..to)
        .map(|minute| values(minute).at(at(START) + minutes(minute)))
        .collect()
}

fn without_counters(sample: &mut Sample) {
    for values in sample.raw.values_mut() {
        values.retain(|epc, _| {
            ![
                SOLAR_GENERATED,
                BATTERY_CHARGED_AC,
                BATTERY_DISCHARGED_AC,
                PCS_GRID_ENERGY,
                PCS_ENERGY_IN,
                PCS_ENERGY_OUT,
            ]
            .contains(epc)
        });
    }
}

#[tokio::test]
async fn a_day_that_is_over_is_known_in_full() {
    with_home(
        "2026-12-26T03:00:00Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            // Twice as much is bought as counted by the others.
            let counters = |minute: i64| Values {
                bought: (2000 + 2 * minute) as u32,
                ..Values::counters((1000 + minute) as u32)
            };
            // The day before and the day after have more extreme values.
            let extreme = |minute: i64| Values {
                pv_power: 9000,
                house_power: 9000,
                soc: Some(if minute % 2 == 0 { 0 } else { 100 }),
                dischargeable: Some(0),
                discharge_capacity: Some(20_000),
                ..counters(minute)
            };
            let usual = |minute: i64| Values {
                pv_power: if minute == 700 { 3000 } else { 10 },
                house_power: if minute == 1200 { 4000 } else { 200 },
                soc: Some(if minute < 60 { 20 } else { 80 }),
                dischargeable: Some(if (100..130).contains(&minute) { 0 } else { 1 }),
                discharge_capacity: Some(if minute == 5 { 10_001 } else { 10_000 }),
                health: Some(97),
                ..counters(minute)
            };
            storage.store(&every_minute(-5, 0, extreme)).await;
            storage.store(&every_minute(0, 1440, usual)).await;
            storage.store(&every_minute(1440, 1445, extreme)).await;
            storage.roll_up().await;
            let summary = ask(server, home.site, cookie, DAY).await;
            assert_eq!(
                summary,
                json!({
                    "energy": {
                        "start": START, "end": "2026-12-24T15:00:00Z", "pv_wh": 1440,
                        "house_wh": 1440, "bought_wh": 2880, "sold_wh": 1440,
                        "charged_wh": 1440, "discharged_wh": 1440, "soc_last": null,
                        "has_data": true, "samples": 1440, "restrained": 0, "faulty": 0,
                        "fault_code": null, "gap_from": null,
                        "energy_until": "2026-12-24T15:00:00Z", "resets": 0, "implausible": 0,
                        "device_replaced": false, "discharge_capacity_wh": 10_001,
                        "islanded": 0, "health_last": 97
                    },
                    "energy_counted_later": false,
                    "expected_samples": 1440,
                    "is_partial": false, "soc_min": 20, "soc_max": 80, "empty_minutes": 30,
                    "pv_power_max": {"power_w": 3000, "at": "2026-12-24T02:40:00Z", "step_s": 60},
                    "house_power_max": {"power_w": 4000, "at": "2026-12-24T11:00:00Z", "step_s": 60},
                    "efficiency_percent": null, "no_efficiency": "too_little_charged"
                })
            );
        },
    )
    .await;
}

/// The present is 4:00:30 in Tokyo.
#[tokio::test]
async fn a_day_that_is_not_over_is_compared_with_the_time_so_far() {
    with_home(
        "2026-12-23T19:00:30Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let values = |minute: i64| Values::counters(1000 + minute as u32);
            // 228 of 240 minutes are just enough.
            storage.store(&every_minute(0, 227, values)).await;
            storage.roll_up().await;
            let summary = ask(server, home.site, cookie, DAY).await;
            assert_eq!(summary["expected_samples"], json!(240));
            assert_eq!(summary["is_partial"], json!(true));
            assert_eq!(
                summary["energy"]["energy_until"],
                json!("2026-12-23T18:46:00Z")
            );
            assert_eq!(summary["energy"]["pv_wh"], json!(226));

            storage.store(&every_minute(239, 240, values)).await;
            storage.roll_up().await;
            let summary = ask(server, home.site, cookie, DAY).await;
            assert_eq!(summary["is_partial"], json!(false));
            assert_eq!(
                summary["energy"]["energy_until"],
                json!("2026-12-23T18:59:00Z")
            );
            assert_eq!(summary["energy"]["pv_wh"], json!(239));

            let tomorrow = "summary?from=2026-12-25&to=2026-12-26";
            let tomorrow = ask(server, home.site, cookie, tomorrow).await;
            assert_eq!(tomorrow["expected_samples"], json!(0));
            assert_eq!(tomorrow["is_partial"], json!(false));
            assert_eq!(tomorrow["energy"]["energy_until"], Value::Null);
        },
    )
    .await;
}

#[tokio::test]
async fn it_says_up_to_when_the_energy_is_known() {
    with_home(
        "2026-12-28T03:00:00Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let ends = async |from: &str, to: &str| {
                let question = format!("summary?from={from}&to={to}");
                let summary = ask(server, home.site, cookie, &question).await;
                (
                    summary["energy"]["gap_from"].clone(),
                    summary["energy"]["energy_until"].clone(),
                )
            };
            let day = async || ends("2026-12-24", "2026-12-25").await;
            let start = at(START);
            let end = start + minutes(1440);
            storage.store_counters(start - minutes(10), 1000).await;
            storage.store_counters(start + minutes(5), 1010).await;
            storage.store_counters(end - minutes(20), 1020).await;
            storage.roll_up().await;
            // The device has not been heard of since.
            let gap = json!((start - minutes(10)).to_string());
            let last = json!((end - minutes(20)).to_string());
            assert_eq!(day().await, (gap.clone(), last.clone()));
            assert_eq!(
                ends("2026-12-25", "2026-12-26").await,
                (Value::Null, Value::Null)
            );

            // Newer readings that the rollups do not have yet, so their energy is not in the answer.
            storage.store_counters(end - minutes(10), 1020).await;
            storage.store_counters(end + minutes(30), 1020).await;
            assert_eq!(day().await, (gap.clone(), last.clone()));
            let last = json!((end - minutes(10)).to_string());
            // It is back within the first hour of the next day, and stays for the next one.
            storage.store_counters(end + minutes(70), 1020).await;
            storage.roll_up().await;
            assert_eq!(day().await, (gap.clone(), last.clone()));
            // The reading at the end has arrived late.
            storage.store_counters(end, 1020).await;
            storage.roll_up().await;
            assert_eq!(day().await, (gap, json!(end.to_string())));
        },
    )
    .await;
}

#[tokio::test]
async fn a_day_within_a_gap_is_known_from_the_next_reading_on() {
    with_home(
        "2026-12-28T03:00:00Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let ends = async |from: &str, to: &str| {
                let question = format!("summary?from={from}&to={to}");
                let summary = ask(server, home.site, cookie, &question).await;
                (
                    summary["energy"]["gap_from"].clone(),
                    summary["energy"]["energy_until"].clone(),
                )
            };
            let end = at(START) + minutes(1440);
            storage.store_counters(end - minutes(30), 1000).await;
            storage.store_counters(end - minutes(20), 1020).await;
            // It is back two days later.
            storage.store_counters(end + minutes(2 * 1440), 1030).await;
            storage.roll_up().await;
            let last = json!((end - minutes(20)).to_string());
            assert_eq!(
                ends("2026-12-24", "2026-12-25").await,
                (Value::Null, last.clone())
            );
            assert_eq!(
                ends("2026-12-25", "2026-12-26").await,
                (Value::Null, Value::Null)
            );
            // All of this day is a gap, but its end is known.
            let from_gap = ends("2026-12-26", "2026-12-27").await;
            assert_eq!(from_gap, (last, json!("2026-12-26T15:00:00Z")));
            for (from, to, is_later) in [
                ("2026-12-24", "2026-12-25", true),
                ("2026-12-25", "2026-12-26", true),
                ("2026-12-26", "2026-12-27", false),
                ("2026-12-24", "2026-12-28", false),
            ] {
                let question = format!("summary?from={from}&to={to}");
                let summary = ask(server, home.site, cookie, &question).await;
                assert_eq!(summary["energy_counted_later"], json!(is_later), "{from}");
            }
        },
    )
    .await;
}

/// Readings without counters go on. They do not tell anything about the energy.
#[tokio::test]
async fn energy_is_not_known_while_the_counters_are_missing() {
    with_home(
        "2026-12-24T19:00:30Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let ends = async |from: &str, to: &str| {
                let question = format!("summary?from={from}&to={to}");
                let summary = ask(server, home.site, cookie, &question).await;
                let energy = &summary["energy"];
                assert_eq!(energy["samples"], summary["expected_samples"], "{from}");
                (
                    energy["gap_from"].clone(),
                    summary["energy"]["energy_until"].clone(),
                )
            };
            let start = at(START);
            let store = async |from: i64, to: i64, has_counters: bool| {
                let mut samples =
                    every_minute(from, to, |minute| Values::counters(1000 + minute as u32));
                if !has_counters {
                    samples.iter_mut().for_each(without_counters);
                }
                storage.store(&samples).await;
                storage.roll_up().await;
            };
            let text = |minute: i64| json!((start + minutes(minute)).to_string());
            let first = async || ends("2026-12-24", "2026-12-25").await;
            let second = async || ends("2026-12-25", "2026-12-26").await;

            // From 20 o'clock on, they are missing. At 4 o'clock of the next day, they still are.
            store(0, 1200, true).await;
            store(1200, 1680, false).await;
            assert_eq!(first().await, (Value::Null, text(1199)));
            assert_eq!(second().await, (Value::Null, Value::Null));
            // There are readings all the same.
            let hours = "energy?from=2026-12-25&to=2026-12-26&unit=hour";
            let hour = &ask(server, home.site, cookie, hours).await["items"][1];
            assert_eq!(hour["pv_wh"], Value::Null);
            assert_eq!(
                (&hour["samples"], &hour["has_data"]),
                (&json!(60), &json!(true))
            );
        },
    )
    .await;
}

/// As before, but the counters are back at 2 o'clock, and missing again from 3 o'clock on.
#[tokio::test]
async fn energy_is_known_up_to_the_last_counters() {
    with_home(
        "2026-12-24T19:00:30Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let start = at(START);
            let mut samples =
                every_minute(0, 1680, |minute| Values::counters(1000 + minute as u32));
            samples[1200..1560].iter_mut().for_each(without_counters);
            samples[1620..].iter_mut().for_each(without_counters);
            storage.store(&samples).await;
            storage.roll_up().await;
            let text = |minute: i64| json!((start + minutes(minute)).to_string());
            for (from, to, gap_from, until) in [
                ("2026-12-24", "2026-12-25", Value::Null, 1199),
                ("2026-12-25", "2026-12-26", text(1199), 1619),
                ("2026-12-24", "2026-12-26", Value::Null, 1619),
            ] {
                let question = format!("summary?from={from}&to={to}");
                let summary = ask(server, home.site, cookie, &question).await;
                assert_eq!(summary["energy"]["gap_from"], gap_from, "{from} {to}");
                assert_eq!(
                    summary["energy"]["energy_until"],
                    text(until),
                    "{from} {to}"
                );
            }
        },
    )
    .await;
}

/// The counters of the grid are missing from an hour before midnight on, the others are not. On the next
/// day, there are no counters at all, and on the day after, all of them are back. What is known least far
/// counts.
#[tokio::test]
async fn the_counter_that_is_missing_for_longest_counts() {
    with_home(
        "2026-12-30T03:00:00Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let end = at(START) + minutes(1440);
            // Another home has a longer gap.
            let other = Storage::new(server.pool.clone(), "Asia/Tokyo").await;
            other.store_counters(end - minutes(300), 1).await;
            other.store_counters(end + minutes(300), 2).await;
            other.roll_up().await;

            for minute in [-60, -30, 0, 720, 1470, 1500, 2880, 2910] {
                let values = Values::counters((2000 + minute) as u32);
                let mut sample = values.at(end + minutes(minute));
                match minute {
                    -30 | 0 => {
                        for values in sample.raw.values_mut() {
                            values.remove(&PCS_GRID_ENERGY);
                        }
                    }
                    720 => without_counters(&mut sample),
                    _ => {}
                }
                storage.store(&[sample]).await;
            }
            storage.roll_up().await;
            let summary = ask(server, home.site, cookie, DAY).await;
            assert_eq!(summary["energy"]["pv_wh"], json!(60));
            let until = end - minutes(60);
            assert_eq!(summary["energy"]["energy_until"], json!(until.to_string()));
            // Each day says so too, whether or not the answer has the one that knows it.
            for (to, count) in [("2026-12-25", 1), ("2026-12-28", 4)] {
                let question = format!("energy?from=2026-12-24&to={to}&unit=day");
                let energy = ask(server, home.site, cookie, &question).await;
                let items = energy["items"].as_array().unwrap();
                assert_eq!(items.len(), count);
                assert_eq!(items[0]["energy_until"], json!(until.to_string()), "{to}");
            }
            let hours = "energy?from=2026-12-24&to=2026-12-25&unit=hour";
            let hours = ask(server, home.site, cookie, hours).await;
            assert_eq!(hours["items"][23]["energy_until"], json!(until.to_string()));
        },
    )
    .await;
}

/// The counter of the grid is missing after 20:00 on the first day until 10:00 on the third one, and that
/// of the generation at 21:00 and 22:00 of the first day.
#[tokio::test]
async fn only_the_time_in_which_a_counter_gets_lost_ends_early() {
    with_home(
        "2026-12-30T03:00:00Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let time = |hour: i64| at(START) + minutes(60 * hour);
            for hour in 0..=72 {
                let mut values = Values::counters(2000 + hour as u32);
                if (21..23).contains(&hour) {
                    values.pv = None;
                }
                let mut sample = values.at(time(hour));
                if (21..58).contains(&hour) {
                    for values in sample.raw.values_mut() {
                        values.remove(&PCS_GRID_ENERGY);
                    }
                }
                storage.store(&[sample]).await;
            }
            storage.roll_up().await;
            let ends = async |from: &str, to: &str, unit: &str| -> Vec<Value> {
                let question = format!("energy?from={from}&to={to}&unit={unit}");
                let energy = ask(server, home.site, cookie, &question).await;
                let items = energy["items"].as_array().unwrap().iter();
                items.map(|item| item["energy_until"].clone()).collect()
            };
            let text = |hour: i64| json!(time(hour).to_string());
            assert_eq!(
                ends("2026-12-24", "2026-12-27", "day").await,
                [text(20), text(48), text(72)]
            );
            // The same if the answer does not have the day on which it is back.
            for (from, to, until) in [
                ("2026-12-24", "2026-12-25", 20),
                ("2026-12-25", "2026-12-26", 48),
                ("2026-12-26", "2026-12-27", 72),
            ] {
                assert_eq!(ends(from, to, "day").await, [text(until)], "{from}");
                let question = format!("summary?from={from}&to={to}");
                let summary = ask(server, home.site, cookie, &question).await;
                assert_eq!(summary["energy"]["energy_until"], text(until), "{from}");
            }
            // The generation is lost in the hour that begins at 20:00 as well.
            let hours: Vec<_> = (0..48)
                .map(|hour| text(if hour == 20 { 20 } else { hour + 1 }))
                .collect();
            assert_eq!(ends("2026-12-24", "2026-12-26", "hour").await, hours);
        },
    )
    .await;
}

/// The old device is last heard of at one time, and the new one first at another, both in minutes after
/// the start of 24 December.
#[tokio::test]
async fn what_a_replacement_has_lost_is_announced_where_the_new_device_begins() {
    for (until, from, new_hour) in [
        // Within an hour, within a day, and past the end of one.
        (600, 630, 10),
        (600, 930, 15),
        (1200, 2010, 33),
        // The only reading of an hour and of a day is the one at its end.
        (1200, 2880, 47),
    ] {
        with_home(
            "2026-12-30T03:00:00Z",
            "Asia/Tokyo",
            async |server, storage, cookie, home| {
                let time = |minute: i64| at(START) + minutes(minute);
                assert!(storage.bind(time(0), 1).await);
                storage.store_counters(time(until - 6), 5000).await;
                storage.store_counters(time(until), 5010).await;
                storage.rebind(time(from - 1), 2).await;
                storage.store_counters(time(from), 100).await;
                storage.store_counters(time(from + 6), 107).await;
                storage.roll_up().await;

                for (unit, first, last, expected) in [
                    ("hour", "2026-12-24", "2026-12-28", new_hour),
                    ("day", "2026-12-24", "2026-12-28", new_hour / 24),
                    ("month", "2026-12-01", "2027-01-01", 0),
                    ("year", "2026-01-01", "2027-01-01", 0),
                ] {
                    let question = format!("energy?from={first}&to={last}&unit={unit}");
                    let energy = ask(server, home.site, cookie, &question).await;
                    let items = energy["items"].as_array().unwrap().iter().enumerate();
                    let marked: Vec<_> = items
                        .filter(|(_, item)| item["device_replaced"] == json!(true))
                        .map(|(index, _)| index)
                        .collect();
                    assert_eq!(marked, [expected], "{unit} {from}");
                }
                let summary = "summary?from=2026-12-24&to=2026-12-28";
                let summary = ask(server, home.site, cookie, summary).await;
                assert_eq!(summary["energy"]["device_replaced"], json!(true), "{from}");
                assert_eq!(summary["energy"]["pv_wh"], json!(17), "{from}");

                // The mark alone is nothing that is known about a day, and no later day has its energy.
                let second = "summary?from=2026-12-25&to=2026-12-26";
                let second = ask(server, home.site, cookie, second).await;
                let has_readings = from == 2010;
                assert_eq!(second["energy"]["has_data"], json!(has_readings), "{from}");
                assert_eq!(second["energy_counted_later"], json!(false), "{from}");
            },
        )
        .await;
    }
}

/// Such a home has everything but the generation.
#[tokio::test]
async fn a_home_without_solar_panels_has_energy() {
    with_home(
        "2026-12-26T03:00:00Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let samples = every_minute(0, 1441, |minute| Values {
                pv: None,
                ..Values::counters(1000 + minute as u32)
            });
            storage.store(&samples).await;
            storage.roll_up().await;
            let summary = ask(server, home.site, cookie, DAY).await;
            assert_eq!(summary["energy"]["pv_wh"], Value::Null);
            assert_eq!(summary["energy"]["bought_wh"], json!(1440));
            assert_eq!(
                summary["energy"]["energy_until"],
                json!("2026-12-24T15:00:00Z")
            );

            // On the day after, only what flows through the PCS is known, which is not in the answer.
            let mut samples =
                every_minute(1441, 1500, |minute| Values::counters(1000 + minute as u32));
            for sample in &mut samples {
                let pcs = sample.raw.values().find_map(|values| {
                    let of_pcs =
                        [PCS_ENERGY_IN, PCS_ENERGY_OUT].map(|epc| values.get(&epc).cloned());
                    of_pcs.iter().all(Option::is_some).then_some(of_pcs)
                });
                let [pcs_in, pcs_out] = pcs.unwrap();
                without_counters(sample);
                let values = sample.raw.get_mut(&PCS.instance(1)).unwrap();
                values.insert(PCS_ENERGY_IN, pcs_in.unwrap());
                values.insert(PCS_ENERGY_OUT, pcs_out.unwrap());
            }
            storage.store(&samples).await;
            storage.roll_up().await;
            let next = ask(
                server,
                home.site,
                cookie,
                "summary?from=2026-12-25&to=2026-12-26",
            )
            .await;
            assert_eq!(next["energy"]["bought_wh"], Value::Null);
            assert_eq!(next["energy"]["energy_until"], Value::Null);
        },
    )
    .await;
}

/// The site begins at 20:30. Its first day, month and year are complete all the same, and stay so when
/// the minutes are gone.
#[tokio::test]
async fn nothing_is_missing_before_the_first_reading_of_a_site() {
    with_home(
        "2027-12-26T03:00:00Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let values = |minute: i64| Values::counters((1000 + minute) as u32);
            // Another site has been there for longer.
            let other = Storage::new(server.pool.clone(), "Asia/Tokyo").await;
            other.store(&every_minute(-100, -90, values)).await;
            other.roll_up().await;
            storage.store(&every_minute(1230, 1440, values)).await;
            storage.roll_up().await;
            let check = async || {
                for (from, to, expected, is_partial) in [
                    ("2026-12-23", "2026-12-24", 0, false),
                    ("2026-12-24", "2026-12-25", 210, false),
                    ("2026-12-01", "2026-12-25", 210, false),
                    ("2026-01-01", "2026-12-25", 210, false),
                    ("2026-12-24", "2026-12-26", 210 + 1440, true),
                    ("2026-12-25", "2026-12-26", 1440, true),
                ] {
                    let question = format!("summary?from={from}&to={to}");
                    let summary = ask(server, home.site, cookie, &question).await;
                    assert_eq!(summary["expected_samples"], json!(expected), "{from} {to}");
                    assert_eq!(summary["is_partial"], json!(is_partial), "{from} {to}");
                }
            };
            check().await;
            let retention = Retention {
                samples_1m_days: 90,
                samples_raw_days: 30,
                rollup_15m_days: 90,
            };
            let now = at("2027-12-26T03:00:00Z");
            let dropped = partitions::drop_expired(&server.pool, now, retention).await;
            assert!(!dropped.unwrap().is_empty());
            check().await;
        },
    )
    .await;
}

/// The highest power is the same whatever is left, only its time becomes less exact.
#[tokio::test]
async fn the_time_of_the_highest_power_is_as_exact_as_what_is_left() {
    with_home(
        "2026-12-24T03:00:00Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let start = at("2026-03-09T15:00:00Z");
            let samples: Vec<_> = [
                (100, 500, 100),
                (141, 900, 100),
                (142, 700, 800),
                // As high as before, in the same hour, in another quarter and in another hour.
                (143, 900, 800),
                (170, 900, 800),
                (300, 900, 800),
            ]
            .map(|(minute, pv_power, house_power)| {
                let values = Values {
                    pv_power,
                    house_power,
                    ..Values::default()
                };
                values.at(start + minutes(minute))
            })
            .into();
            storage.store(&samples).await;
            let as_high = |ts| {
                let values = Values {
                    pv_power: 900,
                    house_power: 800,
                    ..Values::default()
                };
                [values.at(ts)]
            };
            // As high again, but at a time of which every minute is left at the end.
            storage.store(&as_high(at("2026-12-20T03:00:00Z"))).await;
            storage.roll_up().await;
            // As high at another home, in the same hour, but earlier.
            let other = Storage::new(server.pool.clone(), "Asia/Tokyo").await;
            other.store(&as_high(start + minutes(121))).await;
            other.roll_up().await;
            let peaks = async || {
                let question = "summary?from=2026-03-01&to=2027-01-01";
                let summary = ask(server, home.site, cookie, question).await;
                (
                    summary["pv_power_max"].clone(),
                    summary["house_power_max"].clone(),
                )
            };
            let expected = |pv: i64, house: i64, step_s: i64| {
                let peak = |power_w: i64, minute| {
                    let at = (start + minutes(minute)).to_string();
                    json!({"power_w": power_w, "at": at, "step_s": step_s})
                };
                (peak(900, pv), peak(800, house))
            };
            assert_eq!(peaks().await, expected(141, 142, 60));
            for (retention_15m, minute, step_s) in [(1000, 135, 900), (90, 120, 3600)] {
                let retention = Retention {
                    samples_1m_days: 90,
                    samples_raw_days: 30,
                    rollup_15m_days: retention_15m,
                };
                let now = at("2026-12-24T03:00:00Z");
                partitions::drop_expired(&server.pool, now, retention)
                    .await
                    .unwrap();
                assert_eq!(peaks().await, expected(minute, minute, step_s));
            }
        },
    )
    .await;
}

/// It counts how high the power was within the minutes, not only at their start. In a minute without
/// that, the reading at its start is all there is.
#[tokio::test]
async fn the_highest_power_can_be_between_two_full_minutes() {
    with_home(
        "2026-12-24T03:00:30Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let values = |minute: i64| Values {
                pv_power: if minute == 95 { 1500 } else { 1000 },
                house_power: if minute == 40 { 2500 } else { 300 },
                ..Values::default()
            };
            storage.store(&every_minute(0, 120, values)).await;
            storage.roll_up().await;
            let peaks = async || {
                storage.roll_up().await;
                let summary = ask(server, home.site, cookie, DAY).await;
                ["pv_power_max", "house_power_max"].map(|name| summary[name].clone())
            };
            let peak = |power_w: i32, minute| {
                let at = at(START) + minutes(minute);
                json!({"power_w": power_w, "at": at.to_string(), "step_s": 60})
            };
            assert_eq!(peaks().await, [peak(1500, 95), peak(2500, 40)]);
            let within = |minute| at(START) + minutes(minute);
            let house = [None, None, None, Some([800, 290, 2400])];
            storage.add_powers(within(30), house).await;
            assert_eq!(peaks().await, [peak(1500, 95), peak(2500, 40)]);
            let both = [None, Some([1000, 990, 1700]), None, Some([800, 290, 2600])];
            storage.add_powers(within(50), both).await;
            assert_eq!(peaks().await, [peak(1700, 50), peak(2600, 50)]);
        },
    )
    .await;
}

/// Stores a reading every six hours. In each, 1,000 Wh are charged and 900 Wh discharged. A full
/// battery has 1,000 Wh.
async fn store_cycles(storage: &Storage, from: Timestamp, socs: &[u8], first: u32) {
    for (n, soc) in (0..).zip(socs) {
        let values = Values {
            soc: Some(*soc),
            charged: first + 1000 * n,
            discharged: (first + 1000 * n) / 10 * 9,
            discharge_capacity: Some(1000),
            ..Values::counters(1000)
        };
        let ts = from + minutes(360 * i64::from(n));
        storage.store(&[values.at(ts)]).await;
    }
    storage.roll_up().await;
}

#[tokio::test]
async fn the_efficiency_begins_with_the_last_charge_before_the_period() {
    with_home(
        "2026-12-28T03:00:00Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let efficiency = async |from: &str, to: &str| {
                let question = format!("summary?from={from}&to={to}");
                let summary = ask(server, home.site, cookie, &question).await;
                json!([summary["efficiency_percent"], summary["no_efficiency"]])
            };
            // Readings at 3, 9, 15 and 21 o'clock.
            let first = at(START) + minutes(180);
            store_cycles(
                &storage,
                first,
                &[10, 90, 30, 40, 60, 20, 50, 70, 80, 0],
                5000,
            )
            .await;
            // Four times and three times the capacity.
            let too_little = json!([null, "too_little_charged"]);
            assert_eq!(efficiency("2026-12-24", "2026-12-25").await, too_little);
            assert_eq!(efficiency("2026-12-25", "2026-12-26").await, too_little);
            // Without anything before, it begins with the first reading: 7 × 900 + 600 of 7 × 1000.
            assert_eq!(
                efficiency("2026-12-24", "2026-12-26").await,
                json!([98.6, null])
            );
            // From 21 o'clock with 40 % on: 6 × 900 - 400 of 6 × 1000.
            assert_eq!(
                efficiency("2026-12-25", "2026-12-28").await,
                json!([83.3, null])
            );
        },
    )
    .await;
}

/// What is charged in the first hour is not known to belong to the charge at its end.
#[tokio::test]
async fn the_efficiency_of_a_new_site_begins_after_its_first_hour() {
    with_home(
        "2026-12-28T03:00:00Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let first = at(START) + minutes(185);
            // Another 7,000 Wh are charged, and nothing comes out.
            storage
                .store(&[Values {
                    soc: Some(50),
                    ..Values::counters(1000)
                }
                .at(first)])
                .await;
            let charged = Values {
                soc: Some(50),
                charged: 8000,
                discharge_capacity: Some(1000),
                ..Values::counters(1000)
            };
            storage.store(&[charged.at(first + minutes(50))]).await;
            storage.roll_up().await;
            let summary = ask(server, home.site, cookie, DAY).await;
            assert_eq!(summary["energy"]["charged_wh"], json!(7000));
            assert_eq!(summary["efficiency_percent"], Value::Null);
            assert_eq!(summary["no_efficiency"], json!("unknown"));
            store_cycles(&storage, first + minutes(360), &[50; 2], 9000).await;
            let summary = ask(server, home.site, cookie, DAY).await;
            assert_eq!(summary["energy"]["charged_wh"], json!(9000));
            assert_eq!(summary["efficiency_percent"], Value::Null);
        },
    )
    .await;
}

#[tokio::test]
async fn there_is_no_efficiency_if_the_counters_cannot_be_compared() {
    with_home(
        "2027-01-08T03:00:00Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let start = at(START);
            // Another home, whose battery is full at the start of each block and empty at the end, and
            // whose device is replaced in the first one.
            let other = Storage::new(server.pool.clone(), "Asia/Tokyo").await;
            assert!(other.bind(start, 11).await);
            for block in 0..7 {
                for (minute, soc) in [(30, 100), (2 * 1440 - 30, 0)] {
                    let values = Values {
                        soc: Some(soc),
                        ..Values::counters(1000)
                    };
                    let ts = start + minutes(block * 2 * 1440 + minute);
                    other.store(&[values.at(ts)]).await;
                }
                if block == 0 {
                    other.rebind(start + minutes(2 * 1440 - 10), 12).await;
                }
            }

            // Two days each, from 1 o'clock on.
            assert!(storage.bind(start, 1).await);
            for (block, first) in (0..).zip([
                5000, // Reset.
                500, 8500, // Impossible.
                50_000_000, 50_008_000, // Another device.
                90_000, 98_000,
            ]) {
                let from = start + minutes(block * 2 * 1440 + 60);
                if block == 5 {
                    storage.rebind(from, 2).await;
                }
                store_cycles(&storage, from, &[50; 8], first).await;
            }
            other.roll_up().await;

            for (from, to, expected) in [
                ("2026-12-24", "2026-12-26", json!(90.0)),
                ("2026-12-26", "2026-12-28", Value::Null),
                ("2026-12-28", "2026-12-30", json!(90.0)),
                ("2026-12-30", "2027-01-01", Value::Null),
                // The device was replaced after the last reading of this block, or in the next one.
                ("2027-01-01", "2027-01-03", Value::Null),
                ("2027-01-03", "2027-01-05", Value::Null),
                ("2027-01-05", "2027-01-07", json!(90.0)),
                ("2026-12-24", "2027-01-07", Value::Null),
            ] {
                let question = format!("summary?from={from}&to={to}");
                let summary = ask(server, home.site, cookie, &question).await;
                assert_eq!(summary["efficiency_percent"], expected, "{from}");
                let reason = expected.is_null().then_some("disturbed");
                assert_eq!(summary["no_efficiency"], json!(reason), "{from}");
            }
        },
    )
    .await;
}

/// The same total is given for a year in one piece as in months.
#[tokio::test]
async fn long_periods_add_up() {
    with_home(
        "2026-12-24T03:00:00Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let days = ["2026-01-05", "2026-01-31", "2026-02-01", "2026-11-30"];
            let socs = [30, 20, 60, 50];
            for ((n, day), capacity) in (1..).zip(days).zip([11_900, 12_000, 11_800, 11_700]) {
                let values = Values {
                    soc: Some(socs[n as usize - 1]),
                    dischargeable: Some(if n == 4 { 1 } else { 0 }),
                    discharge_capacity: Some(capacity),
                    ..Values::counters(1000 * n)
                };
                let ts = at(&format!("{day}T10:00:00Z"));
                storage.store(&[values.at(ts)]).await;
            }
            storage.roll_up().await;
            let year = "energy?from=2026-01-01&to=2027-01-01&unit=year";
            let year = ask(server, home.site, cookie, year).await;
            let summary = "summary?from=2026-01-01&to=2027-01-01";
            let summary = ask(server, home.site, cookie, summary).await;
            assert_eq!(summary["energy"], year["items"][0]);
            assert_eq!(summary["energy"]["pv_wh"], json!(3000));
            assert_eq!(summary["energy"]["samples"], json!(4));
            assert_eq!(
                (&summary["soc_min"], &summary["soc_max"]),
                (&json!(20), &json!(60))
            );
            assert_eq!(summary["empty_minutes"], json!(3));
            assert_eq!(summary["energy"]["discharge_capacity_wh"], json!(12_000));
            let capacities = async |question: &str| -> Vec<Value> {
                let energy = ask(server, home.site, cookie, question).await;
                let items = energy["items"].as_array().unwrap().iter();
                let known = items.map(|item| item["discharge_capacity_wh"].clone());
                known.filter(|capacity| !capacity.is_null()).collect()
            };
            // The highest one of each time.
            let months = "energy?from=2026-01-01&to=2027-01-01&unit=month";
            assert_eq!(capacities(months).await, [12_000, 11_800, 11_700]);
            let days = "energy?from=2026-01-01&to=2026-02-01&unit=day";
            assert_eq!(capacities(days).await, [11_900, 12_000]);
            let hours = "energy?from=2026-01-05&to=2026-01-06&unit=hour";
            assert_eq!(capacities(hours).await, [11_900]);
        },
    )
    .await;
}
