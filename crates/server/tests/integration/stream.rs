//! The stream of a site for browsers.

use std::time::Duration;

use hyper::header::HeaderValue;
use jiff::Timestamp;
use nichikon_protocol::{CollectorMessage, DeviceState, Live, SerialNumber, ServerMessage};
use nichikon_server::{
    ServerConfig, SiteId,
    accounts::{create_collector, revoke_collector},
};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::{TcpSocket, TcpStream},
    time::{Instant, sleep, timeout},
};

use crate::{
    browser::{ACCOUNT, LOGOUT, PASSWORD, login_request, post, site_path},
    common::{
        Client, Log, PATIENCE, TestServer, Values, discharging, hello, live_report, minutes,
        recent_minute, status, with_server,
    },
};

const SHORT: Duration = Duration::from_millis(300);
const GRACE: Duration = Duration::from_millis(600);

fn short_grace(config: &mut ServerConfig) {
    config.live.grace = GRACE;
}

/// A reading of this moment that can be recognised by its power.
fn now_with(pv_power: u16) -> CollectorMessage {
    let values = Values {
        pv_power,
        ..Values::default()
    };
    live_report(vec![values.at(Timestamp::now())])
}

impl Client {
    async fn wait_for_live(&mut self, on: bool) {
        loop {
            match self.receive().await {
                ServerMessage::Live(Live::Start { .. }) if on => return,
                ServerMessage::Live(Live::Stop) if !on => return,
                _ => {}
            }
        }
    }
}

async fn wait_for_viewers(server: &TestServer, site: SiteId, count: usize) {
    let reached = async {
        while server.hub.viewers(site) != count {
            sleep(Duration::from_millis(5)).await;
        }
    };
    let result = timeout(PATIENCE, reached).await;
    result.unwrap_or_else(|_| panic!("{} viewers", server.hub.viewers(site)));
}

#[tokio::test]
async fn a_viewer_gets_the_present_at_once_and_then_every_reading() {
    with_server(short_grace, async |server| {
        let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
        let mut client = server.connect_device(&home.token, 1).await;
        client.send(&status(DeviceState::Found)).await;
        let minute = recent_minute(0);
        client.store(vec![Values::default().at(minute)]).await;

        let opened = Instant::now();
        let mut events = server.watch(home.site, &cookie).await;
        client.wait_for_live(true).await;
        assert!(opened.elapsed() < Duration::from_secs(1));
        for (name, value) in [
            ("content-type", "text/event-stream"),
            ("cache-control", "no-store"),
            ("x-content-type-options", "nosniff"),
            ("x-accel-buffering", "no"),
            ("connection", "close"),
        ] {
            assert_eq!(
                events.headers.get(name),
                Some(&HeaderValue::from_static(value))
            );
        }

        let first = events.next_text().await.unwrap();
        assert!(first.lines().any(|line| line == "retry: 1000"), "{first}");
        assert!(first.lines().any(|line| line == "event: state"), "{first}");
        let data = first.lines().find_map(|line| line.strip_prefix("data: "));
        let state: Value = serde_json::from_str(data.unwrap()).unwrap();
        assert_eq!(state["collector"]["connection"], json!("online"));
        assert_eq!(state["collector"]["device"], json!("found"));
        assert_eq!(state["estimate"], Value::Null);
        let reading = events.expect("reading").await;
        assert_eq!(reading["ts"], json!(minute.to_string()));
        assert_eq!(reading["pv_power_w"], json!(1000));

        for power in [2001, 2002, 2003] {
            client.send(&now_with(power)).await;
            let reading = events.expect("reading").await;
            assert_eq!(reading["pv_power_w"], json!(power));
            assert_eq!(reading["age_s"], json!(0));
        }
        // Late, and older than what has been shown.
        let late = Values::default().at(minute + minutes(-1));
        client.store(vec![late]).await;
        events.expect_nothing(SHORT).await;

        drop(events);
        wait_for_viewers(server, home.site, 0).await;
        let left = Instant::now();
        client.wait_for_live(false).await;
        assert!(left.elapsed() + Duration::from_millis(50) >= GRACE);
    })
    .await;
}

#[tokio::test]
async fn the_first_reading_is_the_newest_one_even_if_it_was_only_shown() {
    with_server(
        |_| {},
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            let mut client = server.connect_device(&home.token, 1).await;
            client
                .store(vec![Values::default().at(recent_minute(-1))])
                .await;
            client.send(&now_with(2001)).await;
            client.store(vec![]).await;
            let mut events = server.watch(home.site, &cookie).await;
            events.expect("state").await;
            assert_eq!(events.expect("reading").await["pv_power_w"], json!(2001));
        },
    )
    .await;
}

#[tokio::test]
async fn the_state_follows_the_collector_and_the_device() {
    with_server(
        |config| {
            config.live.lost_grace = SHORT;
            config.live.start_grace = Duration::ZERO;
        },
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            let mut events = server.watch(home.site, &cookie).await;
            let mut collector = async || {
                let state = events.wait_for("state").await["collector"].clone();
                (state["connection"].clone(), state["device"].clone())
            };
            assert_eq!(collector().await, (json!("offline"), json!("unknown")));
            let mut client = server.connect_device(&home.token, 1).await;
            assert_eq!(collector().await, (json!("online"), json!("unknown")));
            for (state, shown) in [
                (DeviceState::Found, "found"),
                (DeviceState::NotFound, "not_found"),
                (DeviceState::IpChanged, "found"),
                (DeviceState::OtherDeviceFound, "other_device_found"),
            ] {
                client.send(&status(state)).await;
                assert_eq!(collector().await, (json!("online"), json!(shown)));
            }
            // It could come back in a moment. If it does not, viewers hear of that by themselves.
            let device = || json!("other_device_found");
            drop(client);
            assert_eq!(collector().await, (json!("connecting"), device()));
            let lost = Instant::now();
            assert_eq!(collector().await, (json!("offline"), device()));
            assert!(lost.elapsed() < Duration::from_secs(2));
            let mut client = server.connect_device(&home.token, 1).await;
            assert_eq!(collector().await, (json!("online"), device()));
            drop(client);
            assert_eq!(collector().await, (json!("connecting"), device()));
            client = server.connect_device(&home.token, 1).await;
            assert_eq!(collector().await, (json!("online"), device()));
            drop(client);
            assert_eq!(collector().await, (json!("connecting"), device()));
            assert_eq!(collector().await, (json!("offline"), device()));

            // A second collector, and then its token is revoked, which another process could do.
            let (second, token) = create_collector(&server.pool, home.site, "second")
                .await
                .unwrap();
            let mut client = server.connect_device(&token, 1).await;
            assert_eq!(collector().await, (json!("online"), json!("unknown")));
            client.send(&status(DeviceState::Found)).await;
            assert_eq!(collector().await, (json!("online"), json!("found")));
            revoke_collector(&server.pool, second).await.unwrap();
            assert_eq!(
                collector().await,
                (json!("offline"), json!("other_device_found"))
            );
        },
    )
    .await;
}

/// After a restart, the server does not know the collectors yet, but the database does.
#[tokio::test]
async fn after_the_start_of_the_server_known_collectors_are_expected() {
    const START_GRACE: Duration = Duration::from_secs(3);
    let started = Instant::now();
    with_server(
        |config| config.live.start_grace = START_GRACE,
        async |server| {
            let seen = "UPDATE collectors SET last_seen_at = now() WHERE site_id = $1";
            let revoked = "UPDATE collectors SET last_seen_at = now(), revoked_at = now()
                 WHERE site_id = $1";
            let cases = [
                ("alice", Some(seen), "connecting"),
                ("bob", Some(revoked), "offline"),
                ("carol", None, "offline"),
            ];
            let mut streams = Vec::new();
            for (user, change, expected) in cases {
                let (home, cookie) = server.home(user, "Asia/Tokyo").await;
                if let Some(change) = change {
                    let change = sqlx::query(change).bind(home.site.0);
                    change.execute(&server.pool).await.unwrap();
                }
                let mut events = server.watch(home.site, &cookie).await;
                let state = events.expect("state").await;
                assert_eq!(state["collector"]["connection"], json!(expected), "{user}");
                assert_eq!(state["estimate"], Value::Null);
                let current = server.get(&site_path(home.site, "current"), &cookie).await;
                assert_eq!(current.body["collector"], state["collector"], "{user}");
                streams.push(events);
            }
            let state = streams[0].expect("state").await;
            assert_eq!(state["collector"]["connection"], json!("offline"));
            assert!(started.elapsed() >= START_GRACE);
            streams[1].expect_nothing(SHORT).await;
        },
    )
    .await;
}

#[tokio::test]
async fn a_stored_minute_changes_the_estimate() {
    with_server(
        |_| {},
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            let mut client = server.connect_device(&home.token, 1).await;
            // One reading is missing. The oldest one is out of the 15 minutes.
            let mut samples: Vec<_> = (-9..0).map(|at| discharging(recent_minute(at))).collect();
            samples.push(discharging(recent_minute(-17)));
            client.store(samples).await;
            let mut events = server.watch(home.site, &cookie).await;
            assert_eq!(events.expect("state").await["estimate"], Value::Null);
            client.wait_for_live(true).await;

            client.store(vec![discharging(recent_minute(0))]).await;
            let expected = json!({"kind": "empty", "minutes": 240});
            assert_eq!(events.wait_for("state").await["estimate"], expected);
            let current = server.get(&site_path(home.site, "current"), &cookie).await;
            assert_eq!(current.body["estimate"], expected);

            // Without the device, nothing is known about what the battery does.
            client.send(&status(DeviceState::NotFound)).await;
            assert_eq!(events.wait_for("state").await["estimate"], Value::Null);
            client.send(&status(DeviceState::Found)).await;
            assert_eq!(events.wait_for("state").await["estimate"], expected);
            drop(client);
            assert_eq!(events.wait_for("state").await["estimate"], Value::Null);
        },
    )
    .await;
}

#[tokio::test]
async fn viewers_of_one_site_share_live_mode_and_see_nothing_of_others() {
    with_server(short_grace, async |server| {
        let (home, alice) = server.home("alice", "Asia/Tokyo").await;
        let (other, bob) = server.home("bob", "Asia/Tokyo").await;
        let mut client = server.connect_device(&home.token, 1).await;
        let mut other_client = server.connect_device(&other.token, 2).await;
        for client in [&mut client, &mut other_client] {
            client.store(vec![]).await;
        }
        let mut first = server.watch(home.site, &alice).await;
        let mut second = server.watch(home.site, &alice).await;
        let mut foreign = server.watch(other.site, &bob).await;
        assert_eq!(server.hub.viewers(home.site), 2);
        for events in [&mut first, &mut second, &mut foreign] {
            events.expect("state").await;
        }
        client.send(&now_with(2001)).await;
        other_client.send(&now_with(3001)).await;
        for (events, power) in [
            (&mut first, 2001),
            (&mut second, 2001),
            (&mut foreign, 3001),
        ] {
            assert_eq!(events.expect("reading").await["pv_power_w"], json!(power));
            events.expect_nothing(Duration::from_millis(100)).await;
        }

        drop(first);
        wait_for_viewers(server, home.site, 1).await;
        client.wait_for_live(true).await;
        assert_eq!(client.receive_within(GRACE * 2).await, None, "one is left");
        client.send(&now_with(2002)).await;
        assert_eq!(second.expect("reading").await["pv_power_w"], json!(2002));
        drop(second);
        client.wait_for_live(false).await;
    })
    .await;
}

#[tokio::test]
async fn a_stream_ends_after_its_time_and_live_mode_goes_on() {
    with_server(
        |config| {
            config.live.stream_limit = Duration::from_secs(1);
            config.live.stream_ping = Duration::from_millis(400);
        },
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            let mut client = server.connect_device(&home.token, 1).await;
            client.store(vec![]).await;
            let mut events = None;
            for _ in 0..2 {
                let opened = Instant::now();
                // The browser still has the old stream until it opens the next one.
                let events = events.insert(server.watch(home.site, &cookie).await);
                events.expect("state").await;
                assert_eq!(events.expect("ping").await, json!({}));
                events.end().await;
                let time = opened.elapsed();
                assert!((Duration::from_millis(900)..Duration::from_secs(3)).contains(&time));
                assert_eq!(server.hub.viewers(home.site), 0);
            }
            client.wait_for_live(true).await;
            assert_eq!(client.receive_within(SHORT).await, None);
        },
    )
    .await;
}

#[tokio::test]
async fn logging_out_ends_the_streams_of_that_session_at_once() {
    with_server(
        |_| {},
        async |server| {
            let (home, phone) = server.home("alice", "Asia/Tokyo").await;
            let computer = server.cookie("alice").await;
            let mut on_phone = [
                server.watch(home.site, &phone).await,
                server.watch(home.site, &phone).await,
            ];
            let mut on_computer = server.watch(home.site, &computer).await;
            assert_eq!(server.logout(&phone).await.status, 204);
            let started = Instant::now();
            for events in &mut on_phone {
                events.end().await;
            }
            assert!(started.elapsed() < Duration::from_secs(1));
            on_computer.expect("state").await;
            on_computer.expect_nothing(SHORT).await;
            assert_eq!(server.hub.viewers(home.site), 1);

            // A login ends the session that the browser had before.
            server.user("bob").await;
            let mut request = login_request("bob", PASSWORD);
            let headers = request.headers_mut();
            headers.insert("cookie", computer.parse().unwrap());
            assert_eq!(server.request(request).await.status, 200);
            on_computer.end().await;
        },
    )
    .await;
}

#[tokio::test]
async fn losing_access_ends_the_stream_at_once() {
    with_server(
        |_| {},
        async |server| {
            let (home, owner) = server.home("alice", "Asia/Tokyo").await;
            let bob = server.user("bob").await;
            server.add_viewer(home.site, bob).await;
            let viewer = server.cookie("bob").await;
            let mut kept = server.watch(home.site, &owner).await;
            let mut lost = server.watch(home.site, &viewer).await;
            sqlx::query("DELETE FROM site_members WHERE user_id = $1")
                .bind(bob.0)
                .execute(&server.pool)
                .await
                .unwrap();
            server.hub.access_changed(bob);
            let started = Instant::now();
            lost.end().await;
            assert!(started.elapsed() < Duration::from_secs(1));
            kept.expect("state").await;
            kept.expect_nothing(SHORT).await;
            let answer = server.get(&site_path(home.site, "live"), &viewer).await;
            answer.assert_error(404, "not_found");
        },
    )
    .await;
}

/// The browser closes the connection while the session is being deleted, as it does when a page is
/// left. The session ends all the same, and so must the streams.
#[tokio::test]
async fn ending_a_session_is_not_given_up_with_the_request() {
    with_server(
        |_| {},
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            server.user("bob").await;
            let requests = [
                post(LOGOUT).body(String::new()).unwrap(),
                login_request("bob", PASSWORD),
            ];
            let cookies = [cookie, server.cookie("alice").await];
            for (mut request, cookie) in requests.into_iter().zip(&cookies) {
                let headers = request.headers_mut();
                headers.insert("cookie", cookie.parse().unwrap());
                let mut events = server.watch(home.site, cookie).await;
                events.expect("state").await;

                let mut outside = server.outside().await;
                sqlx::raw_sql("BEGIN; SELECT FROM sessions FOR UPDATE")
                    .execute(&mut outside)
                    .await
                    .unwrap();
                tokio::select! {
                    answer = server.request(request) => panic!("{answer:?}"),
                    () = wait_for_lock(server) => {}
                }
                // For the server to notice that the browser is gone.
                sleep(Duration::from_millis(100)).await;
                sqlx::raw_sql("ROLLBACK")
                    .execute(&mut outside)
                    .await
                    .unwrap();
                let released = Instant::now();
                events.end().await;
                assert!(released.elapsed() < Duration::from_secs(1));
                let answer = server.get(ACCOUNT, cookie).await;
                answer.assert_error(401, "unauthenticated");
            }
        },
    )
    .await;
}

/// Waits until a statement of the server waits for a lock.
async fn wait_for_lock(server: &TestServer) {
    let waiting = async {
        let query = "SELECT EXISTS (SELECT FROM pg_stat_activity
             WHERE datname = current_database() AND wait_event_type = 'Lock')";
        while !sqlx::query_scalar::<_, bool>(query)
            .fetch_one(&server.pool)
            .await
            .unwrap()
        {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(PATIENCE, waiting).await.expect("the request waits");
}

#[tokio::test]
async fn a_user_can_have_only_so_many_streams() {
    with_server(
        |config| config.limits.streams_per_user = 2,
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            let bob = server.user("bob").await;
            server.add_viewer(home.site, bob).await;
            let bob = server.cookie("bob").await;
            let on_phone = server.cookie("alice").await;
            let first = server.watch(home.site, &alice).await;
            let _second = server.watch(home.site, &on_phone).await;
            let path = site_path(home.site, "live");
            let refused = server.get(&path, &alice).await;
            refused.assert_error(429, "too_many_streams");
            assert_eq!(server.hub.viewers(home.site), 2);
            let _other = server.watch(home.site, &bob).await;

            // The page is loaded again.
            drop(first);
            let _again = server.watch(home.site, &alice).await;
        },
    )
    .await;
}

/// The session is looked up first and the role after that, so a lock on the roles holds the request
/// in between.
#[tokio::test]
async fn a_logout_while_a_stream_is_being_opened_is_not_missed() {
    with_server(
        |_| {},
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            let mut outside = server.outside().await;
            sqlx::raw_sql("BEGIN; LOCK TABLE site_members")
                .execute(&mut outside)
                .await
                .unwrap();
            let path = site_path(home.site, "live");
            let open = server.get(&path, &cookie);
            let log_out = async {
                wait_for_lock(server).await;
                assert_eq!(server.logout(&cookie).await.status, 204);
                sqlx::raw_sql("ROLLBACK")
                    .execute(&mut outside)
                    .await
                    .unwrap();
            };
            let (answer, ()) = tokio::join!(open, log_out);
            answer.assert_error(401, "unauthenticated");
            assert_eq!(server.hub.viewers(home.site), 0);
        },
    )
    .await;
}

#[tokio::test]
async fn what_identifies_the_device_is_not_shown() {
    let log = Log::capture();
    with_server(
        |_| {},
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            let mut client = server.connect(&home.token).await;
            let CollectorMessage::Hello(mut hello) = hello(Some(0xAB)) else {
                unreachable!()
            };
            hello.serial_number = SerialNumber::new(b"MADE-UP-4711");
            client.send(&CollectorMessage::Hello(hello)).await;
            client.store(vec![discharging(recent_minute(0))]).await;
            let mut events = server.watch(home.site, &cookie).await;
            let mut answers = String::new();
            for _ in 0..2 {
                answers += &events.next_text().await.unwrap();
            }
            let today = "from=2026-12-24&to=2026-12-25";
            for question in [
                "current",
                &format!("power?{today}"),
                &format!("energy?{today}&unit=day"),
            ] {
                let answer = server.get(&site_path(home.site, question), &cookie).await;
                assert_eq!(answer.status, 200);
                answers += &answer.body.to_string();
            }
            let known: Option<String> = sqlx::query_scalar("SELECT serial_number FROM devices")
                .fetch_one(&server.pool)
                .await
                .unwrap();
            assert_eq!(known.as_deref(), Some("MADE-UP-4711"));
            for text in [answers, log.text()] {
                let text = text.to_lowercase();
                assert!(!text.is_empty());
                assert!(!text.contains("made-up-4711") && !text.contains("abababababab"));
            }
        },
    )
    .await;
}

/// Opens a stream over a connection that takes little, and reads nothing but the start.
async fn vanish(server: &TestServer, site: SiteId, cookie: &str) -> TcpStream {
    let socket = TcpSocket::new_v4().unwrap();
    socket.set_recv_buffer_size(4096).unwrap();
    let mut stream = socket.connect(server.addr).await.unwrap();
    let path = site_path(site, "live");
    let request = format!("GET {path} HTTP/1.1\r\nHost: x\r\nCookie: {cookie}\r\n\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut start = [0; 12];
    stream.read_exact(&mut start).await.unwrap();
    assert_eq!(&start, b"HTTP/1.1 200");
    stream
}

#[tokio::test]
async fn a_viewer_that_has_vanished_is_not_counted_for_ever() {
    with_server(
        |config| {
            config.live.stream_limit = Duration::from_secs(2);
            config.limits.message_interval = Duration::ZERO;
        },
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            let mut client = server.connect_device(&home.token, 1).await;
            let opened = Instant::now();
            let mut stream = vanish(server, home.site, &cookie).await;
            while opened.elapsed() < Duration::from_millis(1500) {
                client.send(&now_with(2001)).await;
                sleep(Duration::from_micros(200)).await;
            }
            assert_eq!(server.hub.viewers(home.site), 1);
            wait_for_viewers(server, home.site, 0).await;
            assert!(opened.elapsed() < Duration::from_secs(3));

            // What is left of the connection is closed soon after. The client does not see the end
            // as long as it does not read, but the server then takes nothing from it any more.
            let closed = async {
                while stream.write_all(b"x").await.is_ok() {
                    sleep(Duration::from_millis(20)).await;
                }
            };
            let closed = timeout(Duration::from_secs(4), closed).await;
            closed.expect("the connection is closed");
        },
    )
    .await;
}

#[tokio::test]
async fn stopping_the_server_ends_streams_at_once() {
    let mut open = None;
    let mut stopped = Instant::now();
    with_server(
        |_| {},
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            let mut events = server.watch(home.site, &cookie).await;
            events.expect("state").await;
            let vanished = vanish(server, home.site, &cookie).await;
            open = Some((events, vanished));
            stopped = Instant::now();
        },
    )
    .await;
    if let Some((mut events, _vanished)) = open {
        assert!(
            stopped.elapsed() < Duration::from_secs(1),
            "{:?}",
            stopped.elapsed()
        );
        events.end().await;
    }
}
