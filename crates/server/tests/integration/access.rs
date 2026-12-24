use std::time::Duration;

use nichikon_server::{
    SiteId, Token,
    accounts::{self, Role, create_collector, revoke_collector},
};

use sqlx::{AssertSqlSafe, Connection as _, PgConnection};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::TcpStream,
    time::timeout,
};

use crate::common::{PATIENCE, Values, count, hello, recent_minute, with_database, with_server};

#[tokio::test]
async fn requests_without_a_valid_token_get_401() {
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            let revoked = server.site().await;
            revoke_collector(&server.pool, revoked.collector)
                .await
                .unwrap();
            let valid = site.token.expose();
            for header in [
                String::new(),
                "Bearer".to_owned(),
                "Bearer nkc_".to_owned(),
                format!("Basic {valid}"),
                valid.to_owned(),
                format!("Bearer {}", Token::generate().unwrap().expose()),
                format!("Bearer {}", revoked.token.expose()),
            ] {
                let status = server.try_connect(&header).await.err();
                assert_eq!(status.map(|status| status.as_u16()), Some(401));
            }
            assert!(server.try_connect(&format!("bearer {valid}")).await.is_ok());
        },
    )
    .await;
}

#[tokio::test]
async fn only_the_hash_of_a_token_is_stored() {
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            let row: String = sqlx::query_scalar("SELECT c::text FROM collectors c WHERE id = $1")
                .bind(site.collector.0)
                .fetch_one(&server.pool)
                .await
                .unwrap();
            let digits = site.token.expose().strip_prefix("nkc_").unwrap();
            assert!(!row.contains(digits));
        },
    )
    .await;
}

#[tokio::test]
async fn revoking_a_token_ends_its_connection() {
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            let (_, other_token) = create_collector(&server.pool, site.site, "other")
                .await
                .unwrap();
            let mut client = server.connect_device(&site.token, 1).await;
            let mut other = server.connect_device(&other_token, 1).await;
            client
                .store(vec![Values::default().at(recent_minute(-1))])
                .await;
            other.store(vec![]).await;

            // What the command line does in a process of its own.
            revoke_collector(&server.pool, site.collector)
                .await
                .unwrap();
            let (code, reason) = client.closed().await;
            assert_eq!(
                (code, reason.as_str()),
                (1008, "the token has been revoked")
            );
            other
                .store(vec![Values::default().at(recent_minute(-2))])
                .await;
        },
    )
    .await;
}

#[tokio::test]
async fn a_token_can_be_revoked_before_hello() {
    with_server(
        |_| {},
        async |server| {
            // The server looks for revoked tokens when it starts. Afterwards it does so only when
            // one is announced, so this one shows that the first look is over.
            let announced = server.site().await;
            let mut client = server.connect_device(&announced.token, 2).await;
            client.store(vec![]).await;
            revoke_collector(&server.pool, announced.collector)
                .await
                .unwrap();
            client.closed().await;

            let site = server.site().await;
            let mut client = server.connect(&site.token).await;
            server.revoke_silently(site.collector).await;
            client.send(&hello(Some(1))).await;
            let end = (1008, "the token has been revoked".to_owned());
            assert_eq!(client.closed().await, end);
            assert!(!server.hub.is_online(site.site));
        },
    )
    .await;
}

#[tokio::test]
async fn a_revocation_is_found_without_its_announcement() {
    with_server(
        |config| config.revocation_check_interval = Duration::from_millis(200),
        async |server| {
            let site = server.site().await;
            let mut client = server.connect_device(&site.token, 1).await;
            client.store(vec![]).await;
            server.revoke_silently(site.collector).await;
            let end = (1008, "the token has been revoked".to_owned());
            assert_eq!(client.closed().await, end);
        },
    )
    .await;
}

#[tokio::test]
async fn collectors_get_503_while_the_database_is_down() {
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            // As close as one database comes to being down while the others are needed.
            let options = server.pool.connect_options();
            let name = options.get_database().unwrap();
            let mut admin =
                PgConnection::connect_with(&options.as_ref().clone().database("postgres"))
                    .await
                    .unwrap();
            let mut allow = async |allowed: bool| {
                sqlx::query(AssertSqlSafe(format!(
                    "ALTER DATABASE {name} ALLOW_CONNECTIONS {allowed}"
                )))
                .execute(&mut admin)
                .await
                .unwrap();
                sqlx::query(
                    "SELECT pg_terminate_backend(pid) FROM pg_stat_activity
                     WHERE datname = $1 AND NOT $2",
                )
                .bind(name)
                .bind(allowed)
                .execute(&mut admin)
                .await
                .unwrap();
            };
            let authorization = format!("Bearer {}", site.token.expose());

            allow(false).await;
            let status = server.try_connect(&authorization).await.err();
            assert_eq!(status.map(|status| status.as_u16()), Some(503));
            allow(true).await;
            let mut client = server.connect_device(&site.token, 1).await;
            client.store(vec![]).await;
        },
    )
    .await;
}

#[tokio::test]
async fn a_request_whose_headers_never_end_is_cut_off() {
    with_server(
        |config| config.limits.header_timeout = Duration::from_millis(300),
        async |server| {
            let mut stream = TcpStream::connect(server.addr).await.unwrap();
            stream.write_all(b"GET / HTTP/1.1\r\nHost:").await.unwrap();
            let mut answer = Vec::new();
            // Ends when the server closes the connection.
            let end = timeout(PATIENCE / 2, stream.read_to_end(&mut answer)).await;
            end.expect("the server closes").unwrap();
        },
    )
    .await;
}

#[tokio::test]
async fn a_second_connection_replaces_the_first() {
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            let mut first = server.connect_device(&site.token, 1).await;
            first.store(vec![]).await;
            let mut second = server.connect_device(&site.token, 1).await;
            let (code, reason) = first.closed().await;
            assert_eq!(
                (code, reason.as_str()),
                (1008, "replaced by a newer connection")
            );
            second.store(vec![]).await;
            assert!(server.hub.is_online(site.site));
        },
    )
    .await;
}

#[tokio::test]
async fn sites_never_see_each_others_data() {
    with_server(
        |_| {},
        async |server| {
            let a = server.site().await;
            let b = server.site().await;
            let mut client_a = server.connect_device(&a.token, 1).await;
            let mut client_b = server.connect_device(&b.token, 2).await;
            let ts = recent_minute(-1);
            client_a.store(vec![Values::counters(100).at(ts)]).await;
            client_b
                .store(vec![
                    Values::counters(700).at(recent_minute(-2)),
                    Values::counters(705).at(ts),
                ])
                .await;
            nichikon_server::rollup::run_pending(&server.pool)
                .await
                .unwrap();

            assert_eq!(count(&server.pool, "samples_1m", a.site).await, 1);
            assert_eq!(count(&server.pool, "samples_1m", b.site).await, 2);
            for (site, wh) in [(a.site, 100), (b.site, 705)] {
                let latest = nichikon_server::db::latest(&server.pool, site)
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(latest.reading.metrics.pv_total_wh, Some(wh));
            }
            let energy: Vec<(i64, Option<i64>)> = sqlx::query_as(
            "SELECT site_id, sum(pv_wh)::bigint FROM rollup_1d GROUP BY site_id ORDER BY site_id",
        )
        .fetch_all(&server.pool)
        .await
        .unwrap();
            assert_eq!(energy, [(a.site.0, None), (b.site.0, Some(5))]);
        },
    )
    .await;
}

#[tokio::test]
async fn accounts_and_roles() {
    with_database(async |pool| {
        let password = "Correct-horse";
        let owner = accounts::create_user(&pool, "Alice", password, true)
            .await
            .unwrap();
        let other = accounts::create_user(&pool, "bob", password, true)
            .await
            .unwrap();
        for (name, password, reason) in [
            ("ALICE", password, "NameTaken"),
            ("a b", password, "InvalidName"),
            ("", password, "InvalidName"),
            ("carol", "Short-1", "UnfitPassword(TooShort)"),
            ("carol", "correct-horse", "UnfitPassword(TooSimple)"),
            ("carol", "Correct horse", "UnfitPassword(InvalidCharacters)"),
        ] {
            let answer = accounts::create_user(&pool, name, password, false).await;
            assert_eq!(format!("{:?}", answer.unwrap_err()), reason);
        }
        let hash: String = sqlx::query_scalar("SELECT password_hash FROM users WHERE id = $1")
            .bind(owner.0)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(hash.starts_with("$argon2id$"));

        let site = accounts::create_site(&pool, "Alice", "Home", "Asia/Tokyo")
            .await
            .unwrap();
        assert_eq!(accounts::find_user(&pool, "Alice").await.unwrap(), owner);
        // The commands say what is wrong with a name.
        for (name, zone, reason) in [
            ("Alice", "Mars/Base", "unknown time zone"),
            ("nobody", "Asia/Tokyo", "there is no user with this name"),
            (
                "alice",
                "Asia/Tokyo",
                "there is no user with this name, but there is \"Alice\": upper and lower case are \
                 different",
            ),
        ] {
            let site = accounts::create_site(&pool, name, "Another", zone).await;
            assert_eq!(site.unwrap_err().to_string(), reason);
        }
        let role = async |user| accounts::role(&pool, user, site).await.unwrap();
        assert_eq!(role(owner).await, Some(Role::Owner));
        assert_eq!(role(other).await, None, "admins have no special access");
        sqlx::query("INSERT INTO site_members (site_id, user_id, role) VALUES ($1, $2, 'viewer')")
            .bind(site.0)
            .bind(other.0)
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(role(other).await, Some(Role::Viewer));

        assert!(create_collector(&pool, SiteId(999), "x").await.is_err());
        create_collector(&pool, site, "x").await.unwrap();
        let sites = accounts::list_sites(&pool).await.unwrap();
        assert_eq!(sites[0].owners, ["Alice"]);
        assert_eq!(sites[0].viewers, ["bob"]);
        assert_eq!(accounts::list_collectors(&pool).await.unwrap().len(), 1);
    })
    .await;
}
