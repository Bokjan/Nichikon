//! The present state, curves and energy of a site for browsers.

use hyper::Request;
use jiff::{SignedDuration, Timestamp};
use nichikon_protocol::{
    DeviceState, Sample,
    properties::{BATTERY, BATTERY_POWER},
};
use nichikon_server::{
    Clock, Retention, SiteId,
    accounts::{create_site, create_user, revoke_collector},
    db, partitions,
};
use serde_json::{Value, json};

use crate::{
    browser::{PASSWORD, SITES, get, site_path},
    common::{
        Storage, TestServer, TestSite, Values, at, discharging, hello_at, live_report, minutes,
        recent_minute, status, with_server,
    },
};

/// Everything that can be asked about a site, in a form that is answered.
const QUESTIONS: [&str; 7] = [
    "current",
    "live",
    "power?from=2026-12-24&to=2026-12-25",
    "energy?from=2026-12-24&to=2026-12-25&unit=hour",
    "summary?from=2026-12-24&to=2026-12-25",
    "periods?from=2026-12-24&to=2026-12-25",
    "extent",
];

const HOUR: SignedDuration = SignedDuration::from_hours(1);

/// A server at a moment of its own, with a site and the cookie of its owner.
pub async fn with_home(
    now: &str,
    timezone: &str,
    test: impl AsyncFnOnce(&TestServer, Storage, &str, &TestSite),
) {
    with_server(
        |config| config.clock = Clock::starting_at(at(now)),
        async |server| {
            let (home, cookie) = server.home("alice", timezone).await;
            test(server, Storage::of(server, &home), &cookie, &home).await;
        },
    )
    .await;
}

pub async fn ask(server: &TestServer, site: SiteId, cookie: &str, question: &str) -> Value {
    let answer = server.get(&site_path(site, question), cookie).await;
    assert_eq!(answer.status, 200, "{question}: {}", answer.body);
    answer.assert_common_headers();
    answer.body
}

#[tokio::test]
async fn a_foreign_site_looks_like_one_that_does_not_exist() {
    with_server(
        |_| {},
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            // The viewer has a role, but in another site.
            let bob = server.user("bob").await;
            create_site(&server.pool, "bob", "Cabin", "Asia/Tokyo")
                .await
                .unwrap();
            create_user(&server.pool, "admin", PASSWORD, true)
                .await
                .unwrap();
            let (viewer, admin) = (server.cookie("bob").await, server.cookie("admin").await);
            let site = home.site.0.to_string();
            for question in QUESTIONS {
                for wrong in [None, Some("__Host-nichikon_session=0")] {
                    let mut request = get(&site_path(home.site, question));
                    if let Some(cookie) = wrong {
                        request = request.header("cookie", cookie);
                    }
                    let request: Request<String> = request.body(String::new()).unwrap();
                    let answer = server.request(request).await;
                    answer.assert_error(401, "unauthenticated");
                }

                let mut expected = server.get(&site_path(home.site, question), &viewer).await;
                expected.assert_error(404, "not_found");
                expected.headers.remove("date");
                let (what, query) = question.split_once('?').unwrap_or((question, ""));
                let missing = [
                    "999999",
                    "0",
                    "-1",
                    "abc",
                    "1.0",
                    "99999999999999999999",
                    "%FF",
                ];
                let missing = missing.map(|id| (id, &viewer));
                let foreign = [(site.as_str(), &viewer), (&site, &admin)];
                // Other ways to write the number of a site that the user may see.
                let odd = ["+", "%2B", "0", "%20"].map(|start| format!("{start}{site}"));
                let odd = odd.iter().map(|id| (id.as_str(), &alice));
                for (id, cookie) in missing.into_iter().chain(foreign).chain(odd) {
                    // Whether the rest of the request makes sense is not told either.
                    for query in [query, "from=nonsense"] {
                        let path = format!("{SITES}/{id}/{what}?{query}");
                        let mut answer = server.get(&path, cookie).await;
                        answer.headers.remove("date");
                        assert_eq!(answer.status, expected.status, "{path}");
                        assert_eq!(answer.body, expected.body, "{path}");
                        assert_eq!(answer.headers, expected.headers, "{path}");
                    }
                }
            }

            server.add_viewer(home.site, bob).await;
            for (cookie, role) in [(&alice, "owner"), (&viewer, "viewer")] {
                let current = ask(server, home.site, cookie, "current").await;
                let shared_by = (role == "viewer").then_some("alice");
                let expected = json!({"id": home.site.0, "name": "Home", "timezone": "Asia/Tokyo",
                                      "role": role, "shared_by": shared_by});
                assert_eq!(current["site"], expected);
                for question in &QUESTIONS[2..] {
                    ask(server, home.site, cookie, question).await;
                }
                server.watch(home.site, cookie).await;
            }
        },
    )
    .await;
}

#[tokio::test]
async fn a_new_site_has_nothing_to_show() {
    with_home(
        "2026-12-24T03:00:00Z",
        "Asia/Tokyo",
        async |server, _, cookie, home| {
            let current = ask(server, home.site, cookie, "current").await;
            let nobody =
                json!({"connection": "offline", "last_seen_at": null, "device": "unknown"});
            assert_eq!(current["collector"], nobody);
            assert_eq!(
                (&current["reading"], &current["estimate"]),
                (&Value::Null, &Value::Null)
            );
            let power = ask(
                server,
                home.site,
                cookie,
                "power?from=2026-12-23&to=2026-12-24",
            )
            .await;
            assert_eq!(power["step_s"], json!(60));
            assert_eq!(power["pv_power_w"], json!(vec![Value::Null; 1440]));
            let energy = "energy?from=2026-01-01&to=2027-01-01&unit=year";
            let energy = ask(server, home.site, cookie, energy).await;
            assert_eq!(
                energy["items"],
                json!([{
                    "start": "2025-12-31T15:00:00Z", "end": "2026-12-31T15:00:00Z",
                    "pv_wh": null, "house_wh": null, "bought_wh": null, "sold_wh": null,
                    "charged_wh": null, "discharged_wh": null, "soc_last": null,
                    "has_data": false, "samples": 0, "restrained": 0, "faulty": 0,
                    "fault_code": null, "gap_from": null, "energy_until": null, "resets": 0,
                    "implausible": 0, "device_replaced": false,
                    "discharge_capacity_wh": null
                }])
            );
            let summary = "summary?from=2026-12-23&to=2026-12-24";
            let mut summary = ask(server, home.site, cookie, summary).await;
            assert_eq!(summary["energy"].take()["has_data"], json!(false));
            assert_eq!(
                summary,
                json!({
                    "energy": null, "energy_counted_later": false, "expected_samples": 0,
                    "is_partial": false, "soc_min": null, "soc_max": null, "empty_minutes": 0,
                    "pv_power_max": null, "house_power_max": null, "efficiency_percent": null,
                    "no_efficiency": "unknown"
                })
            );
            let periods = "periods?from=2026-12-23&to=2026-12-25";
            let periods = ask(server, home.site, cookie, periods).await;
            assert_eq!(periods, json!({"periods": [], "truncated": []}));
            let extent = ask(server, home.site, cookie, "extent").await;
            assert_eq!(extent, json!({"first_day": null, "last_day": null}));
        },
    )
    .await;
}

/// All values differ, so that no two can be mixed up unnoticed.
#[tokio::test]
async fn the_current_reading_has_everything_the_device_says() {
    with_home(
        "2026-12-24T03:00:30Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let raw = r#"{
            "027D01": {"88": "42", "CF": "43", "D3": "FFFFFF14", "E4": "22", "A4": "0000006F",
                       "A3": "00000071", "A5": "00000070", "F0": "02", "F8": "020100010100001700"},
            "027901": {"88": "42", "E0": "0123", "D1": "42"},
            "02A501": {"88": "42", "F5": "FFFFFFE10000010B000000007FFFFFFF"}
        }"#;
            let sample = Sample {
                ts: at("2026-12-24T03:00:00Z"),
                raw: serde_json::from_str(raw).unwrap(),
            };
            storage.store(&[sample]).await;
            let current = ask(server, home.site, cookie, "current").await;
            let mut reading = current["reading"].clone();
            let age = reading["age_s"].take().as_i64().unwrap();
            assert!((30..40).contains(&age), "{age}");
            assert_eq!(
                reading,
                json!({
                    "ts": "2026-12-24T03:00:00Z", "age_s": null,
                    "pv_power_w": 291, "house_power_w": 267, "grid_power_w": -31,
                    "battery_power_w": -236, "soc_percent": 34, "fault": false,
                    "operating_state": "discharging", "operation_mode": "green",
                    "schedule": {"charge_start": "01:00", "charge_stop": "01:01",
                                 "discharge_start": "00:00", "discharge_stop": "23:00"},
                    "output_restrained": true, "chargeable_wh": 111, "dischargeable_wh": 112,
                    "discharge_capacity_wh": 113
                })
            );
            assert_eq!(
                current["collector"]["last_seen_at"],
                json!("2026-12-24T03:01:00Z")
            );

            // What it does not say is there as well.
            let empty = Sample {
                ts: at("2026-12-24T03:01:00Z"),
                raw: Default::default(),
            };
            storage.store(&[empty]).await;
            let current = ask(server, home.site, cookie, "current").await;
            let reading = current["reading"].as_object().unwrap();
            assert_eq!(reading["age_s"], json!(0), "never negative");
            assert_eq!(reading.values().filter(|value| value.is_null()).count(), 13);

            revoke_collector(&server.pool, home.collector)
                .await
                .unwrap();
            let current = ask(server, home.site, cookie, "current").await;
            assert_eq!(current["collector"]["last_seen_at"], Value::Null);
        },
    )
    .await;
}

#[tokio::test]
async fn the_newest_reading_wins_wherever_it_is() {
    with_server(
        |_| {},
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            let power = async || {
                let current = ask(server, home.site, &cookie, "current").await;
                current["reading"]["pv_power_w"].clone()
            };
            let with = |pv_power| Values {
                pv_power,
                ..Values::default()
            };
            let mut client = server.connect_device(&home.token, 1).await;
            // Too old to be shown to viewers, but it is the newest one.
            client.store(vec![with(1).at(recent_minute(-30))]).await;
            assert_eq!(power().await, json!(1));
            client.store(vec![with(2).at(recent_minute(-3))]).await;
            assert_eq!(power().await, json!(2));
            let shown = Timestamp::now() - SignedDuration::from_secs(70);
            client.send(&live_report(vec![with(3).at(shown)])).await;
            client.store(vec![with(4).at(recent_minute(-20))]).await;
            assert_eq!(power().await, json!(3));

            // The hub does not hear of this one.
            let storage = Storage::of(server, &home);
            storage.store(&[with(5).at(recent_minute(0))]).await;
            assert_eq!(power().await, json!(5));
        },
    )
    .await;
}

/// The clock of the server and that of the collector have been an hour fast until now.
#[tokio::test]
async fn a_reading_from_the_future_does_not_hide_new_ones() {
    with_server(
        |_| {},
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            let mut client = server.connect_device(&home.token, 1).await;
            let with = |pv_power| Values {
                pv_power,
                ..Values::default()
            };
            Storage::of(server, &home)
                .store(&[with(1).at(recent_minute(60))])
                .await;
            let reading = async || {
                let current = ask(server, home.site, &cookie, "current").await;
                let value = |name: &str| current["reading"][name].as_i64().unwrap();
                (value("pv_power_w"), value("age_s"))
            };
            assert_eq!(reading().await, (1, 0), "there is nothing better");
            let mut events = server.watch(home.site, &cookie).await;
            assert_eq!(events.wait_for("reading").await["pv_power_w"], json!(1));

            // Taken before the stream was opened.
            let earlier = Timestamp::now() - SignedDuration::from_secs(20);
            client.send(&live_report(vec![with(2).at(earlier)])).await;
            assert_eq!(events.wait_for("reading").await["pv_power_w"], json!(2));
            let (power, age) = reading().await;
            assert!(power == 2 && (20..25).contains(&age), "{power} {age}");
        },
    )
    .await;
}

/// Nine readings of the last 15 minutes are one too few.
#[tokio::test]
async fn an_estimate_needs_enough_readings_of_the_present() {
    with_server(
        |_| {},
        async |server| {
            let minute = recent_minute(0);
            let cases: [(&str, &[i64], bool); 3] = [
                ("enough", &[-10, -9, -8, -7, -6, -5, -4, -3, -2, -1], true),
                // The first one is less than 15 minutes older than the last, but not than now.
                (
                    "one_too_old",
                    &[-15, -9, -8, -7, -6, -5, -4, -3, -2, -1],
                    false,
                ),
                // All of them count, but what has happened since is not known.
                (
                    "none_new",
                    &[-14, -13, -12, -11, -10, -9, -8, -7, -6, -5],
                    false,
                ),
            ];
            for (number, (user, at, is_known)) in (1..).zip(cases) {
                let (home, cookie) = server.home(user, "Asia/Tokyo").await;
                let mut client = server.connect_device(&home.token, number).await;
                let samples = at.iter().map(|at| discharging(minute + minutes(*at)));
                client.store(samples.collect()).await;
                let current = ask(server, home.site, &cookie, "current").await;
                assert_eq!(current["collector"]["connection"], json!("online"));
                assert_eq!(current["estimate"].is_object(), is_known, "{user}");
            }
        },
    )
    .await;
}

/// The clock of the collector is wrong by almost a minute, in both directions.
#[tokio::test]
async fn the_age_does_not_depend_on_the_clock_of_the_collector() {
    with_server(
        |_| {},
        async |server| {
            for (number, wrong) in [(1, 55), (2, -55)] {
                let user = format!("user{number}");
                let (home, cookie) = server.home(&user, "Asia/Tokyo").await;
                let wrong = SignedDuration::from_secs(wrong);
                let mut client = server.connect(&home.token).await;
                client
                    .introduce(&hello_at(Timestamp::now() + wrong, Some(number)))
                    .await;
                // The last full minute of that clock.
                let shown = Timestamp::now() + wrong;
                let minute = Timestamp::from_second(shown.as_second() / 60 * 60).unwrap();
                let age = shown.duration_since(minute).as_secs();
                client.store(vec![Values::default().at(minute)]).await;
                let current = ask(server, home.site, &cookie, "current").await;
                let shown = current["reading"]["age_s"].as_i64().unwrap();
                assert!((age..age + 5).contains(&shown), "{wrong}: {age} {shown}");

                // The database knows it too, for when the server is started again.
                let latest = db::latest(&server.pool, home.site).await.unwrap().unwrap();
                let error = latest.taken_at.duration_since(minute - wrong);
                assert!(error.abs() < SignedDuration::from_secs(2), "{error}");
            }
        },
    )
    .await;
}

fn numbers(value: &Value) -> Vec<Option<i64>> {
    let values = value.as_array().unwrap().iter();
    values.map(Value::as_i64).collect()
}

const POWERS: [&str; 5] = [
    "pv_power_w",
    "house_power_w",
    "grid_power_w",
    "battery_power_w",
    "soc_percent",
];

const MAXIMA: [&str; 2] = ["pv_power_max_w", "house_power_max_w"];

/// Length of all the arrays, which has to be the same.
fn length(power: &Value) -> usize {
    let length = |name: &str| power[name].as_array().unwrap().len();
    for name in POWERS.into_iter().chain(MAXIMA) {
        assert_eq!(length(name), length(POWERS[0]), "{name}");
    }
    length(POWERS[0])
}

#[tokio::test]
async fn up_to_two_days_have_every_minute_up_to_the_present() {
    // 12:00:30 in Tokyo.
    with_home(
        "2026-12-24T03:00:30Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let start = at("2026-12-23T15:00:00Z");
            let sample = |minute: i64| {
                let values = Values {
                    pv_power: (1000 + minute) as u16,
                    house_power: 2000,
                    grid_power: -300,
                    battery_power: -700,
                    soc: (minute != 2).then_some(40),
                    ..Values::default()
                };
                values.at(start + minutes(minute))
            };
            storage.store(&[-1, 0, 2, 719, 720].map(sample)).await;
            let other = Storage::new(server.pool.clone(), "Asia/Tokyo").await;
            other.store(&[sample(1)]).await;

            let power = ask(
                server,
                home.site,
                cookie,
                "power?from=2026-12-24&to=2026-12-25",
            )
            .await;
            assert_eq!(power["start"], json!("2026-12-23T15:00:00Z"));
            assert_eq!(power["end"], json!("2026-12-24T15:00:00Z"));
            assert_eq!(power["step_s"], json!(60));
            assert_eq!(length(&power), 721);
            let pv = numbers(&power["pv_power_w"]);
            assert_eq!(pv[..4], [Some(1000), None, Some(1002), None]);
            assert_eq!(pv[718..], [None, Some(1719), Some(1720)]);
            let at_start = POWERS.map(|name| power[name][0].clone());
            assert_eq!(at_start, [1000, 2000, -300, -700, 40].map(Value::from));
            assert_eq!(power["soc_percent"][2], Value::Null);

            let two_days = ask(
                server,
                home.site,
                cookie,
                "power?from=2026-12-23&to=2026-12-25",
            )
            .await;
            assert_eq!(
                (&two_days["step_s"], length(&two_days)),
                (&json!(60), 1440 + 721)
            );
            assert_eq!(
                numbers(&two_days["pv_power_w"])[1439..1441],
                [Some(999), Some(1000)]
            );

            let future = ask(
                server,
                home.site,
                cookie,
                "power?from=2026-12-25&to=2026-12-26",
            )
            .await;
            assert_eq!(length(&future), 0);
            assert_eq!(future["end"], json!("2026-12-25T15:00:00Z"));
        },
    )
    .await;
}

/// The highest power is given for each tier. Where nothing is known of the time within a minute, the
/// reading at its start takes the place of the average and of the maximum, for each power by itself.
#[tokio::test]
async fn the_power_of_a_minute_is_its_average() {
    with_home(
        "2026-12-24T03:00:30Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let start = at("2026-12-23T15:00:00Z");
            let sample = |minute: i64| {
                let values = Values {
                    pv_power: 1000,
                    house_power: 300,
                    grid_power: 700,
                    battery_power: 0,
                    ..Values::counters(1000 + 10 * minute as u32)
                };
                values.at(start + minutes(minute))
            };
            let samples: Vec<_> = (0..=60).map(sample).collect();
            storage.store(&samples).await;
            let powers = |minute| match minute {
                1 => [
                    Some([-100, -500, 20]),
                    Some([1010, 900, 1200]),
                    Some([-90, -400, 750]),
                    Some([1200, 300, 1600]),
                ],
                _ => [None, None, None, Some([310, 280, 350])],
            };
            for minute in [1, 2] {
                let at = start + minutes(minute);
                storage.add_powers(at, powers(minute)).await;
            }
            storage.roll_up().await;

            let question = "power?from=2026-12-24&to=2026-12-25";
            let answer = ask(server, home.site, cookie, question).await;
            assert_eq!(answer["step_s"], json!(60));
            length(&answer);
            let shown = |answer: &Value, name: &str, count: usize| {
                let values: Vec<_> = numbers(&answer[name]).into_iter().take(count).collect();
                values.into_iter().map(Option::unwrap).collect::<Vec<_>>()
            };
            for (name, expected) in [
                ("pv_power_w", [1000, 1010, 1000, 1000]),
                ("pv_power_max_w", [1000, 1200, 1000, 1000]),
                ("house_power_w", [300, 1200, 310, 300]),
                ("house_power_max_w", [300, 1600, 350, 300]),
                ("grid_power_w", [700, -90, 700, 700]),
                ("battery_power_w", [0, -100, 0, 0]),
            ] {
                assert_eq!(shown(&answer, name, 4), expected, "{name}");
            }

            let question = "power?from=2026-12-22&to=2026-12-25";
            let answer = ask(server, home.site, cookie, question).await;
            assert_eq!(answer["step_s"], json!(900));
            length(&answer);
            let quarter = |name: &str| answer[name][2 * 96].clone();
            // (12 × 300 + 1200 + 310 + 300) / 15, and so on.
            assert_eq!(quarter("house_power_w"), json!(361));
            assert_eq!(quarter("house_power_max_w"), json!(1600));
            assert_eq!(quarter("pv_power_w"), json!(1001));
            assert_eq!(quarter("pv_power_max_w"), json!(1200));
            assert_eq!(quarter("grid_power_w"), json!(647));
            assert_eq!(quarter("battery_power_w"), json!(-7));

            sqlx::raw_sql("DELETE FROM samples_1m; DELETE FROM rollup_15m")
                .execute(&server.pool)
                .await
                .unwrap();
            partitions::drop_expired(
                &server.pool,
                at("2027-06-01T00:00:00Z"),
                Retention {
                    samples_1m_days: 8,
                    samples_raw_days: 8,
                    rollup_15m_days: 8,
                },
            )
            .await
            .unwrap();
            let question = "power?from=2026-12-24&to=2026-12-25";
            let answer = ask(server, home.site, cookie, question).await;
            assert_eq!(answer["step_s"], json!(3600));
            // From the energy of the counters, whatever the averages were.
            assert_eq!(answer["house_power_w"][0], json!(0));
            assert_eq!(answer["pv_power_w"][0], json!(600));
            assert_eq!(answer["house_power_max_w"][0], json!(1600));
            assert_eq!(answer["pv_power_max_w"][0], json!(1200));
        },
    )
    .await;
}

/// The battery was idle at the start of each minute, and discharging the rest of the time.
#[tokio::test]
async fn an_estimate_goes_by_the_averages() {
    with_server(
        |_| {},
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            let mut client = server.connect_device(&home.token, 1).await;
            let idle = |minute| {
                let mut sample = discharging(minute);
                let raw = Values::default().at(minute).raw;
                let battery = raw[&BATTERY.instance(1)].clone();
                let power = battery[&BATTERY_POWER].clone();
                let own = sample.raw.get_mut(&BATTERY.instance(1)).unwrap();
                own.insert(BATTERY_POWER, power);
                sample
            };
            let minute = recent_minute(0);
            let readings = (-12..=0).map(|at| idle(minute + minutes(at)));
            client.store(readings.collect()).await;
            // 4 kWh at 200 W.
            let estimate =
                async || ask(server, home.site, &cookie, "current").await["estimate"].clone();
            assert_eq!(estimate().await, json!({"kind": "empty", "minutes": 1200}));
            let storage = Storage::of(server, &home);
            for at in -12..0 {
                let powers = [Some([-1000, -1300, -200]), None, None, None];
                storage.add_powers(minute + minutes(at), powers).await;
            }
            // 12 × 1000 W and 200 W are 938 W on average.
            assert_eq!(estimate().await, json!({"kind": "empty", "minutes": 270}));
        },
    )
    .await;
}

#[tokio::test]
async fn longer_periods_have_averages_of_quarters_that_are_over() {
    // 12:20 in Tokyo.
    with_home(
        "2026-12-24T03:20:00Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let quarter = at("2026-12-24T03:00:00Z");
            let sample = |(minute, pv_power, soc): (i64, u16, u8)| {
                let values = Values {
                    pv_power,
                    grid_power: -(i32::from(pv_power)),
                    battery_power: 10,
                    house_power: 20,
                    soc: Some(soc),
                    ..Values::default()
                };
                values.at(quarter + minutes(minute))
            };
            // The last one is in the quarter that is not over yet.
            let samples = [(0, 100, 50), (1, 101, 51), (2, 101, 52), (15, 5000, 60)];
            storage.store(&samples.map(sample)).await;
            storage.roll_up().await;
            let power = ask(
                server,
                home.site,
                cookie,
                "power?from=2026-12-22&to=2026-12-25",
            )
            .await;
            assert_eq!(power["step_s"], json!(900));
            // Two days and the 49 quarters from 0:00 to 12:15.
            let last = 2 * 96 + 48;
            assert_eq!(length(&power), last + 1);
            let values = POWERS.map(|name| power[name][last].clone());
            assert_eq!(values, [101, 20, -101, 10, 52].map(Value::from));
            let measured = numbers(&power["pv_power_w"]);
            assert_eq!(measured.iter().flatten().count(), 1);

            let month = ask(
                server,
                home.site,
                cookie,
                "power?from=2026-11-24&to=2026-12-25",
            )
            .await;
            assert_eq!(
                (&month["step_s"], length(&month)),
                (&json!(900), 30 * 96 + 49)
            );
        },
    )
    .await;
}

/// The tier follows what has really been dropped, not only what the settings would allow.
#[tokio::test]
async fn days_whose_data_has_been_dropped_are_coarser() {
    with_home(
        "2026-12-24T03:00:00Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let day = at("2026-03-09T15:00:00Z");
            // 10 Wh a minute with all counters, but twice as much is bought. After two hours, nothing
            // is known for an hour. Later a single reading is missing, and in the end all.
            let sample = |minute: i64| {
                let wh = 1000 + 10 * minute as u32;
                let values = Values {
                    bought: 2 * wh,
                    discharged: 3 * wh,
                    // Always just when there is less than on average.
                    pv_power: 400,
                    house_power: 300,
                    soc: Some(40),
                    ..Values::counters(wh)
                };
                values.at(day + minutes(minute))
            };
            let samples: Vec<_> = (0..=120)
                .chain(185..=299)
                .chain(301..=395)
                .map(sample)
                .collect();
            storage.store(&samples).await;
            storage.roll_up().await;
            let steps = async |from: &str, to: &str| {
                let question = format!("power?from={from}&to={to}");
                let power = ask(server, home.site, cookie, &question).await;
                (power["step_s"].as_i64().unwrap(), power)
            };
            // Older than the settings keep it, but still there.
            assert_eq!(steps("2026-03-10", "2026-03-11").await.0, 60);

            let mut retention = Retention {
                samples_1m_days: 90,
                samples_raw_days: 30,
                rollup_15m_days: 1000,
            };
            let now = at("2026-12-24T03:00:00Z");
            partitions::drop_expired(&server.pool, now, retention)
                .await
                .unwrap();
            let (step, power) = steps("2026-03-10", "2026-03-11").await;
            assert_eq!((step, length(&power)), (900, 96));
            assert_eq!(numbers(&power["pv_power_w"])[..2], [Some(400); 2]);
            // It ends where there still is a table for minutes.
            assert_eq!(steps("2026-03-09", "2026-03-11").await.0, 900);
            // Nothing has ever been measured on these days, so nothing has been lost.
            assert_eq!(steps("2026-03-11", "2026-03-13").await.0, 60);
            assert_eq!(steps("2025-03-11", "2025-03-12").await.0, 60);

            retention.rollup_15m_days = 90;
            partitions::drop_expired(&server.pool, now, retention)
                .await
                .unwrap();
            for to in ["2026-03-11", "2026-04-10"] {
                let (step, power) = steps("2026-03-10", to).await;
                assert_eq!(step, 3600);
                assert_eq!(length(&power) % 24, 0);
                let start = |name: &str| numbers(&power[name])[..8].to_vec();
                // The fourth hour has the energy of the third one as well, and the seventh that of
                // 35 minutes, which says nothing about their power. In the fifth, the last minute is
                // missing, and the sixth has it. The charge is that of a moment.
                let expected = |w: i64| {
                    [60, 60, 0, 0, 59, 60, 0, 0].map(|part| (part > 0).then_some(w * part / 60))
                };
                assert_eq!(start("pv_power_w"), expected(600));
                assert_eq!(start("house_power_w"), expected(600));
                // Never less than the average. Without one, there are still the readings.
                let highest = [600, 600, 300, 300, 590, 600, 300, 0].map(|w| (w > 0).then_some(w));
                assert_eq!(start("house_power_max_w"), highest);
                let highest = [600, 600, 400, 400, 590, 600, 400, 0].map(|w| (w > 0).then_some(w));
                assert_eq!(start("pv_power_max_w"), highest);
                assert_eq!(start("grid_power_w"), expected(-600));
                assert_eq!(start("battery_power_w"), expected(-1200));
                assert_eq!(start("soc_percent")[..7], [Some(40); 7]);
                assert_eq!(start("soc_percent")[7], None);
            }
        },
    )
    .await;
}

/// All answers about a site, first with everything that has been measured, then without the minutes and
/// then without the quarters of an hour, once with data of another site and once without.
#[tokio::test]
async fn data_of_another_site_changes_nothing() {
    const NOW: &str = "2026-12-24T03:00:00Z";
    let answers = async |with_other: bool| {
        let mut answers = Vec::new();
        with_home(NOW, "Asia/Tokyo", async |server, storage, cookie, home| {
            let (other, _) = server.home("bob", "Asia/Tokyo").await;
            let other_storage = Storage::of(server, &other);
            let now = at(NOW);
            let day = at("2026-03-09T15:00:00Z");
            let sample = |factor: u32| {
                move |minute: i64| {
                    let values = Values {
                        pv_power: 600 * factor as u16,
                        house_power: 700 * factor as i32,
                        soc: Some(10 * factor as u8),
                        restraint: Some(if factor == 3 { 0x41 } else { 0x44 }),
                        fault: Some(factor == 3),
                        fault_code: Some(factor as u16),
                        dischargeable: Some(3 - factor),
                        mode: Some(factor as u8),
                        discharge_capacity: Some(factor),
                        ..Values::counters(1000 + 10 * factor * minute as u32)
                    };
                    values.at(day + minutes(minute))
                }
            };
            // The other one always has more, and comes first, so that it would be found first.
            if with_other {
                let samples = (0..=240).chain(24 * 60..=26 * 60).map(sample(3));
                other_storage.store(&samples.collect::<Vec<_>>()).await;
                let mut client = server.connect(&other.token).await;
                client.introduce(&hello_at(now, Some(2))).await;
                client.send(&status(DeviceState::NotFound)).await;
                let samples = (-9..=0).map(|at| discharging(now + minutes(at)));
                client.store(samples.collect()).await;
            }
            storage
                .store(&(0..=60).map(sample(1)).collect::<Vec<_>>())
                .await;
            let mut client = server.connect(&home.token).await;
            client.introduce(&hello_at(now, Some(1))).await;
            // One too few for an estimate.
            let samples = (-9..0).map(|at| discharging(now + minutes(at)));
            client.store(samples.collect()).await;
            storage.roll_up().await;

            let mut current = ask(server, home.site, cookie, "current").await;
            assert_eq!(current["estimate"], Value::Null);
            current["reading"]["age_s"].take();
            current["collector"]["last_seen_at"].take();
            answers.push(("current".to_owned(), current));

            let mut retention = Retention {
                samples_1m_days: 1000,
                samples_raw_days: 1000,
                rollup_15m_days: 1000,
            };
            for steps in [[60, 60, 900], [900, 60, 900], [3600, 60, 3600]] {
                match steps[0] {
                    900 => retention.samples_1m_days = 90,
                    3600 => retention.rollup_15m_days = 90,
                    _ => {}
                }
                partitions::drop_expired(&server.pool, now, retention)
                    .await
                    .unwrap();
                // On the second day, only the other one has been measured.
                for (period, step) in [
                    ("from=2026-03-10&to=2026-03-11", steps[0]),
                    ("from=2026-03-11&to=2026-03-12", steps[1]),
                    ("from=2026-03-09&to=2026-03-12", steps[2]),
                    ("from=2026-12-24&to=2026-12-25", 60),
                ] {
                    let question = format!("power?{period}");
                    let power = ask(server, home.site, cookie, &question).await;
                    assert_eq!(power["step_s"], json!(step), "{question}");
                    answers.push((question, power));
                    for what in ["summary", "periods"] {
                        let question = format!("{what}?{period}");
                        let answer = ask(server, home.site, cookie, &question).await;
                        answers.push((question, answer));
                    }
                }
            }
            for question in [
                "energy?from=2026-03-10&to=2026-03-12&unit=hour",
                "energy?from=2026-03-10&to=2026-03-12&unit=day",
                "energy?from=2026-03-01&to=2027-01-01&unit=month",
                "energy?from=2026-01-01&to=2027-01-01&unit=year",
                "summary?from=2020-01-01&to=2027-01-01",
                "periods?from=2020-01-01&to=2027-01-01",
                "extent",
            ] {
                let answer = ask(server, home.site, cookie, question).await;
                answers.push((question.to_owned(), answer));
            }
        })
        .await;
        answers
    };
    let alone = answers(false).await;
    let beside = answers(true).await;
    for ((question, alone), (_, beside)) in alone.iter().zip(&beside) {
        assert_eq!(alone, beside, "{question}");
    }
}

#[tokio::test]
async fn name_and_collector_of_another_site_are_not_shown() {
    with_server(
        |_| {},
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            let (other, others) = server.home("bob", "Asia/Tokyo").await;
            let mut client = server.connect_device(&other.token, 1).await;
            client.send(&status(DeviceState::Found)).await;
            client.store(vec![]).await;
            sqlx::query("UPDATE sites SET name = 'Here' WHERE id = $1")
                .bind(home.site.0)
                .execute(&server.pool)
                .await
                .unwrap();
            let current = ask(server, home.site, &cookie, "current").await;
            assert_eq!(current["site"]["name"], json!("Here"));
            let nobody =
                json!({"connection": "offline", "last_seen_at": null, "device": "unknown"});
            assert_eq!(current["collector"], nobody);
            let current = ask(server, other.site, &others, "current").await;
            assert_eq!(current["collector"]["connection"], json!("online"));
            assert_eq!(current["collector"]["device"], json!("found"));
        },
    )
    .await;
}

#[tokio::test]
async fn days_have_the_length_of_the_time_zone() {
    for (timezone, from, to, start, hours) in [
        (
            "Europe/Berlin",
            "2026-03-29",
            "2026-03-30",
            "2026-03-28T23:00:00Z",
            23,
        ),
        (
            "Europe/Berlin",
            "2026-10-25",
            "2026-10-26",
            "2026-10-24T22:00:00Z",
            25,
        ),
        (
            "Asia/Kolkata",
            "2026-10-25",
            "2026-10-26",
            "2026-10-24T18:30:00Z",
            24,
        ),
    ] {
        with_home(
            "2026-12-24T03:00:00Z",
            timezone,
            async |server, storage, cookie, home| {
                let (start, hours) = (at(start), hours);
                let end = start + HOUR * hours;
                for (wh, ts) in [
                    (0, start),
                    (10, start + minutes(1)),
                    (17, end),
                    (99, end + HOUR),
                ] {
                    storage.store_counters(ts, 1000 + wh).await;
                }
                storage.roll_up().await;
                let power = format!("power?from={from}&to={to}");
                let power = ask(server, home.site, cookie, &power).await;
                assert_eq!(length(&power), hours as usize * 60, "{timezone}");
                assert_eq!(power["start"], json!(start.to_string()));
                assert_eq!(power["end"], json!(end.to_string()));
                assert_eq!(numbers(&power["pv_power_w"]).iter().flatten().count(), 2);

                let energy = async |unit: &str| {
                    let question = format!("energy?from={from}&to={to}&unit={unit}");
                    let mut energy = ask(server, home.site, cookie, &question).await;
                    energy["items"].as_array_mut().unwrap().split_off(0)
                };
                let by_hour = energy("hour").await;
                assert_eq!(by_hour.len(), hours as usize);
                assert_eq!(by_hour[0]["pv_wh"], json!(10));
                assert_eq!(by_hour.last().unwrap()["pv_wh"], json!(7));
                let by_day = energy("day").await;
                assert_eq!(by_day.len(), 1);
                assert_eq!(by_day[0]["pv_wh"], json!(17));
                assert_eq!(by_day[0]["end"], json!(end.to_string()));

                let summary = format!("summary?from={from}&to={to}");
                let summary = ask(server, home.site, cookie, &summary).await;
                assert_eq!(summary["energy"], by_day[0]);
                // The site begins with the first two readings.
                assert_eq!(summary["expected_samples"], json!((hours - 1) * 60 + 2));
                assert_eq!(summary["energy"]["energy_until"], json!(end.to_string()));
                let periods = format!("periods?from={from}&to={to}");
                let periods = ask(server, home.site, cookie, &periods).await;
                let missing = json!([{
                    "kind": "missing", "start": (start + minutes(2)).to_string(),
                    "end": end.to_string(), "mode": null, "code": null
                }]);
                assert_eq!(periods["periods"], missing);
                let extent = ask(server, home.site, cookie, "extent").await;
                assert_eq!(extent, json!({"first_day": from, "last_day": to}));
            },
        )
        .await;
    }
}

#[tokio::test]
async fn energy_is_given_for_every_hour_up_to_the_present() {
    // 4:30 in Tokyo.
    with_home(
        "2026-12-23T19:30:00Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let start = at("2026-12-23T15:00:00Z");
            let sample = |(minute, wh, soc): (i64, u32, u8)| {
                let values = Values {
                    soc: Some(soc),
                    bought: 1000 + 2 * wh,
                    sold: 1000 + 3 * wh,
                    charged: 1000 + 4 * wh,
                    discharged: 1000 + 5 * wh,
                    ..Values::counters(1000 + wh)
                };
                values.at(start + minutes(minute))
            };
            let samples = [
                (0, 0, 50),
                (30, 7, 45),
                (60, 10, 44),
                (185, 40, 30),
                (240, 50, 20),
            ];
            storage.store(&samples.map(sample)).await;
            // The counters begin again.
            storage
                .store(&[Values::counters(5).at(start + minutes(250))])
                .await;
            storage.roll_up().await;
            let question = "energy?from=2026-12-24&to=2026-12-25&unit=hour";
            let energy = ask(server, home.site, cookie, question).await;
            let items = energy["items"].as_array().unwrap();
            assert_eq!(items.len(), 5);
            assert_eq!(
                items[0],
                json!({
                    "start": "2026-12-23T15:00:00Z", "end": "2026-12-23T16:00:00Z",
                    "pv_wh": 10, "house_wh": -10, "bought_wh": 20, "sold_wh": 30, "charged_wh": 40,
                    "discharged_wh": 50, "soc_last": 45, "has_data": true, "samples": 2,
                    "restrained": 0, "faulty": 0, "fault_code": null, "gap_from": null,
                    "energy_until": "2026-12-23T16:00:00Z", "resets": 0, "implausible": 0,
                    "device_replaced": false, "discharge_capacity_wh": null
                })
            );
            let column = |name: &str| -> Vec<Value> {
                items.iter().map(|item| item[name].clone()).collect()
            };
            let json = |value: Value| value.as_array().unwrap().clone();
            assert_eq!(
                column("has_data"),
                json(json!([true, true, false, true, true]))
            );
            assert_eq!(column("samples"), json(json!([2, 1, 0, 1, 2])));
            assert_eq!(column("pv_wh"), json(json!([10, null, null, 40, 5])));
            let gap = "2026-12-23T16:00:00Z";
            assert_eq!(
                column("gap_from"),
                json(json!([null, null, null, gap, null]))
            );
            let ends = ["2026-12-23T19:00:00Z", "2026-12-23T19:10:00Z"];
            assert_eq!(
                column("energy_until"),
                json(json!([gap, null, null, ends[0], ends[1]]))
            );
            assert_eq!(column("soc_last"), json(json!([45, 44, null, 30, 50])));
            assert_eq!(column("resets"), json(json!([0, 0, 0, 0, 7])));
            assert_eq!(
                items[4]["end"],
                json!("2026-12-23T20:00:00Z"),
                "not over yet"
            );
        },
    )
    .await;
}

#[tokio::test]
async fn energy_adds_up_to_days_months_and_years() {
    with_home(
        "2026-03-02T03:00:00Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            // Noon in Tokyo, except for the midnight at which February starts. All gaps go past the
            // end of a day, and some past that of a month or a year.
            for (ts, wh) in [
                ("2025-12-30T03:00:00Z", 0),
                ("2026-01-10T03:00:00Z", 100),
                ("2026-01-12T03:00:00Z", 130),
                ("2026-01-13T03:00:00Z", 135),
                ("2026-01-31T15:00:00Z", 200),
                ("2026-02-10T03:00:00Z", 230),
                ("2026-03-02T03:00:00Z", 335),
            ] {
                storage.store_counters(at(ts), 1000 + wh).await;
            }
            storage.roll_up().await;
            let other = Storage::new(server.pool.clone(), "Asia/Tokyo").await;
            for (minute, wh) in [(0, 0), (1, 900)] {
                let ts = at("2026-01-12T03:00:00Z") + minutes(minute);
                other.store_counters(ts, wh).await;
            }
            other.roll_up().await;

            let energy = async |from: &str, to: &str, unit: &str| -> Vec<Value> {
                let question = format!("energy?from={from}&to={to}&unit={unit}");
                let energy = ask(server, home.site, cookie, &question).await;
                let items = energy["items"].as_array().unwrap().iter();
                items
                    .map(|item| {
                        assert_eq!(item["soc_last"], Value::Null);
                        json!([
                            item["start"],
                            item["pv_wh"],
                            item["samples"],
                            item["gap_from"]
                        ])
                    })
                    .collect()
            };
            let days = energy("2026-01-11", "2026-01-15", "day").await;
            assert_eq!(
                days,
                [
                    json!(["2026-01-10T15:00:00Z", null, 0, null]),
                    json!(["2026-01-11T15:00:00Z", 30, 1, "2026-01-10T03:00:00Z"]),
                    json!(["2026-01-12T15:00:00Z", 5, 1, "2026-01-12T03:00:00Z"]),
                    json!(["2026-01-13T15:00:00Z", null, 0, null]),
                ]
            );
            // The gap in February starts with the month, so its energy is in the right place. January
            // has several, and the first one started before it.
            let months = energy("2025-11-01", "2027-01-01", "month").await;
            assert_eq!(
                months,
                [
                    json!(["2025-10-31T15:00:00Z", null, 0, null]),
                    json!(["2025-11-30T15:00:00Z", null, 1, null]),
                    json!(["2025-12-31T15:00:00Z", 200, 3, "2025-12-30T03:00:00Z"]),
                    json!(["2026-01-31T15:00:00Z", 30, 2, null]),
                    json!(["2026-02-28T15:00:00Z", 105, 1, "2026-02-10T03:00:00Z"]),
                ]
            );
            let years = energy("2025-01-01", "2028-01-01", "year").await;
            assert_eq!(
                years,
                [
                    json!(["2024-12-31T15:00:00Z", null, 1, null]),
                    json!(["2025-12-31T15:00:00Z", 335, 6, "2025-12-30T03:00:00Z"]),
                ]
            );
            assert_eq!(
                energy("2030-01-01", "2031-01-01", "month").await,
                [Value::Null; 0]
            );
        },
    )
    .await;
}

/// Without a fault, a code means nothing, whatever else the period has.
#[tokio::test]
async fn a_code_without_a_fault_is_not_given() {
    with_home(
        "2026-12-31T03:00:00Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            for (ts, fault, code) in [
                ("2026-12-10T03:00:00Z", Some(true), 5),
                ("2026-12-11T03:00:00Z", Some(false), 7),
                ("2026-12-12T03:00:00Z", None, 8),
            ] {
                let values = Values {
                    fault,
                    fault_code: Some(code),
                    ..Values::default()
                };
                storage.store(&[values.at(at(ts))]).await;
            }
            storage.roll_up().await;
            for (from, to, faulty, code) in [
                ("2026-12-10", "2026-12-11", 1, json!(5)),
                ("2026-12-11", "2026-12-12", 0, Value::Null),
                ("2026-12-12", "2026-12-13", 0, Value::Null),
                ("2026-12-01", "2027-01-01", 1, json!(5)),
            ] {
                let expected = (json!(faulty), code);
                let marks = |item: &Value| (item["faulty"].clone(), item["fault_code"].clone());
                let days = format!("from={from}&to={to}");
                let summary = ask(server, home.site, cookie, &format!("summary?{days}")).await;
                assert_eq!(marks(&summary["energy"]), expected, "{from}");
                let hours = format!("energy?{days}&unit=hour");
                let hours = ask(server, home.site, cookie, &hours).await;
                let codes: Vec<_> = (hours["items"].as_array().unwrap().iter())
                    .map(|hour| hour["fault_code"].clone())
                    .filter(|code| !code.is_null())
                    .collect();
                assert_eq!(
                    codes,
                    Vec::from_iter((faulty > 0).then_some(json!(5))),
                    "{from}"
                );
                let periods = format!("periods?{days}");
                let periods = ask(server, home.site, cookie, &periods).await;
                let codes: Vec<_> = (periods["periods"].as_array().unwrap().iter())
                    .filter(|period| period["kind"] == "fault")
                    .map(|period| period["code"].clone())
                    .collect();
                assert_eq!(
                    codes,
                    Vec::from_iter((faulty > 0).then_some(json!(5))),
                    "{from}"
                );
            }
            let month = "energy?from=2026-12-01&to=2027-01-01&unit=month";
            let month = ask(server, home.site, cookie, month).await;
            assert_eq!(month["items"][0]["fault_code"], json!(5));
        },
    )
    .await;
}

/// The code of a longer time is the last one, not the highest.
#[tokio::test]
async fn restraint_and_faults_are_counted_for_every_unit() {
    with_home(
        "2026-03-02T03:00:00Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            for (ts, restraint, fault, code) in [
                ("2025-12-31T14:59:00Z", 0x42, false, 0),
                ("2025-12-31T15:00:00Z", 0x41, true, 900),
                ("2026-01-10T03:00:00Z", 0x43, true, 7),
                ("2026-01-10T03:01:00Z", 0x44, true, 5),
                ("2026-01-10T04:00:00Z", 0x44, false, 0),
                ("2026-02-10T03:00:00Z", 0x41, false, 0),
            ] {
                let values = Values {
                    restraint: Some(restraint),
                    fault: Some(fault),
                    fault_code: Some(code),
                    ..Values::default()
                };
                storage.store(&[values.at(at(ts))]).await;
            }
            storage.roll_up().await;
            let marks = async |from: &str, to: &str, unit: &str| -> Vec<Value> {
                let question = format!("energy?from={from}&to={to}&unit={unit}");
                let energy = ask(server, home.site, cookie, &question).await;
                let items = energy["items"].as_array().unwrap().iter();
                items
                    .map(|item| json!([item["restrained"], item["faulty"], item["fault_code"]]))
                    .collect()
            };
            let hours = marks("2026-01-10", "2026-01-11", "hour").await;
            assert_eq!(
                hours[11..14],
                [json!([0, 0, null]), json!([1, 2, 5]), json!([0, 0, null])]
            );
            let days = marks("2026-01-01", "2026-01-11", "day").await;
            assert_eq!(
                (&days[0], &days[9]),
                (&json!([1, 1, 900]), &json!([1, 2, 5]))
            );
            assert_eq!(days[1], json!([0, 0, null]));
            assert_eq!(
                marks("2025-12-01", "2026-04-01", "month").await,
                [
                    json!([1, 0, null]),
                    json!([2, 3, 5]),
                    json!([1, 0, null]),
                    json!([0, 0, null])
                ]
            );
            assert_eq!(
                marks("2025-01-01", "2027-01-01", "year").await,
                [json!([1, 0, null]), json!([3, 3, 5])]
            );
        },
    )
    .await;
}

#[tokio::test]
async fn the_extent_goes_from_the_first_to_the_last_day_with_data() {
    with_home(
        "2026-12-24T03:00:00Z",
        "Asia/Tokyo",
        async |server, storage, cookie, home| {
            let extent = async || {
                let extent = ask(server, home.site, cookie, "extent").await;
                (extent["first_day"].clone(), extent["last_day"].clone())
            };
            // Another home has data from before and after.
            let other = Storage::new(server.pool.clone(), "Asia/Tokyo").await;
            other.store_counters(at("2020-01-01T00:00:00Z"), 1).await;
            other.store_counters(at("2026-12-24T00:00:00Z"), 1).await;
            other.roll_up().await;
            assert_eq!(extent().await, (Value::Null, Value::Null));
            // The first moment of a day in Tokyo, and the last minute of another one.
            storage.store_counters(at("2024-02-28T15:00:00Z"), 1).await;
            storage.roll_up().await;
            assert_eq!(extent().await, (json!("2024-02-29"), json!("2024-02-29")));
            storage.store_counters(at("2026-12-23T14:59:00Z"), 2).await;
            storage.roll_up().await;
            assert_eq!(extent().await, (json!("2024-02-29"), json!("2026-12-23")));
        },
    )
    .await;
}

#[tokio::test]
async fn periods_that_are_too_long_or_do_not_fit_are_refused() {
    with_home(
        "2026-12-24T03:00:00Z",
        "Asia/Tokyo",
        async |server, _, cookie, home| {
            for (question, is_accepted) in [
                ("power?from=2026-11-24&to=2026-12-25", true),
                ("power?from=2026-11-23&to=2026-12-25", false),
                ("power?from=2026-12-24&to=2026-12-24", false),
                ("power?from=2026-12-24", false),
                ("power", false),
                ("power?from=9998-12-30&to=9998-12-31", true),
                ("energy?from=2024-01-01&to=2025-01-01&unit=hour", true),
                ("energy?from=2024-01-01&to=2025-01-02&unit=hour", false),
                ("energy?from=2024-01-01&to=2027-01-01&unit=day", true),
                ("energy?from=2024-01-01&to=2028-01-01&unit=day", false),
                ("energy?from=1977-01-01&to=2027-01-01&unit=month", true),
                ("energy?from=1976-12-01&to=2027-01-01&unit=month", false),
                ("energy?from=2026-01-02&to=2026-03-01&unit=month", false),
                ("energy?from=2026-01-01&to=2026-03-02&unit=month", false),
                ("energy?from=1970-01-01&to=2070-01-01&unit=year", true),
                ("energy?from=1970-01-01&to=2071-01-01&unit=year", false),
                ("energy?from=2026-02-01&to=2027-01-01&unit=year", false),
                ("energy?from=2026-01-01&to=2027-02-01&unit=year", false),
                ("energy?from=2026-01-01&to=2027-01-01&unit=week", false),
                ("energy?from=2026-01-01&to=2027-01-01", false),
                ("summary?from=1970-02-03&to=2070-02-03", true),
                ("summary?from=1970-02-03&to=2070-02-04", false),
                ("summary?from=2026-12-24&to=2026-12-24", false),
                ("summary?from=2026-12-24", false),
                ("periods?from=1970-02-03&to=2070-02-03", true),
                ("periods?from=1970-02-03&to=2070-02-04", false),
                ("periods?from=2026-12-24&to=2026-12-24", false),
                ("periods", false),
            ] {
                let answer = server.get(&site_path(home.site, question), cookie).await;
                if is_accepted {
                    assert_eq!(answer.status, 200, "{question}");
                } else {
                    assert_eq!(answer.status, 400, "{question}");
                    answer.assert_error(400, "invalid_request");
                }
            }
        },
    )
    .await;
}

/// `create_site` refuses such a name, so somebody has changed it in the database.
#[tokio::test]
async fn a_site_with_an_unusable_time_zone_can_still_be_seen() {
    with_home(
        "2026-12-24T03:00:00Z",
        "Asia/Tokyo",
        async |server, _, cookie, home| {
            assert!(
                create_site(&server.pool, "alice", "x", "Nowhere")
                    .await
                    .is_err()
            );
            sqlx::query("UPDATE sites SET timezone = 'Nowhere'")
                .execute(&server.pool)
                .await
                .unwrap();
            let power = ask(
                server,
                home.site,
                cookie,
                "power?from=2026-12-24&to=2026-12-25",
            )
            .await;
            assert_eq!(power["start"], json!("2026-12-24T00:00:00Z"));
            let summary = "summary?from=2026-12-24&to=2026-12-25";
            let summary = ask(server, home.site, cookie, summary).await;
            assert_eq!(summary["energy"]["start"], power["start"]);
            let periods = "periods?from=2026-12-24&to=2026-12-25";
            ask(server, home.site, cookie, periods).await;
        },
    )
    .await;
}

#[tokio::test]
async fn only_long_answers_about_the_past_are_compressed() {
    with_server(
        |_| {},
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            let ask = async |question: &str, encoding: &str| {
                let request = get(&site_path(home.site, question))
                    .header("cookie", &cookie)
                    .header("accept-encoding", encoding)
                    .body(String::new());
                let (head, body) = server.request_bytes(request.unwrap()).await;
                assert_eq!(head.status, 200);
                let compressed = head.headers.get("content-encoding").cloned();
                (head.headers, compressed, body)
            };
            let long = "energy?from=2024-01-01&to=2024-12-31&unit=hour";
            for question in [long, "power?from=2024-01-01&to=2024-01-02"] {
                let (_, compressed, plain) = ask(question, "identity").await;
                assert_eq!(compressed, None);
                let (headers, compressed, short) = ask(question, "gzip, deflate, br").await;
                assert_eq!(compressed.unwrap(), "gzip");
                assert_eq!(headers["vary"], "accept-encoding");
                assert_eq!(headers["cache-control"], "no-store");
                assert!(short.starts_with(&[0x1f, 0x8b]));
                assert!(short.len() * 5 < plain.len(), "{}", short.len());
            }
            for question in ["energy?from=2024-01-01&to=2024-01-02&unit=day", "current"] {
                let (_, compressed, body) = ask(question, "gzip, deflate, br").await;
                assert_eq!(compressed, None, "{question}");
                assert!(serde_json::from_slice::<Value>(&body).is_ok());
            }
        },
    )
    .await;
}
