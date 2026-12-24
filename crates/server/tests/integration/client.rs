//! From which address requests come, and what that is used for.

use std::time::Duration;

use futures_util::future::join_all;
use hyper::{Request, header::HeaderValue};
use nichikon_server::{ServerConfig, health};
use sqlx::raw_sql;

use crate::{
    browser::{PASSWORD, get, login_request},
    common::{Answer, Log, TestServer, with_server},
};

const ALICE: &str = "198.51.100.7";
const BOB: &str = "198.51.100.8";

/// The test plays the part of the proxy.
fn behind_a_proxy(config: &mut ServerConfig) {
    config.trusted_proxies = vec!["127.0.0.1".parse().unwrap()];
    config.login.failures_per_address = 3;
}

fn from(forwarded_for: &str, username: &str, password: &str) -> Request<String> {
    let mut request = login_request(username, password);
    let value = HeaderValue::from_str(forwarded_for).unwrap();
    request.headers_mut().insert("x-forwarded-for", value);
    request
}

impl TestServer {
    async fn login_from(&self, forwarded_for: &str, username: &str, password: &str) -> Answer {
        self.request(from(forwarded_for, username, password)).await
    }
}

#[tokio::test]
async fn an_address_has_to_wait_after_too_many_failures() {
    let log = Log::capture();
    with_server(behind_a_proxy, async |server| {
        server.user("alice").await;
        // With another name each time, and pretending to come from elsewhere.
        for i in 0..3 {
            let forwarded = format!("203.0.113.{i}, {ALICE}");
            let name = format!("typed-{i}");
            let answer = server.login_from(&forwarded, &name, "wrong password");
            assert_eq!(answer.await.status, 401);
        }
        for (name, password) in [("typed-9", "wrong password"), ("alice", PASSWORD)] {
            let answer = server.login_from(ALICE, name, password).await;
            answer.assert_error(429, "too_many_attempts");
            let wait: u64 = answer.header("retry-after").unwrap().parse().unwrap();
            assert!((14 * 60..=15 * 60).contains(&wait), "{wait}");
        }
        // Nobody else is kept out, not even with the same name.
        assert_eq!(server.login_from(BOB, "alice", PASSWORD).await.status, 200);

        let text = log.text();
        for reason in ["wrong user name or password", "too many wrong passwords"] {
            let line = text.lines().find(|line| line.contains(reason)).unwrap();
            assert!(line.contains(&format!("address={ALICE}")), "{line}");
        }
        assert!(text.contains("logged in"));
        for secret in [BOB, "typed-", "203.0.113."] {
            assert!(!text.contains(secret), "{secret}");
        }
    })
    .await;
}

#[tokio::test]
async fn only_failures_count_for_an_address() {
    let configure = |config: &mut ServerConfig| {
        behind_a_proxy(config);
        config.login.failures = 1;
    };
    with_server(configure, async |server| {
        server.user("alice").await;
        let login = async |name, password, status| {
            let answer = server.login_from(ALICE, name, password).await;
            assert_eq!(answer.status, status, "{name}");
        };
        // The second one is refused because of the name, without looking at the password.
        for status in [401, 429, 429, 429, 429] {
            login("typed-1", "wrong password", status).await;
        }
        login("typed-2", "wrong password", 401).await;
        // Those who know a password can neither lose their address by it nor win new attempts.
        for _ in 0..5 {
            login("alice", PASSWORD, 200).await;
        }
        login("typed-3", "wrong password", 401).await;
        login("alice", PASSWORD, 429).await;
    })
    .await;
}

#[tokio::test]
async fn attempts_at_the_same_time_do_not_get_past_the_limit_of_an_address() {
    let configure = |config: &mut ServerConfig| {
        behind_a_proxy(config);
        config.login.hashes = 1;
    };
    with_server(configure, async |server| {
        let names: Vec<_> = (0..20).map(|i| format!("typed-{i}")).collect();
        let logins = names
            .iter()
            .map(|name| server.login_from(ALICE, name, "wrong password"));
        let answers = join_all(logins).await;
        let count = |status| answers.iter().filter(|a| a.status == status).count();
        assert_eq!((count(401), count(429)), (3, 17));
    })
    .await;
}

#[tokio::test]
async fn nobody_is_locked_out_if_the_proxy_has_been_forgotten() {
    let log = Log::capture();
    let configure = |config: &mut ServerConfig| {
        behind_a_proxy(config);
        config.trusted_proxies.clear();
    };
    with_server(configure, async |server| {
        server.user("alice").await;
        for i in 0..5 {
            let name = format!("typed-{i}");
            let answer = server.login_from(ALICE, &name, "wrong password");
            assert_eq!(answer.await.status, 401);
        }
        assert_eq!(server.login_from(BOB, "alice", PASSWORD).await.status, 200);
        let text = log.text();
        assert_eq!(text.matches("TRUSTED_PROXY").count(), 1);
        assert!(text.contains("proxy=127.0.0.1"));
        assert!(!text.contains(ALICE), "nobody believes the header");
    })
    .await;
}

#[tokio::test]
async fn strangers_cannot_fill_the_log() {
    let log = Log::capture();
    with_server(behind_a_proxy, async |server| {
        let collector = |forwarded_for: String| {
            let request = get("/collector/v1").header("x-forwarded-for", forwarded_for);
            request.body(String::new()).unwrap()
        };
        let mut connection = server.open().await;
        for i in 0..30 {
            let request = collector(format!("198.51.100.{i}"));
            assert_eq!(connection.request_bytes(request).await.0.status, 401);
            let request = from(ALICE, "alice", "wrong password");
            connection.request_bytes(request).await;
        }
        let text = log.text();
        for refused in ["collector refused: no usable token", "login refused: "] {
            assert_eq!(text.matches(refused).count(), 10, "{refused}");
        }
        assert!(text.contains("address=198.51.100.9"));
        assert_eq!(text.matches("no more lines for a minute").count(), 2);
    })
    .await;
}

#[tokio::test]
async fn the_health_check_notices_a_broken_server_and_a_broken_database() {
    with_server(
        |config| config.limits.step_timeout = Duration::from_secs(1),
        async |server| {
            let port = server.addr.port();
            // Also if the server listens on all addresses.
            for listen in [server.addr, ([0, 0, 0, 0], port).into()] {
                health::check(listen, false).await.unwrap();
            }
            raw_sql("ALTER TABLE sessions RENAME TO away")
                .execute(&server.pool)
                .await
                .unwrap();
            assert!(health::check(server.addr, false).await.is_err());
            // Whoever does not look for a session does not ask the database.
            assert!(health::check(server.addr, true).await.is_ok());

            let nobody = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let unused = nobody.local_addr().unwrap();
            drop(nobody);
            assert!(health::check(unused, false).await.is_err());
        },
    )
    .await;
}
