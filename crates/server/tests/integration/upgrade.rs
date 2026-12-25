//! Migrations that were added after the first deployment, with the data that was there before.

use jiff::Timestamp;
use nichikon_server::{UserId, accounts, db, partitions};
use sqlx::{Connection as _, PgConnection, PgPool};

use crate::{
    browser::{ACCOUNT, PASSWORD, SITES},
    common::{Storage, Values, at, minutes, run_server, with_database_url},
};

/// Brings the database to an earlier version.
async fn migrate_to(version: i64, connection: &mut PgConnection) {
    let migrator = sqlx::migrate!("../../migrations");
    migrator.run_to(version, connection).await.unwrap();
}

#[tokio::test]
async fn users_from_before_exact_names_stay() {
    with_database_url(async |url| {
        // The hash of the password is made in the same way as before.
        let hash = {
            let pool = db::connect(&url).await.unwrap();
            accounts::create_user(&pool, "somebody", PASSWORD, false)
                .await
                .unwrap();
            let hash: String = sqlx::query_scalar("SELECT password_hash FROM users")
                .fetch_one(&pool)
                .await
                .unwrap();
            sqlx::raw_sql("DROP SCHEMA public CASCADE; CREATE SCHEMA public")
                .execute(&pool)
                .await
                .unwrap();
            pool.close().await;
            hash
        };
        let mut before = PgConnection::connect(&url).await.unwrap();
        migrate_to(3, &mut before).await;
        for name in ["alice", "bob"] {
            sqlx::query("INSERT INTO users (username, password_hash, is_admin) VALUES ($1, $2, $1 = 'alice')")
                .bind(name)
                .bind(&hash)
                .execute(&mut before)
                .await
                .unwrap();
        }
        let refused = sqlx::raw_sql("UPDATE users SET username = 'Bob' WHERE username = 'bob'");
        assert!(refused.execute(&mut before).await.is_err(), "as it was then");
        let add = "INSERT INTO sites (name) VALUES ('Home');
                   INSERT INTO site_members (site_id, user_id, role)
                   SELECT s.id, u.id, 'owner' FROM sites s, users u WHERE username = 'alice'";
        sqlx::raw_sql(add).execute(&mut before).await.unwrap();
        before.close().await.unwrap();

        run_server(
            url,
            |_| {},
            async |server| {
                let session = "ab".repeat(32);
                let alice = server.session(UserId(1), session).await;
                assert_eq!(server.get(ACCOUNT, &alice).await.body["username"], "alice");
                let sites = server.get(SITES, &alice).await.body;
                assert_eq!(sites["sites"][0]["name"], "Home");
                for (name, status) in [("alice", 200), ("bob", 200), ("Alice", 401)] {
                    assert_eq!(server.login(name, PASSWORD).await.status, status, "{name}");
                }
                let create = async |name: &str| {
                    let user = accounts::create_user(&server.pool, name, PASSWORD, false).await;
                    user.map_err(|error| format!("{error:?}"))
                };
                assert_eq!(create("Alice").await.unwrap_err(), "NameTaken");
                assert!(create("Carol").await.is_ok());

                // Whoever wants the old spelling back, see docs/security.md.
                sqlx::raw_sql("UPDATE users SET username = 'Bob' WHERE username = 'bob'")
                    .execute(&server.pool)
                    .await
                    .unwrap();
                assert_eq!(server.login("Bob", PASSWORD).await.status, 200);
                let twin = sqlx::raw_sql("UPDATE users SET username = 'ALICE' WHERE username = 'Bob'");
                assert!(twin.execute(&server.pool).await.is_err());
            },
        )
        .await;
    })
    .await;
}

/// The same as the rollups calculate for new readings.
#[tokio::test]
async fn rollups_from_before_get_the_energy_that_was_left() {
    const START: &str = "2026-12-10T10:00:00Z";
    const SHORT_HOUR: &str = "2026-04-04T15:00:00Z";
    with_database_url(async |url| {
        let read = async |pool: &PgPool, table: &str| {
            let query = format!(
                "SELECT site_id, extract(epoch FROM bucket_start - '{START}')::bigint / 60,
                        dischargeable_last
                 FROM {table} ORDER BY 1, 2"
            );
            sqlx::query_as::<_, (i64, i64, Option<i32>)>(sqlx::AssertSqlSafe(query))
                .fetch_all(pool)
                .await
                .unwrap()
        };
        let pool = db::connect(&url).await.unwrap();
        partitions::create_upcoming(&pool, Timestamp::now())
            .await
            .unwrap();
        partitions::create_upcoming(&pool, at(SHORT_HOUR))
            .await
            .unwrap();
        let mut sites = Vec::new();
        for (zone, start, more) in [
            ("Asia/Tokyo", START, 0),
            // Its hours begin at half past.
            ("Asia/Kolkata", START, 5),
            // The clocks go back by half an hour, so the first hour has only 30 minutes.
            ("Australia/Lord_Howe", SHORT_HOUR, 10),
        ] {
            let storage = Storage::new(pool.clone(), zone).await;
            let samples = [
                (0, Some(4000)),
                (14, Some(3000)),
                (15, Some(3500)),
                (29, None),
                (31, Some(2000)),
                (46, None),
                (60, Some(1000)),
                (130, None),
            ]
            .map(|(minute, wh)| {
                let values = Values {
                    dischargeable: wh.map(|wh| wh + more),
                    ..Values::default()
                };
                values.at(at(start) + minutes(minute))
            });
            storage.store(&samples).await;
            storage.roll_up().await;
            sites.push(storage.site.0);
        }
        let quarters = read(&pool, "rollup_15m").await;
        let hours = read(&pool, "rollup_1h").await;
        let of = |rows: &[(i64, i64, Option<i32>)], site| -> Vec<_> {
            let own = rows.iter().filter(|(id, ..)| *id == site);
            own.map(|(_, minute, wh)| (*minute, *wh)).collect()
        };
        let expected = [(0, Some(2000)), (60, Some(1000)), (120, None)];
        assert_eq!(of(&hours, sites[0]), expected);
        let expected = [(-30, Some(3505)), (30, Some(1005)), (90, None)];
        assert_eq!(of(&hours, sites[1]), expected);
        let first = (at(SHORT_HOUR) - at(START)).as_mins();
        let expected = [(0, Some(3510)), (30, Some(1010)), (90, None)];
        assert_eq!(
            of(&hours, sites[2]),
            expected.map(|(minute, wh)| (first + minute, wh))
        );

        sqlx::raw_sql(
            "ALTER TABLE rollup_15m DROP COLUMN dischargeable_last;
             ALTER TABLE rollup_1h DROP COLUMN dischargeable_last;
             DELETE FROM _sqlx_migrations WHERE version = 5",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;
        let pool = db::connect(&url).await.unwrap();
        assert_eq!(read(&pool, "rollup_15m").await, quarters);
        assert_eq!(read(&pool, "rollup_1h").await, hours);
        pool.close().await;
    })
    .await;
}
