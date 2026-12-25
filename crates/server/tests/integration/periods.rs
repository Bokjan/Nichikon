//! Times of restraint, faults, supply without the grid, modes and missing readings.

use jiff::Timestamp;
use nichikon_protocol::Sample;
use nichikon_server::{Retention, SiteId, partitions};
use serde_json::{Value, json};

use crate::{
    browser::{get, site_path},
    common::{TestServer, Values, at, minutes},
    data::{ask, with_home},
};

const RESTRAINED: u8 = 0x41;
const FREE: u8 = 0x44;

/// A period as a short text, with minutes from `start`.
fn text(period: &Value, start: Timestamp) -> String {
    let minute = |name: &str| {
        let ts = at(period[name].as_str().unwrap());
        ts.duration_since(start).as_secs() as f64 / 60.0
    };
    let mut text = format!(
        "{} {}-{}",
        period["kind"].as_str().unwrap(),
        minute("start"),
        minute("end")
    );
    for detail in ["mode", "code"] {
        if !period[detail].is_null() {
            text += &format!(" {}", period[detail].to_string().trim_matches('"'));
        }
    }
    text
}

async fn periods(
    server: &TestServer,
    site: SiteId,
    cookie: &str,
    (from, to): (&str, &str),
    start: Timestamp,
) -> Vec<String> {
    let question = format!("periods?from={from}&to={to}");
    let answer = ask(server, site, cookie, &question).await;
    assert_eq!(answer["truncated"], json!([]));
    let periods = answer["periods"].as_array().unwrap().iter();
    periods.map(|period| text(period, start)).collect()
}

/// The present is 12:00:30 in Tokyo.
#[tokio::test]
async fn a_day_has_its_periods_to_the_minute() {
    with_home(
        "2026-12-24T03:00:30Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let start = at("2026-12-23T15:00:00Z");
            let sample = |minute: i64| -> Sample {
                let values = Values {
                    mode: Some(match minute {
                        ..100 => 2,
                        100..160 => 3,
                        _ => 1,
                    }),
                    restraint: Some(match minute {
                        // For different reasons.
                        200 => 0x42,
                        -5..5 | 201..230 => RESTRAINED,
                        _ => FREE,
                    }),
                    fault: Some((300..310).contains(&minute)),
                    fault_code: Some(if minute == 305 { 77 } else { 0 }),
                    grid_connection: match minute {
                        // Read, but without this property.
                        ..0 | 330 => None,
                        // Both ways of being connected.
                        0..10 => Some(2),
                        320..340 => Some(1),
                        _ => Some(0),
                    },
                    ..Values::default()
                };
                values.at(start + minutes(minute))
            };
            // Three minutes are missing at 50, and four at 60.
            let measured = (-10..50).chain(53..60).chain(64..400).chain(720..721);
            storage
                .store(&measured.map(sample).collect::<Vec<_>>())
                .await;
            storage.roll_up().await;
            let today = ("2026-12-24", "2026-12-25");
            assert_eq!(
                periods(server, home.site, cookie, today, start).await,
                [
                    "restraint 0-5",
                    "mode 0-60 green",
                    "missing 60-64",
                    "mode 64-100 green",
                    "mode 100-160 manual_charging",
                    "mode 160-400 selling",
                    "restraint 200-230",
                    "fault 300-310 77",
                    "islanded 320-340",
                    "missing 400-720",
                ]
            );
            // Nothing is missing before the first reading of all.
            let yesterday = ("2026-12-22", "2026-12-24");
            assert_eq!(
                periods(server, home.site, cookie, yesterday, start).await,
                ["mode -10-0 green", "restraint -5-0"]
            );
            let both = ("2026-12-23", "2026-12-25");
            let both = periods(server, home.site, cookie, both, start).await;
            assert_eq!(both[..2], ["mode -10-60 green", "restraint -5-5"]);
            let tomorrow = ("2026-12-25", "2026-12-26");
            assert_eq!(
                periods(server, home.site, cookie, tomorrow, start).await,
                [""; 0]
            );
        },
    )
    .await;
}

#[tokio::test]
async fn readings_are_missing_up_to_the_present() {
    with_home(
        "2026-12-24T03:00:00Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let start = at("2026-12-23T15:00:00Z");
            storage
                .store_counters(start - minutes(2 * 1440 + 1), 1)
                .await;
            storage.roll_up().await;
            for (from, to, expected) in [
                ("2026-12-20", "2026-12-21", &[][..]),
                ("2026-12-21", "2026-12-22", &[]),
                ("2026-12-22", "2026-12-23", &["missing -2880--1440"]),
                ("2026-12-22", "2026-12-25", &["missing -2880-720"]),
                ("2026-12-24", "2026-12-25", &["missing 0-720"]),
                ("2026-12-01", "2027-02-01", &["missing -2880-720"]),
                ("2020-01-01", "2027-02-01", &["missing -2880-720"]),
            ] {
                let found = periods(server, home.site, cookie, (from, to), start).await;
                assert_eq!(found, expected, "{from} {to}");
            }
        },
    )
    .await;
}

/// The same time in each tier, chosen by the length of the period and by what is left.
#[tokio::test]
async fn longer_and_older_periods_are_coarser() {
    with_home(
        "2026-12-24T03:00:00Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let start = at("2026-03-09T15:00:00Z");
            let sample = |minute: i64| {
                let values = Values {
                    // On the next day, it is another one again.
                    mode: Some(if (100..1440).contains(&minute) { 1 } else { 2 }),
                    restraint: Some(if minute == 200 { RESTRAINED } else { FREE }),
                    fault: Some((250..255).contains(&minute)),
                    fault_code: Some(if minute == 251 { 9 } else { 0 }),
                    grid_connection: Some(if minute == 280 { 1 } else { 0 }),
                    ..Values::default()
                };
                values.at(start + minutes(minute))
            };
            // Without 90 minutes, then without 20, and then without whole quarters and a whole hour.
            let measured = (0..305).chain(395..500).chain(520..750);
            // They end just after a boundary: otherwise, the bucket before has a row for the energy.
            let measured = measured.chain(781..900).chain(961..1500);
            storage
                .store(&measured.map(sample).collect::<Vec<_>>())
                .await;
            storage.roll_up().await;

            let by_minute = [
                "mode 0-100 green",
                "mode 100-305 selling",
                "restraint 200-201",
                "fault 250-255 9",
                "islanded 280-281",
                "missing 305-395",
                "mode 395-500 selling",
                "missing 500-520",
                "mode 520-750 selling",
                "missing 750-781",
                "mode 781-900 selling",
                "missing 900-961",
                "mode 961-1440 selling",
            ];
            // Five readings of the quarter from 300 on are there, as of those from 495 and 510 on,
            // but ten of the one from 390 on.
            let by_quarter = [
                "mode 0-90 green",
                "mode 90-315 selling",
                "restraint 195-210",
                "fault 240-255 9",
                "islanded 270-285",
                "missing 300-390",
                "mode 390-750 selling",
                "missing 495-525",
                "missing 750-780",
                "mode 780-900 selling",
                "missing 900-960",
                "mode 960-1440 selling",
            ];
            // Of the hour from 300 on, five minutes are there, and of the next one 25. Of the one from 720
            // on, it is just half of them.
            let by_hour = [
                "mode 0-60 green",
                "mode 60-900 selling",
                "restraint 180-240",
                "fault 240-300 9",
                "islanded 240-300",
                "missing 300-420",
                "missing 900-960",
                "mode 960-1440 selling",
            ];
            let day = ("2026-03-10", "2026-03-11");
            let month = ("2026-02-08", "2026-03-11");
            let longer = ("2026-02-07", "2026-03-11");
            let years = ("2023-03-11", "2026-03-11");
            let more_years = ("2023-03-10", "2026-03-11");
            let found = async |period| periods(server, home.site, cookie, period, start).await;
            assert_eq!(found(day).await, by_minute);
            assert_eq!(found(month).await, by_minute);
            assert_eq!(found(longer).await, by_quarter);
            assert_eq!(found(years).await, by_quarter);
            assert_eq!(found(more_years).await, by_hour);

            let mut retention = Retention {
                samples_1m_days: 90,
                samples_raw_days: 30,
                rollup_15m_days: 1000,
            };
            let now = at("2026-12-24T03:00:00Z");
            partitions::drop_expired(&server.pool, now, retention)
                .await
                .unwrap();
            assert_eq!(found(day).await, by_quarter);
            assert_eq!(found(years).await, by_quarter);
            retention.rollup_15m_days = 90;
            partitions::drop_expired(&server.pool, now, retention)
                .await
                .unwrap();
            for period in [day, month, years] {
                assert_eq!(found(period).await, by_hour);
            }
        },
    )
    .await;
}

/// The first hour of a new site is mostly without readings, but none are missing.
#[tokio::test]
async fn nothing_is_missing_before_a_site_begins() {
    with_home(
        "2026-12-24T03:20:00Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let start = at("2026-12-23T15:00:00Z");
            let samples = (700..740).map(|m| Values::default().at(start + minutes(m)));
            storage.store(&samples.collect::<Vec<_>>()).await;
            storage.roll_up().await;
            for from in ["2026-12-24", "2026-11-01", "2020-01-01"] {
                let found = periods(server, home.site, cookie, (from, "2026-12-25"), start).await;
                assert_eq!(found, [""; 0], "{from}");
            }
        },
    )
    .await;
}

/// The present hour and the present quarter are judged by the time that has passed.
#[tokio::test]
async fn a_step_that_is_not_over_is_not_missing() {
    with_home(
        "2026-12-24T03:05:10Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let start = at("2026-12-23T15:00:00Z");
            let samples = (0..725).map(|m| Values::default().at(start + minutes(m)));
            storage.store(&samples.collect::<Vec<_>>()).await;
            storage.roll_up().await;
            for from in ["2026-12-24", "2026-11-01", "2020-01-01"] {
                let found = periods(server, home.site, cookie, (from, "2026-12-25"), start).await;
                assert_eq!(found, [""; 0], "{from}");
            }
        },
    )
    .await;
}

/// Where the clocks change by half an hour, an hour has only 30 minutes. A few that are missing do not
/// matter, in this hour as in the others.
#[tokio::test]
async fn a_short_hour_is_not_missing() {
    with_home(
        "2026-04-07T03:00:00Z",
        "Australia/Lord_Howe",
        async |server, storage, cookie, home| {
            let start = at("2026-04-03T13:00:00Z");
            // The two days are half an hour longer than usual.
            let measured = (0..2 * 1440 + 30).filter(|minute| ![5, 6].contains(&(minute % 30)));
            let samples = measured.map(|m| Values::default().at(start + minutes(m)));
            storage.store(&samples.collect::<Vec<_>>()).await;
            storage.roll_up().await;
            for from in ["2026-04-04", "2026-01-01", "2020-01-01"] {
                let period = (from, "2026-04-06");
                let found = periods(server, home.site, cookie, period, start).await;
                assert_eq!(found, [""; 0], "{from}");
            }
        },
    )
    .await;
}

#[tokio::test]
async fn only_the_newest_of_very_many_periods_are_listed() {
    with_home(
        "2026-12-25T03:00:00Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let start = at("2026-12-23T15:00:00Z");
            let samples = (0..1004).map(|minute| {
                let values = Values {
                    restraint: Some(if minute % 2 == 0 { RESTRAINED } else { FREE }),
                    fault: Some(minute == 3),
                    ..Values::default()
                };
                values.at(start + minutes(minute))
            });
            storage.store(&samples.collect::<Vec<_>>()).await;
            storage.roll_up().await;
            let question = "periods?from=2026-12-24&to=2026-12-25";
            let answer = ask(server, home.site, cookie, question).await;
            assert_eq!(answer["truncated"], json!(["restraint"]));
            let periods = answer["periods"].as_array().unwrap();
            let texts: Vec<_> = periods.iter().map(|period| text(period, start)).collect();
            assert_eq!(texts.len(), 502);
            assert_eq!(texts[..2], ["fault 3-4", "restraint 4-5"]);
            assert_eq!(texts[500..], ["restraint 1002-1003", "missing 1004-1440"]);

            // So long an answer is compressed.
            let request = get(&site_path(home.site, question))
                .header("cookie", cookie)
                .header("accept-encoding", "gzip")
                .body(String::new());
            let (head, _) = server.request_bytes(request.unwrap()).await;
            assert_eq!(head.headers["content-encoding"], "gzip");
        },
    )
    .await;
}

/// SplitMix64, as in the comparison of the rollups.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (z ^ (z >> 31)) % limit
    }
}

/// What is known about one minute, or about a longer step.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct State {
    restrained: Option<bool>,
    fault: Option<bool>,
    code: Option<u16>,
    mode: Option<u8>,
    islanded: Option<bool>,
    is_measured: bool,
}

const MODES: [&str; 5] = ["other", "selling", "green", "manual_charging", "other"];

/// Goes from step to step and looks at each kind alone.
fn expected(states: &[State], step: i64) -> Vec<String> {
    // Start, end, and what it is.
    let mut found: Vec<(i64, i64, String)> = Vec::new();
    let mut add = |kind: &str, value: &dyn Fn(&State) -> Option<Option<String>>| {
        // Of the open one: where it starts, up to where it is known, and its value.
        let mut open: Option<(i64, i64, String)> = None;
        for (index, state) in (0..).zip(states) {
            let now = index * step;
            let Some(value) = value(state) else {
                continue;
            };
            let fits = open.as_ref().is_some_and(|(_, until, old)| {
                let is_same = value.as_ref().is_some_and(|new| {
                    old == new || (kind == "fault" && (old.is_empty() || new.is_empty()))
                });
                is_same && now - until <= 3
            });
            if !fits && let Some((start, end, value)) = open.take() {
                found.push((start, end, format!("{kind} {start}-{end}{value}")));
            }
            if let Some(value) = value {
                open = Some(match open {
                    Some((start, _, old)) if old.is_empty() => (start, now + step, value),
                    Some((start, _, old)) => (start, now + step, old),
                    None => (now, now + step, value),
                });
            }
        }
        if let Some((start, end, value)) = open {
            found.push((start, end, format!("{kind} {start}-{end}{value}")));
        }
    };
    let nothing = String::new;
    add("restraint", &|s| s.restrained.map(|is| is.then(nothing)));
    add("fault", &|s| {
        let code = s.code.map_or_else(nothing, |code| format!(" {code}"));
        s.fault.map(|is| is.then_some(code))
    });
    add("islanded", &|s| s.islanded.map(|is| is.then(nothing)));
    add("mode", &|s| {
        s.mode
            .map(|mode| Some(format!(" {}", MODES[usize::from(mode)])))
    });
    let mut start = 0;
    for index in 0..=states.len() {
        let now = index as i64 * step;
        if index == states.len() || states[index].is_measured {
            if now - start > 3 {
                found.push((start, now, format!("missing {start}-{now}")));
            }
            start = now + step;
        }
    }
    let kinds = ["restraint", "fault", "islanded", "mode", "missing"];
    let kind = |text: &str| kinds.iter().position(|kind| text.starts_with(kind));
    found.sort_by_key(|(start, _, text)| (*start, kind(text)));
    found.into_iter().map(|(_, _, text)| text).collect()
}

/// The states of longer steps, as the rollups have them. There, what is not known is taken as "no".
fn combined(minutes: &[State], step: usize) -> Vec<State> {
    let state = |minutes: &[State]| {
        let measured: Vec<_> = minutes.iter().filter(|state| state.is_measured).collect();
        if measured.is_empty() {
            return State::default();
        }
        let is_faulty = measured.iter().any(|state| state.fault == Some(true));
        State {
            restrained: Some(measured.iter().any(|state| state.restrained == Some(true))),
            fault: Some(is_faulty),
            code: measured
                .iter()
                .rev()
                .find_map(|s| s.code)
                .filter(|_| is_faulty),
            mode: measured.iter().rev().find_map(|state| state.mode),
            islanded: Some(measured.iter().any(|state| state.islanded == Some(true))),
            is_measured: measured.len() * 2 >= minutes.len(),
        }
    };
    minutes.chunks(step).map(state).collect()
}

/// Random days, in which each value stays the same for some minutes or changes all the time, against
/// a calculation from minute to minute.
#[tokio::test]
async fn periods_agree_with_a_simple_calculation() {
    with_home(
        "2026-12-24T03:00:00Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let start = at("2026-03-09T15:00:00Z");
            let mut random = Random(1);
            let mut state = State {
                is_measured: true,
                ..State::default()
            };
            let mut states = Vec::new();
            for minute in 0..2 * 1440 {
                // Quiet and restless hours take turns.
                let rate = [2, 60, 400][(minute / 60 % 3) as usize];
                let mut changes = || random.below(rate) == 0;
                let changes = [(); 6].map(|()| changes());
                let mut one_of = |count| random.below(count);
                if changes[0] {
                    state.restrained = [None, Some(true), Some(false)][one_of(3) as usize];
                }
                if changes[1] {
                    state.fault = [None, Some(true), Some(false)][one_of(3) as usize];
                }
                if changes[2] {
                    state.code = [None, Some(7), Some(8)][one_of(3) as usize];
                }
                if changes[3] {
                    state.mode = [None, Some(0), Some(1), Some(2), Some(4)][one_of(5) as usize];
                }
                if changes[4] {
                    state.is_measured = one_of(3) > 0;
                }
                if changes[5] {
                    state.islanded = [None, Some(true), Some(false)][one_of(3) as usize];
                }
                states.push(if state.is_measured {
                    // The code counts only together with a fault.
                    let code = state.code.filter(|_| state.fault == Some(true));
                    State { code, ..state }
                } else {
                    State::default()
                });
            }
            // One before, so that everything can be missing from the start on.
            let mut samples = vec![Values::default().at(start - minutes(1))];
            samples.extend(
                (0..)
                    .zip(&states)
                    .filter(|(_, s)| s.is_measured)
                    .map(|(minute, s)| {
                        let values = Values {
                            restraint: s.restrained.map(|is| if is { RESTRAINED } else { FREE }),
                            fault: s.fault,
                            fault_code: s.code,
                            mode: s.mode,
                            grid_connection: s.islanded.map(u8::from),
                            ..Values::default()
                        };
                        values.at(start + minutes(minute))
                    }),
            );
            storage.store(&samples).await;
            storage.roll_up().await;

            let mut retention = Retention {
                samples_1m_days: 1000,
                samples_raw_days: 1000,
                rollup_15m_days: 1000,
            };
            for step in [1, 15, 60] {
                match step {
                    15 => retention.samples_1m_days = 90,
                    60 => retention.rollup_15m_days = 90,
                    _ => {}
                }
                let now = at("2026-12-24T03:00:00Z");
                partitions::drop_expired(&server.pool, now, retention)
                    .await
                    .unwrap();
                let days = ("2026-03-10", "2026-03-12");
                let found = periods(server, home.site, cookie, days, start).await;
                let states = match step {
                    1 => states.clone(),
                    _ => combined(&states, step),
                };
                let expected = expected(&states, step as i64);
                assert!(expected.len() > 20, "{step}: {}", expected.len());
                assert_eq!(found, expected, "{step}");
            }
        },
    )
    .await;
}
