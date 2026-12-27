//! What has happened in a home, as users are told, and what of it is new to them.

use jiff::Timestamp;
use jiff_sqlx::ToSqlx as _;
use nichikon_protocol::Sample;
use nichikon_server::{Retention, SiteId, UserId, partitions};
use serde_json::{Value, json};

use crate::{
    browser::{request, site_path},
    common::{Log, Storage, TestServer, Values, at, minutes},
    data::{ask, with_home},
    random::Random,
};

/// Noon in Tokyo, and 30 seconds.
const NOW: &str = "2026-12-24T03:00:30Z";
/// Where the first list begins, 31 days with the present one.
const BOUNDARY: &str = "2026-11-23T15:00:00Z";
const BOUNDARY_DAY: &str = "2026-11-24";

/// Fault code (0 for one without a code) and grid of a reading. `None` where the device does not say.
#[derive(Debug, Clone, Copy, PartialEq)]
struct State {
    fault: Option<Option<u16>>,
    grid: Option<u8>,
}

const FINE: State = State {
    fault: Some(None),
    grid: Some(0),
};
const ISLANDED: State = State {
    grid: Some(1),
    ..FINE
};
const UNKNOWN: State = State {
    fault: None,
    grid: None,
};

fn faulty(code: u16) -> State {
    State {
        fault: Some(Some(code)),
        ..FINE
    }
}

impl State {
    fn at(self, ts: Timestamp) -> Sample {
        let values = Values {
            fault: self.fault.map(|code| code.is_some()),
            fault_code: self.fault.flatten(),
            grid_connection: self.grid,
            ..Values::default()
        };
        values.at(ts)
    }
}

/// Stores readings for these minutes after `start`, and calculates the rollups.
async fn store(
    storage: &Storage,
    start: Timestamp,
    states: impl IntoIterator<Item = (std::ops::Range<i64>, State)>,
) {
    let samples = states
        .into_iter()
        .flat_map(|(range, state)| range.map(move |minute| state.at(start + minutes(minute))));
    storage.store(&samples.collect::<Vec<_>>()).await;
    storage.roll_up().await;
}

/// Writes down an event as the server does, some minutes after it has begun.
async fn record(
    server: &TestServer,
    site: SiteId,
    kind: &str,
    start: Timestamp,
    end: Option<Timestamp>,
) {
    sqlx::query(
        "INSERT INTO site_events (site_id, kind, started_at, ended_at, recorded_at)
         VALUES ($1, $2, $3, $4, $3 + interval '3 minutes')",
    )
    .bind(site.0)
    .bind(kind)
    .bind(start.to_sqlx())
    .bind(end.map(|end| end.to_sqlx()))
    .execute(&server.pool)
    .await
    .unwrap();
}

/// Everybody has seen what there was up to these times.
async fn set_marks(server: &TestServer, site: SiteId, events: Timestamp, readings: Timestamp) {
    sqlx::query(
        "UPDATE site_members SET events_seen_at = $2, readings_seen_at = $3 WHERE site_id = $1",
    )
    .bind(site.0)
    .bind(events.to_sqlx())
    .bind(readings.to_sqlx())
    .execute(&server.pool)
    .await
    .unwrap();
}

/// An event as a short text, with minutes from `start`.
fn text(event: &Value, start: Timestamp) -> String {
    let minute = |name: &str| {
        let ts = event[name].as_str().map(at);
        ts.map_or(String::new(), |ts| {
            (ts.duration_since(start).as_secs() as f64 / 60.0).to_string()
        })
    };
    let word = |name: &str| event[name].as_str().unwrap();
    let mut text = format!("{} {}..{}", word("kind"), minute("start"), minute("end"));
    text += &format!(" {}", word("ending"));
    if !event["code"].is_null() {
        text += &format!(" code {}", event["code"]);
    }
    if event["step_s"] != json!(60) {
        text += &format!(" /{}", event["step_s"]);
    }
    text
}

fn texts(answer: &Value, start: Timestamp) -> Vec<String> {
    let events = answer["events"].as_array().unwrap().iter();
    events.map(|event| text(event, start)).collect()
}

async fn list(server: &TestServer, site: SiteId, cookie: &str) -> Value {
    ask(server, site, cookie, "events").await
}

async fn older(server: &TestServer, site: SiteId, cookie: &str, before: &str) -> Value {
    let answer = ask(server, site, cookie, &format!("events?before={before}")).await;
    assert_eq!(answer["seen"], Value::Null);
    assert_eq!(answer["older_before"], Value::Null);
    answer
}

async fn has_new(server: &TestServer, site: SiteId, cookie: &str) -> bool {
    let answer = ask(server, site, cookie, "events/unread").await;
    answer["has_new"].as_bool().unwrap()
}

/// Whether anything is new, which both lists and the short question have to say in the same way.
async fn new_events(server: &TestServer, site: SiteId, cookie: &str, title: &str) -> Vec<String> {
    let first = list(server, site, cookie).await;
    let mut events = first["events"].as_array().unwrap().clone();
    if let Some(before) = first["older_before"].as_str() {
        let older = older(server, site, cookie, before).await;
        events.extend(older["events"].as_array().unwrap().clone());
    }
    let new = events.iter().filter(|event| event["is_new"] == json!(true));
    let new: Vec<_> = new.map(|event| text(event, at(NOW))).collect();
    let short = has_new(server, site, cookie).await;
    assert_eq!(short, !new.is_empty(), "{title}: {new:?} of {events:#?}");
    new
}

async fn see(server: &TestServer, site: SiteId, cookie: &str, seen: &Value) -> u16 {
    let path = site_path(site, "events/seen");
    let body = Some(seen.clone());
    let answer = server.request(request("PUT", &path, cookie, body)).await;
    answer.status
}

/// Looks at the list and says so.
async fn look(server: &TestServer, site: SiteId, cookie: &str) {
    let seen = &list(server, site, cookie).await["seen"];
    assert_eq!(see(server, site, cookie, seen).await, 204);
}

#[tokio::test]
async fn a_list_has_what_has_happened_and_how_it_ended() {
    with_home(NOW, "Asia/Tokyo", async |server, storage, cookie, home| {
        let empty = list(server, home.site, cookie).await;
        assert_eq!(empty["events"], json!([]));
        assert_eq!(empty["truncated"], json!([]));
        assert_eq!(empty["older_before"], Value::Null);
        // The database has given the owner marks by its own clock, which is later than this one.
        let long_ago = at("2026-12-01T00:00:00Z");
        set_marks(server, home.site, long_ago, long_ago).await;
        let noon = at("2026-12-24T03:00:00Z");
        store(
            &storage,
            noon,
            [
                (-700..-600, FINE),
                (-600..-590, faulty(7)),
                (-590..-580, FINE),
                (-580..-570, ISLANDED),
                // Three minutes do not matter, whether they are missing or say nothing.
                (-567..-560, ISLANDED),
                (-560..-557, UNKNOWN),
                (-557..-550, ISLANDED),
                // The end was not seen, as the readings stop.
                (-500..-490, FINE),
                (-490..-480, faulty(0)),
                (-480..-478, faulty(9)),
                // The other code may hide this one.
                (-478..-470, faulty(8)),
                (-470..-460, FINE),
                (-10..0, ISLANDED),
            ],
        )
        .await;
        let events = [
            ("collector_offline", -550, Some(-500)),
            ("device_not_found", -300, Some(-200)),
        ];
        for (kind, start, end) in events {
            let end = end.map(|end| noon + minutes(end));
            record(server, home.site, kind, noon + minutes(start), end).await;
        }
        let answer = list(server, home.site, cookie).await;
        assert_eq!(
            texts(&answer, noon),
            [
                "islanded -10.. ongoing",
                "device_not_found -300..-200 ended",
                "fault -478..-470 ended code 8",
                "fault -490..-478 unknown code 9",
                "collector_offline -550..-500 ended",
                "islanded -580..-550 unknown",
                "fault -600..-590 ended code 7",
            ]
        );
        assert_eq!(answer["older_before"], Value::Null);
        assert_eq!(answer["seen"]["readings_at"], json!(noon + minutes(-1)));
    })
    .await;
}

/// It must not be taken for one of the others.
#[tokio::test]
async fn an_event_of_an_unknown_kind_is_left_out() {
    let log = Log::capture();
    with_home(NOW, "Asia/Tokyo", async |server, _, cookie, home| {
        // As if a later version of the server had been here.
        sqlx::query("ALTER TABLE site_events DROP CONSTRAINT site_events_kind_check")
            .execute(&server.pool)
            .await
            .unwrap();
        let noon = at("2026-12-24T03:00:00Z");
        for (kind, start) in [("device_not_found", -30), ("battery_on_holiday", -20)] {
            let (start, end) = (noon + minutes(start), noon + minutes(start + 5));
            record(server, home.site, kind, start, Some(end)).await;
        }
        let answer = list(server, home.site, cookie).await;
        assert_eq!(texts(&answer, noon), ["device_not_found -30..-25 ended"]);
        let log = log.text();
        let error = log.lines().find(|line| line.contains("ERROR"));
        assert!(error.unwrap().contains("battery_on_holiday"), "{log}");
    })
    .await;
}

/// Nobody may take it for a recovery that nothing is heard any more.
#[tokio::test]
async fn what_is_not_known_neither_goes_on_nor_has_ended() {
    with_home(NOW, "Asia/Tokyo", async |server, storage, cookie, home| {
        let noon = at("2026-12-24T03:00:00Z");
        let texts = async || texts(&list(server, home.site, cookie).await, noon);
        store(&storage, noon, [(-30..-10, FINE), (-10..-3, ISLANDED)]).await;
        // The last reading is more than three minutes old.
        assert_eq!(texts().await, ["islanded -10..-3 unknown"]);
        store(&storage, noon, [(-3..-1, ISLANDED)]).await;
        assert_eq!(texts().await, ["islanded -10.. ongoing"]);
        store(&storage, noon, [(-1..0, UNKNOWN)]).await;
        assert_eq!(texts().await, ["islanded -10.. ongoing"]);

        // The device was missing when the collector was lost, so nobody can say whether it is back.
        let (missing, offline) = (noon + minutes(-120), noon + minutes(-60));
        record(server, home.site, "device_not_found", missing, None).await;
        assert_eq!(texts().await[1..], ["device_not_found -120.. ongoing"]);
        record(server, home.site, "collector_offline", offline, None).await;
        assert_eq!(
            texts().await[1..],
            [
                "collector_offline -60.. ongoing",
                "device_not_found -120..-60 unknown"
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn readings_that_are_sent_later_correct_the_list() {
    with_home(NOW, "Asia/Tokyo", async |server, storage, cookie, home| {
        let noon = at("2026-12-24T03:00:00Z");
        let texts = async || texts(&list(server, home.site, cookie).await, noon);
        store(
            &storage,
            noon,
            [(-90..-80, FINE), (-80..-70, faulty(7)), (-20..0, FINE)],
        )
        .await;
        assert_eq!(texts().await, ["fault -80..-70 unknown code 7"]);
        store(&storage, noon, [(-70..-40, faulty(7)), (-40..-30, FINE)]).await;
        assert_eq!(texts().await, ["fault -80..-40 ended code 7"]);
    })
    .await;
}

/// Both lists together have everything once, whatever is at the day between them.
#[tokio::test]
async fn an_event_that_crosses_the_boundary_is_only_in_the_first_list() {
    let quarter = "/900";
    for (states, first, second) in [
        // It goes on for a while, and its end was seen by the minute.
        (
            vec![(-600..-120, FINE), (-120..30, faulty(7)), (30..60, FINE)],
            vec![format!("fault -120..30 ended code 7 {quarter}")],
            vec![],
        ),
        // It ends exactly there, or begins.
        (
            vec![(-600..-120, FINE), (-120..0, ISLANDED), (0..60, FINE)],
            vec![],
            vec![format!("islanded -120..0 unknown {quarter}")],
        ),
        (
            vec![(-600..0, FINE), (0..30, ISLANDED), (30..60, FINE)],
            vec!["islanded 0..30 ended".to_owned()],
            vec![],
        ),
        // Three minutes are missing between two parts, and then four.
        (
            vec![
                (-600..-120, FINE),
                (-120..0, ISLANDED),
                (3..30, ISLANDED),
                (30..60, FINE),
            ],
            vec![format!("islanded -120..30 ended {quarter}")],
            vec![],
        ),
        (
            vec![
                (-600..-120, FINE),
                (-120..0, ISLANDED),
                (4..30, ISLANDED),
                (30..60, FINE),
            ],
            vec!["islanded 4..30 ended".to_owned()],
            vec![format!("islanded -120..0 unknown {quarter}")],
        ),
        // Each has its own fault, and one of them goes on without the grid.
        (
            vec![
                (-600..-120, FINE),
                (-120..0, faulty(7)),
                (0..30, faulty(9)),
                (30..60, FINE),
            ],
            vec!["fault 0..30 ended code 9".to_owned()],
            vec![format!("fault -120..0 unknown code 7 {quarter}")],
        ),
    ] {
        with_home(NOW, "Asia/Tokyo", async |server, storage, cookie, home| {
            let boundary = at(BOUNDARY);
            // Long before, so that the older days are not looked at by the minute.
            store(&storage, boundary, [(-60 * 1440..-60 * 1440 + 10, FINE)]).await;
            store(&storage, boundary, states).await;
            let answer = list(server, home.site, cookie).await;
            assert_eq!(texts(&answer, boundary), first);
            assert_eq!(answer["older_before"], json!(BOUNDARY_DAY));
            let answer = older(server, home.site, cookie, BOUNDARY_DAY).await;
            assert_eq!(texts(&answer, boundary), second);
        })
        .await;
    }
}

#[tokio::test]
async fn recorded_events_are_in_one_of_the_lists() {
    with_home(NOW, "Asia/Tokyo", async |server, _, cookie, home| {
        let boundary = at(BOUNDARY);
        for (start, end) in [
            (-90, Some(-60)),
            (-50, Some(0)),
            (-40, Some(10)),
            (20, None),
        ] {
            let end = end.map(|end| boundary + minutes(end));
            let start = boundary + minutes(start);
            record(server, home.site, "collector_offline", start, end).await;
        }
        let answer = list(server, home.site, cookie).await;
        assert_eq!(
            texts(&answer, boundary),
            [
                "collector_offline 20.. ongoing",
                "collector_offline -40..10 ended"
            ]
        );
        assert_eq!(answer["older_before"], json!(BOUNDARY_DAY));
        let answer = older(server, home.site, cookie, BOUNDARY_DAY).await;
        assert_eq!(
            texts(&answer, boundary),
            [
                "collector_offline -50..0 ended",
                "collector_offline -90..-60 ended"
            ]
        );
        // The first list was made some days ago, so what has moved out of it since is in the other one.
        let answer = older(server, home.site, cookie, "2026-11-23").await;
        assert_eq!(texts(&answer, boundary), [""; 0]);
        // No more than what is not in the first list.
        let answer = older(server, home.site, cookie, "2026-12-24").await;
        assert_eq!(texts(&answer, boundary).len(), 2);
        for wrong in [
            "",
            "2026-13-01",
            "yesterday",
            "2026-11-24&before=2026-11-24",
        ] {
            let path = site_path(home.site, &format!("events?before={wrong}"));
            let answer = server.get(&path, cookie).await;
            answer.assert_error(400, "invalid_request");
        }
    })
    .await;
}

#[tokio::test]
async fn older_events_are_as_coarse_as_what_is_left() {
    with_home(NOW, "Asia/Tokyo", async |server, storage, cookie, home| {
        let boundary = at(BOUNDARY);
        let old = [
            (-600..-125, FINE),
            (-125..-110, faulty(7)),
            (-110..-20, FINE),
        ];
        store(&storage, boundary, old).await;
        let found = async || {
            let answer = older(server, home.site, cookie, BOUNDARY_DAY).await;
            texts(&answer, boundary)
        };
        assert_eq!(found().await, ["fault -125..-110 ended code 7"], "one day");
        store(&storage, boundary, [(-60 * 1440..-60 * 1440 + 10, FINE)]).await;
        assert_eq!(found().await, ["fault -135..-105 unknown code 7 /900"]);
        let long_ago = at("2023-06-01T00:00:00Z");
        store(&storage, long_ago, [(0..10, FINE)]).await;
        // The last hour has only 40 of its minutes, but the one with the fault has all.
        assert_eq!(found().await, ["fault -180..-60 unknown code 7 /3600"]);
    })
    .await;
}

/// The settings may keep less than the days of the first list by the minute.
#[tokio::test]
async fn coarse_data_does_not_say_that_something_goes_on() {
    with_home(NOW, "Asia/Tokyo", async |server, storage, cookie, home| {
        let noon = at("2026-12-24T03:00:00Z");
        let old = at("2026-11-25T03:00:00Z");
        store(
            &storage,
            old,
            [(-60..-30, FINE), (-30..-20, faulty(7)), (-20..60, FINE)],
        )
        .await;
        store(
            &storage,
            noon,
            [(-60..-12, FINE), (-12..-8, ISLANDED), (-8..-1, FINE)],
        )
        .await;
        let retention = Retention {
            samples_1m_days: 8,
            samples_raw_days: 8,
            rollup_15m_days: 90,
        };
        let dropped = partitions::drop_expired(&server.pool, at(NOW), retention).await;
        assert!(!dropped.unwrap().is_empty());
        let found = async || {
            let answer = list(server, home.site, cookie).await;
            (texts(&answer, noon), answer["seen"]["readings_at"].clone())
        };
        let ts = |minute| json!(noon + minutes(minute));
        let fault = (old - noon).as_mins();
        let fault = format!("fault {}..{} unknown code 7 /900", fault - 30, fault - 15);
        let (events, seen) = found().await;
        assert_eq!(events, ["islanded -15..-2 unknown /900", &fault]);
        // A mark that is older than everything here is moved to the newest reading.
        set_marks(
            server,
            home.site,
            at("2026-01-01T00:00:00Z"),
            at("2026-01-01T00:00:00Z"),
        )
        .await;
        assert_ne!(seen, found().await.1);
        assert_eq!(found().await.1, ts(-2));
        new_events(server, home.site, cookie, "coarse").await;
        store(&storage, noon, [(-1..0, ISLANDED)]).await;
        let (events, seen) = found().await;
        assert_eq!(events, ["islanded -15.. ongoing /900", &fault]);
        assert_eq!(seen, ts(-1));

        // The reading at the mark says that there was nothing. That is in the middle of a step, so it is not enough
        // to look only at what comes after it.
        set_marks(server, home.site, at(NOW), noon + minutes(-13)).await;
        let new = new_events(server, home.site, cookie, "within a step").await;
        assert!(new.is_empty(), "{new:?}");
    })
    .await;
}

#[tokio::test]
async fn only_the_newest_of_very_many_events_are_listed() {
    with_home(NOW, "Asia/Tokyo", async |server, _, cookie, home| {
        let add = "INSERT INTO site_events (site_id, kind, started_at, ended_at, recorded_at)
                   SELECT $1, 'collector_offline', start, start + interval '4 minutes', start
                   FROM generate_series($2::timestamptz - interval '10 minutes' * 502,
                                        $2::timestamptz - interval '10 minutes', '10 minutes') start";
        sqlx::query(add)
            .bind(home.site.0)
            .bind(at("2026-12-24T03:00:00Z").to_sqlx())
            .execute(&server.pool)
            .await
            .unwrap();
        let noon = at("2026-12-24T03:00:00Z");
        record(server, home.site, "device_not_found", noon + minutes(-9000), None).await;
        let answer = list(server, home.site, cookie).await;
        let texts = texts(&answer, noon);
        assert_eq!(texts.len(), 501);
        assert_eq!(texts[0], "collector_offline -10..-6 ended");
        assert_eq!(texts[499], "collector_offline -5000..-4996 ended");
        assert_eq!(texts[500], "device_not_found -9000.. ongoing");
        assert_eq!(answer["truncated"], json!(["collector_offline"]));
    })
    .await;
}

#[tokio::test]
async fn what_was_not_known_at_the_last_look_is_new() {
    with_home(NOW, "Asia/Tokyo", async |server, storage, cookie, home| {
        let noon = at("2026-12-24T03:00:00Z");
        let long_ago = at("2026-12-01T00:00:00Z");
        set_marks(server, home.site, long_ago, long_ago).await;
        let new = async |title: &str| new_events(server, home.site, cookie, title).await;
        assert!(new("nothing").await.is_empty());

        // An event is seen while it goes on. Then it ends.
        store(
            &storage,
            noon,
            [(-300..-200, FINE), (-200..-190, faulty(7))],
        )
        .await;
        record(
            server,
            home.site,
            "device_not_found",
            noon + minutes(-190),
            None,
        )
        .await;
        assert_eq!(new("two events").await.len(), 2);
        look(server, home.site, cookie).await;
        assert!(new("both are seen").await.is_empty());
        store(
            &storage,
            noon,
            [(-190..-180, faulty(7)), (-180..-170, FINE)],
        )
        .await;
        sqlx::query("UPDATE site_events SET ended_at = $1")
            .bind((noon + minutes(-180)).to_sqlx())
            .execute(&server.pool)
            .await
            .unwrap();
        assert!(new("both have ended").await.is_empty());

        // The user looks again, long before the home sends that it was without the grid at that time.
        look(server, home.site, cookie).await;
        store(&storage, noon, [(-170..-160, ISLANDED), (-160..0, FINE)]).await;
        assert_eq!(new("sent later").await, ["islanded -170.5..-160.5 ended"]);
        look(server, home.site, cookie).await;
        assert!(new("seen as well").await.is_empty());
    })
    .await;
}

/// Within the same hour as something that was seen, so that the hours alone do not tell.
#[tokio::test]
async fn something_new_can_also_be_among_the_older_events() {
    with_home(NOW, "Asia/Tokyo", async |server, storage, cookie, home| {
        let start = at("2026-10-01T00:00:00Z");
        store(
            &storage,
            start,
            [
                (-60..5, FINE),
                (5..10, faulty(7)),
                (10..40, FINE),
                (40..50, ISLANDED),
                (50..180, FINE),
            ],
        )
        .await;
        for (mark, expected) in [(-30, 2), (20, 1), (100, 0)] {
            set_marks(server, home.site, at(NOW), start + minutes(mark)).await;
            let new = new_events(server, home.site, cookie, "older").await;
            assert_eq!(new.len(), expected, "{new:?}");
        }
    })
    .await;
}

#[tokio::test]
async fn what_arrives_while_somebody_looks_stays_new() {
    with_home(NOW, "Asia/Tokyo", async |server, storage, cookie, home| {
        let noon = at("2026-12-24T03:00:00Z");
        let long_ago = at("2026-12-01T00:00:00Z");
        set_marks(server, home.site, long_ago, long_ago).await;
        store(&storage, noon, [(-90..-80, faulty(7)), (-80..-70, FINE)]).await;
        record(
            server,
            home.site,
            "collector_offline",
            noon + minutes(-70),
            None,
        )
        .await;
        let shown = list(server, home.site, cookie).await;
        assert_eq!(shown["events"].as_array().unwrap().len(), 2);
        store(&storage, noon, [(-70..-60, ISLANDED), (-60..-50, FINE)]).await;
        record(
            server,
            home.site,
            "device_not_found",
            noon + minutes(-40),
            None,
        )
        .await;
        assert_eq!(see(server, home.site, cookie, &shown["seen"]).await, 204);
        let new = new_events(server, home.site, cookie, "in between").await;
        assert_eq!(new.len(), 2, "{new:?}");
        assert!(new[0].starts_with("device_not_found") && new[1].starts_with("islanded"));
    })
    .await;
}

async fn stored_marks(server: &TestServer, site: SiteId, user: &str) -> [Timestamp; 2] {
    let (events, readings): (jiff_sqlx::Timestamp, jiff_sqlx::Timestamp) = sqlx::query_as(
        "SELECT events_seen_at, readings_seen_at FROM site_members JOIN users ON id = user_id
         WHERE site_id = $1 AND username = $2",
    )
    .bind(site.0)
    .bind(user)
    .fetch_one(&server.pool)
    .await
    .unwrap();
    [events.to_jiff(), readings.to_jiff()]
}

#[tokio::test]
async fn marks_go_only_forward_and_not_beyond_what_there_is() {
    with_home(NOW, "Asia/Tokyo", async |server, storage, cookie, home| {
        let noon = at("2026-12-24T03:00:00Z");
        let start = noon + minutes(-1000);
        set_marks(server, home.site, start, start).await;
        let marks = async || {
            let marks = stored_marks(server, home.site, "alice").await;
            marks.map(|mark| (mark - noon).as_mins())
        };
        let put = async |events: Timestamp, readings: Timestamp| {
            let seen = json!({"events_at": events, "readings_at": readings});
            assert_eq!(see(server, home.site, cookie, &seen).await, 204);
        };
        // There is no reading at all.
        put(noon + minutes(-900), noon + minutes(-900)).await;
        assert_eq!(marks().await, [-900, -1000]);
        store(&storage, noon, [(-100..-50, FINE)]).await;
        put(noon + minutes(-90), noon + minutes(-80)).await;
        assert_eq!(marks().await, [-90, -80]);
        put(noon + minutes(-95), noon + minutes(-85)).await;
        assert_eq!(marks().await, [-90, -80], "back");
        put(Timestamp::MIN, Timestamp::MIN).await;
        assert_eq!(marks().await, [-90, -80], "far back");
        put(noon + minutes(60), noon + minutes(60)).await;
        assert_eq!(marks().await, [0, -51], "the future");
        put(Timestamp::MAX, Timestamp::MAX).await;
        assert_eq!(marks().await, [0, -51], "the end of all time");
        for wrong in [
            json!({}),
            json!({"events_at": noon}),
            json!({"events_at": 1, "readings_at": 1}),
        ] {
            assert_eq!(see(server, home.site, cookie, &wrong).await, 400, "{wrong}");
        }
        assert_eq!(marks().await, [0, -51]);
    })
    .await;
}

/// The one that is stored last is the one that says less.
#[tokio::test]
async fn of_two_looks_at_once_the_later_one_counts() {
    with_home(NOW, "Asia/Tokyo", async |server, storage, cookie, home| {
        let noon = at("2026-12-24T03:00:00Z");
        set_marks(
            server,
            home.site,
            noon + minutes(-1000),
            noon + minutes(-1000),
        )
        .await;
        store(&storage, noon, [(-100..0, FINE)]).await;
        let mut outside = server.outside().await;
        let lock = "BEGIN; SELECT FROM site_members FOR UPDATE";
        sqlx::raw_sql(lock).execute(&mut outside).await.unwrap();
        let seen = |minute| {
            let ts = noon + minutes(minute);
            json!({"events_at": ts, "readings_at": ts})
        };
        let (late, early) = (seen(-10), seen(-50));
        let first = see(server, home.site, cookie, &late);
        let second = async {
            server.wait_for_locks(1).await;
            see(server, home.site, cookie, &early).await
        };
        let unlock = async {
            server.wait_for_locks(2).await;
            sqlx::raw_sql("ROLLBACK")
                .execute(&mut outside)
                .await
                .unwrap();
        };
        let (first, second, ()) = tokio::join!(first, second, unlock);
        assert_eq!((first, second), (204, 204));
        let marks = stored_marks(server, home.site, "alice").await;
        assert_eq!(marks, [noon + minutes(-10); 2]);
    })
    .await;
}

#[tokio::test]
async fn every_member_has_marks_of_their_own() {
    with_home(NOW, "Asia/Tokyo", async |server, storage, cookie, home| {
        let noon = at("2026-12-24T03:00:00Z");
        let bob = server.user("bob").await;
        server.add_viewer(home.site, bob).await;
        let long_ago = at("2026-10-01T00:00:00Z");
        set_marks(server, home.site, long_ago, long_ago).await;
        store(&storage, noon, [(-90..-80, faulty(7)), (-80..0, FINE)]).await;
        record(
            server,
            home.site,
            "collector_offline",
            at(BOUNDARY) + minutes(-90),
            Some(at(BOUNDARY) + minutes(-60)),
        )
        .await;
        let bobs = server.cookie("bob").await;
        assert_eq!(
            new_events(server, home.site, cookie, "alice").await.len(),
            2
        );
        assert_eq!(new_events(server, home.site, &bobs, "bob").await.len(), 2);
        look(server, home.site, cookie).await;
        assert!(
            new_events(server, home.site, cookie, "alice")
                .await
                .is_empty()
        );
        assert_eq!(new_events(server, home.site, &bobs, "bob").await.len(), 2);

        // Somebody who comes only now sees all of it, but nothing is new.
        let carol = server.user("carol").await;
        join(server, home.site, carol, at(NOW)).await;
        let carols = server.cookie("carol").await;
        let shown = list(server, home.site, &carols).await;
        assert_eq!(shown["events"].as_array().unwrap().len(), 1);
        assert!(
            new_events(server, home.site, &carols, "carol")
                .await
                .is_empty()
        );
    })
    .await;
}

/// As the database does it, by the clock of this server.
async fn join(server: &TestServer, site: SiteId, user: UserId, now: Timestamp) {
    server.add_viewer(site, user).await;
    sqlx::query(
        "UPDATE site_members SET events_seen_at = $2, readings_seen_at = $2 WHERE user_id = $1",
    )
    .bind(user.0)
    .bind(now.to_sqlx())
    .execute(&server.pool)
    .await
    .unwrap();
}

/// Made-up times around the boundary and before the present, and somebody who has last looked at any of them.
#[tokio::test]
async fn the_short_question_agrees_with_the_lists() {
    // How often nothing was new, and how often something was.
    let mut news = [0; 2];
    for seed in 1..=4 {
        with_home(NOW, "Asia/Tokyo", async |server, storage, cookie, home| {
            let mut random = Random(seed);
            let noon = at("2026-12-24T03:00:00Z");
            let mut times = Vec::new();
            // The first two are far back in the older list, one so far that it is not known by the minute.
            for (start, length) in [
                (at("2026-09-20T00:00:00Z"), 200),
                (at("2026-10-20T00:00:00Z"), 200),
                (at(BOUNDARY) + minutes(-250), 500),
                (noon + minutes(-300), 300),
            ] {
                let mut minute = 0;
                let mut states = Vec::new();
                while minute < length {
                    let end = (minute + 1 + random.below(40).cast_signed()).min(length);
                    let state = match random.below(10) {
                        0..3 => Some(FINE),
                        3 => Some(ISLANDED),
                        4 => Some(faulty(7)),
                        5 => Some(faulty(9)),
                        6 => Some(faulty(0)),
                        7 => Some(UNKNOWN),
                        _ => None,
                    };
                    states.extend(state.map(|state| (minute..end, state)));
                    times.push(start + minutes(minute));
                    minute = end;
                }
                store(&storage, start, states).await;
            }
            for look in 0..30 {
                // Every other time among the last ones, after which there may be nothing.
                let first = if look % 2 == 0 { 0 } else { times.len() - 6 };
                let index = random.below((times.len() - first) as u64) as usize;
                let time = times[first + index];
                let mark = time + minutes(random.below(9).cast_signed() - 4);
                set_marks(server, home.site, at(NOW), mark).await;
                let title = format!("seed {seed}, last looked at {mark}");
                let new = new_events(server, home.site, cookie, &title).await;
                news[usize::from(!new.is_empty())] += 1;
            }
        })
        .await;
    }
    // Without a database, nothing was asked.
    assert!(
        news == [0; 2] || news.iter().all(|count| *count > 5),
        "{news:?}"
    );
}
