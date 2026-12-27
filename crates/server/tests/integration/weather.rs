//! Where a home is, and its weather.

use std::{
    ops::RangeInclusive,
    time::{Duration, Instant},
};

use futures_util::future::join_all;
use jiff::Timestamp;
use nichikon_server::{ServerConfig, SiteId, WeatherService, accounts::create_site, partitions};
use serde_json::{Value, json};
use tokio::time::sleep;

use crate::{
    browser::site_path,
    common::{Answer, Log, Storage, TestServer, Values, minutes, recent_minute, with_server},
    push_service::{Behaviour, PushService},
};

/// The palace in Tokyo.
const CODE: &str = "1000001";

impl TestServer {
    async fn put_code(&self, site: SiteId, cookie: &str, code: Value) -> Answer {
        let path = site_path(site, "postal-code");
        let body = json!({"postal_code": code});
        self.send("PUT", &path, cookie, Some(body)).await
    }

    async fn code(&self, site: SiteId, cookie: &str) -> Value {
        let answer = self.get(&site_path(site, "postal-code"), cookie).await;
        assert_eq!(answer.status, 200, "{:?}", answer.body);
        answer.assert_common_headers();
        answer.body
    }

    async fn weather(&self, site: SiteId, cookie: &str) -> Value {
        let answer = self.get(&site_path(site, "weather"), cookie).await;
        assert_eq!(answer.status, 200, "{:?}", answer.body);
        answer.assert_common_headers();
        answer.body
    }
}

/// Runs a test with a server that asks a weather service of this computer. What that is for makes no difference
/// to the one for notifications.
async fn with_service(
    configure: impl FnOnce(&mut ServerConfig),
    test: impl AsyncFnOnce(&TestServer, &PushService),
) {
    let service = PushService::start("api.open-meteo.com").await;
    service.behave(clouds(93));
    let set_up = |config: &mut ServerConfig| {
        config.weather_service = WeatherService::made_up(service.address, &service.authority);
        configure(config);
    };
    with_server(set_up, async |server| test(server, &service).await).await;
}

/// Asks again after every failure.
fn without_pauses(config: &mut ServerConfig) {
    config.weather.first_pause = Duration::ZERO;
}

/// An answer with light rain.
fn clouds(percent: u8) -> Behaviour {
    let time = Timestamp::now().as_second();
    let current = json!({"time": time, "interval": 900, "cloud_cover": percent, "precipitation": 0.4,
                         "snowfall": 0.0});
    Behaviour::Answer(200, Vec::new(), json!({"current": current}).to_string())
}

fn rain_at(position: Value, percent: u8) -> Value {
    json!({"source": "forecast", "cloud_cover_percent": percent, "precipitation": "rain",
           "intensity": "light", "position": position})
}

fn unknown_at(position: Value) -> Value {
    json!({"source": null, "cloud_cover_percent": null, "precipitation": null, "intensity": null,
           "position": position})
}

/// Of the palace, for everybody who sees the home.
fn tokyo() -> Value {
    json!({"latitude": 36, "longitude": 140})
}

#[tokio::test]
async fn an_owner_can_say_where_the_home_is_and_take_it_back() {
    let log = Log::capture();
    with_server(
        |_| {},
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            let site = home.site;
            let nothing = json!({"postal_code": null});
            assert_eq!(server.code(site, &alice).await, nothing);

            // One that begins with 0 keeps it.
            for code in ["0600001", CODE] {
                let answer = server.put_code(site, &alice, json!(code)).await;
                assert_eq!((answer.status, &answer.body), (204, &Value::Null));
                assert_eq!(
                    server.code(site, &alice).await,
                    json!({"postal_code": code})
                );
            }
            for (code, error) in [
                (json!(""), "invalid_postal_code"),
                (json!("100"), "invalid_postal_code"),
                (json!("100-0001"), "invalid_postal_code"),
                (json!("１０００００１"), "invalid_postal_code"),
                (json!("0000000"), "unknown_postal_code"),
                (json!("9999999"), "unknown_postal_code"),
                (json!(1000001), "invalid_request"),
                (Value::Null, "invalid_request"),
            ] {
                let answer = server.put_code(site, &alice, code).await;
                answer.assert_error(400, error);
            }
            assert_eq!(
                server.code(site, &alice).await,
                json!({"postal_code": CODE})
            );

            let path = site_path(site, "postal-code");
            for _ in 0..2 {
                assert_eq!(server.send("DELETE", &path, &alice, None).await.status, 204);
                assert_eq!(server.code(site, &alice).await, nothing);
            }
        },
    )
    .await;
    let log = log.text();
    for code in ["0600001", CODE, "9999999"] {
        assert!(!log.contains(code), "the log has a postal code");
    }
}

/// Or a viewer could try all places around a home, and see from the time of the answers in which one it is.
#[tokio::test]
async fn a_user_can_set_ten_postal_codes_in_a_day() {
    with_server(
        |_| {},
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            let cabin = create_site(&server.pool, "alice", "Cabin", "Asia/Tokyo").await;
            let cabin = cabin.unwrap();
            let (other, bob) = server.home("bob", "Asia/Tokyo").await;
            // What is no code does not count.
            for _ in 0..12 {
                let answer = server.put_code(home.site, &alice, json!("100")).await;
                answer.assert_error(400, "invalid_postal_code");
            }
            for _ in 0..5 {
                let answer = server.put_code(home.site, &alice, json!(CODE)).await;
                assert_eq!(answer.status, 204);
                let answer = server.put_code(cabin, &alice, json!("0000000")).await;
                answer.assert_error(400, "unknown_postal_code");
            }
            for (site, code) in [(home.site, "0600001"), (cabin, CODE), (cabin, "0000000")] {
                let answer = server.put_code(site, &alice, json!(code)).await;
                answer.assert_error(429, "too_many_postal_codes");
                let wait: u32 = answer.header("retry-after").unwrap().parse().unwrap();
                assert!((86_000..=86_400).contains(&wait), "{wait}");
            }
            assert_eq!(
                server.code(home.site, &alice).await,
                json!({"postal_code": CODE})
            );

            // Nobody else has to wait, and a code can always be removed.
            let answer = server.put_code(other.site, &bob, json!(CODE)).await;
            assert_eq!(answer.status, 204);
            let path = site_path(home.site, "postal-code");
            let answer = server.send("DELETE", &path, &alice, None).await;
            assert_eq!(answer.status, 204);
        },
    )
    .await;
}

#[tokio::test]
async fn the_weather_service_learns_only_roughly_where_a_home_is() {
    let log = Log::capture();
    with_service(
        |_| {},
        async |server, service| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            let bob = server.user("bob").await;
            server.add_viewer(home.site, bob).await;
            let bob = server.cookie("bob").await;
            let nowhere = unknown_at(Value::Null);
            assert_eq!(server.weather(home.site, &alice).await, nowhere);
            server.put_code(home.site, &alice, json!(CODE)).await;
            assert!(service.take().is_empty(), "nobody has asked for it yet");

            for cookie in [&bob, &alice] {
                let weather = server.weather(home.site, cookie).await;
                assert_eq!(weather, rain_at(tokyo(), 93));
            }
            // Another home nearby.
            let cabin = create_site(&server.pool, "alice", "Cabin", "Asia/Tokyo").await;
            let cabin = cabin.unwrap();
            server.put_code(cabin, &alice, json!("1000002")).await;
            let weather = server.weather(cabin, &alice).await;
            assert_eq!(weather, rain_at(tokyo(), 93));

            let [request] = service.take().try_into().ok().expect("one for all of them");
            assert_eq!(request.method, "GET");
            assert_eq!(
                request.target,
                "/v1/forecast?latitude=35.675&longitude=139.775&models=jma_msm\
                 &current=cloud_cover,precipitation,snowfall&timeformat=unixtime"
            );
            let headers: Vec<_> = request.headers.keys().collect();
            assert_eq!(headers, ["host"]);
            assert!(request.body.is_empty());

            let path = site_path(home.site, "postal-code");
            server.send("DELETE", &path, &alice, None).await;
            assert_eq!(server.weather(home.site, &bob).await, nowhere);
            assert!(service.take().is_empty());

            // Also if something goes wrong.
            service.behave(Behaviour::status(500));
            server.put_code(home.site, &alice, json!("0600001")).await;
            server.weather(home.site, &bob).await;
            assert_eq!(service.take().len(), 1);
        },
    )
    .await;
    let log = log.text();
    if !log.is_empty() {
        assert!(log.contains("no weather from the service"), "{log}");
        assert!(log.contains("status 500"));
    }
    for secret in [CODE, "1000002", "0600001", "latitude", "longitude"] {
        assert!(!log.contains(secret), "the log says where a home is");
    }
}

#[tokio::test]
async fn a_weather_service_with_a_fault_does_no_harm() {
    with_service(without_pauses, async |server, service| {
        let (home, alice) = server.home("alice", "Asia/Tokyo").await;
        server.put_code(home.site, &alice, json!(CODE)).await;
        let elsewhere = vec![("location", "https://api.open-meteo.com/other".to_owned())];
        let answer = |body: &str| Behaviour::Answer(200, Vec::new(), body.to_owned());
        let Behaviour::Answer(_, _, good) = clouds(93) else {
            unreachable!()
        };
        let long = format!("{good}{}", " ".repeat(20_000));
        for fault in [
            Behaviour::Answer(400, Vec::new(), r#"{"error":true,"reason":"x"}"#.to_owned()),
            Behaviour::Answer(302, elsewhere, good),
            Behaviour::status(429),
            Behaviour::status(500),
            answer(""),
            answer("<html>"),
            answer(r#"{"current":{}}"#),
            answer(&long),
            Behaviour::Raw(b"220 smtp.example.com\r\n".to_vec()),
            Behaviour::Raw(Vec::new()),
        ] {
            service.behave(fault);
            let weather = server.weather(home.site, &alice).await;
            assert_eq!(weather, unknown_at(tokyo()));
        }
        // Those that send something that is no HTTP do not count. No redirect was followed.
        assert_eq!(service.take().len(), 8);
        service.behave(clouds(40));
        let weather = server.weather(home.site, &alice).await;
        assert_eq!(weather, rain_at(tokyo(), 40));
    })
    .await;
}

#[tokio::test]
async fn after_a_failure_the_service_is_left_alone() {
    let log = Log::capture();
    with_service(
        |_| {},
        async |server, service| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            server.put_code(home.site, &alice, json!(CODE)).await;
            service.behave(Behaviour::status(503));
            for _ in 0..3 {
                let weather = server.weather(home.site, &alice).await;
                assert_eq!(weather, unknown_at(tokyo()));
            }
            assert_eq!(service.take().len(), 1);
            // Also for other places.
            for code in ["0600001", "5300001"] {
                server.put_code(home.site, &alice, json!(code)).await;
                server.weather(home.site, &alice).await;
            }
            assert!(service.take().is_empty());
        },
    )
    .await;
    let log = log.text();
    let warnings = log.matches("no weather from the service").count();
    assert!(log.is_empty() || warnings == 1, "{warnings}");
}

#[tokio::test]
async fn a_failure_for_one_place_is_not_one_for_the_others() {
    with_service(
        |_| {},
        async |server, service| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            server.put_code(home.site, &alice, json!(CODE)).await;
            service.behave(Behaviour::status(400));
            for _ in 0..2 {
                server.weather(home.site, &alice).await;
            }
            assert_eq!(service.take().len(), 1);
            service.behave(clouds(93));
            server.put_code(home.site, &alice, json!("0600001")).await;
            let sapporo = json!({"latitude": 43, "longitude": 141});
            let weather = server.weather(home.site, &alice).await;
            assert_eq!(weather, rain_at(sapporo, 93));
        },
    )
    .await;
}

#[tokio::test]
async fn the_service_gets_only_four_requests_at_the_same_time() {
    let shorter = |config: &mut ServerConfig| config.weather.wait = Duration::from_millis(500);
    with_service(shorter, async |server, service| {
        let (home, alice) = server.home("alice", "Asia/Tokyo").await;
        let codes = [
            CODE, "0600001", "5300001", "4600001", "9000001", "1002101", "9070001",
        ];
        let mut sites = vec![home.site];
        for number in 1..codes.len() {
            let name = format!("Home {number}");
            let site = create_site(&server.pool, "alice", &name, "Asia/Tokyo").await;
            sites.push(site.unwrap());
        }
        for (site, code) in sites.iter().zip(codes) {
            server.put_code(*site, &alice, json!(code)).await;
        }
        service.behave(Behaviour::Silence);
        join_all(sites.iter().map(|site| server.weather(*site, &alice))).await;
        assert_eq!(service.most_at_once(), 4);
        assert_eq!(service.take().len(), 4);

        // The others get their turn afterwards.
        service.behave(clouds(20));
        for site in &sites {
            assert_eq!(server.weather(*site, &alice).await["source"], "forecast");
        }
        assert_eq!(service.most_at_once(), 4);
        assert_eq!(service.take().len(), 3);
    })
    .await;
}

#[tokio::test]
async fn nobody_waits_long_for_a_slow_weather_service() {
    let shorter = |config: &mut ServerConfig| config.weather.wait = Duration::from_millis(300);
    let mut end = None;
    with_service(shorter, async |server, service| {
        let (home, alice) = server.home("alice", "Asia/Tokyo").await;
        server.put_code(home.site, &alice, json!(CODE)).await;
        service.behave(Behaviour::Silence);
        let start = Instant::now();
        // All of them wait for the same request.
        let asked = (0..10).map(|_| server.weather(home.site, &alice));
        for weather in join_all(asked).await {
            assert_eq!(weather, unknown_at(tokyo()));
        }
        assert!(start.elapsed() < Duration::from_secs(3));

        // What comes later is there for the next one.
        service.behave(clouds(20));
        while server.weather(home.site, &alice).await != rain_at(tokyo(), 20) {
            assert!(start.elapsed() < Duration::from_secs(8));
            sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(service.take().len(), 1);

        // A request that is on its way does not hold up the end of the server.
        service.behave(Behaviour::Silence);
        server.put_code(home.site, &alice, json!("0600001")).await;
        server.weather(home.site, &alice).await;
        assert_eq!(service.take().len(), 1);
        end = Some(Instant::now());
    })
    .await;
    assert!(end.is_none_or(|end| end.elapsed() < Duration::from_secs(4)));
}

#[tokio::test]
async fn a_request_that_takes_too_long_is_given_up() {
    let service = PushService::start("api.open-meteo.com").await;
    let set_up = |config: &mut ServerConfig| {
        let made_up = WeatherService::made_up(service.address, &service.authority);
        config.weather_service = made_up.with_timeout(Duration::from_millis(300));
        without_pauses(config);
    };
    with_server(set_up, async |server| {
        let (home, alice) = server.home("alice", "Asia/Tokyo").await;
        server.put_code(home.site, &alice, json!(CODE)).await;
        let start = Instant::now();
        for hanging in [Behaviour::Silence, Behaviour::HeadOnly(200)] {
            service.behave(hanging);
            let weather = server.weather(home.site, &alice).await;
            assert_eq!(weather, unknown_at(tokyo()));
        }
        assert!(start.elapsed() < Duration::from_millis(2500));
        // So the next one can ask again.
        service.behave(clouds(93));
        let weather = server.weather(home.site, &alice).await;
        assert_eq!(weather, rain_at(tokyo(), 93));
    })
    .await;
}

#[tokio::test]
async fn the_last_weather_is_used_only_for_some_time() {
    let set_up = |config: &mut ServerConfig| {
        without_pauses(config);
        config.weather.fresh = Duration::ZERO;
        config.weather.valid = Duration::from_secs(2);
    };
    with_service(set_up, async |server, service| {
        let (home, alice) = server.home("alice", "Asia/Tokyo").await;
        server.put_code(home.site, &alice, json!(CODE)).await;
        assert_eq!(
            server.weather(home.site, &alice).await,
            rain_at(tokyo(), 93)
        );
        service.behave(Behaviour::status(500));
        assert_eq!(
            server.weather(home.site, &alice).await,
            rain_at(tokyo(), 93)
        );
        sleep(Duration::from_secs(2)).await;
        assert_eq!(server.weather(home.site, &alice).await, unknown_at(tokyo()));
        assert_eq!(service.take().len(), 3);
    })
    .await;
}

/// As in every other test, and in a program that was not told to use one.
#[tokio::test]
async fn without_a_weather_service_there_is_still_the_position() {
    let log = Log::capture();
    with_server(
        |_| {},
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            server.put_code(home.site, &alice, json!("0600001")).await;
            let sapporo = json!({"latitude": 43, "longitude": 141});
            assert_eq!(server.weather(home.site, &alice).await, unknown_at(sapporo));
        },
    )
    .await;
    assert!(!log.text().contains("weather from the service"));
}

/// A home whose panels generated 2000 W around this time on each of these days before, and now this. At another time of
/// some days, there was more: 9000 W for a quarter of an hour.
async fn sunny_home(
    server: &TestServer,
    name: &str,
    days: RangeInclusive<i64>,
    more: Option<i64>,
    now: Values,
) -> (SiteId, String) {
    let (home, cookie) = server.home(name, "Asia/Tokyo").await;
    let storage = Storage::of(server, &home);
    let start = recent_minute(-9);
    let day_before = |day: i64| start - minutes(day * 24 * 60);
    let generating = |pv_power| Values {
        pv_power,
        ..Values::default()
    };
    // Those of a month before have no place yet.
    partitions::create_upcoming(&server.pool, day_before(22))
        .await
        .unwrap();
    if let Some(day) = more {
        let quarter = (0..30).map(|m| day_before(day) + minutes(m - 5 * 60));
        let samples: Vec<_> = quarter.map(|ts| generating(9000).at(ts)).collect();
        storage.store(&samples).await;
    }
    for day in days.rev() {
        let around = (-40..50).map(|m| day_before(day) + minutes(m));
        let samples: Vec<_> = around.map(|ts| generating(2000).at(ts)).collect();
        storage.store(&samples).await;
    }
    let samples: Vec<_> = (0..10).map(|m| now.at(start + minutes(m))).collect();
    storage.store(&samples).await;
    storage.roll_up().await;
    (home.site, cookie)
}

fn guessed_at(position: Value, percent: u8) -> Value {
    json!({"source": "generation", "cloud_cover_percent": percent, "precipitation": null,
           "intensity": null, "position": position})
}

#[tokio::test]
async fn without_a_postal_code_the_clouds_are_guessed_from_the_generated_power() {
    let generating = |pv_power| Values {
        pv_power,
        ..Values::default()
    };
    with_service(
        |_| {},
        async |server, service| {
            for (name, days, now, percent) in [
                ("clear", 5, generating(1800), Some(10)),
                ("cloudy", 5, generating(1000), Some(60)),
                ("overcast", 5, generating(200), Some(95)),
                ("nothing", 5, generating(0), None),
                ("new", 4, generating(1800), None),
                (
                    "restrained",
                    5,
                    Values {
                        restraint: Some(0x41),
                        ..generating(200)
                    },
                    None,
                ),
                (
                    "islanded",
                    5,
                    Values {
                        grid_connection: Some(1),
                        ..generating(200)
                    },
                    None,
                ),
                (
                    "faulty",
                    5,
                    Values {
                        fault: Some(true),
                        ..generating(200)
                    },
                    None,
                ),
                (
                    "full",
                    5,
                    Values {
                        soc: Some(100),
                        grid_power: 0,
                        ..generating(200)
                    },
                    None,
                ),
                (
                    "full_and_selling",
                    5,
                    Values {
                        soc: Some(100),
                        ..generating(200)
                    },
                    Some(95),
                ),
            ] {
                let (site, cookie) = sunny_home(server, name, 1..=days, None, now).await;
                let expected = match percent {
                    Some(percent) => guessed_at(Value::Null, percent),
                    None => unknown_at(Value::Null),
                };
                assert_eq!(server.weather(site, &cookie).await, expected, "{name}");
            }
            assert!(service.take().is_empty());
        },
    )
    .await;
}

#[tokio::test]
async fn the_last_21_days_count_for_a_guess() {
    with_server(
        |_| {},
        async |server| {
            let now = Values {
                pv_power: 1000,
                ..Values::default()
            };
            for (name, days, more, percent) in [
                ("first", 17..=21, None, Some(60)),
                // Only four of them count.
                ("too_early", 18..=22, None, None),
                // The sun was much higher at another time, so it is low now.
                ("low_sun", 1..=5, Some(20), None),
                ("long_ago", 1..=5, Some(22), Some(60)),
            ] {
                let (site, cookie) = sunny_home(server, name, days, more, now).await;
                let expected = match percent {
                    Some(percent) => guessed_at(Value::Null, percent),
                    None => unknown_at(Value::Null),
                };
                assert_eq!(server.weather(site, &cookie).await, expected, "{name}");
            }
        },
    )
    .await;
}

#[tokio::test]
async fn the_clouds_are_guessed_while_the_weather_service_fails() {
    with_service(without_pauses, async |server, service| {
        let now = Values {
            pv_power: 1000,
            ..Values::default()
        };
        let (site, alice) = sunny_home(server, "alice", 1..=5, None, now).await;
        server.put_code(site, &alice, json!(CODE)).await;
        assert_eq!(server.weather(site, &alice).await, rain_at(tokyo(), 93));

        server.put_code(site, &alice, json!("0600001")).await;
        let sapporo = json!({"latitude": 43, "longitude": 141});
        service.behave(Behaviour::status(500));
        let guess = guessed_at(sapporo.clone(), 60);
        assert_eq!(server.weather(site, &alice).await, guess);
        service.behave(clouds(20));
        assert_eq!(server.weather(site, &alice).await, rain_at(sapporo, 20));
    })
    .await;
}
