//! Adding homes, and what their owners see and change: names, credentials and the device.

use std::time::Duration;

use futures_util::future::join_all;
use hyper::Request;
use jiff::SignedDuration;
use jiff_sqlx::Timestamp as SqlxTimestamp;
use nichikon_protocol::{
    CollectorMessage, DeviceState, RejectCode, SerialNumber, ServerMessage, SwitchDevice,
};
use nichikon_server::{
    SiteId, Token,
    accounts::{create_site, create_user},
};
use serde_json::{Value, json};
use sqlx::Connection as _;
use tokio::time::{sleep, timeout};

use crate::{
    browser::{PASSWORD, SITES, site_path},
    common::{
        Answer, Client, Log, PATIENCE, TestServer, Values, count, device_id, device_status, hello,
        hello_at, live_report, recent_minute, status, with_server,
    },
};

const REVOKED: &str = "the token has been revoked";

fn request(method: &str, path: &str, cookie: &str, body: Option<Value>) -> Request<String> {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("cookie", cookie);
    if body.is_some() {
        request = request.header("content-type", "application/json");
    }
    let body = body.map(|body| body.to_string()).unwrap_or_default();
    request.body(body).unwrap()
}

impl TestServer {
    async fn send(&self, method: &str, path: &str, cookie: &str, body: Option<Value>) -> Answer {
        self.request(request(method, path, cookie, body)).await
    }

    async fn add_home(&self, cookie: &str, name: &str) -> Answer {
        let body = json!({"name": name, "timezone": "Asia/Tokyo"});
        self.send("POST", SITES, cookie, Some(body)).await
    }

    async fn rename(&self, site: SiteId, cookie: &str, name: &str) -> Answer {
        let path = format!("{SITES}/{}", site.0);
        self.send("PATCH", &path, cookie, Some(json!({"name": name})))
            .await
    }

    async fn settings(&self, site: SiteId, cookie: &str) -> Value {
        let answer = self.get(&site_path(site, "settings"), cookie).await;
        assert_eq!(answer.status, 200, "{:?}", answer.body);
        answer.assert_common_headers();
        answer.body
    }

    async fn issue(&self, site: SiteId, cookie: &str, name: &str) -> Answer {
        let path = site_path(site, "collectors");
        self.send("POST", &path, cookie, Some(json!({"name": name})))
            .await
    }

    async fn revoke(&self, site: SiteId, cookie: &str, credential: &Value) -> Answer {
        let path = site_path(site, &format!("collectors/{credential}"));
        self.send("DELETE", &path, cookie, None).await
    }

    async fn release(&self, site: SiteId, cookie: &str, device: &Value) -> Answer {
        let path = site_path(site, &format!("devices/{device}"));
        self.send("DELETE", &path, cookie, None).await
    }

    /// Has the device that a collector has reported registered in place of the present one.
    async fn register(&self, site: SiteId, cookie: &str, key: &Value, replaces: &Value) -> Answer {
        let body = json!({"key": key, "replaces": replaces});
        let path = site_path(site, "devices");
        self.send("POST", &path, cookie, Some(body)).await
    }

    /// The device that a collector has found instead of that of the home.
    async fn other_device(&self, site: SiteId, cookie: &str) -> Value {
        self.settings(site, cookie).await["other_device"].clone()
    }

    /// Connects as a collector that waits for one device and has found another one instead.
    async fn connect_waiting(&self, token: &Token, waits_for: u8, found: u8) -> Client {
        let mut client = self.connect(token).await;
        let mut message = hello(Some(waits_for));
        if let CollectorMessage::Hello(hello) = &mut message {
            hello.can_switch_device = true;
        }
        client.send(&message).await;
        client.send(&other_device_found(found)).await;
        client
    }

    /// Waits until the settings are as expected.
    async fn wait_for(&self, site: SiteId, cookie: &str, is_right: impl Fn(&Value) -> bool) {
        let waiting = async {
            while !is_right(&self.settings(site, cookie).await) {
                sleep(Duration::from_millis(10)).await;
            }
        };
        timeout(PATIENCE, waiting).await.expect("the settings");
    }

    async fn wait_until_offline(&self, site: SiteId) {
        let waiting = async {
            while self.hub.is_online(site) {
                sleep(Duration::from_millis(5)).await;
            }
        };
        timeout(PATIENCE, waiting).await.expect("it is offline");
    }
}

fn other_device_found(device: u8) -> CollectorMessage {
    let mut message = device_status(DeviceState::OtherDeviceFound, Some(device));
    if let CollectorMessage::Status(status) = &mut message {
        status.product_code = Some("NEW-MODEL".to_owned());
        status.serial_number = SerialNumber::new(b"MADE-UP-0002");
    }
    message
}

fn switch(from: u8, to: u8) -> ServerMessage {
    ServerMessage::SwitchDevice(SwitchDevice {
        from: device_id(from),
        to: device_id(to),
    })
}

fn token_of(issued: &Answer) -> Token {
    assert_eq!(issued.status, 201, "{:?}", issued.body);
    Token::parse(issued.body["token"].as_str().unwrap()).unwrap()
}

fn count_of(answers: &[Answer], status: u16) -> usize {
    answers.iter().filter(|a| a.status == status).count()
}

#[tokio::test]
async fn every_user_can_add_homes() {
    with_server(
        |_| {},
        async |server| {
            server.user("alice").await;
            server.user("bob").await;
            let alice = server.cookie("alice").await;
            let bob = server.cookie("bob").await;

            let body = json!({"name": " \u{3000}自宅 \n", "timezone": "asia/tokyo"});
            let added = server.send("POST", SITES, &alice, Some(body)).await;
            added.assert_common_headers();
            let id = added.body["id"].clone();
            let home = json!(
                {"id": id, "name": "自宅", "timezone": "Asia/Tokyo", "role": "owner"}
            );
            assert_eq!((added.status, &added.body), (201, &home));
            let list = server.get(SITES, &alice).await.body;
            assert_eq!(list, json!({"sites": [home]}));
            assert_eq!(server.get(SITES, &bob).await.body, json!({"sites": []}));

            for (name, timezone, code) in [
                ("", "Asia/Tokyo", "invalid_name"),
                (" \u{3000}", "Asia/Tokyo", "invalid_name"),
                ("a\nb", "Asia/Tokyo", "invalid_name"),
                (&"家".repeat(51), "Asia/Tokyo", "invalid_name"),
                ("Cabin", "", "invalid_timezone"),
                ("Cabin", "Mars/Base", "invalid_timezone"),
                ("Cabin", "JST-9", "invalid_timezone"),
                ("Cabin", "../../etc/passwd", "invalid_timezone"),
            ] {
                let body = json!({"name": name, "timezone": timezone});
                let answer = server.send("POST", SITES, &alice, Some(body)).await;
                answer.assert_error(400, code);
            }
            let answer = server.send("POST", SITES, &alice, Some(json!({}))).await;
            answer.assert_error(400, "invalid_request");
            // Nobody could tell them apart. Those of others are another matter.
            let twice = server.add_home(&alice, "自宅 ").await;
            twice.assert_error(409, "name_taken");
            let twice = server.add_home(&alice, "自\u{200b}宅").await;
            twice.assert_error(409, "name_taken");
            assert_eq!(server.add_home(&bob, "自宅").await.status, 201);
            for name in ["Home", "home"] {
                assert_eq!(server.add_home(&alice, name).await.status, 201);
            }
            assert_eq!(server.add_home(&alice, &"家".repeat(50)).await.status, 201);
            server
                .add_home("", "Cabin")
                .await
                .assert_error(401, "unauthenticated");
        },
    )
    .await;
}

#[tokio::test]
async fn a_user_can_have_ten_homes() {
    with_server(
        |_| {},
        async |server| {
            let alice = server.user("alice").await;
            server.user("bob").await;
            let (cookie, bob) = (server.cookie("alice").await, server.cookie("bob").await);
            // The same request twice at the same time leaves one home.
            let twice = join_all([(); 2].map(|()| server.add_home(&cookie, "Home"))).await;
            assert_eq!((count_of(&twice, 201), count_of(&twice, 409)), (1, 1));
            for number in 2..=8 {
                let added = server.add_home(&cookie, &format!("Home {number}")).await;
                assert_eq!(added.status, 201);
            }
            // One that is shared does not count.
            let shared = server.add_home(&bob, "Shared").await.body["id"].as_i64();
            server.add_viewer(SiteId(shared.unwrap()), alice).await;
            let names: Vec<_> = (0..6).map(|number| format!("Last {number}")).collect();
            let last = join_all(names.iter().map(|name| server.add_home(&cookie, name))).await;
            assert_eq!((count_of(&last, 201), count_of(&last, 409)), (2, 4));
            let refused = last.iter().find(|answer| answer.status == 409).unwrap();
            refused.assert_error(409, "too_many_sites");
            // It holds for the command as well.
            let answer = create_site(&server.pool, "alice", "One more", "Asia/Tokyo").await;
            assert!(answer.unwrap_err().to_string().contains("at most 10"));
            assert_eq!(server.add_home(&bob, "Home").await.status, 201);
        },
    )
    .await;
}

#[tokio::test]
async fn a_user_who_is_deleted_meanwhile_gets_no_home() {
    with_server(
        |_| {},
        async |server| {
            server.user("alice").await;
            let cookie = server.cookie("alice").await;
            let mut outside = server.outside().await;
            let mut blocker = outside.begin().await.unwrap();
            sqlx::query("DELETE FROM users")
                .execute(&mut *blocker)
                .await
                .unwrap();
            let release = async {
                server.wait_for_locks(1).await;
                blocker.commit().await.unwrap();
            };
            let (answer, ()) = tokio::join!(server.add_home(&cookie, "Home"), release);
            answer.assert_error(401, "unauthenticated");
        },
    )
    .await;
}

/// Not left to chance: both requests have begun before either can go on.
#[tokio::test]
async fn the_limits_hold_for_requests_at_the_same_time() {
    with_server(
        |_| {},
        async |server| {
            // One home and one credential.
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            for number in 2..=9 {
                let added = server.add_home(&cookie, &format!("Home {number}")).await;
                assert_eq!(added.status, 201);
                token_of(&server.issue(home.site, &cookie, "Raspberry Pi").await);
            }
            let mut outside = server.outside().await;
            let mut blocker = outside.begin().await.unwrap();
            for lock in [
                "SELECT FROM users FOR NO KEY UPDATE",
                "SELECT FROM sites FOR NO KEY UPDATE",
            ] {
                sqlx::query(lock).execute(&mut *blocker).await.unwrap();
            }
            let release = async {
                server.wait_for_locks(4).await;
                blocker.commit().await.unwrap();
            };
            let (first, second, third, fourth, ()) = tokio::join!(
                server.add_home(&cookie, "First"),
                server.add_home(&cookie, "Second"),
                server.issue(home.site, &cookie, "First"),
                server.issue(home.site, &cookie, "Second"),
                release
            );
            for (pair, code) in [
                ([first, second], "too_many_sites"),
                ([third, fourth], "too_many_collectors"),
            ] {
                assert_eq!(count_of(&pair, 201), 1);
                let refused = pair.iter().find(|answer| answer.status != 201).unwrap();
                refused.assert_error(409, code);
            }
        },
    )
    .await;
}

#[tokio::test]
async fn only_owners_change_a_home_or_see_its_settings() {
    with_server(
        |_| {},
        async |server| {
            let (home, owner) = server.home("alice", "Asia/Tokyo").await;
            let viewer = server.user("bob").await;
            server.add_viewer(home.site, viewer).await;
            create_user(&server.pool, "admin", PASSWORD, true)
                .await
                .unwrap();
            let mut client = server.connect_device(&home.token, 1).await;
            client.store(vec![]).await;
            drop(client);
            server.wait_until_offline(home.site).await;
            let before = server.settings(home.site, &owner).await;
            let device = &before["device"]["id"];

            let at = |site: i64| {
                let name = Some(json!({"name": "New"}));
                [
                    ("PATCH", format!("{SITES}/{site}"), name.clone()),
                    ("GET", format!("{SITES}/{site}/settings"), None),
                    ("POST", format!("{SITES}/{site}/collectors"), name),
                    (
                        "DELETE",
                        format!("{SITES}/{site}/collectors/{}", home.collector.0),
                        None,
                    ),
                    ("DELETE", format!("{SITES}/{site}/devices/{device}"), None),
                    (
                        "POST",
                        format!("{SITES}/{site}/devices"),
                        Some(json!({"key": "", "replaces": device})),
                    ),
                ]
            };
            let (viewer, admin) = (server.cookie("bob").await, server.cookie("admin").await);
            for (cookie, status, code) in [
                ("", 401, "unauthenticated"),
                (&viewer, 403, "not_owner"),
                (&admin, 404, "not_found"),
            ] {
                for (method, path, body) in at(home.site.0) {
                    let answer = server.send(method, &path, cookie, body).await;
                    answer.assert_error(status, code);
                }
            }
            // One that does not exist looks the same as one of somebody else, also to an owner.
            for (method, path, body) in at(home.site.0 + 1) {
                let answer = server.send(method, &path, &owner, body).await;
                answer.assert_error(404, "not_found");
            }
            // Another web site cannot do any of it in the name of the owner.
            for (method, path, body) in at(home.site.0) {
                if method != "GET" {
                    let mut request = request(method, &path, &owner, body);
                    let origin = "cross-site".parse().unwrap();
                    request.headers_mut().insert("sec-fetch-site", origin);
                    let answer = server.request(request).await;
                    answer.assert_error(403, "forbidden_origin");
                }
            }
            // Everything has a single address.
            for path in [
                format!("collectors/0{}", home.collector.0),
                format!("collectors/+{}", home.collector.0),
                "collectors/x".to_owned(),
                format!("devices/0{device}"),
                "devices/99999999999999999999".to_owned(),
            ] {
                let path = site_path(home.site, &path);
                let answer = server.send("DELETE", &path, &owner, None).await;
                answer.assert_error(404, "not_found");
            }
            assert_eq!(
                server.settings(home.site, &owner).await["device"],
                before["device"]
            );
            assert_eq!(
                server.settings(home.site, &owner).await["site"],
                before["site"]
            );
            assert_eq!(
                server.settings(home.site, &owner).await["credentials"][0]["id"],
                home.collector.0
            );
        },
    )
    .await;
}

#[tokio::test]
async fn a_new_name_is_seen_by_everybody() {
    with_server(
        |_| {},
        async |server| {
            let (home, owner) = server.home("alice", "Asia/Tokyo").await;
            let bob = server.user("bob").await;
            server.add_viewer(home.site, bob).await;
            let viewer = server.cookie("bob").await;
            assert_eq!(server.add_home(&owner, "Cabin").await.status, 201);

            let renamed = server.rename(home.site, &owner, " 実家 ").await;
            let expected = json!({"id": home.site.0, "name": "実家", "timezone": "Asia/Tokyo",
                                  "role": "owner"});
            assert_eq!((renamed.status, &renamed.body), (200, &expected));
            let list = server.get(SITES, &viewer).await.body;
            assert_eq!(list["sites"][0]["name"], "実家");
            let current = server.get(&site_path(home.site, "current"), &viewer).await;
            assert_eq!(current.body["site"]["name"], "実家");

            // To the name that it has.
            assert_eq!(server.rename(home.site, &owner, "実家").await.status, 200);
            let taken = server.rename(home.site, &owner, "Cabin").await;
            taken.assert_error(409, "name_taken");
            let taken = server.rename(home.site, &owner, "Cabin\u{fe0f}").await;
            taken.assert_error(409, "name_taken");
            let empty = server.rename(home.site, &owner, " ").await;
            empty.assert_error(400, "invalid_name");
            // The time zone cannot be changed, and nobody is left to believe that it was.
            let path = format!("{SITES}/{}", home.site.0);
            let body = json!({"timezone": "Europe/Paris"});
            let answer = server.send("PATCH", &path, &owner, Some(body)).await;
            answer.assert_error(400, "invalid_request");
        },
    )
    .await;
}

#[tokio::test]
async fn an_issued_credential_works_until_it_is_revoked() {
    let log = Log::capture();
    with_server(
        |_| {},
        async |server| {
            server.user("alice").await;
            let cookie = server.cookie("alice").await;
            let site = server.add_home(&cookie, "Home").await.body["id"].as_i64();
            let site = SiteId(site.unwrap());
            let empty = server.settings(site, &cookie).await;
            assert_eq!(empty["credentials"], json!([]));
            assert_eq!(empty["has_reading"], json!(false));

            let issued = server.issue(site, &cookie, " Raspberry Pi ").await;
            issued.assert_common_headers();
            let token = token_of(&issued);
            let id = &issued.body["id"];
            let settings = server.settings(site, &cookie).await;
            assert!(!settings.to_string().contains(token.expose()));
            let credential = &settings["credentials"][0];
            assert_eq!(credential["name"], "Raspberry Pi");
            let unused = json!([null, "offline", null, "unknown"]);
            let of = |credential: &Value| {
                let fields = ["last_seen_at", "connection", "version", "device"];
                json!(fields.map(|field| credential[field].clone()))
            };
            assert_eq!(of(credential), unused);

            let mut client = server.connect_device(&token, 1).await;
            client.send(&status(DeviceState::Found)).await;
            // Only shown and not stored, but it is a reading.
            let now = jiff::Timestamp::now();
            client
                .send(&live_report(vec![Values::default().at(now)]))
                .await;
            server
                .wait_for(site, &cookie, |settings| settings["has_reading"] == true)
                .await;
            let settings = server.settings(site, &cookie).await;
            let credential = &settings["credentials"][0];
            assert_eq!(credential["connection"], "online");
            assert_eq!(credential["device"], "found");
            assert!(credential["last_seen_at"].is_string() && credential["version"].is_string());

            assert_eq!(server.revoke(site, &cookie, id).await.status, 204);
            assert_eq!(client.closed().await, (1008, REVOKED.to_owned()));
            let settings = server.settings(site, &cookie).await;
            assert_eq!(settings["credentials"], json!([]));
            let authorization = format!("Bearer {}", token.expose());
            assert!(server.try_connect(&authorization).await.is_err());
            // Whoever revokes it twice has what they want. It does not count as the last one then.
            let revoked_at = async || -> SqlxTimestamp {
                let query = sqlx::query_scalar("SELECT revoked_at FROM collectors");
                query.fetch_one(&server.pool).await.unwrap()
            };
            let before = revoked_at().await;
            assert_eq!(server.revoke(site, &cookie, id).await.status, 204);
            assert_eq!(revoked_at().await, before);
            let text = log.text();
            assert!(text.contains("token issued"), "{text}");
            assert!(!text.contains(token.expose()));
        },
    )
    .await;
}

#[tokio::test]
async fn viewers_learn_at_once_that_a_credential_is_gone() {
    with_server(
        |_| {},
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            let mut client = server.connect_device(&home.token, 1).await;
            client.store(vec![]).await;
            drop(client);
            server.wait_until_offline(home.site).await;
            let mut events = server.watch(home.site, &cookie).await;
            let state = events.expect("state").await;
            assert!(state["collector"]["last_seen_at"].is_string());
            // There is no connection whose end could tell them.
            let id = json!(home.collector.0);
            assert_eq!(server.revoke(home.site, &cookie, &id).await.status, 204);
            let state = events.expect("state").await;
            assert!(state["collector"]["last_seen_at"].is_null());
        },
    )
    .await;
}

#[tokio::test]
async fn a_credential_can_be_revoked_while_its_collector_connects() {
    with_server(
        |_| {},
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            let mut client = server.connect(&home.token).await;
            let (id, hello) = (json!(home.collector.0), hello(Some(1)));
            // The connection exists, and the collector has not said hello.
            let (answer, ()) =
                tokio::join!(server.revoke(home.site, &cookie, &id), client.send(&hello));
            assert_eq!(answer.status, 204);
            assert_eq!(client.closed().await, (1008, REVOKED.to_owned()));
            assert!(!server.hub.is_online(home.site));
        },
    )
    .await;
}

#[tokio::test]
async fn credentials_of_another_home_are_out_of_reach() {
    with_server(
        |_| {},
        async |server| {
            let (alices, alice) = server.home("alice", "Asia/Tokyo").await;
            let (bobs, _) = server.home("bob", "Asia/Tokyo").await;
            let mut client = server.connect_device(&bobs.token, 1).await;
            client.store(vec![]).await;
            let credential = json!(bobs.collector.0);
            let answer = server.revoke(alices.site, &alice, &credential).await;
            answer.assert_error(404, "not_found");
            client.store(vec![]).await;

            // The same goes for the device, when nothing else is in the way.
            drop(client);
            server.wait_until_offline(bobs.site).await;
            let devices = "SELECT id FROM devices WHERE site_id = $1 AND released_at IS NULL";
            let devices = sqlx::query_scalar::<_, i64>(devices).bind(bobs.site.0);
            let device = devices.fetch_one(&server.pool).await.unwrap();
            let answer = server.release(alices.site, &alice, &json!(device)).await;
            answer.assert_error(404, "not_found");
            let bob = server.cookie("bob").await;
            let settings = server.settings(bobs.site, &bob).await;
            assert_eq!(settings["device"]["id"], device);
        },
    )
    .await;
}

#[tokio::test]
async fn a_home_can_have_ten_credentials() {
    with_server(
        |_| {},
        async |server| {
            // It has one already.
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            for _ in 0..7 {
                token_of(&server.issue(home.site, &cookie, "Same name").await);
            }
            let last = (0..5).map(|_| server.issue(home.site, &cookie, "Last"));
            let last = join_all(last).await;
            assert_eq!((count_of(&last, 201), count_of(&last, 409)), (2, 3));
            let refused = last.iter().find(|answer| answer.status == 409).unwrap();
            refused.assert_error(409, "too_many_collectors");
            for name in ["", "a\nb", &"x".repeat(51)] {
                let answer = server.issue(home.site, &cookie, name).await;
                answer.assert_error(400, "invalid_name");
            }
            // Revoked ones make room, and only the last of them are kept.
            for _ in 0..15 {
                let id = json!(home.collector.0);
                server.revoke(home.site, &cookie, &id).await;
                let settings = server.settings(home.site, &cookie).await;
                let credentials = settings["credentials"].as_array().unwrap();
                let oldest = credentials[0]["id"].clone();
                assert_eq!(server.revoke(home.site, &cookie, &oldest).await.status, 204);
                token_of(&server.issue(home.site, &cookie, "Next").await);
            }
            let settings = server.settings(home.site, &cookie).await;
            assert_eq!(settings["credentials"].as_array().unwrap().len(), 9);
            assert_eq!(count(&server.pool, "collectors", home.site).await, 19);
            // Those that were revoked last are kept.
            let revoked = "SELECT id FROM collectors WHERE revoked_at IS NOT NULL ORDER BY id";
            let revoked: Vec<i64> = sqlx::query_scalar(revoked)
                .fetch_all(&server.pool)
                .await
                .unwrap();
            let oldest = settings["credentials"][0]["id"].as_i64().unwrap();
            assert!(revoked.iter().all(|id| *id < oldest));
            assert_eq!(revoked.last(), Some(&(oldest - 1)));
            assert!(revoked[0] > home.collector.0 + 1, "{revoked:?}");

            // The oldest is first, wherever the table has it. A change of a column with an index moves it.
            let ids = |settings: &Value| -> Vec<i64> {
                let credentials = settings["credentials"].as_array().unwrap();
                credentials
                    .iter()
                    .map(|c| c["id"].as_i64().unwrap())
                    .collect()
            };
            let before = ids(&settings);
            assert!(before.is_sorted());
            sqlx::query("UPDATE collectors SET token_hash = sha256(token_hash) WHERE id = $1")
                .bind(oldest)
                .execute(&server.pool)
                .await
                .unwrap();
            assert_eq!(ids(&server.settings(home.site, &cookie).await), before);
        },
    )
    .await;
}

#[tokio::test]
async fn the_device_is_shown_to_the_owner_only() {
    let log = Log::capture();
    with_server(
        |_| {},
        async |server| {
            let (home, owner) = server.home("alice", "Asia/Tokyo").await;
            let bob = server.user("bob").await;
            server.add_viewer(home.site, bob).await;
            let viewer = server.cookie("bob").await;
            let mut message = hello(Some(1));
            if let CollectorMessage::Hello(hello) = &mut message {
                hello.serial_number = SerialNumber::new(b"MADE-UP-0001");
                hello.product_code = Some("MADE-UP-MODEL".to_owned());
            }
            let mut client = server.connect(&home.token).await;
            client.introduce(&message).await;
            client
                .store(vec![Values::default().at(recent_minute(-1))])
                .await;

            let device = &server.settings(home.site, &owner).await["device"];
            assert_eq!(device["serial_number"], "MADE-UP-0001");
            assert_eq!(device["product_code"], "MADE-UP-MODEL");
            assert!(device["bound_at"].is_string());
            for cookie in [&owner, &viewer] {
                let mut texts = vec![
                    server.get(SITES, cookie).await.body.to_string(),
                    server
                        .get(&site_path(home.site, "current"), cookie)
                        .await
                        .body
                        .to_string(),
                ];
                let mut events = server.watch(home.site, cookie).await;
                texts.push(events.expect("state").await.to_string());
                texts.push(events.expect("reading").await.to_string());
                for text in texts {
                    assert!(!text.contains("MADE-UP"), "{text}");
                }
            }
            let refused = server.get(&site_path(home.site, "settings"), &viewer).await;
            refused.assert_error(403, "not_owner");
            assert!(!log.text().contains("MADE-UP"));
        },
    )
    .await;
}

#[tokio::test]
async fn a_replaced_device_can_be_released_by_the_owner() {
    with_server(
        |_| {},
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            let (other, _) = server.home("bob", "Asia/Tokyo").await;
            let mut client = server.connect_device(&home.token, 1).await;
            client
                .store(vec![Values::default().at(recent_minute(-3))])
                .await;
            let old = server.settings(home.site, &cookie).await["device"]["id"].clone();

            // While readings arrive, the same device would come back at once.
            let (answer, ()) = tokio::join!(
                server.release(home.site, &cookie, &old),
                client.store(vec![Values::default().at(recent_minute(-2))])
            );
            answer.assert_error(409, "collector_connected");
            assert_eq!(
                server.settings(home.site, &cookie).await["device"]["id"],
                old
            );
            assert_eq!(count(&server.pool, "samples_1m", home.site).await, 2);

            drop(client);
            server.wait_until_offline(home.site).await;
            for _ in 0..2 {
                assert_eq!(server.release(home.site, &cookie, &old).await.status, 204);
            }
            let settings = server.settings(home.site, &cookie).await;
            assert_eq!(settings["device"], Value::Null);
            assert_eq!(settings["has_reading"], true, "the readings stay");
            assert_eq!(count(&server.pool, "samples_1m", home.site).await, 2);

            let mut client = server.connect_device(&home.token, 2).await;
            client
                .store(vec![Values::default().at(recent_minute(-1))])
                .await;
            let new = server.settings(home.site, &cookie).await["device"]["id"].clone();
            assert!(new != old && new.is_i64());
            // A page that still shows the old one does no harm, whether or not the collector is there.
            assert_eq!(server.release(home.site, &cookie, &old).await.status, 204);
            drop(client);
            server.wait_until_offline(home.site).await;
            assert_eq!(server.release(home.site, &cookie, &old).await.status, 204);
            assert_eq!(
                server.settings(home.site, &cookie).await["device"]["id"],
                new
            );
            // The old one is free for somebody else.
            let mut client = server.connect_device(&other.token, 1).await;
            client.store(vec![]).await;
        },
    )
    .await;
}

#[tokio::test]
async fn the_owner_sees_why_a_device_is_refused() {
    with_server(
        |_| {},
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            let (other, others) = server.home("bob", "Asia/Tokyo").await;
            let refused = async || {
                let settings = server.settings(home.site, &cookie).await;
                settings["refused_device"].clone()
            };
            assert_eq!(refused().await, Value::Null);
            server
                .connect_device(&other.token, 1)
                .await
                .store(vec![])
                .await;
            server.wait_until_offline(other.site).await;

            let mut client = server.connect_device(&home.token, 1).await;
            assert_eq!(client.refused().await.code, RejectCode::DeviceMismatch);
            assert_eq!(refused().await, "other_site");
            // Not a word about which one.
            let text = server.settings(home.site, &cookie).await.to_string();
            assert!(
                !text.contains("bob") && !text.contains("\"site_id\""),
                "{text}"
            );
            let device = server.settings(other.site, &others).await["device"]["id"].clone();
            let released = server.release(other.site, &others, &device).await;
            assert_eq!(released.status, 204);
            assert_eq!(
                refused().await,
                Value::Null,
                "nothing speaks against it now"
            );

            server
                .connect_device(&home.token, 1)
                .await
                .store(vec![])
                .await;
            let mut client = server.connect_device(&home.token, 2).await;
            assert_eq!(client.refused().await.code, RejectCode::DeviceMismatch);
            assert_eq!(refused().await, "other_device");
            server
                .connect_device(&home.token, 1)
                .await
                .store(vec![])
                .await;
            assert_eq!(refused().await, Value::Null);
        },
    )
    .await;
}

#[tokio::test]
async fn the_owner_sees_why_a_collector_cannot_connect() {
    with_server(
        |_| {},
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            let (other, others) = server.home("bob", "Asia/Tokyo").await;
            let reason = async |site, cookie: &str| {
                let settings = server.settings(site, cookie).await;
                let refused = &settings["refused_connection"];
                assert_eq!(refused.is_null(), refused["at"].is_null());
                refused["reason"].clone()
            };
            assert_eq!(reason(home.site, &cookie).await, Value::Null);
            let with_protocol = |protocol| {
                let mut message = hello(Some(1));
                if let CollectorMessage::Hello(hello) = &mut message {
                    hello.protocol = protocol;
                }
                message
            };
            let late = jiff::Timestamp::now() - SignedDuration::from_mins(5);
            for (message, expected) in [
                (with_protocol(0), "collector_too_old"),
                (with_protocol(2), "collector_too_new"),
                (hello_at(late, Some(1)), "clock_skew"),
            ] {
                let mut client = server.connect(&home.token).await;
                client.send(&message).await;
                client.refused().await;
                assert_eq!(reason(home.site, &cookie).await, expected);
            }
            // Over as soon as one is accepted.
            server
                .connect_device(&home.token, 1)
                .await
                .store(vec![])
                .await;
            assert_eq!(reason(home.site, &cookie).await, Value::Null);

            let id = json!(home.collector.0);
            assert_eq!(server.revoke(home.site, &cookie, &id).await.status, 204);
            let authorization = format!("Bearer {}", home.token.expose());
            assert!(server.try_connect(&authorization).await.is_err());
            assert_eq!(reason(home.site, &cookie).await, "token_revoked");
            assert_eq!(reason(other.site, &others).await, Value::Null);
        },
    )
    .await;
}

#[tokio::test]
async fn the_owner_changes_to_a_new_device_with_one_request() {
    let log = Log::capture();
    with_server(
        |_| {},
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            let mut client = server.connect_device(&home.token, 1).await;
            client
                .store(vec![Values::default().at(recent_minute(-3))])
                .await;
            let old = server.settings(home.site, &cookie).await["device"]["id"].clone();
            drop(client);

            let mut client = server.connect_waiting(&home.token, 1, 2).await;
            client.store(vec![]).await;
            let settings = server.settings(home.site, &cookie).await;
            let other = &settings["other_device"];
            assert_eq!(other["product_code"], "NEW-MODEL");
            assert_eq!(other["serial_number"], "MADE-UP-0002");
            assert_eq!(other["registration"], "possible");
            let text = settings.to_string().to_uppercase();
            assert!(!text.contains(&device_id(2).to_string().to_uppercase()));

            // Nothing happens by itself, nor if the page shows something that is over.
            for (key, replaces) in [
                (&json!("0123"), &old),
                (&other["key"], &Value::Null),
                (&other["key"], &json!(old.as_i64().unwrap() + 1)),
            ] {
                let answer = server.register(home.site, &cookie, key, replaces).await;
                answer.assert_error(409, "device_changed");
            }
            let path = site_path(home.site, "devices");
            for body in [json!({"key": other["key"]}), json!({"replaces": old})] {
                let answer = server.send("POST", &path, &cookie, Some(body)).await;
                answer.assert_error(400, "invalid_request");
            }
            client.store(vec![]).await;
            assert_eq!(
                server.settings(home.site, &cookie).await["device"]["id"],
                old
            );

            let answers =
                [(); 2].map(|()| server.register(home.site, &cookie, &other["key"], &old));
            for answer in join_all(answers).await {
                assert_eq!(answer.status, 204, "{:?}", answer.body);
            }
            assert_eq!(client.receive().await, switch(1, 2));
            let settings = server.settings(home.site, &cookie).await;
            let new = settings["device"]["id"].clone();
            assert!(new.is_i64() && new != old);
            assert_eq!(settings["device"]["serial_number"], "MADE-UP-0002");
            assert_eq!(settings["other_device"], Value::Null);
            // It may still have something of the old device.
            while let Some(message) = client.receive_within(Duration::from_millis(50)).await {
                assert_eq!(message, switch(1, 2));
            }
            client
                .store(vec![Values::default().at(recent_minute(-2))])
                .await;
            client
                .send(&device_status(DeviceState::Found, Some(2)))
                .await;
            client
                .store(vec![Values::default().at(recent_minute(-1))])
                .await;
            assert_eq!(count(&server.pool, "samples_1m", home.site).await, 3);
            // The page of a second browser, a while later.
            let answer = server
                .register(home.site, &cookie, &other["key"], &old)
                .await;
            assert_eq!(answer.status, 204);
            assert_eq!(
                server.settings(home.site, &cookie).await["device"]["id"],
                new
            );
            // The old one was released, so another home can have it.
            let (bobs, _) = server.home("bob", "Asia/Tokyo").await;
            server
                .connect_device(&bobs.token, 1)
                .await
                .store(vec![])
                .await;
            let text = log.text().to_uppercase();
            assert!(text.contains("DEVICE REPLACED"));
            assert!(!text.contains("MADE-UP"));
            assert!(!text.contains(&device_id(2).to_string().to_uppercase()));
        },
    )
    .await;
}

/// The message can be lost, and there can be a second collector that has to be told too.
#[tokio::test]
async fn a_collector_is_told_of_the_new_device_until_it_knows() {
    with_server(
        |_| {},
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            server
                .connect_device(&home.token, 1)
                .await
                .store(vec![])
                .await;
            let mut client = server.connect_waiting(&home.token, 1, 2).await;
            client.store(vec![]).await;
            let settings = server.settings(home.site, &cookie).await;
            let (key, old) = (&settings["other_device"]["key"], &settings["device"]["id"]);
            // The connection ends while the owner reads the question.
            drop(client);
            server.wait_until_offline(home.site).await;
            assert_eq!(server.other_device(home.site, &cookie).await, Value::Null);
            assert_eq!(
                server.register(home.site, &cookie, key, old).await.status,
                204
            );

            for _ in 0..2 {
                let mut client = server.connect_waiting(&home.token, 1, 2).await;
                assert_eq!(client.receive().await, switch(1, 2));
                assert_eq!(server.other_device(home.site, &cookie).await, Value::Null);
            }
            let second = token_of(&server.issue(home.site, &cookie, "Second").await);
            let mut client = server.connect_waiting(&second, 1, 2).await;
            assert_eq!(client.receive().await, switch(1, 2));
            // An old one would not know what that means.
            let mut client = server.connect(&home.token).await;
            client.send(&hello(Some(1))).await;
            client.send(&other_device_found(2)).await;
            client.report(vec![]).await;
            let code = RejectCode::Other("device_unknown".to_owned());
            assert_eq!(client.refused().await.code, code);
            // Not if it has changed already, nor for a device that is not that of the home.
            let mut client = server.connect_waiting(&home.token, 2, 2).await;
            client.store(vec![]).await;
            let mut client = server.connect_waiting(&home.token, 1, 3).await;
            client.report(vec![]).await;
            assert_eq!(client.refused().await.code, code);
        },
    )
    .await;
}

/// It does not know the message, and is not sent it. What it remembers has to be deleted by hand. Then
/// it reads the new device, and only that has to be registered.
#[tokio::test]
async fn the_device_of_an_old_collector_can_be_changed_as_well() {
    with_server(
        |_| {},
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            let mut client = server.connect_device(&home.token, 1).await;
            client.send(&other_device_found(2)).await;
            client.store(vec![]).await;
            let other = server.other_device(home.site, &cookie).await;
            assert_eq!(other["registration"], "by_hand");
            let old = server.settings(home.site, &cookie).await["device"]["id"].clone();
            let answer = server
                .register(home.site, &cookie, &other["key"], &old)
                .await;
            answer.assert_error(409, "device_changed");
            client.store(vec![]).await;

            let mut client = server.connect(&home.token).await;
            client.send(&hello(None)).await;
            client
                .send(&device_status(DeviceState::Found, Some(2)))
                .await;
            assert_eq!(client.refused().await.code, RejectCode::DeviceMismatch);
            server.wait_until_offline(home.site).await;
            // It is not connected, but reads the device and comes back.
            let other = server.other_device(home.site, &cookie).await;
            assert_eq!(other["registration"], "possible");
            let answer = server
                .register(home.site, &cookie, &other["key"], &old)
                .await;
            assert_eq!(answer.status, 204);
            let settings = server.settings(home.site, &cookie).await;
            assert_eq!(
                (&settings["refused_device"], &settings["other_device"]),
                (&Value::Null, &Value::Null)
            );
            let mut client = server.connect(&home.token).await;
            client.send(&hello(Some(2))).await;
            client.store(vec![]).await;
        },
    )
    .await;
}

#[tokio::test]
async fn a_device_is_not_replaced_while_it_is_read() {
    with_server(
        |_| {},
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            let second = token_of(&server.issue(home.site, &cookie, "Second").await);
            let mut reader = server.connect_device(&home.token, 1).await;
            reader.store(vec![]).await;
            let old = server.settings(home.site, &cookie).await["device"]["id"].clone();
            let mut waiting = server.connect_waiting(&second, 1, 2).await;
            waiting.store(vec![]).await;
            let other = server.other_device(home.site, &cookie).await;
            assert_eq!(other["registration"], "device_in_use");
            let register = async || {
                server
                    .register(home.site, &cookie, &other["key"], &old)
                    .await
            };
            register().await.assert_error(409, "device_changed");

            // Not any more when that one is gone. When it comes back, it is told as well.
            drop(reader);
            let is_possible =
                |settings: &Value| settings["other_device"]["registration"] == "possible";
            server.wait_for(home.site, &cookie, is_possible).await;
            assert_eq!(register().await.status, 204);
            assert_eq!(waiting.receive().await, switch(1, 2));
            let mut reader = server.connect_waiting(&home.token, 1, 2).await;
            assert_eq!(reader.receive().await, switch(1, 2));
            // One that knows nothing better reads the wrong one, and is not asked for until it has gone.
            let mut wrong = server.connect_device(&second, 1).await;
            assert_eq!(wrong.refused().await.code, RejectCode::DeviceMismatch);
        },
    )
    .await;
}

#[tokio::test]
async fn a_device_of_another_home_cannot_be_registered() {
    with_server(
        |_| {},
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            let (bobs, bob) = server.home("bob", "Asia/Tokyo").await;
            server
                .connect_device(&home.token, 1)
                .await
                .store(vec![])
                .await;
            let mut client = server.connect_waiting(&home.token, 1, 2).await;
            client.store(vec![]).await;
            let settings = server.settings(home.site, &cookie).await;
            let (key, old) = (&settings["other_device"]["key"], &settings["device"]["id"]);
            assert_eq!(settings["other_device"]["registration"], "possible");
            // It becomes that of the other one while the owner reads the question.
            server
                .connect_device(&bobs.token, 2)
                .await
                .store(vec![])
                .await;
            let answer = server.register(home.site, &cookie, key, old).await;
            answer.assert_error(409, "device_elsewhere");
            let after = server.settings(home.site, &cookie).await;
            assert_eq!(after["device"], settings["device"], "it keeps its own");
            assert_eq!(after["other_device"]["registration"], "other_site");
            client.store(vec![]).await;
            // What a collector of one home has found is nothing for another one.
            assert_eq!(server.other_device(bobs.site, &bob).await, Value::Null);
            let answer = server.register(bobs.site, &bob, key, &Value::Null).await;
            answer.assert_error(409, "device_changed");
        },
    )
    .await;
}

/// After a release, the page offers the new device in the same way.
#[tokio::test]
async fn a_home_without_a_device_can_take_the_one_that_was_found() {
    with_server(
        |_| {},
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            let mut client = server.connect_waiting(&home.token, 1, 2).await;
            client
                .send(&device_status(DeviceState::NotFound, None))
                .await;
            server
                .wait_for(home.site, &cookie, |settings| {
                    settings["credentials"][0]["device"] == "not_found"
                })
                .await;
            assert_eq!(server.other_device(home.site, &cookie).await, Value::Null);
            client.send(&other_device_found(2)).await;
            server
                .wait_for(home.site, &cookie, |settings| {
                    settings["other_device"].is_object()
                })
                .await;
            let key = &server.other_device(home.site, &cookie).await["key"];
            let answer = server.register(home.site, &cookie, key, &Value::Null).await;
            assert_eq!(answer.status, 204);
            assert_eq!(client.receive().await, switch(1, 2));

            // Nobody can be told by a collector that has no credential any more.
            client.send(&other_device_found(3)).await;
            server
                .wait_for(home.site, &cookie, |settings| {
                    settings["other_device"].is_object()
                })
                .await;
            server
                .revoke(home.site, &cookie, &json!(home.collector.0))
                .await;
            assert_eq!(server.other_device(home.site, &cookie).await, Value::Null);
        },
    )
    .await;
}

/// It has the token accepted, and its device would be bound again right after the release.
#[tokio::test]
async fn a_device_is_not_released_while_a_collector_connects() {
    with_server(
        |_| {},
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            let mut client = server.connect_device(&home.token, 1).await;
            client.store(vec![]).await;
            let device = server.settings(home.site, &cookie).await["device"]["id"].clone();
            drop(client);
            server.wait_until_offline(home.site).await;

            // The request waits for the row, and the connection is there before it can go on.
            let mut outside = server.outside().await;
            let mut blocker = outside.begin().await.unwrap();
            sqlx::query("SELECT FROM devices FOR UPDATE")
                .execute(&mut *blocker)
                .await
                .unwrap();
            let connect = async {
                server.wait_for_locks(1).await;
                let client = server.connect(&home.token).await;
                blocker.commit().await.unwrap();
                client
            };
            let (answer, client) =
                tokio::join!(server.release(home.site, &cookie, &device), connect);
            assert!(!server.hub.is_online(home.site));
            answer.assert_error(409, "collector_connected");

            // The other way round: it is there after the release has looked for it, and that is over
            // before the collector is taken for one that reads the device of the home.
            drop(client);
            for remembered in [Some(1), None] {
                let mut client = server.connect_device(&home.token, 1).await;
                client.store(vec![]).await;
                drop(client);
                server.wait_until_offline(home.site).await;
                let mut blocker = outside.begin().await.unwrap();
                sqlx::query("UPDATE devices SET released_at = now()")
                    .execute(&mut *blocker)
                    .await
                    .unwrap();
                let mut client = server.connect(&home.token).await;
                client.send(&hello(remembered)).await;
                server.wait_for_locks(1).await;
                blocker.commit().await.unwrap();
                client.report(vec![]).await;
                let code = RejectCode::Other("device_unknown".to_owned());
                assert_eq!(client.refused().await.code, code);
                let settings = server.settings(home.site, &cookie).await;
                assert_eq!(settings["device"], Value::Null);
            }
        },
    )
    .await;
}
