use nichikon_server::{
    SiteId, Token,
    accounts::{self, Role, create_collector, revoke_collector},
};

use crate::common::{Values, count, recent_minute, with_database, with_server};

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
                assert_eq!(latest.metrics.pv_total_wh, Some(wh));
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
        let password = "correct horse";
        let owner = accounts::create_user(&pool, "Alice", password, true)
            .await
            .unwrap();
        let other = accounts::create_user(&pool, "bob", password, true)
            .await
            .unwrap();
        for (name, password) in [("ALICE", password), ("carol", "short"), ("a b", password)] {
            assert!(
                accounts::create_user(&pool, name, password, false)
                    .await
                    .is_err()
            );
        }
        let hash: String = sqlx::query_scalar("SELECT password_hash FROM users WHERE id = $1")
            .bind(owner.0)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(hash.starts_with("$argon2id$"));

        let site = accounts::create_site(&pool, "alice", "Home", "Asia/Tokyo")
            .await
            .unwrap();
        assert!(
            accounts::create_site(&pool, "alice", "Home", "Mars/Base")
                .await
                .is_err()
        );
        assert!(
            accounts::create_site(&pool, "nobody", "Home", "Asia/Tokyo")
                .await
                .is_err()
        );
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
        assert_eq!(sites[0].owners, ["alice"]);
        assert_eq!(sites[0].viewers, ["bob"]);
        assert_eq!(accounts::list_collectors(&pool).await.unwrap().len(), 1);
    })
    .await;
}
