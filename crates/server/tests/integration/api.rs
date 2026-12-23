use std::time::Duration;

use futures_util::future::join_all;
use hyper::{Request, header::HeaderValue, http::request::Builder};
use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx as _;
use nichikon_server::{
    Clock, UserId,
    accounts::{create_site, create_user},
};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::TcpStream,
    time::{Instant, sleep, timeout},
};

use crate::common::{Answer, Log, PATIENCE, TestServer, at, with_server};

const PASSWORD: &str = "made up password";
const LOGIN: &str = "/api/v1/auth/login";
const LOGOUT: &str = "/api/v1/auth/logout";
const ACCOUNT: &str = "/api/v1/account";
const SITES: &str = "/api/v1/sites";

fn get(path: &str) -> Builder {
    Request::get(path)
}

fn post(path: &str) -> Builder {
    Request::post(path)
}

fn login_request(username: &str, password: &str) -> Request<String> {
    post(LOGIN)
        .header("content-type", "application/json")
        .body(json!({"username": username, "password": password}).to_string())
        .unwrap()
}

impl TestServer {
    async fn user(&self, name: &str) -> UserId {
        create_user(&self.pool, name, PASSWORD, false)
            .await
            .unwrap()
    }

    async fn login(&self, username: &str, password: &str) -> Answer {
        self.request(login_request(username, password)).await
    }

    /// Logs in and returns what the browser sends as `Cookie` from then on.
    async fn cookie(&self, username: &str) -> String {
        let answer = self.login(username, PASSWORD).await;
        assert_eq!(answer.status, 200);
        answer.cookie().0
    }

    async fn get(&self, path: &str, cookie: &str) -> Answer {
        let request = get(path).header("cookie", cookie).body(String::new());
        self.request(request.unwrap()).await
    }

    async fn logout(&self, cookie: &str) -> Answer {
        let request = post(LOGOUT).header("cookie", cookie).body(String::new());
        self.request(request.unwrap()).await
    }
}

impl Answer {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(|value| value.to_str().unwrap())
    }

    /// The only cookie that is set, and its attributes.
    fn cookie(&self) -> (String, String) {
        assert_eq!(self.headers.get_all("set-cookie").iter().count(), 1);
        let text = self.header("set-cookie").unwrap();
        let (cookie, attributes) = text.split_once("; ").unwrap();
        (cookie.to_owned(), attributes.to_owned())
    }

    fn assert_error(&self, status: u16, code: &str) {
        assert_eq!((self.status, &self.body), (status, &json!({"code": code})));
        assert_eq!(self.header("content-type"), Some("application/json"));
        self.assert_common_headers();
    }

    fn assert_common_headers(&self) {
        assert_eq!(self.header("cache-control"), Some("no-store"));
        assert_eq!(self.header("x-content-type-options"), Some("nosniff"));
        let cors = |name: &hyper::header::HeaderName| name.as_str().starts_with("access-control");
        assert!(!self.headers.keys().any(cors));
    }
}

/// Makes the only session look as if it had not been used for longer.
async fn age_session(pool: &PgPool, hours: i32) {
    let result =
        sqlx::query("UPDATE sessions SET last_used_at = last_used_at - make_interval(hours => $1)")
            .bind(hours)
            .execute(pool)
            .await
            .unwrap();
    assert_eq!(result.rows_affected(), 1);
}

async fn last_used(pool: &PgPool) -> Timestamp {
    sqlx::query_scalar::<_, jiff_sqlx::Timestamp>("SELECT last_used_at FROM sessions")
        .fetch_one(pool)
        .await
        .unwrap()
        .to_jiff()
}

async fn sessions(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM sessions")
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_user_logs_in_and_out() {
    with_server(
        |_| {},
        async |server| {
            create_user(&server.pool, "Alice", PASSWORD, true)
                .await
                .unwrap();
            let alice = json!({"username": "alice", "is_admin": true});
            let answer = server.login("ALICE", PASSWORD).await;
            assert_eq!((answer.status, &answer.body), (200, &alice));
            answer.assert_common_headers();
            let (cookie, attributes) = answer.cookie();
            let value = cookie.strip_prefix("__Host-nichikon_session=").unwrap();
            assert_eq!(value.len(), 64);
            assert_eq!(
                attributes,
                "Path=/; Max-Age=7776000; HttpOnly; SameSite=Strict; Secure"
            );
            let row: String = sqlx::query_scalar("SELECT s::text FROM sessions s")
                .fetch_one(&server.pool)
                .await
                .unwrap();
            assert!(!row.contains(value), "only the hash is stored");

            let answer = server.get(ACCOUNT, &cookie).await;
            assert_eq!((answer.status, &answer.body), (200, &alice));
            assert_eq!(answer.header("set-cookie"), None);
            answer.assert_common_headers();

            for _ in 0..2 {
                let answer = server.logout(&cookie).await;
                assert_eq!((answer.status, &answer.body), (204, &Value::Null));
                answer.assert_common_headers();
                let (cleared, attributes) = answer.cookie();
                assert_eq!(cleared, "__Host-nichikon_session=");
                assert_eq!(
                    attributes,
                    "Path=/; Max-Age=0; HttpOnly; SameSite=Strict; Secure"
                );
                assert_eq!(sessions(&server.pool).await, 0);
            }
            let without = post(LOGOUT).body(String::new()).unwrap();
            assert_eq!(server.request(without).await.status, 204);
            server
                .get(ACCOUNT, &cookie)
                .await
                .assert_error(401, "unauthenticated");
        },
    )
    .await;
}

#[tokio::test]
async fn cookies_can_work_over_plain_http() {
    let log = Log::capture();
    with_server(
        |config| config.insecure_cookies = true,
        async |server| {
            server.user("alice").await;
            let (cookie, attributes) = server.login("alice", PASSWORD).await.cookie();
            assert!(cookie.starts_with("nichikon_session="));
            assert_eq!(
                attributes,
                "Path=/; Max-Age=7776000; HttpOnly; SameSite=Strict"
            );
            assert_eq!(server.get(ACCOUNT, &cookie).await.status, 200);
            let (cleared, _) = server.logout(&cookie).await.cookie();
            assert_eq!(cleared, "nichikon_session=");
            assert_eq!(server.get(ACCOUNT, &cookie).await.status, 401);
        },
    )
    .await;
    assert!(log.text().contains("cookies are also sent over plain HTTP"));
}

#[tokio::test]
async fn users_see_only_the_sites_they_are_members_of() {
    with_server(
        |_| {},
        async |server| {
            let alice = server.user("alice").await;
            server.user("bob").await;
            create_user(&server.pool, "admin", PASSWORD, true)
                .await
                .unwrap();
            let home = create_site(&server.pool, "alice", "Home", "Asia/Tokyo").await;
            let other = create_site(&server.pool, "bob", "Bob's", "Europe/Paris").await;
            let office = create_site(&server.pool, "alice", "Office", "Asia/Tokyo").await;
            let (home, other, office) = (home.unwrap(), other.unwrap(), office.unwrap());

            let list = async |user: &str| {
                let cookie = server.cookie(user).await;
                let answer = server.get(SITES, &cookie).await;
                assert_eq!(answer.status, 200);
                answer.assert_common_headers();
                answer.body
            };
            let home = json!(
                {"id": home.0, "name": "Home", "timezone": "Asia/Tokyo", "role": "owner"}
            );
            let office = json!(
                {"id": office.0, "name": "Office", "timezone": "Asia/Tokyo", "role": "owner"}
            );
            let bobs = |role: &str| {
                json!({"id": other.0, "name": "Bob's", "timezone": "Europe/Paris", "role": role})
            };
            assert_eq!(list("alice").await, json!({"sites": [home, office]}));
            assert_eq!(list("bob").await, json!({"sites": [bobs("owner")]}));
            assert_eq!(list("admin").await, json!({"sites": []}));

            sqlx::query(
                "INSERT INTO site_members (site_id, user_id, role) VALUES ($1, $2, 'viewer')",
            )
            .bind(other.0)
            .bind(alice.0)
            .execute(&server.pool)
            .await
            .unwrap();
            assert_eq!(
                list("alice").await,
                json!({"sites": [home, bobs("viewer"), office]})
            );
        },
    )
    .await;
}

#[tokio::test]
async fn requests_without_a_valid_session_get_401() {
    with_server(
        |_| {},
        async |server| {
            server.user("alice").await;
            let cookie = server.cookie("alice").await;
            let (name, value) = cookie.split_once('=').unwrap();
            for path in [ACCOUNT, SITES] {
                let nothing = get(path).body(String::new()).unwrap();
                server
                    .request(nothing)
                    .await
                    .assert_error(401, "unauthenticated");
                for wrong in [
                    format!("{name}="),
                    format!("{name}={}", &value[1..]),
                    format!("{name}={}", "0".repeat(64)),
                    format!("nichikon_session={value}"),
                ] {
                    server
                        .get(path, &wrong)
                        .await
                        .assert_error(401, "unauthenticated");
                }
                assert_eq!(server.get(path, &cookie).await.status, 200);
            }

            // Together with a user, the sessions go too.
            sqlx::query("DELETE FROM users")
                .execute(&server.pool)
                .await
                .unwrap();
            assert_eq!(sessions(&server.pool).await, 0);
            assert_eq!(server.get(ACCOUNT, &cookie).await.status, 401);
        },
    )
    .await;
}

#[tokio::test]
async fn a_session_ends_90_days_after_its_last_use() {
    with_server(
        // So that nothing can take the real time instead.
        |config| config.clock = Clock::starting_at(at("2031-05-06T07:08:09Z")),
        async |server| {
            server.user("alice").await;
            let cookie = server.cookie("alice").await;
            // One hour less than 90 days, twice.
            for _ in 0..2 {
                age_session(&server.pool, 90 * 24 - 1).await;
                assert_eq!(server.get(ACCOUNT, &cookie).await.status, 200);
            }
            age_session(&server.pool, 90 * 24).await;
            let answer = server.get(ACCOUNT, &cookie).await;
            answer.assert_error(401, "unauthenticated");
            assert_eq!(answer.header("set-cookie"), None);
            assert_eq!(sessions(&server.pool).await, 1, "refused, not deleted");
        },
    )
    .await;
}

#[tokio::test]
async fn the_row_and_the_cookie_are_renewed_together() {
    let clock = Clock::starting_at(at("2031-05-06T07:08:09Z"));
    with_server(
        |config| config.clock = clock,
        async |server| {
            server.user("alice").await;
            let answer = server.login("alice", PASSWORD).await;
            let set = answer.cookie();
            let cookie = &set.0;

            age_session(&server.pool, 1).await;
            sqlx::query("UPDATE sessions SET last_used_at = last_used_at + interval '1 minute'")
                .execute(&server.pool)
                .await
                .unwrap();
            let before = last_used(&server.pool).await;
            let answer = server.get(ACCOUNT, cookie).await;
            assert_eq!(answer.header("set-cookie"), None, "within the hour");
            assert_eq!(last_used(&server.pool).await, before);

            age_session(&server.pool, 1).await;
            let answers = join_all((0..5).map(|_| server.get(SITES, cookie))).await;
            let renewed: Vec<_> = answers
                .iter()
                .filter(|answer| answer.header("set-cookie").is_some())
                .collect();
            assert!(answers.iter().all(|answer| answer.status == 200));
            assert_eq!(renewed.len(), 1, "written once");
            assert_eq!(renewed[0].cookie(), set, "the same cookie as at the login");
            let age = clock.now().duration_since(last_used(&server.pool).await);
            assert!(age.abs() < SignedDuration::from_secs(30), "{age}");

            let answer = server.get(ACCOUNT, cookie).await;
            assert_eq!(answer.header("set-cookie"), None);
        },
    )
    .await;
}

#[tokio::test]
async fn expired_sessions_are_deleted_by_the_clock_of_the_server() {
    let now = at("2031-05-06T07:08:09Z");
    with_server(
        |config| {
            config.clock = Clock::starting_at(now);
            config.maintenance_interval = Duration::from_millis(100);
        },
        async |server| {
            let user = server.user("alice").await;
            let cookie = server.cookie("alice").await;
            assert!(last_used(&server.pool).await >= now);
            let day = SignedDuration::from_hours(24);
            for (byte, age) in [(1_u8, 90 * day), (2, 89 * day)] {
                sqlx::query(
                    "INSERT INTO sessions (token_hash, user_id, created_at, last_used_at)
                     VALUES ($1, $2, $3, $3)",
                )
                .bind([byte; 32])
                .bind(user.0)
                .bind((now - age).to_sqlx())
                .execute(&server.pool)
                .await
                .unwrap();
            }
            let deleted = async {
                while sessions(&server.pool).await == 3 {
                    sleep(Duration::from_millis(20)).await;
                }
            };
            timeout(PATIENCE, deleted).await.expect("one is deleted");
            sleep(Duration::from_millis(300)).await;
            assert_eq!(sessions(&server.pool).await, 2);
            assert_eq!(server.get(ACCOUNT, &cookie).await.status, 200);
        },
    )
    .await;
}

#[tokio::test]
async fn a_login_replaces_the_session_of_the_same_browser() {
    with_server(
        |_| {},
        async |server| {
            server.user("alice").await;
            server.user("bob").await;
            let phone = server.cookie("alice").await;
            let first = server.cookie("alice").await;
            assert_ne!(first, phone);

            let mut request = login_request("bob", PASSWORD);
            let headers = request.headers_mut();
            headers.insert("cookie", first.parse().unwrap());
            let second = server.request(request).await.cookie().0;
            assert_ne!(
                second, first,
                "a cookie from before the login is worth nothing"
            );
            assert_eq!(server.get(ACCOUNT, &first).await.status, 401);
            assert_eq!(
                server.get(ACCOUNT, &second).await.body["username"],
                json!("bob")
            );
            assert_eq!(server.get(ACCOUNT, &phone).await.status, 200);

            // A login that fails leaves the session alone.
            let mut request = login_request("bob", "wrong password");
            let headers = request.headers_mut();
            headers.insert("cookie", second.parse().unwrap());
            assert_eq!(server.request(request).await.status, 401);
            assert_eq!(server.get(ACCOUNT, &second).await.status, 200);
        },
    )
    .await;
}

#[tokio::test]
async fn other_web_sites_cannot_send_requests() {
    with_server(
        |_| {},
        async |server| {
            server.user("alice").await;
            let cookie = server.cookie("alice").await;
            let own = format!("http://{}", server.addr);
            let foreign: [&[(&str, &str)]; 5] = [
                &[("sec-fetch-site", "cross-site")],
                &[("sec-fetch-site", "same-site")],
                &[("sec-fetch-site", "cross-site"), ("origin", &own)],
                &[("origin", "https://other.example")],
                &[("origin", "null")],
            ];
            let with = |mut request: Request<String>, headers: &[(&'static str, &str)]| {
                for (name, value) in headers {
                    request.headers_mut().insert(*name, value.parse().unwrap());
                }
                request
            };
            let logout = || {
                post(LOGOUT)
                    .header("cookie", &cookie)
                    .body(String::new())
                    .unwrap()
            };
            for headers in foreign {
                for request in [
                    login_request("alice", PASSWORD),
                    logout(),
                    post("/api/unknown").body(String::new()).unwrap(),
                ] {
                    let answer = server.request(with(request, headers)).await;
                    answer.assert_error(403, "forbidden_origin");
                    assert_eq!(answer.header("set-cookie"), None);
                }
                // Reading is harmless, because the browser does not show the answer to the site.
                let read = get(ACCOUNT).header("cookie", &cookie).body(String::new());
                let answer = server.request(with(read.unwrap(), headers)).await;
                assert_eq!(answer.status, 200);
                answer.assert_common_headers();
            }
            let preflight = Request::options(LOGIN)
                .header("origin", "https://other.example")
                .header("access-control-request-method", "POST")
                .body(String::new());
            let answer = server.request(preflight.unwrap()).await;
            answer.assert_error(405, "method_not_allowed");

            for headers in [
                &[("sec-fetch-site", "same-origin"), ("origin", own.as_str())][..],
                &[("sec-fetch-site", "none")],
                &[("origin", &own)],
            ] {
                let request = with(login_request("alice", PASSWORD), headers);
                assert_eq!(server.request(request).await.status, 200);
            }
            let request = with(logout(), &[("sec-fetch-site", "same-origin")]);
            assert_eq!(server.request(request).await.status, 204);
        },
    )
    .await;
}

#[tokio::test]
async fn every_error_has_a_code() {
    with_server(
        |_| {},
        async |server| {
            let send = async |request: Builder, body: &str| {
                server.request(request.body(body.to_owned()).unwrap()).await
            };
            let login = json!({"username": "alice", "password": PASSWORD}).to_string();
            for path in ["/api", "/api/", "/api/unknown", "/api/v1", "/api/v2/sites"] {
                send(get(path), "").await.assert_error(404, "not_found");
            }
            let answer = send(get(LOGIN), "").await;
            answer.assert_error(405, "method_not_allowed");
            assert_eq!(answer.header("allow"), Some("POST"));

            for content_type in ["text/plain", "application/x-www-form-urlencoded", ""] {
                send(post(LOGIN).header("content-type", content_type), &login)
                    .await
                    .assert_error(415, "unsupported_media_type");
            }
            send(post(LOGIN), &login)
                .await
                .assert_error(415, "unsupported_media_type");
            send(post(LOGIN), "")
                .await
                .assert_error(415, "unsupported_media_type");

            let json = || post(LOGIN).header("content-type", "application/json; charset=utf-8");
            for body in ["", "{", "[]", "{}", r#"{"username": "a", "password": 1}"#] {
                send(json(), body)
                    .await
                    .assert_error(400, "invalid_request");
            }
            let large = json!({"username": "alice", "password": "x".repeat(20_000)});
            send(json(), &large.to_string())
                .await
                .assert_error(413, "request_too_large");
            send(json(), &login)
                .await
                .assert_error(401, "invalid_credentials");
        },
    )
    .await;
}

#[tokio::test]
async fn an_unknown_user_looks_like_a_wrong_password() {
    with_server(
        |_| {},
        async |server| {
            server.user("alice").await;
            let expected = server.login("alice", "wrong password").await;
            expected.assert_error(401, "invalid_credentials");
            let long = "x".repeat(2000);
            for (username, password) in [
                ("bob", "wrong password"),
                ("bob", PASSWORD),
                ("", ""),
                ("alice\0", PASSWORD),
                ("alice ", PASSWORD),
                (&long, PASSWORD),
                ("alice", &long),
                ("bob", &long),
            ] {
                let mut answer = server.login(username, password).await;
                answer
                    .headers
                    .insert("date", expected.headers["date"].clone());
                assert_eq!(answer.status, expected.status);
                assert_eq!(answer.body, expected.body);
                assert_eq!(answer.headers, expected.headers);
            }
            assert_eq!(sessions(&server.pool).await, 0);
        },
    )
    .await;
}

#[tokio::test]
async fn every_login_calculates_a_hash() {
    let log = Log::capture();
    with_server(
        |config| {
            // Whoever needs one waits in vain.
            config.login.hashes = 0;
            config.login.hash_wait = Duration::from_millis(50);
        },
        async |server| {
            server.user("alice").await;
            let long = "x".repeat(2000);
            // More than the failures that are allowed, since no password has been checked.
            for _ in 0..12 {
                for (username, password) in [
                    ("alice", PASSWORD),
                    ("bob", PASSWORD),
                    ("typed into the name field", PASSWORD),
                    (&long, PASSWORD),
                    ("alice", &long),
                ] {
                    let answer = server.login(username, password).await;
                    answer.assert_error(503, "unavailable");
                }
            }
        },
    )
    .await;
    let text = log.text();
    assert!(text.contains("too many at the same time"));
    for secret in [PASSWORD, "typed into the name field", "xxxxxxxx"] {
        assert!(!text.contains(secret), "{secret}");
    }
}

#[tokio::test]
async fn a_mistake_in_the_server_is_no_reason_to_try_again() {
    let log = Log::capture();
    with_server(
        |_| {},
        async |server| {
            server.user("alice").await;
            let cookie = server.cookie("alice").await;
            age_session(&server.pool, 2).await;
            sqlx::raw_sql(
                "ALTER TABLE sites RENAME COLUMN timezone TO zone;
                 UPDATE users SET password_hash = 'broken'",
            )
            .execute(&server.pool)
            .await
            .unwrap();
            let answer = server.get(SITES, &cookie).await;
            answer.assert_error(500, "internal");
            // The row has been written by then, so the browser has to hear of it all the same.
            assert_eq!(answer.cookie().0, cookie);
            let answer = server.login("alice", PASSWORD).await;
            answer.assert_error(500, "internal");
        },
    )
    .await;
    let text = log.text();
    assert!(text.contains("timezone") && text.contains("cannot check a password"));
}

#[tokio::test]
async fn a_user_who_is_deleted_during_the_login_is_unknown() {
    with_server(
        |_| {},
        async |server| {
            server.user("alice").await;
            // The latest possible moment.
            sqlx::raw_sql(
                "CREATE FUNCTION delete_user() RETURNS trigger LANGUAGE plpgsql AS
                 $$ BEGIN DELETE FROM users WHERE id = NEW.user_id; RETURN NEW; END $$;
                 CREATE TRIGGER delete_user BEFORE INSERT ON sessions
                 FOR EACH ROW EXECUTE FUNCTION delete_user()",
            )
            .execute(&server.pool)
            .await
            .unwrap();
            let answer = server.login("alice", PASSWORD).await;
            answer.assert_error(401, "invalid_credentials");
            assert_eq!(answer.header("set-cookie"), None);
        },
    )
    .await;
}

#[tokio::test]
async fn the_longest_name_and_password_fit_however_they_are_written() {
    with_server(
        |_| {},
        async |server| {
            let (name, password) = ("n".repeat(254), "p".repeat(1024));
            create_user(&server.pool, &name, &password, false)
                .await
                .unwrap();
            let escaped = |text: &str| -> String {
                text.chars()
                    .map(|c| format!("\\u{:04x}", c as u32))
                    .collect()
            };
            let body = format!(
                r#"{{"username": "{}", "password": "{}"}}"#,
                escaped(&name),
                escaped(&password)
            );
            let request = post(LOGIN).header("content-type", "application/json");
            let answer = server.request(request.body(body).unwrap()).await;
            assert_eq!(
                (answer.status, &answer.body["username"]),
                (200, &json!(name))
            );
        },
    )
    .await;
}

#[tokio::test]
async fn handlers_without_a_body_do_not_look_at_it() {
    with_server(
        |_| {},
        async |server| {
            server.user("alice").await;
            let cookie = server.cookie("alice").await;
            for (method, path, status) in [("GET", ACCOUNT, "200"), ("POST", LOGOUT, "204")] {
                let mut stream = TcpStream::connect(server.addr).await.unwrap();
                let request = format!(
                    "{method} {path} HTTP/1.1\r\nHost: x\r\nCookie: {cookie}\r\n\
                     Transfer-Encoding: chunked\r\nConnection: close\r\n\r\n0\r\n\r\n"
                );
                stream.write_all(request.as_bytes()).await.unwrap();
                let mut answer = String::new();
                let end = timeout(PATIENCE, stream.read_to_string(&mut answer)).await;
                end.expect("the server closes").unwrap();
                let start = format!("HTTP/1.1 {status}");
                assert!(answer.starts_with(&start), "{answer}");
            }
            assert_eq!(sessions(&server.pool).await, 0);

            let cookie = server.cookie("alice").await;
            let request = post(LOGOUT)
                .header("cookie", cookie)
                .header("content-type", "text/plain")
                .body("anything".to_owned());
            assert_eq!(server.request(request.unwrap()).await.status, 204);
            assert_eq!(sessions(&server.pool).await, 0);
        },
    )
    .await;
}

#[tokio::test]
async fn a_cookie_planted_by_another_host_does_not_count() {
    with_server(
        |_| {},
        async |server| {
            server.user("alice").await;
            server.user("mallory").await;
            let own = server.cookie("alice").await;
            let planted = server.cookie("mallory").await;
            for space in ['\u{a0}', '\u{85}', '\u{2000}', '\u{3000}'] {
                let send = async |cookies: String| {
                    let cookies = HeaderValue::from_bytes(cookies.as_bytes()).unwrap();
                    let request = get(ACCOUNT).header("cookie", cookies).body(String::new());
                    server.request(request.unwrap()).await
                };
                let answer = send(format!("{space}{planted}")).await;
                answer.assert_error(401, "unauthenticated");
                let answer = send(format!("{space}{planted}; {own}")).await;
                assert_eq!(answer.body["username"], json!("alice"));
            }
        },
    )
    .await;
}

#[tokio::test]
async fn a_name_has_to_wait_after_ten_failures() {
    with_server(
        |_| {},
        async |server| {
            server.user("alice").await;
            server.user("bob").await;
            // Nine failures are forgiven by a success.
            for _ in 0..2 {
                for _ in 0..9 {
                    assert_eq!(server.login("alice", "wrong password").await.status, 401);
                }
                assert_eq!(server.login("alice", PASSWORD).await.status, 200);
            }
            for name in ["alice", "nobody"] {
                for attempt in 0..10 {
                    let name = if attempt % 2 == 0 {
                        name.to_owned()
                    } else {
                        name.to_uppercase()
                    };
                    assert_eq!(server.login(&name, "wrong password").await.status, 401);
                }
                for password in ["wrong password", PASSWORD] {
                    let answer = server.login(name, password).await;
                    answer.assert_error(429, "too_many_attempts");
                    let wait: u64 = answer.header("retry-after").unwrap().parse().unwrap();
                    assert!((14 * 60..=15 * 60).contains(&wait), "{wait}");
                }
            }
            assert_eq!(server.login("bob", PASSWORD).await.status, 200);
        },
    )
    .await;
}

#[tokio::test]
async fn attempts_at_the_same_time_do_not_get_past_the_limit() {
    with_server(
        |config| {
            config.login.hashes = 1;
            config.login.hash_wait = PATIENCE;
        },
        async |server| {
            server.user("alice").await;
            let wrong = join_all((0..40).map(|_| server.login("alice", "wrong password")));
            // Arrives while the others wait for their turn, and few of them have failed yet.
            let right = async {
                sleep(Duration::from_millis(50)).await;
                server.login("alice", PASSWORD).await
            };
            let (wrong, right) = tokio::join!(wrong, right);
            let count = |status| wrong.iter().filter(|a| a.status == status).count();
            assert_eq!((count(401), count(429)), (10, 30));
            right.assert_error(429, "too_many_attempts");
        },
    )
    .await;
}

#[tokio::test]
async fn a_failure_is_forgotten_after_its_time() {
    with_server(
        |config| {
            config.login.failures = 2;
            config.login.period = Duration::from_secs(2);
        },
        async |server| {
            server.user("alice").await;
            for status in [401, 401, 429] {
                assert_eq!(server.login("alice", "wrong password").await.status, status);
            }
            let answer = server.login("alice", PASSWORD).await;
            let wait: u64 = answer.header("retry-after").unwrap().parse().unwrap();
            sleep(Duration::from_secs(wait)).await;
            assert_eq!(server.login("alice", PASSWORD).await.status, 200);
        },
    )
    .await;
}

#[tokio::test]
async fn a_stuck_database_does_not_hold_requests() {
    with_server(
        |config| config.limits.step_timeout = Duration::from_secs(1),
        async |server| {
            server.user("alice").await;
            let cookie = server.cookie("alice").await;
            let mut outside = server.outside().await;
            sqlx::raw_sql("BEGIN; LOCK TABLE users, sessions")
                .execute(&mut outside)
                .await
                .unwrap();
            let started = Instant::now();
            let (login, account, logout) = tokio::join!(
                server.login("alice", PASSWORD),
                server.get(ACCOUNT, &cookie),
                server.logout(&cookie),
            );
            for answer in [login, account, logout] {
                answer.assert_error(503, "unavailable");
            }
            assert!(started.elapsed() < Duration::from_secs(3));
            sqlx::raw_sql("ROLLBACK")
                .execute(&mut outside)
                .await
                .unwrap();
            assert_eq!(server.get(ACCOUNT, &cookie).await.status, 200);
        },
    )
    .await;
}

#[tokio::test]
async fn a_body_that_never_ends_is_cut_off() {
    with_server(
        |config| config.limits.step_timeout = Duration::from_millis(500),
        async |server| {
            let mut stream = TcpStream::connect(server.addr).await.unwrap();
            let head = format!(
                "POST {LOGIN} HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\n\
                 Content-Length: 100\r\n\r\n{{"
            );
            stream.write_all(head.as_bytes()).await.unwrap();
            let mut answer = String::new();
            let end = timeout(PATIENCE / 2, stream.read_to_string(&mut answer)).await;
            end.expect("the server closes").unwrap();
            assert!(answer.starts_with("HTTP/1.1 503"), "{answer}");
        },
    )
    .await;
}

#[tokio::test]
async fn no_secrets_get_into_the_log() {
    let log = Log::capture();
    let mut secrets = vec![PASSWORD.to_owned()];
    with_server(
        |_| {},
        async |server| {
            server.user("alice").await;
            create_site(&server.pool, "alice", "Home", "Asia/Tokyo")
                .await
                .unwrap();
            let cookie = server.cookie("alice").await;
            age_session(&server.pool, 2).await;
            let answer = server.get(SITES, &cookie).await;
            assert!(answer.header("set-cookie").is_some());
            secrets.push(cookie.split_once('=').unwrap().1.to_owned());

            // The password in the wrong field, too often, and in a body that cannot be read.
            for _ in 0..11 {
                server.login("typed-into-the-name-field", "wrong-one").await;
            }
            for body in [
                r#"{"username": "typed-into-the-name-field", "password": 4815162342}"#,
                r#"{"username": "typed-into-the-name-field", "password": "wrong-one""#,
            ] {
                let request = post(LOGIN).header("content-type", "application/json");
                let request = request.body(body.to_owned()).unwrap();
                assert_eq!(server.request(request).await.status, 400);
            }
            assert_eq!(server.logout(&cookie).await.status, 204);
        },
    )
    .await;
    secrets.extend(["typed-into-the-name-field", "wrong-one", "4815162342"].map(str::to_owned));
    let text = log.text();
    assert!(text.contains("logged in") && text.contains("login refused"));
    for secret in secrets {
        assert!(!text.contains(&secret), "{secret}");
    }
}
