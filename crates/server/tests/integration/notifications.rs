//! Which browsers get notifications, for how long, and what of a home.

use std::time::{Duration, Instant};

use futures_util::future::join_all;
use hyper::Request;
use jiff::Timestamp;
use nichikon_server::{SiteId, UserId, accounts::create_site, invitations::Scope};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use sqlx::Connection as _;

use crate::{
    browser::{LOGIN, PASSWORD, SITES, change_request, login_request, request, site_path},
    common::{Answer, Log, PATIENCE, TestServer, run_server, with_database_url, with_server},
    push_service::{Behaviour, Browser, HOST, PushService, new_key, with_push_service},
};

const SUBSCRIPTION: &str = "/api/v1/account/push-subscription";
const TEST: &str = "/api/v1/account/push-subscription/test";
pub const PAGE: &str = "https://battery.example.com";

/// The address that a browser has at the push service.
pub fn address(name: &str) -> String {
    format!("https://{HOST}/send/{name}?token=made%2bup")
}

/// How a browser says which address is its own.
fn hash_of(name: &str) -> String {
    hex::encode(Sha256::digest(address(name)))
}

fn which(name: &str) -> Option<Value> {
    Some(json!({"address_hash": hash_of(name)}))
}

/// Registers a browser, as a page does.
fn registration(cookie: &str, address: &str, browser: &Browser) -> Request<String> {
    let (p256dh, auth) = browser.keys();
    let body = json!({"address": address, "p256dh": p256dh, "auth": auth, "origin": PAGE});
    let mut request = request("PUT", SUBSCRIPTION, cookie, Some(body));
    let headers = request.headers_mut();
    headers.insert("origin", PAGE.parse().unwrap());
    // The page has another address than the server of the test.
    headers.insert("sec-fetch-site", "same-origin".parse().unwrap());
    request
}

/// The same after the browser has given up the address that it had.
fn renewal(cookie: &str, old: &str, new: &str, browser: &Browser) -> Request<String> {
    let mut request = registration(cookie, &address(new), browser);
    let mut body: Value = serde_json::from_str(request.body()).unwrap();
    body["replaces"] = json!(hash_of(old));
    *request.body_mut() = body.to_string();
    request
}

impl TestServer {
    pub async fn register_browser(&self, cookie: &str, address: &str, browser: &Browser) -> Answer {
        self.request(registration(cookie, address, browser)).await
    }

    /// Logs in and registers a browser. Returns the cookie.
    async fn subscribe(&self, user: &str, name: &str) -> String {
        let cookie = self.cookie(user).await;
        let answer = self
            .register_browser(&cookie, &address(name), &Browser::new())
            .await;
        assert_eq!(answer.status, 204, "{answer:?}");
        cookie
    }

    /// The names of the addresses that are registered.
    async fn registered(&self) -> Vec<String> {
        let names = sqlx::query_scalar(
            "SELECT substring(address FROM '/send/(.*)[?]') FROM push_subscriptions ORDER BY 1",
        );
        names.fetch_all(&self.pool).await.unwrap()
    }

    pub async fn renew_browser(&self, cookie: &str, old: &str, new: &str, browser: &Browser) {
        let answer = self.request(renewal(cookie, old, new, browser)).await;
        assert_eq!(answer.status, 204, "{answer:?}");
    }

    /// Whether a page with this login finds the address of its browser.
    async fn is_registered(&self, cookie: &str, name: &str) -> bool {
        let answer = self.get(SUBSCRIPTION, cookie).await;
        assert_eq!(answer.status, 200);
        let hashes = answer.body["address_hashes"].as_array().unwrap();
        hashes.contains(&json!(hash_of(name)))
    }

    async fn turn_off(&self, cookie: &str, name: &str) -> Answer {
        self.send("DELETE", SUBSCRIPTION, cookie, which(name)).await
    }

    async fn test(&self, cookie: &str, name: &str) -> Answer {
        self.send("POST", TEST, cookie, which(name)).await
    }

    async fn run(&self, query: &'static str) {
        sqlx::raw_sql(query).execute(&self.pool).await.unwrap();
    }
}

#[tokio::test]
async fn a_browser_is_registered_and_gets_a_test() {
    let log = Log::capture();
    with_push_service(
        |_| {},
        async |server, service| {
            // A home is not needed.
            server.user("alice").await;
            let cookie = server.cookie("alice").await;
            let before = server.get(SUBSCRIPTION, &cookie).await.body;
            assert_eq!(before["address_hashes"], json!([]));
            assert_eq!(before["server_key"].as_str().unwrap().len(), 87);
            server
                .test(&cookie, "abc")
                .await
                .assert_error(409, "not_subscribed");

            let browser = Browser::new();
            let answer = server
                .register_browser(&cookie, &address("abc"), &browser)
                .await;
            assert_eq!((answer.status, answer.body), (204, Value::Null));
            let state = server.get(SUBSCRIPTION, &cookie).await.body;
            let hash = hex::encode(Sha256::digest(address("abc")));
            let expected = json!({"server_key": before["server_key"], "address_hashes": [hash]});
            assert_eq!(state, expected);

            let answer = server.test(&cookie, "abc").await;
            assert_eq!(
                (answer.status, answer.body),
                (200, json!({"result": "accepted"}))
            );
            let [delivery] = service.take().try_into().ok().unwrap();
            assert_eq!(delivery.target, "/send/abc?token=made%2bup");
            let text = browser.read(&delivery.body).unwrap();
            let expected = json!({
                "web_push": 8030,
                "notification": {
                    "title": "テスト通知",
                    "body": "この端末で通知を受け取れます。",
                    "navigate": "https://battery.example.com/account/notifications",
                    "tag": "test",
                    "lang": "ja",
                },
            });
            assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), expected);

            for _ in 0..2 {
                let answer = server.turn_off(&cookie, "abc").await;
                assert_eq!(answer.status, 204);
                assert!(!server.is_registered(&cookie, "abc").await);
            }
            server
                .test(&cookie, "abc")
                .await
                .assert_error(409, "not_subscribed");

            let (key, secret) = browser.keys();
            let log = log.text();
            assert!(log.contains("notifications turned on") && log.contains(HOST));
            for hidden in ["abc", "made%2bup", &key, &secret, &hash, "テスト通知"] {
                assert!(!log.contains(hidden), "{hidden}");
            }
        },
    )
    .await;
}

#[tokio::test]
async fn registering_again_changes_only_what_is_different() {
    with_push_service(
        |_| {},
        async |server, _| {
            server.user("alice").await;
            let cookie = server.cookie("alice").await;
            let browser = Browser::new();
            let register = async |name: &str, browser: &Browser| {
                let answer = server
                    .register_browser(&cookie, &address(name), browser)
                    .await;
                assert_eq!(answer.status, 204);
            };
            // The first one says which transaction has written the row.
            let row = async || {
                let query =
                    "SELECT xmin::text, id, registered_at < now() - interval '1 day', address
                             FROM push_subscriptions";
                let row = sqlx::query_as::<_, (String, i64, bool, String)>(query);
                row.fetch_one(&server.pool).await.unwrap()
            };
            register("abc", &browser).await;
            assert!(!row().await.2);
            server
                .run("UPDATE push_subscriptions SET registered_at = now() - interval '2 days'")
                .await;
            let first = row().await;
            register("abc", &browser).await;
            assert_eq!(row().await, first, "nothing is written");

            // The browser has another address or other keys. It has been told of everything until now.
            server.renew_browser(&cookie, "abc", "def", &browser).await;
            let second = row().await;
            assert_eq!((second.1, second.2), (first.1, true));
            assert_eq!(second.3, address("def"));
            let other = Browser::new();
            register("def", &other).await;
            assert_ne!(row().await.0, second.0);
            assert!(row().await.2);

            // The server has got another key, so nothing could be sent since then.
            server
                .run("UPDATE push_subscriptions SET server_key = 'another'")
                .await;
            assert!(!server.is_registered(&cookie, "def").await);
            server
                .test(&cookie, "def")
                .await
                .assert_error(409, "not_subscribed");
            register("def", &other).await;
            assert!(server.is_registered(&cookie, "def").await);
            assert!(!row().await.2);
        },
    )
    .await;
}

/// Safari on a Mac and its web app in the Dock, which gets the cookies.
#[tokio::test]
async fn two_browsers_with_the_same_login_do_not_disturb_each_other() {
    with_push_service(
        |_| {},
        async |server, service| {
            server.user("alice").await;
            let cookie = server.subscribe("alice", "safari").await;
            let dock = Browser::new();
            // Each start of one of them asks, and registers only if its own address is missing.
            for _ in 0..2 {
                let answer = server
                    .register_browser(&cookie, &address("dock"), &dock)
                    .await;
                assert_eq!(answer.status, 204);
                assert_eq!(server.registered().await, ["dock", "safari"]);
                for name in ["dock", "safari"] {
                    assert!(server.is_registered(&cookie, name).await, "{name}");
                }
            }
            let state = server.get(SUBSCRIPTION, &cookie).await.body.to_string();
            assert!(
                !state.contains(HOST) && !state.contains("/send/"),
                "{state}"
            );

            let answer = server.test(&cookie, "dock").await;
            assert_eq!(answer.body, json!({"result": "accepted"}));
            let [delivery] = service.take().try_into().ok().unwrap();
            assert!(dock.read(&delivery.body).is_some(), "it is for this one");

            // The push service has given up one of them.
            service.behave(Behaviour::status(410));
            assert_eq!(
                server.test(&cookie, "dock").await.body,
                json!({"result": "ended"})
            );
            assert_eq!(server.registered().await, ["safari"]);
            let answer = server
                .register_browser(&cookie, &address("dock"), &dock)
                .await;
            assert_eq!(answer.status, 204);

            assert_eq!(server.turn_off(&cookie, "safari").await.status, 204);
            assert_eq!(server.registered().await, ["dock"]);
            server
                .test(&cookie, "safari")
                .await
                .assert_error(409, "not_subscribed");
            let answer = server
                .register_browser(&cookie, &address("safari"), &Browser::new())
                .await;
            assert_eq!(answer.status, 204);
            // They have one login, so both are logged out.
            assert_eq!(server.logout(&cookie).await.status, 204);
            assert!(server.registered().await.is_empty());
        },
    )
    .await;
}

#[tokio::test]
async fn a_new_address_takes_the_place_of_the_one_that_the_browser_names() {
    with_push_service(
        |_| {},
        async |server, _| {
            server.user("alice").await;
            let cookie = server.subscribe("alice", "a1").await;
            let browser = Browser::new();
            let register = async |name: &str| {
                let answer = server
                    .register_browser(&cookie, &address(name), &browser)
                    .await;
                assert_eq!(answer.status, 204);
            };
            register("b").await;
            server.renew_browser(&cookie, "a1", "a2", &browser).await;
            assert_eq!(server.registered().await, ["a2", "b"]);
            // The answer was lost, so it says the same again.
            server.renew_browser(&cookie, "a1", "a2", &browser).await;
            assert_eq!(server.registered().await, ["a2", "b"]);
            server.renew_browser(&cookie, "a2", "a2", &browser).await;
            assert_eq!(server.registered().await, ["a2", "b"]);
            // The new one is there already.
            register("a3").await;
            server.renew_browser(&cookie, "a2", "a3", &browser).await;
            assert_eq!(server.registered().await, ["a3", "b"]);
        },
    )
    .await;
}

/// The hash is no secret as the address is, so knowing it must not be enough.
#[tokio::test]
async fn nobody_can_do_anything_with_the_address_of_another_login() {
    with_push_service(
        |_| {},
        async |server, service| {
            for user in ["alice", "bob"] {
                server.user(user).await;
            }
            server.subscribe("alice", "phone").await;
            for user in ["alice", "bob"] {
                let other = server.subscribe(user, user).await;
                assert!(!server.is_registered(&other, "phone").await);
                server
                    .test(&other, "phone")
                    .await
                    .assert_error(409, "not_subscribed");
                assert_eq!(server.turn_off(&other, "phone").await.status, 204);
                let browser = Browser::new();
                server.renew_browser(&other, "phone", user, &browser).await;
                assert!(server.registered().await.contains(&"phone".to_owned()));
                let new = format!("{user}-new");
                server.renew_browser(&other, "phone", &new, &browser).await;
                assert!(server.registered().await.contains(&"phone".to_owned()));
                for wrong in ["", "abc", &"0".repeat(63), &"x".repeat(64), &"0".repeat(66)] {
                    let body = Some(json!({"address_hash": wrong}));
                    for (method, path) in [("DELETE", SUBSCRIPTION), ("POST", TEST)] {
                        let answer = server.send(method, path, &other, body.clone()).await;
                        answer.assert_error(400, "invalid_request");
                    }
                }
            }
            assert!(service.take().is_empty());
        },
    )
    .await;
}

/// The hash is that of what the browser has, and not of how the server writes it.
#[tokio::test]
async fn a_browser_recognises_its_address_however_it_is_written() {
    with_push_service(
        |_| {},
        async |server, _| {
            server.user("alice").await;
            let cookie = server.cookie("alice").await;
            let written = address("abc").replace(HOST, "PUSH.example.com:443");
            let answer = server
                .register_browser(&cookie, &written, &Browser::new())
                .await;
            assert_eq!(answer.status, 204);
            let state = server.get(SUBSCRIPTION, &cookie).await.body;
            assert_eq!(
                state["address_hashes"],
                json!([hex::encode(Sha256::digest(&written))])
            );
            // The same address, so it is taken over.
            server.subscribe("alice", "abc").await;
            assert_eq!(server.registered().await, ["abc"]);
        },
    )
    .await;
}

#[tokio::test]
async fn whatever_ends_a_session_ends_its_notifications() {
    let configure = |config: &mut nichikon_server::ServerConfig| {
        config.maintenance_interval = Duration::from_millis(50);
    };
    with_push_service(configure, async |server, service| {
        let alice = server.user("alice").await;
        let bob = server.user("bob").await;
        let site = create_site(&server.pool, "alice", "Home", "Asia/Tokyo");
        let site = site.await.unwrap();
        // The one that stays while the others end.
        let kept = server.subscribe("bob", "kept").await;
        let assert_left = async |names: &[&str], ended: &str, title: &str| {
            assert_eq!(server.registered().await, names, "{title}");
            server
                .test(ended, "kept")
                .await
                .assert_error(401, "unauthenticated");
        };

        let cookie = server.subscribe("alice", "logout").await;
        assert_eq!(server.logout(&cookie).await.status, 204);
        assert_left(&["kept"], &cookie, "logout").await;

        // Somebody logs in in a browser in which somebody was logged in.
        for user in ["alice", "bob"] {
            let cookie = server.subscribe("alice", "login").await;
            let mut login = login_request(user, PASSWORD);
            assert_eq!(login.uri(), LOGIN);
            login
                .headers_mut()
                .insert("cookie", cookie.parse().unwrap());
            let answer = server.request(login).await;
            assert_eq!(answer.status, 200);
            assert_left(&["kept"], &cookie, "login").await;
            assert!(
                !server.is_registered(&answer.cookie().0, "login").await,
                "it registers again"
            );
        }

        let other = server.subscribe("alice", "other").await;
        let own = server.subscribe("alice", "own").await;
        let answer = server
            .send("DELETE", "/api/v1/account/sessions", &own, None)
            .await;
        assert_eq!(answer.status, 200);
        assert_left(&["kept", "own"], &other, "logout everywhere else").await;

        let other = server.subscribe("alice", "other").await;
        let answer = server
            .request(change_request(&own, PASSWORD, PASSWORD))
            .await;
        assert_eq!(answer.status, 200);
        assert_left(&["kept"], &other, "new password").await;
        assert_left(&["kept"], &own, "new password in this browser").await;
        let again = answer.cookie().0;
        assert!(!server.is_registered(&again, "own").await);
        let answer = server
            .register_browser(&again, &address("own"), &Browser::new())
            .await;
        assert_eq!(answer.status, 204);

        // With a link, in the browser of somebody else.
        let carol = server.user("carol").await;
        let carols = server.subscribe("carol", "carol").await;
        let link = server.issue_reset(carol, Timestamp::now()).await.unwrap().0;
        let body = json!({"token": link.expose(), "new_password": PASSWORD});
        let path = "/api/v1/password-resets/complete";
        assert_eq!(
            server.send("POST", path, &again, Some(body)).await.status,
            200
        );
        assert_left(&["kept"], &carols, "link").await;
        assert_left(&["kept"], &again, "link in this browser").await;

        // A new account takes the place of the session, too.
        let cookie = server.subscribe("alice", "invited").await;
        let mut tx = server.pool.begin().await.unwrap();
        let invitation = nichikon_server::invitations::issue(
            &mut tx,
            Scope::Site(site),
            alice,
            None,
            Timestamp::now(),
        );
        let token = invitation.await.unwrap().token.expose().to_owned();
        tx.commit().await.unwrap();
        let body = json!({"token": token, "username": "dave", "new_password": PASSWORD});
        let path = "/api/v1/invitations/accept";
        assert_eq!(
            server.send("POST", path, &cookie, Some(body)).await.status,
            200
        );
        assert_left(&["kept"], &cookie, "new account").await;

        // By SQL and by the clean-up.
        let cookie = server.subscribe("carol", "deleted").await;
        server
            .run("DELETE FROM users WHERE username = 'carol'")
            .await;
        assert_left(&["kept"], &cookie, "user deleted").await;
        let cookie = server.subscribe("alice", "expired").await;
        let age =
            "UPDATE sessions SET last_used_at = now() - interval '91 days' WHERE user_id = $1";
        sqlx::query(age)
            .bind(alice.0)
            .execute(&server.pool)
            .await
            .unwrap();
        let start = Instant::now();
        while server.registered().await.len() > 1 {
            assert!(start.elapsed() < PATIENCE, "the clean-up");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_left(&["kept"], &cookie, "expired").await;

        assert!(service.take().is_empty());
        assert_eq!(
            server.test(&kept, "kept").await.body,
            json!({"result": "accepted"})
        );
        let sessions = "DELETE FROM sessions WHERE user_id = $1";
        sqlx::query(sessions)
            .bind(bob.0)
            .execute(&server.pool)
            .await
            .unwrap();
        assert!(server.registered().await.is_empty());
    })
    .await;
}

/// What everything that sends has to ask.
#[tokio::test]
async fn only_valid_sessions_and_the_present_key_are_usable() {
    with_push_service(
        |_| {},
        async |server, _| {
            server.user("alice").await;
            for name in ["valid", "expired", "other-key"] {
                server.subscribe("alice", name).await;
            }
            server
                .run(
                    "UPDATE sessions SET last_used_at = now() - interval '91 days'
                     WHERE token_hash = (SELECT session_hash FROM push_subscriptions
                                         WHERE address LIKE '%/expired?%');
                     UPDATE push_subscriptions SET server_key = 'another'
                     WHERE address LIKE '%/other-key?%'",
                )
                .await;
            assert_eq!(server.registered().await.len(), 3);
            let usable = async |key: &str| {
                let query =
                    "SELECT address FROM usable_push_subscriptions($1, now() - interval '90 days')";
                let usable = sqlx::query_scalar::<_, String>(query).bind(key.to_owned());
                usable.fetch_all(&server.pool).await.unwrap()
            };
            let cookie = server.cookie("alice").await;
            let state = server.get(SUBSCRIPTION, &cookie).await.body;
            let key = state["server_key"].as_str().unwrap();
            assert_eq!(usable(key).await, [address("valid")]);
            assert_eq!(usable("another").await, [address("other-key")]);
        },
    )
    .await;
}

#[tokio::test]
async fn a_browser_belongs_to_whoever_has_logged_in_last() {
    with_push_service(
        |_| {},
        async |server, service| {
            let (alice, bob) = (server.user("alice").await, server.user("bob").await);
            // The session of alice is still there, for example because the cookies were deleted.
            let first = server.subscribe("alice", "same").await;
            for user in ["alice", "bob"] {
                let second = server.subscribe(user, "same").await;
                assert_eq!(server.registered().await, ["same"]);
                assert!(!server.is_registered(&first, "same").await);
                assert!(server.is_registered(&second, "same").await);
                server
                    .test(&first, "same")
                    .await
                    .assert_error(409, "not_subscribed");
            }
            assert!(service.take().is_empty());
            let owner = "SELECT s.user_id FROM push_subscriptions p
                         JOIN sessions s ON s.token_hash = p.session_hash";
            let owner: i64 = sqlx::query_scalar(owner)
                .fetch_one(&server.pool)
                .await
                .unwrap();
            assert_eq!((owner, alice != bob), (bob.0, true));
        },
    )
    .await;
}

#[tokio::test]
async fn registrations_at_the_same_time_do_not_fail() {
    with_push_service(
        |_| {},
        async |server, _| {
            for user in ["alice", "bob"] {
                server.user(user).await;
            }
            let cookies = [
                server.cookie("alice").await,
                server.cookie("alice").await,
                server.cookie("bob").await,
                server.cookie("bob").await,
            ];
            let browser = Browser::new();
            let name = |index: usize, round: usize| match round % 3 {
                0 => "same".to_owned(),
                _ => format!("{}", (index + round) % cookies.len()),
            };
            for round in 1..16 {
                // All the same, or each what another one had before.
                let requests = cookies.iter().enumerate().map(|(index, cookie)| {
                    let (old, new) = (name(index, round - 1), name(index, round));
                    server.request(renewal(cookie, &old, &new, &browser))
                });
                for answer in join_all(requests).await {
                    assert_eq!(answer.status, 204, "round {round}: {:?}", answer.body);
                }
                let registered = server.registered().await;
                match round % 3 {
                    0 => assert_eq!(registered, ["same"]),
                    _ => assert_eq!(registered, ["0", "1", "2", "3"]),
                }
            }
            // While all sessions of one of them end.
            let own = [server.cookie("alice").await, server.cookie("alice").await];
            let change = async {
                let answer = server
                    .request(change_request(&own[0], PASSWORD, PASSWORD))
                    .await;
                assert_eq!(answer.status, 200, "{:?}", answer.body);
            };
            let register = join_all((0..8).map(async |index| {
                let cookie = [&own[1], &cookies[2]][index % 2];
                let answer = server
                    .register_browser(cookie, &address("same"), &browser)
                    .await;
                assert!([204, 401].contains(&answer.status), "{:?}", answer.body);
            }));
            tokio::join!(change, register);
        },
    )
    .await;
}

#[tokio::test]
async fn a_session_that_is_just_ending_registers_nothing() {
    with_push_service(
        |_| {},
        async |server, _| {
            server.user("alice").await;
            let cookie = server.cookie("alice").await;
            let mut outside = server.outside().await;
            let mut tx = outside.begin().await.unwrap();
            sqlx::query("DELETE FROM sessions")
                .execute(&mut *tx)
                .await
                .unwrap();
            let end = async {
                server.wait_for_locks(1).await;
                tx.commit().await.unwrap();
            };
            let (browser, late) = (Browser::new(), address("late"));
            let register = server.register_browser(&cookie, &late, &browser);
            let (answer, ()) = tokio::join!(register, end);
            answer.assert_error(401, "unauthenticated");
            assert!(server.registered().await.is_empty());
            outside.close().await.unwrap();
        },
    )
    .await;
}

#[tokio::test]
async fn a_user_has_at_most_twenty_browsers() {
    with_push_service(
        |_| {},
        async |server, _| {
            let alice = server.user("alice").await;
            server.user("bob").await;
            server.subscribe("bob", "bob").await;
            let mut cookies = Vec::new();
            for number in 10..32 {
                // A login would take a hash each time.
                let session = format!("{number}").repeat(32);
                let cookie = server.session(alice, session).await;
                let name = format!("{number}");
                let answer = server
                    .register_browser(&cookie, &address(&name), &Browser::new())
                    .await;
                assert_eq!(answer.status, 204);
                cookies.push(cookie);
            }
            // Nobody gets more room with a login that has several.
            for name in ["32", "33"] {
                let answer = server
                    .register_browser(&cookies[21], &address(name), &Browser::new())
                    .await;
                assert_eq!(answer.status, 204);
            }
            let mut expected: Vec<_> = (14..34).map(|number| number.to_string()).collect();
            expected.push("bob".to_owned());
            assert_eq!(server.registered().await, expected);
            // It can come back, and then the next one goes.
            let answer = server
                .register_browser(&cookies[0], &address("10"), &Browser::new())
                .await;
            assert_eq!(answer.status, 204);
            expected[0] = "10".to_owned();
            assert_eq!(server.registered().await, expected);
        },
    )
    .await;
}

#[tokio::test]
async fn the_page_has_to_say_where_it_is() {
    with_database_url(async |url| {
        let service = PushService::start(HOST).await;
        for insecure in [false, true] {
            let configure = |config: &mut nichikon_server::ServerConfig| {
                config.push_key = Some(new_key());
                config.push_services = service.services(HOST);
                config.insecure_cookies = insecure;
            };
            run_server(url.clone(), configure, async |server| {
                let name = if insecure { "bob" } else { "alice" };
                server.user(name).await;
                let cookie = server.cookie(name).await;
                let register = async |origin: &str, header: Option<&str>| {
                    let mut request = registration(&cookie, &address("abc"), &Browser::new());
                    let body = request.body().replace(PAGE, origin);
                    *request.body_mut() = body;
                    request.headers_mut().remove("origin");
                    if let Some(header) = header {
                        request
                            .headers_mut()
                            .insert("origin", header.parse().unwrap());
                    }
                    server.request(request).await
                };
                for (origin, header) in [
                    (PAGE, None),
                    (PAGE, Some("null")),
                    (PAGE, Some("https://other.example.com")),
                    ("https://other.example.com", Some(PAGE)),
                    ("null", Some("null")),
                    (
                        "http://battery.example.com",
                        Some("http://battery.example.com"),
                    ),
                    (
                        "https://battery.example.com/",
                        Some("https://battery.example.com/"),
                    ),
                ] {
                    let answer = register(origin, header).await;
                    answer.assert_error(403, "forbidden_origin");
                }
                let own = "http://127.0.0.1:5173";
                let answer = register(own, Some(own)).await;
                if insecure {
                    assert_eq!(answer.status, 204);
                } else {
                    answer.assert_error(403, "forbidden_origin");
                }
                assert_eq!(register(PAGE, Some(PAGE)).await.status, 204);
            })
            .await;
        }
    })
    .await;
}

#[tokio::test]
async fn an_address_that_is_refused_has_a_code_and_is_not_logged() {
    let log = Log::capture();
    with_push_service(
        |_| {},
        async |server, _| {
            server.user("alice").await;
            let cookie = server.cookie("alice").await;
            let browser = Browser::new();
            for (address, code) in [
                (
                    "https://permanently-removed.invalid/hidden",
                    "no_push_service",
                ),
                ("https://new.example.com/hidden", "unknown_push_service"),
                ("http://push.example.com/hidden", "invalid_request"),
                ("https://push.example.com:8443/hidden", "invalid_request"),
                ("https://user:hidden@push.example.com/", "invalid_request"),
                ("hidden", "invalid_request"),
                // Too long only once it is parsed.
                (
                    &format!("https://{HOST}/hidden{}", "\"".repeat(1900)),
                    "invalid_request",
                ),
            ] {
                let answer = server.register_browser(&cookie, address, &browser).await;
                answer.assert_error(400, code);
            }
            // The key and the secret in each other's place.
            let mut request = registration(&cookie, &address("hidden"), &browser);
            let body = request
                .body()
                .replace("p256dh", "x")
                .replace("auth", "p256dh");
            *request.body_mut() = body.replace("\"x\"", "\"auth\"");
            server
                .request(request)
                .await
                .assert_error(400, "invalid_request");

            let lines = |text: &str| log.text().matches(text).count();
            assert_eq!(lines("new.example.com"), 1);
            for number in 0..20 {
                let address = format!("https://new{number}.example.com/hidden");
                let answer = server.register_browser(&cookie, &address, &browser).await;
                answer.assert_error(400, "unknown_push_service");
            }
            assert_eq!(lines("a push service that is not known"), 10);
            assert_eq!(lines("many push services refused"), 1);
            assert!(!log.text().contains("hidden"));
            assert!(server.registered().await.is_empty());
        },
    )
    .await;
}

#[tokio::test]
async fn a_test_says_how_it_went() {
    let log = Log::capture();
    with_push_service(
        |_| {},
        async |server, service| {
            server.user("alice").await;
            let cookie = server.subscribe("alice", "abc").await;
            let because = |status, reason: &str| {
                Behaviour::Answer(status, vec![], json!({"reason": reason}).to_string())
            };
            for (behaviour, expected) in [
                (because(201, ""), "accepted"),
                (because(429, "TooManyRequests"), "busy"),
                (because(503, ""), "busy"),
                (because(403, "BadJwtToken"), "refused"),
                (Behaviour::Raw(Vec::new()), "unreachable"),
                (because(410, "Unregistered"), "ended"),
            ] {
                assert!(server.is_registered(&cookie, "abc").await);
                service.behave(behaviour);
                let answer = server.test(&cookie, "abc").await;
                assert_eq!(answer.status, 200);
                assert_eq!(answer.body, json!({"result": expected}));
            }
            assert!(server.registered().await.is_empty());
            server
                .test(&cookie, "abc")
                .await
                .assert_error(409, "not_subscribed");
            let log = log.text();
            for told in [
                "TooManyRequests",
                "BadJwtToken",
                "status=403",
                "no valid answer",
            ] {
                assert!(log.contains(told), "{told}");
            }
            let shown: Vec<_> = log.lines().filter(|line| line.contains("/send/")).collect();
            // The statement of this test itself is among them, without the values.
            assert!(
                shown.iter().all(|line| line.contains("SELECT substring")),
                "{shown:?}"
            );
            assert!(!log.contains("made%2bup"));
        },
    )
    .await;
}

#[tokio::test]
async fn tests_are_limited_for_each_user() {
    with_push_service(
        |config| config.login.failures = 2,
        async |server, service| {
            for user in ["alice", "bob"] {
                server.user(user).await;
            }
            let first = server.subscribe("alice", "first").await;
            let second = server.subscribe("alice", "second").await;
            let bob = server.subscribe("bob", "bob").await;
            let phones = [(&first, "first"), (&second, "second")];
            for (cookie, name) in phones {
                assert_eq!(server.test(cookie, name).await.status, 200);
            }
            for (cookie, name) in phones {
                let answer = server.test(cookie, name).await;
                answer.assert_error(429, "too_many_tests");
                let wait: u64 = answer.header("retry-after").unwrap().parse().unwrap();
                assert!((800..=900).contains(&wait), "{wait}");
            }
            assert_eq!(server.test(&bob, "bob").await.status, 200);
            assert_eq!(service.take().len(), 3);
            // It has nothing to do with passwords.
            let change = change_request(&first, PASSWORD, PASSWORD);
            assert_eq!(server.request(change).await.status, 200);
        },
    )
    .await;
}

#[tokio::test]
async fn a_test_does_not_wait_long_for_others() {
    with_push_service(
        |_| {},
        async |server, service| {
            server.user("alice").await;
            let cookie = server.subscribe("alice", "abc").await;
            service.behave(Behaviour::Silence);
            let start = Instant::now();
            let mut slow = Box::pin(join_all((0..4).map(|_| server.test(&cookie, "abc"))));
            let last = async {
                while service.most_at_once() < 4 {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                let answer = server.test(&cookie, "abc").await;
                service.behave(Behaviour::status(201));
                answer
            };
            let (slow, last) = tokio::join!(&mut slow, last);
            assert_eq!(last.body, json!({"result": "busy"}));
            assert!(
                start.elapsed() < Duration::from_secs(8),
                "{:?}",
                start.elapsed()
            );
            for answer in slow {
                assert_eq!(answer.body, json!({"result": "accepted"}));
            }
        },
    )
    .await;
}

#[tokio::test]
async fn without_a_key_there_are_no_notifications() {
    with_server(
        |_| {},
        async |server| {
            let (home, cookie) = server.home("alice", "Asia/Tokyo").await;
            let state = server.get(SUBSCRIPTION, &cookie).await;
            let nothing = json!({"server_key": null, "address_hashes": []});
            assert_eq!((state.status, state.body), (200, nothing));
            let register = registration(&cookie, &address("abc"), &Browser::new());
            for answer in [
                server.request(register).await,
                server.turn_off(&cookie, "abc").await,
                server.test(&cookie, "abc").await,
            ] {
                answer.assert_error(409, "notifications_not_set_up");
            }
            // What the user wants does not depend on it.
            let path = site_path(home.site, "notifications");
            assert_eq!(server.get(&path, &cookie).await.status, 200);
        },
    )
    .await;
}

fn wishes(fault: bool, islanded: bool, collector: bool, device: bool) -> Value {
    json!({"fault": fault, "islanded": islanded, "collector_offline": collector,
           "device_not_found": device})
}

#[tokio::test]
async fn everybody_chooses_for_themselves_and_for_each_home() {
    with_server(
        |_| {},
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            let bob_id: UserId = server.user("bob").await;
            let bob = server.cookie("bob").await;
            let new = json!({"name": "Second", "timezone": "Asia/Tokyo"});
            let second = server.send("POST", SITES, &alice, Some(new)).await;
            let second = SiteId(second.body["id"].as_i64().unwrap());
            for site in [home.site, second] {
                server.add_viewer(site, bob_id).await;
            }
            let get = async |site, cookie: &str| {
                let answer = server.get(&site_path(site, "notifications"), cookie).await;
                assert_eq!(answer.status, 200);
                answer.body
            };
            let put = async |site, cookie: &str, new: Value| {
                let path = site_path(site, "notifications");
                server.send("PUT", &path, cookie, Some(new)).await
            };
            let (all, none) = (
                wishes(true, true, true, true),
                wishes(false, false, false, false),
            );
            for site in [home.site, second] {
                assert_eq!(get(site, &alice).await, all);
                assert_eq!(get(site, &bob).await, none);
            }
            // Each one, so that none takes the place of another.
            for index in 0..4 {
                let [a, b, c, d] = [0, 1, 2, 3].map(|own| own == index);
                let one = wishes(a, b, c, d);
                assert_eq!(put(home.site, &bob, one.clone()).await.status, 204);
                assert_eq!(get(home.site, &bob).await, one);
                assert_eq!(get(second, &bob).await, none);
                assert_eq!(get(home.site, &alice).await, all);
            }
            let one = wishes(false, true, false, false);
            assert_eq!(put(home.site, &alice, one.clone()).await.status, 204);
            assert_eq!(get(home.site, &alice).await, one);
            assert_eq!(get(second, &alice).await, all);
            let broken = put(home.site, &alice, json!({"fault": true})).await;
            broken.assert_error(400, "invalid_request");
            assert_eq!(get(home.site, &alice).await, one);

            // Whoever comes back after the sharing has ended begins anew.
            let path = site_path(home.site, "membership");
            assert_eq!(server.send("DELETE", &path, &bob, None).await.status, 204);
            put(home.site, &bob, all)
                .await
                .assert_error(404, "not_found");
            server.add_viewer(home.site, bob_id).await;
            assert_eq!(get(home.site, &bob).await, none);
        },
    )
    .await;
}
