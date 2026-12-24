//! Changing the password, logging out other browsers, and links for a new password.

use std::{process::Command, time::Duration};

use argon2::{Argon2, PasswordHasher as _};
use futures_util::future::join_all;
use hyper::Request;
use jiff::{SignedDuration, Timestamp};
use nichikon_server::{Clock, UserId, accounts::create_user, resets};
use serde_json::{Value, json};
use sqlx::PgConnection;
use tokio::time::{Instant, sleep, timeout};

use crate::{
    browser::{
        ACCOUNT, CHANGE, PASSWORD, SITES, assert_account, change_request, get, login_request, post,
        site_path,
    },
    common::{Answer, Log, PATIENCE, TestServer, at, run_server, with_database_url, with_server},
};

const OTHERS: &str = "/api/v1/account/sessions";
const LOOKUP: &str = "/api/v1/password-resets/lookup";
const COMPLETE: &str = "/api/v1/password-resets/complete";
const NEW: &str = "Another-password";

impl TestServer {
    async fn change(&self, cookie: &str, present: &str, new: &str) -> Answer {
        self.request(change_request(cookie, present, new)).await
    }

    async fn end_others(&self, cookie: &str) -> Answer {
        let request = Request::delete(OTHERS).header("cookie", cookie);
        self.request(request.body(String::new()).unwrap()).await
    }

    /// Issues a link and returns its token.
    async fn link(&self, user: UserId) -> String {
        let link = self.issue_reset(user, Timestamp::now()).await;
        link.unwrap().0.expose().to_owned()
    }

    async fn lookup(&self, token: &str) -> Answer {
        self.request(link_request(LOOKUP, json!({"token": token})))
            .await
    }

    async fn complete(&self, token: &str, new: &str) -> Answer {
        self.request(complete_request(token, new)).await
    }

    async fn count(&self, table: &'static str) -> i64 {
        let query = match table {
            "sessions" => "SELECT count(*) FROM sessions",
            _ => "SELECT count(*) FROM password_resets",
        };
        let count = sqlx::query_scalar(query).fetch_one(&self.pool).await;
        count.unwrap()
    }

    async fn is_logged_in(&self, cookie: &str) -> bool {
        self.get(ACCOUNT, cookie).await.status == 200
    }

    /// Keeps everything that sets a password or logs somebody in waiting until `ROLLBACK`.
    async fn hold_users(&self) -> PgConnection {
        let mut outside = self.outside().await;
        sqlx::raw_sql("BEGIN; SELECT FROM users FOR NO KEY UPDATE")
            .execute(&mut outside)
            .await
            .unwrap();
        outside
    }
}

fn link_request(path: &str, body: Value) -> Request<String> {
    post(path)
        .header("content-type", "application/json")
        .body(body.to_string())
        .unwrap()
}

fn complete_request(token: &str, new: &str) -> Request<String> {
    link_request(COMPLETE, json!({"token": token, "new_password": new}))
}

async fn release(mut outside: PgConnection) {
    sqlx::raw_sql("ROLLBACK")
        .execute(&mut outside)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_new_password_logs_out_all_other_browsers() {
    with_server(
        |_| {},
        async |server| {
            let alice = create_user(&server.pool, "alice", PASSWORD, true).await;
            let alice = alice.unwrap();
            server.user("bob").await;
            let (pc, phone) = (server.cookie("alice").await, server.cookie("alice").await);
            let bob = server.cookie("bob").await;
            let link = server.link(alice).await;

            let answer = server.change(&pc, PASSWORD, NEW).await;
            assert_eq!(answer.status, 200);
            assert_eq!(answer.body["withdrawn_invitations"], 0);
            // The one for alice herself is none of those.
            assert_eq!(answer.body["withdrawn_resets"], 0);
            assert_account(
                &answer.body["account"],
                "alice",
                true,
                false,
                Timestamp::now(),
            );
            answer.assert_common_headers();
            let (cookie, attributes) = answer.cookie();
            assert_eq!(
                attributes,
                "Path=/; Max-Age=7776000; HttpOnly; SameSite=Strict; Secure"
            );
            for old in [&pc, &phone] {
                server
                    .get(ACCOUNT, old)
                    .await
                    .assert_error(401, "unauthenticated");
            }
            assert!(server.is_logged_in(&cookie).await);
            assert!(server.is_logged_in(&bob).await, "somebody else");
            assert_eq!(server.count("sessions").await, 2);

            let login = server.login("alice", PASSWORD).await;
            login.assert_error(401, "invalid_credentials");
            assert_eq!(server.login("alice", NEW).await.status, 200);
            assert_eq!(server.login("bob", PASSWORD).await.status, 200);
            // It would undo the change.
            server.lookup(&link).await.assert_error(404, "invalid_link");
        },
    )
    .await;
}

#[tokio::test]
async fn the_present_password_is_needed() {
    with_server(
        |_| {},
        async |server| {
            server.user("alice").await;
            server.user("bob").await;
            let (pc, phone) = (server.cookie("alice").await, server.cookie("alice").await);
            let long = "x".repeat(2000);
            for wrong in ["wrong password", "", NEW, &long] {
                let answer = server.change(&pc, wrong, NEW).await;
                answer.assert_error(403, "wrong_password");
                assert_eq!(answer.header("set-cookie"), None);
            }
            for nobody in ["", "__Host-nichikon_session=", &"0".repeat(64)] {
                let answer = server.change(nobody, PASSWORD, NEW).await;
                answer.assert_error(401, "unauthenticated");
            }
            for cookie in [&pc, &phone] {
                assert!(server.is_logged_in(cookie).await);
            }
            assert_eq!(server.login("alice", PASSWORD).await.status, 200);
        },
    )
    .await;
}

#[tokio::test]
async fn a_new_password_has_to_fit_the_rules() {
    with_server(
        // A wrong password would be noticed, and calculating a hash as well.
        |config| {
            config.login.failures = 1;
            config.login.hashes = 0;
            config.login.hash_wait = Duration::ZERO;
        },
        async |server| {
            let alice = server.user("alice").await;
            let link = server.link(alice).await;
            let cookie = server.session(alice, "ab".repeat(32)).await;
            for (new, code) in [
                ("", "password_too_short"),
                ("Abcdef1", "password_too_short"),
                ("abcdefg1", "password_too_simple"),
                ("Abcdef 1!", "password_invalid_characters"),
                ("Ａbcdef1!", "password_invalid_characters"),
                (&format!("Ab1{}", "x".repeat(1022)), "password_too_long"),
            ] {
                for _ in 0..2 {
                    let answer = server.change(&cookie, PASSWORD, new).await;
                    answer.assert_error(400, code);
                    server.complete(&link, new).await.assert_error(400, code);
                }
            }
            assert_eq!(server.lookup(&link).await.status, 200, "not used up");
            // With one that fits, both get as far as the hash.
            for answer in [
                server.change(&cookie, PASSWORD, NEW).await,
                server.change(&cookie, "wrong password", NEW).await,
                server.complete(&link, NEW).await,
            ] {
                answer.assert_error(503, "unavailable");
            }
            // Without a valid link, there is not even an attempt at one.
            let answer = server.complete(&"0".repeat(64), NEW).await;
            answer.assert_error(404, "invalid_link");
        },
    )
    .await;
}

impl TestServer {
    /// A session without a login.
    async fn session(&self, user: UserId, value: String) -> String {
        sqlx::query(
            "INSERT INTO sessions (token_hash, user_id, created_at, last_used_at)
             VALUES (sha256(convert_to($1, 'UTF8')), $2, now(), now())",
        )
        .bind(&value)
        .bind(user.0)
        .execute(&self.pool)
        .await
        .unwrap();
        format!("__Host-nichikon_session={value}")
    }
}

#[tokio::test]
async fn the_longest_passwords_fit_however_they_are_written() {
    with_server(
        |_| {},
        async |server| {
            let alice = server.user("alice").await;
            let longest = format!("Pp-{}", "p".repeat(1021));
            let link = server.link(alice).await;
            let cookie = server.complete(&link, &longest).await.cookie().0;
            let escaped = longest.bytes().map(|b| format!("\\u{b:04x}"));
            let escaped: String = escaped.collect();
            let body =
                format!(r#"{{"current_password": "{escaped}", "new_password": "{escaped}"}}"#);
            let request = post(CHANGE)
                .header("content-type", "application/json")
                .header("cookie", cookie);
            let answer = server.request(request.body(body).unwrap()).await;
            assert_eq!(answer.status, 200, "{:?}", answer.body);
        },
    )
    .await;
}

#[tokio::test]
async fn a_password_from_before_the_rule_goes_on_working() {
    with_server(
        |_| {},
        async |server| {
            server.user("alice").await;
            let old = "古い password";
            let hash = Argon2::default().hash_password(old.as_bytes()).unwrap();
            sqlx::query("UPDATE users SET password_hash = $1")
                .bind(hash.to_string())
                .execute(&server.pool)
                .await
                .unwrap();
            let login = server.login("alice", old).await;
            assert_eq!(login.status, 200);
            let cookie = login.cookie().0;
            // It cannot be set again, though.
            let answer = server.change(&cookie, old, old).await;
            answer.assert_error(400, "password_invalid_characters");
            assert_eq!(server.change(&cookie, old, NEW).await.status, 200);
            assert_eq!(server.login("alice", NEW).await.status, 200);
        },
    )
    .await;
}

#[tokio::test]
async fn wrong_passwords_are_counted_apart_from_the_login() {
    with_server(
        |_| {},
        async |server| {
            server.user("alice").await;
            server.user("bob").await;
            let (pc, phone) = (server.cookie("alice").await, server.cookie("alice").await);
            let bob = server.cookie("bob").await;
            // Somebody who has found the phone.
            for _ in 0..10 {
                let answer = server.change(&phone, "wrong password", NEW).await;
                answer.assert_error(403, "wrong_password");
            }
            for (cookie, password) in [
                (&phone, "wrong password"),
                (&phone, PASSWORD),
                (&pc, PASSWORD),
            ] {
                let answer = server.change(cookie, password, NEW).await;
                answer.assert_error(429, "too_many_attempts");
                let wait: u64 = answer.header("retry-after").unwrap().parse().unwrap();
                assert!((14 * 60..=15 * 60).contains(&wait), "{wait}");
            }
            // It keeps nobody from logging in, and nobody else from anything.
            assert_eq!(server.login("alice", PASSWORD).await.status, 200);
            assert_eq!(server.change(&bob, PASSWORD, NEW).await.status, 200);
        },
    )
    .await;
}

#[tokio::test]
async fn failed_logins_do_not_keep_a_user_from_changing_the_password() {
    with_server(
        |_| {},
        async |server| {
            server.user("alice").await;
            let cookie = server.cookie("alice").await;
            for status in [[401; 10].as_slice(), &[429]].concat() {
                let answer = server.login("alice", "wrong password").await;
                assert_eq!(answer.status, status);
            }
            // Nine failures are forgiven by a success.
            for _ in 0..9 {
                let answer = server.change(&cookie, "wrong password", NEW).await;
                answer.assert_error(403, "wrong_password");
            }
            let answer = server.change(&cookie, PASSWORD, NEW).await;
            assert_eq!(answer.status, 200);
            let cookie = answer.cookie().0;
            // The other devices have to log in again now, so they must not have to wait.
            assert_eq!(server.login("alice", NEW).await.status, 200);
            for _ in 0..9 {
                let answer = server.change(&cookie, PASSWORD, NEW).await;
                answer.assert_error(403, "wrong_password");
            }
            assert_eq!(server.change(&cookie, NEW, PASSWORD).await.status, 200);
        },
    )
    .await;
}

#[tokio::test]
async fn a_right_password_is_no_failure_if_the_database_fails_afterwards() {
    with_server(
        |config| {
            config.limits.step_timeout = Duration::from_secs(1);
            config.login.failures = 1;
        },
        async |server| {
            server.user("alice").await;
            let cookie = server.cookie("alice").await;
            // The present password can still be read.
            let outside = server.hold_users().await;
            let answer = server.change(&cookie, PASSWORD, NEW).await;
            answer.assert_error(503, "unavailable");
            release(outside).await;
            assert_eq!(server.change(&cookie, PASSWORD, NEW).await.status, 200);
        },
    )
    .await;
}

#[tokio::test]
async fn changes_at_the_same_time_do_not_get_past_the_limit() {
    with_server(
        |config| {
            config.login.hashes = 1;
            config.login.hash_wait = PATIENCE;
        },
        async |server| {
            server.user("alice").await;
            let cookie = server.cookie("alice").await;
            let wrong = (0..30).map(|_| server.change(&cookie, "wrong password", NEW));
            let wrong = join_all(wrong).await;
            let count = |status| wrong.iter().filter(|a| a.status == status).count();
            assert_eq!((count(403), count(429)), (10, 20));
        },
    )
    .await;
}

#[tokio::test]
async fn the_new_cookie_wins_over_the_renewed_one() {
    with_server(
        |_| {},
        async |server| {
            server.user("alice").await;
            let cookie = server.cookie("alice").await;
            let age = async || {
                sqlx::query("UPDATE sessions SET last_used_at = last_used_at - interval '2 hours'")
                    .execute(&server.pool)
                    .await
                    .unwrap();
            };
            age().await;
            // This one leaves the session as it is.
            let answer = server.change(&cookie, "wrong password", NEW).await;
            assert_eq!((answer.status, answer.cookie().0), (403, cookie.clone()));
            age().await;
            // `cookie` sees to it that there is only one.
            let new = server.change(&cookie, PASSWORD, NEW).await.cookie().0;
            assert_ne!(new, cookie);
            assert!(server.is_logged_in(&new).await);
        },
    )
    .await;
}

#[tokio::test]
async fn a_new_password_ends_streams_at_once() {
    with_server(
        |_| {},
        async |server| {
            let (home, pc) = server.home("alice", "Asia/Tokyo").await;
            let bob = server.user("bob").await;
            server.add_viewer(home.site, bob).await;
            let (phone, bob) = (server.cookie("alice").await, server.cookie("bob").await);
            let mut streams = [
                server.watch(home.site, &pc).await,
                server.watch(home.site, &phone).await,
            ];
            let mut other = server.watch(home.site, &bob).await;
            for events in streams.iter_mut().chain([&mut other]) {
                events.expect("state").await;
            }
            let started = Instant::now();
            let cookie = server.change(&pc, PASSWORD, NEW).await.cookie().0;
            for events in &mut streams {
                events.end().await;
            }
            assert!(started.elapsed() < Duration::from_secs(5));
            other.expect_nothing(Duration::from_millis(200)).await;
            // This browser can go on with its new session.
            let mut again = server.watch(home.site, &cookie).await;
            again.expect("state").await;
        },
    )
    .await;
}

/// The session is looked up first and the role after that, so a lock on the roles holds the request
/// in between.
#[tokio::test]
async fn a_stream_that_opens_during_the_change_does_not_stay() {
    with_server(
        |_| {},
        async |server| {
            let (home, pc) = server.home("alice", "Asia/Tokyo").await;
            let phone = server.cookie("alice").await;
            let mut outside = server.outside().await;
            sqlx::raw_sql("BEGIN; LOCK TABLE site_members")
                .execute(&mut outside)
                .await
                .unwrap();
            let path = site_path(home.site, "live");
            let change = async {
                server.wait_for_locks(1).await;
                assert_eq!(server.change(&pc, PASSWORD, NEW).await.status, 200);
                release(outside).await;
            };
            let (answer, ()) = tokio::join!(server.get(&path, &phone), change);
            answer.assert_error(401, "unauthenticated");
            assert_eq!(server.hub.viewers(home.site), 0);
        },
    )
    .await;
}

#[tokio::test]
async fn a_login_with_the_old_password_does_not_survive_the_change() {
    with_server(
        |_| {},
        async |server| {
            server.user("alice").await;
            let pc = server.cookie("alice").await;
            let phone = server.cookie("alice").await;

            // The password has been found right, but the change is first in the queue.
            let outside = server.hold_users().await;
            let login = async {
                server.wait_for_locks(1).await;
                server.login("alice", PASSWORD).await
            };
            let go = async {
                server.wait_for_locks(2).await;
                release(outside).await;
            };
            let (change, login, ()) = tokio::join!(server.change(&pc, PASSWORD, NEW), login, go);
            assert_eq!(change.status, 200);
            login.assert_error(401, "invalid_credentials");
            assert_eq!(login.header("set-cookie"), None);
            assert_eq!(server.count("sessions").await, 1);

            // The login is first, in a browser that had another session of the same user.
            let pc = change.cookie().0;
            let mut again = login_request("alice", NEW);
            let old = phone.parse().unwrap();
            again.headers_mut().insert("cookie", old);
            let outside = server.hold_users().await;
            let change = async {
                server.wait_for_locks(1).await;
                server.change(&pc, NEW, PASSWORD).await
            };
            let go = async {
                server.wait_for_locks(2).await;
                release(outside).await;
            };
            let (login, change, ()) = tokio::join!(server.request(again), change, go);
            assert_eq!((login.status, change.status), (200, 200));
            assert!(!server.is_logged_in(&login.cookie().0).await);
            assert!(server.is_logged_in(&change.cookie().0).await);
            assert_eq!(server.count("sessions").await, 1);
        },
    )
    .await;
}

#[tokio::test]
async fn of_two_changes_at_the_same_time_one_counts() {
    with_server(
        |_| {},
        async |server| {
            server.user("alice").await;
            let (pc, phone) = (server.cookie("alice").await, server.cookie("alice").await);
            let outside = server.hold_users().await;
            let go = async {
                server.wait_for_locks(2).await;
                release(outside).await;
            };
            let (first, second, ()) = tokio::join!(
                server.change(&pc, PASSWORD, "Password-of-the-pc"),
                server.change(&phone, PASSWORD, "Password-of-the-phone"),
                go
            );
            let (won, lost, password) = if first.status == 200 {
                (first, second, "Password-of-the-pc")
            } else {
                (second, first, "Password-of-the-phone")
            };
            assert_eq!(won.status, 200);
            lost.assert_error(401, "unauthenticated");
            assert!(server.is_logged_in(&won.cookie().0).await);
            assert_eq!(server.count("sessions").await, 1);
            assert_eq!(server.login("alice", password).await.status, 200);
        },
    )
    .await;
}

#[tokio::test]
async fn other_browsers_can_be_logged_out() {
    with_server(
        |_| {},
        async |server| {
            let (home, pc) = server.home("alice", "Asia/Tokyo").await;
            server.user("bob").await;
            let mut others = [server.cookie("alice").await, server.cookie("alice").await];
            let expired = server.cookie("alice").await;
            let bob = server.cookie("bob").await;
            sqlx::query(
                "UPDATE sessions SET last_used_at = last_used_at - interval '90 days'
                 WHERE token_hash = sha256(convert_to($1, 'UTF8'))",
            )
            .bind(expired.split_once('=').unwrap().1)
            .execute(&server.pool)
            .await
            .unwrap();
            let mut own = server.watch(home.site, &pc).await;
            own.expect("state").await;
            let mut phone = server.watch(home.site, &others[0]).await;

            let answer = server.end_others(&pc).await;
            assert_eq!((answer.status, &answer.body), (200, &json!({"ended": 2})));
            answer.assert_common_headers();
            assert_eq!(answer.header("set-cookie"), None);
            phone.end().await;
            for cookie in &mut others {
                assert!(!server.is_logged_in(cookie).await);
            }
            assert!(server.is_logged_in(&pc).await);
            assert!(server.is_logged_in(&bob).await, "somebody else");
            own.expect_nothing(Duration::from_millis(200)).await;
            assert_eq!(server.count("sessions").await, 2, "the expired one as well");

            assert_eq!(server.end_others(&pc).await.body, json!({"ended": 0}));
            assert_eq!(server.login("alice", PASSWORD).await.status, 200);
            for nobody in ["", others[0].as_str()] {
                let answer = server.end_others(nobody).await;
                answer.assert_error(401, "unauthenticated");
            }
            assert_eq!(server.count("sessions").await, 3);
        },
    )
    .await;
}

#[tokio::test]
async fn two_browsers_do_not_log_each_other_out() {
    with_server(
        |_| {},
        async |server| {
            server.user("alice").await;
            let (pc, phone) = (server.cookie("alice").await, server.cookie("alice").await);
            let outside = server.hold_users().await;
            let go = async {
                server.wait_for_locks(2).await;
                release(outside).await;
            };
            let (first, second, ()) =
                tokio::join!(server.end_others(&pc), server.end_others(&phone), go);
            let (won, lost) = if first.status == 200 {
                (first, second)
            } else {
                (second, first)
            };
            assert_eq!(won.body, json!({"ended": 1}));
            lost.assert_error(401, "unauthenticated");
            assert_eq!(server.count("sessions").await, 1);
        },
    )
    .await;
}

#[tokio::test]
async fn a_link_sets_a_new_password_once() {
    with_server(
        |_| {},
        async |server| {
            let (home, pc) = server.home("alice", "Asia/Tokyo").await;
            server.user("bob").await;
            let bob = server.cookie("bob").await;
            let alice: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = 'alice'")
                .fetch_one(&server.pool)
                .await
                .unwrap();
            let link = server.link(UserId(alice)).await;
            let row: String = sqlx::query_scalar("SELECT r::text FROM password_resets r")
                .fetch_one(&server.pool)
                .await
                .unwrap();
            assert!(!row.contains(&link), "only the hash is stored");

            for _ in 0..2 {
                let answer = server.lookup(&link).await;
                let expected = json!({"username": "alice"});
                assert_eq!((answer.status, &answer.body), (200, &expected));
                answer.assert_common_headers();
                assert_eq!(answer.header("set-cookie"), None);
            }
            assert!(server.is_logged_in(&pc).await, "nothing has happened yet");

            // Whoever forgot the password has tried a few, at the login and in a browser that was
            // still logged in.
            for _ in 0..10 {
                assert_eq!(server.login("alice", "wrong password").await.status, 401);
                assert_eq!(server.change(&pc, "wrong password", NEW).await.status, 403);
            }
            let mut events = server.watch(home.site, &pc).await;
            events.expect("state").await;

            let long_ago = async || {
                sqlx::raw_sql(
                    "UPDATE users SET password_set_at = '2020-01-01' WHERE username = 'alice'",
                )
                .execute(&server.pool)
                .await
                .unwrap();
            };
            long_ago().await;
            let answer = server.complete(&link, NEW).await;
            assert_eq!(answer.status, 200);
            let account = &answer.body["account"];
            assert_account(account, "alice", false, true, Timestamp::now());
            answer.assert_common_headers();
            let cookie = answer.cookie().0;
            events.end().await;
            assert_eq!(&server.get(ACCOUNT, &cookie).await.body, account);
            assert!(!server.is_logged_in(&pc).await);
            let other = server.get(ACCOUNT, &bob).await.body;
            assert_account(&other, "bob", false, false, Timestamp::now());
            // Nobody else is told that there was a link.
            let old = server.login("alice", PASSWORD).await;
            old.assert_error(401, "invalid_credentials");
            assert_eq!(&server.login("alice", NEW).await.body, account);

            server.lookup(&link).await.assert_error(404, "invalid_link");
            let again = server.complete(&link, "A-third-password").await;
            again.assert_error(404, "invalid_link");
            assert_eq!(again.header("set-cookie"), None);
            assert_eq!(server.count("password_resets").await, 0);
            assert!(server.is_logged_in(&cookie).await);
            long_ago().await;
            let answer = server.change(&cookie, NEW, PASSWORD).await;
            let account = &answer.body["account"];
            assert_account(account, "alice", false, false, Timestamp::now());
        },
    )
    .await;
}

#[tokio::test]
async fn links_that_do_not_work_all_look_the_same() {
    let now = at("2031-05-06T07:08:09Z");
    let day = SignedDuration::from_hours(24);
    with_server(
        // So that nothing can take the real time instead.
        |config| config.clock = Clock::starting_at(now),
        async |server| {
            let alice = server.user("alice").await;
            let bob = server.user("bob").await;
            let issue = async |user, time| {
                let (token, expires_at) = server.issue_reset(user, time).await.unwrap();
                assert_eq!(expires_at, time + day);
                token.expose().to_owned()
            };
            let expired = issue(bob, now - day).await;
            let replaced = issue(alice, now).await;
            // Almost over.
            let valid = issue(alice, now - day + SignedDuration::from_mins(5)).await;
            assert_eq!(server.count("password_resets").await, 2);

            let unknown = "0".repeat(64);
            let expected = [
                server.lookup(&unknown).await,
                server.complete(&unknown, NEW).await,
            ];
            for token in [
                &expired,
                &replaced,
                "",
                "\0",
                &valid[1..],
                &valid.to_uppercase(),
                &format!("#{valid}"),
            ] {
                let answers = [
                    server.lookup(token).await,
                    server.complete(token, NEW).await,
                ];
                for (mut answer, expected) in answers.into_iter().zip(&expected) {
                    answer.assert_error(404, "invalid_link");
                    let date = expected.headers["date"].clone();
                    answer.headers.insert("date", date);
                    assert_eq!(answer.headers, expected.headers, "{token}");
                }
            }
            assert_eq!(server.count("sessions").await, 0);
            for user in ["alice", "bob"] {
                assert_eq!(server.login(user, PASSWORD).await.status, 200);
            }
            assert_eq!(server.complete(&valid, NEW).await.status, 200);
        },
    )
    .await;
}

#[tokio::test]
async fn expired_links_are_deleted_by_the_clock_of_the_server() {
    let now = at("2031-05-06T07:08:09Z");
    with_server(
        |config| {
            config.clock = Clock::starting_at(now);
            config.maintenance_interval = Duration::from_millis(100);
        },
        async |server| {
            let alice = server.user("alice").await;
            let bob = server.user("bob").await;
            let hours = |hours| now - SignedDuration::from_hours(hours);
            let (valid, _) = server.issue_reset(alice, hours(23)).await.unwrap();
            server.issue_reset(bob, hours(24)).await.unwrap();
            let deleted = async {
                while server.count("password_resets").await == 2 {
                    sleep(Duration::from_millis(20)).await;
                }
            };
            timeout(PATIENCE, deleted).await.expect("one is deleted");
            sleep(Duration::from_millis(300)).await;
            assert_eq!(server.lookup(valid.expose()).await.status, 200);
        },
    )
    .await;
}

#[tokio::test]
async fn a_link_that_replaces_an_old_one_is_valid_for_a_full_day() {
    let now = at("2031-05-06T07:08:09Z");
    with_server(
        |config| config.clock = Clock::starting_at(now),
        async |server| {
            let alice = server.user("alice").await;
            let hours = |hours| now - SignedDuration::from_hours(hours);
            // The first one has expired by now, and the second one would have with its time.
            for issued in [25, 2] {
                let issued = hours(issued);
                let (link, until) = server.issue_reset(alice, issued).await.unwrap();
                assert_eq!(until, issued + SignedDuration::from_hours(24));
                let status = server.lookup(link.expose()).await.status;
                assert_eq!(status, if until > now { 200 } else { 404 });
            }
            let nobody = server.issue_reset(UserId(alice.0 + 1), now).await;
            assert!(matches!(nobody, Err(resets::IssueError::UnknownUser)));
        },
    )
    .await;
}

#[tokio::test]
async fn of_two_uses_of_a_link_at_the_same_time_one_counts() {
    with_server(
        |_| {},
        async |server| {
            let alice = server.user("alice").await;
            let link = server.link(alice).await;
            let outside = server.hold_users().await;
            // Both have found the link valid by then.
            let go = async {
                server.wait_for_locks(2).await;
                release(outside).await;
            };
            let (first, second, ()) = tokio::join!(
                server.complete(&link, "Password-of-the-first"),
                server.complete(&link, "Password-of-the-second"),
                go
            );
            let (won, lost, password) = if first.status == 200 {
                (first, second, "Password-of-the-first")
            } else {
                (second, first, "Password-of-the-second")
            };
            assert_eq!(won.status, 200);
            lost.assert_error(404, "invalid_link");
            assert_eq!(server.count("sessions").await, 1);
            assert!(server.is_logged_in(&won.cookie().0).await);
            assert_eq!(server.login("alice", password).await.status, 200);
        },
    )
    .await;
}

#[tokio::test]
async fn a_link_that_is_replaced_while_it_is_used_does_not_count() {
    with_server(
        |_| {},
        async |server| {
            let alice = server.user("alice").await;
            let old = server.link(alice).await;
            let outside = server.hold_users().await;
            let replace = async {
                server.wait_for_locks(1).await;
                let new = server.link(alice).await;
                release(outside).await;
                new
            };
            let (answer, new) = tokio::join!(server.complete(&old, NEW), replace);
            answer.assert_error(404, "invalid_link");
            assert_eq!(server.login("alice", PASSWORD).await.status, 200);
            assert_eq!(server.complete(&new, NEW).await.status, 200);
        },
    )
    .await;
}

#[tokio::test]
async fn a_link_replaces_the_session_of_somebody_else_in_the_same_browser() {
    with_server(
        |_| {},
        async |server| {
            let alice = server.user("alice").await;
            let (home, bob) = server.home("bob", "Asia/Tokyo").await;
            let on_phone = server.cookie("bob").await;
            let mut events = server.watch(home.site, &bob).await;
            events.expect("state").await;
            let send = async |token: &str| {
                let mut request = complete_request(token, NEW);
                let cookie = bob.parse().unwrap();
                request.headers_mut().insert("cookie", cookie);
                server.request(request).await
            };
            send("wrong").await.assert_error(404, "invalid_link");
            assert!(server.is_logged_in(&bob).await);

            let answer = send(&server.link(alice).await).await;
            let account = server.get(ACCOUNT, &answer.cookie().0).await;
            assert_eq!(account.body["username"], json!("alice"));
            events.end().await;
            assert!(!server.is_logged_in(&bob).await);
            assert!(server.is_logged_in(&on_phone).await);
            assert_eq!(server.login("bob", PASSWORD).await.status, 200);
        },
    )
    .await;
}

#[tokio::test]
async fn links_that_are_used_in_each_others_browsers_do_not_block_each_other() {
    with_server(
        |_| {},
        async |server| {
            let (alice, bob) = (server.user("alice").await, server.user("bob").await);
            for round in 0..5 {
                let at_alice = server.session(alice, format!("a{round:063}")).await;
                let at_bob = server.session(bob, format!("b{round:063}")).await;
                let request = async |user, cookie: &str| {
                    let mut request = complete_request(&server.link(user).await, NEW);
                    let cookie = cookie.parse().unwrap();
                    request.headers_mut().insert("cookie", cookie);
                    request
                };
                let for_bob = request(bob, &at_alice).await;
                let for_alice = request(alice, &at_bob).await;
                let outside = server.hold_users().await;
                let go = async {
                    server.wait_for_locks(2).await;
                    release(outside).await;
                };
                let (first, second, ()) =
                    tokio::join!(server.request(for_bob), server.request(for_alice), go);
                assert_eq!((first.status, second.status), (200, 200));
                assert!(!server.is_logged_in(&at_alice).await);
                assert!(!server.is_logged_in(&at_bob).await);
            }
        },
    )
    .await;
}

#[tokio::test]
async fn the_clean_up_does_not_wait_for_a_session_that_is_being_deleted() {
    with_server(
        |config| config.maintenance_interval = Duration::from_millis(100),
        async |server| {
            let alice = server.user("alice").await;
            let mut outside = server.outside().await;
            sqlx::query(
                "INSERT INTO sessions (token_hash, user_id, created_at, last_used_at)
                 SELECT sha256(convert_to(n::text, 'UTF8')), $1, now(), now() - interval '91 days'
                 FROM generate_series(1, 2) n",
            )
            .bind(alice.0)
            .execute(&mut outside)
            .await
            .unwrap();
            // Unless the clean-up was faster.
            sqlx::raw_sql("BEGIN; SELECT FROM sessions WHERE token_hash = sha256('1') FOR UPDATE")
                .execute(&mut outside)
                .await
                .unwrap();
            let rest = async {
                while server.count("sessions").await > 1 {
                    sleep(Duration::from_millis(20)).await;
                }
            };
            timeout(PATIENCE, rest).await.expect("the other one goes");
            release(outside).await;
            let all = async {
                while server.count("sessions").await > 0 {
                    sleep(Duration::from_millis(20)).await;
                }
            };
            timeout(PATIENCE, all).await.expect("now this one as well");
        },
    )
    .await;
}

#[tokio::test]
async fn other_web_sites_can_do_none_of_it() {
    with_server(
        |_| {},
        async |server| {
            let alice = server.user("alice").await;
            let (cookie, other) = (server.cookie("alice").await, server.cookie("alice").await);
            let link = server.link(alice).await;
            let requests = || {
                let others = Request::delete(OTHERS).header("cookie", &cookie);
                [
                    change_request(&cookie, PASSWORD, NEW),
                    others.body(String::new()).unwrap(),
                    link_request(LOOKUP, json!({"token": link})),
                    complete_request(&link, NEW),
                ]
            };
            for (name, value) in [
                ("sec-fetch-site", "cross-site"),
                ("sec-fetch-site", "same-site"),
                ("origin", "https://other.example"),
            ] {
                for mut request in requests() {
                    request.headers_mut().insert(name, value.parse().unwrap());
                    let answer = server.request(request).await;
                    answer.assert_error(403, "forbidden_origin");
                }
            }
            // What a form of another site can send without asking.
            for mut request in requests() {
                if request.method() == "POST" {
                    let text = "text/plain".parse().unwrap();
                    request.headers_mut().insert("content-type", text);
                    let answer = server.request(request).await;
                    answer.assert_error(415, "unsupported_media_type");
                }
            }
            for path in [CHANGE, OTHERS, LOOKUP, COMPLETE] {
                let answer = server.request(get(path).body(String::new()).unwrap()).await;
                answer.assert_error(405, "method_not_allowed");
            }
            assert!(server.is_logged_in(&cookie).await && server.is_logged_in(&other).await);
            assert_eq!(server.lookup(&link).await.status, 200);
            assert_eq!(server.login("alice", PASSWORD).await.status, 200);
        },
    )
    .await;
}

#[tokio::test]
async fn nothing_changes_while_the_database_is_stuck() {
    with_server(
        |config| config.limits.step_timeout = Duration::from_secs(1),
        async |server| {
            let alice = server.user("alice").await;
            let cookie = server.cookie("alice").await;
            let link = server.link(alice).await;
            let mut outside = server.outside().await;
            sqlx::raw_sql("BEGIN; LOCK TABLE users, sessions, password_resets")
                .execute(&mut outside)
                .await
                .unwrap();
            let answers = tokio::join!(
                server.change(&cookie, PASSWORD, NEW),
                server.end_others(&cookie),
                server.lookup(&link),
                server.complete(&link, NEW),
            );
            for answer in [answers.0, answers.1, answers.2, answers.3] {
                answer.assert_error(503, "unavailable");
            }
            release(outside).await;
            assert!(server.is_logged_in(&cookie).await);
            assert_eq!(server.login("alice", PASSWORD).await.status, 200);
            assert_eq!(server.lookup(&link).await.status, 200);
        },
    )
    .await;
}

#[tokio::test]
async fn no_password_and_no_link_gets_into_the_log() {
    let log = Log::capture();
    with_server(
        |_| {},
        async |server| {
            let alice = server.user("alice").await;
            let cookie = server.cookie("alice").await;
            server.change(&cookie, "wrong-one", NEW).await;
            server.change(&cookie, PASSWORD, "Shrt-1").await;
            let changed = server.change(&cookie, PASSWORD, NEW).await.cookie().0;
            server.end_others(&changed).await;
            let link = server.link(alice).await;
            server.lookup(&link).await;
            for body in [
                json!({"token": link, "new_password": 4815162342_u64}),
                json!({"token": [&link]}),
            ] {
                let answer = server.request(link_request(COMPLETE, body)).await;
                answer.assert_error(400, "invalid_request");
            }
            let used = server.complete(&link, "A-third-password").await.cookie().0;
            server.complete(&link, "A-fourth-password").await;
            server.get(SITES, &used).await;

            let text = log.text();
            for expected in ["password changed", "wrong password", "other sessions ended"] {
                assert!(text.contains(expected), "{expected}");
            }
            let value = |cookie: &str| cookie.split_once('=').unwrap().1.to_owned();
            for secret in [
                PASSWORD,
                NEW,
                "wrong-one",
                "Shrt-1",
                "A-third-password",
                "A-fourth-password",
                "4815162342",
                &link,
                &value(&cookie),
                &value(&changed),
                &value(&used),
                "alice",
            ] {
                assert!(!text.contains(secret), "{secret}");
            }
        },
    )
    .await;
}

#[tokio::test]
async fn the_administrator_issues_links_on_the_command_line() {
    with_database_url(async |url| {
        let database = url.clone();
        let test = async |server: &TestServer| {
            let alice = server.user("alice").await;
            let run = |command: &[&str]| {
                let output = Command::new(env!("CARGO_BIN_EXE_nichikon-server"))
                    .arg("admin")
                    .args(command)
                    .env("DATABASE_URL", &database)
                    .output()
                    .unwrap();
                let text = |bytes| String::from_utf8(bytes).unwrap();
                (
                    output.status.success(),
                    text(output.stdout),
                    text(output.stderr),
                )
            };
            let mut tokens = Vec::new();
            for name in ["Alice", "alice"] {
                let (success, link, notes) = run(&["reset-password", name]);
                assert!(success, "{notes}");
                let token = link.trim_end().strip_prefix("/password-reset#").unwrap();
                assert!(!notes.contains(token));
                tokens.push(token.to_owned());
            }
            let replaced = server.lookup(&tokens[0]).await;
            replaced.assert_error(404, "invalid_link");
            assert_eq!(server.complete(&tokens[1], NEW).await.status, 200);

            let (success, link, notes) = run(&["reset-password", "nobody"]);
            assert!(!success && link.is_empty());
            assert!(notes.contains("no user with this name"), "{notes}");

            // The list says who has brought in whom.
            let bob = server.user("bob").await;
            sqlx::query("UPDATE users SET invited_by = $1 WHERE id = $2")
                .bind(alice.0)
                .bind(bob.0)
                .execute(&server.pool)
                .await
                .unwrap();
            let (success, list, notes) = run(&["list"]);
            assert!(success, "{notes}");
            let expected = format!(
                "user {}: alice\nuser {}: bob, invited by alice\n",
                alice.0, bob.0
            );
            assert_eq!(list, expected);
        };
        run_server(url, |_| {}, test).await;
    })
    .await;
}
