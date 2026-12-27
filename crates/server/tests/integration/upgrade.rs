//! Migrations that were added after the first deployment, with the data that was there before.

use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx as _;
use nichikon_server::{ServerConfig, UserId, accounts, db, partitions};
use serde_json::{Value, json};
use sqlx::{Connection as _, PgConnection, PgPool};
use tokio::time::{sleep, timeout};

use crate::{
    browser::{ACCOUNT, PASSWORD, SITES},
    common::{PATIENCE, Storage, Values, at, minutes, run_server, with_database_url},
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

/// The same as if they had been decoded when they arrived, as far as the raw values are still there.
#[tokio::test]
async fn readings_from_before_get_health_and_grid_connection() {
    const START: &str = "2026-12-10T10:00:00Z";
    const SHORT_HOUR: &str = "2026-04-04T15:00:00Z";
    with_database_url(async |url| {
        let everything = async |pool: &PgPool| {
            let mut tables = Vec::new();
            for (table, key) in [
                ("samples_1m", "ts"),
                ("site_latest", "ts"),
                ("rollup_15m", "bucket_start"),
                ("rollup_1h", "bucket_start"),
                ("rollup_1d", "day"),
            ] {
                let query = format!("SELECT to_jsonb(t) FROM {table} t ORDER BY site_id, {key}");
                let rows: Vec<Value> = sqlx::query_scalar(sqlx::AssertSqlSafe(query))
                    .fetch_all(pool)
                    .await
                    .unwrap();
                tables.push((table, rows));
            }
            tables
        };
        let pool = db::connect(&url).await.unwrap();
        for month in [Timestamp::now(), at(START), at(SHORT_HOUR)] {
            partitions::create_upcoming(&pool, month).await.unwrap();
        }
        let mut storages = Vec::new();
        for (zone, start) in [
            ("Asia/Tokyo", START),
            ("Asia/Kolkata", START),
            ("Australia/Lord_Howe", SHORT_HOUR),
            // Its raw values have been dropped in the meantime.
            ("Asia/Tokyo", START),
        ] {
            let storage = Storage::new(pool.clone(), zone).await;
            let samples = [
                (0, Some(100), Some(0)),
                (14, Some(98), Some(1)),
                (15, Some(99), Some(2)),
                (29, None, Some(1)),
                // Neither is a value that counts.
                (31, Some(101), Some(3)),
                (46, Some(0), None),
                (60, Some(97), Some(1)),
                (61, Some(255), Some(255)),
                (130, None, None),
                // Around midnight in Tokyo.
                (299, Some(96), Some(1)),
                (300, Some(95), Some(1)),
                (2000, Some(94), Some(1)),
            ]
            .map(|(minute, health, grid_connection)| {
                let values = Values {
                    health,
                    grid_connection,
                    ..Values::default()
                };
                values.at(at(start) + minutes(minute))
            });
            storage.store(&samples).await;
            storage.roll_up().await;
            storages.push(storage);
        }
        // What only an error could have left in a reading without the two.
        let broken = [
            r#"[]"#,
            r#"{"027D01": "64", "02A501": null}"#,
            r#"{"027D01": {"E5": "ZZ"}, "02A501": {"D0": "Z1"}}"#,
            r#"{"027D01": {"E5": ""}, "02A501": {"D0": ""}}"#,
            r#"{"027D01": {"E5": "6"}, "02A501": {"D0": "1"}}"#,
            r#"{"027D01": {"E5": "64\n"}, "02A501": {"D0": "01\n"}}"#,
            r#"{"027D01": {"E5": "0064"}, "02A501": {"D0": "0001"}}"#,
            r#"{"027D01": {"E5": null}, "02A501": {"D0": null}}"#,
            r#"{"027D01": {"E5": {"64": "64"}}, "02A501": {"D0": ["01"]}}"#,
            // Other sources with a similar meaning.
            r#"{"027D01": {"DB": "01"}, "027D02": {"E5": "64"}, "027901": {"D0": "01"}}"#,
        ];
        let site = &storages[0];
        for (minute, raw) in (3000..).zip(broken) {
            let ts = at(START) + minutes(minute);
            site.store(&[Values::default().at(ts)]).await;
            let changed = sqlx::query(
                "UPDATE samples_raw SET raw = $3::jsonb WHERE site_id = $1 AND ts = $2",
            )
            .bind(site.site.0)
            .bind(ts.to_sqlx())
            .bind(raw)
            .execute(&pool)
            .await
            .unwrap();
            assert_eq!(changed.rows_affected(), 1);
        }
        site.roll_up().await;

        let mut expected = everything(&pool).await;
        let forgotten = storages[3].site.0;
        for (table, rows) in &mut expected {
            assert!(rows.len() >= 4, "{table}");
            for row in rows.iter_mut().filter(|row| row["site_id"] == forgotten) {
                for (column, nothing) in [
                    ("health_percent", Value::Null),
                    ("grid_connection", Value::Null),
                    ("health_last", Value::Null),
                    ("islanded", 0.into()),
                ] {
                    if let Some(value) = row.get_mut(column) {
                        *value = nothing;
                    }
                }
            }
        }
        let islanded: Vec<_> = expected[4].1.iter().map(|day| &day["islanded"]).collect();
        assert_eq!(islanded[..3], [4, 1, 1], "the days in Tokyo");

        sqlx::query("DELETE FROM samples_raw WHERE site_id = $1")
            .bind(forgotten)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::raw_sql(
            "ALTER TABLE samples_1m DROP COLUMN health_percent, DROP COLUMN grid_connection;
             ALTER TABLE site_latest DROP COLUMN health_percent, DROP COLUMN grid_connection;
             ALTER TABLE rollup_15m DROP COLUMN health_last, DROP COLUMN islanded;
             ALTER TABLE rollup_1h DROP COLUMN health_last, DROP COLUMN islanded;
             ALTER TABLE rollup_1d DROP COLUMN health_last, DROP COLUMN islanded;
             DELETE FROM _sqlx_migrations WHERE version = 6",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;
        let pool = db::connect(&url).await.unwrap();
        for ((table, actual), (_, expected)) in everything(&pool).await.iter().zip(&expected) {
            assert_eq!(actual, expected, "{table}");
        }
        pool.close().await;
    })
    .await;
}

/// Nothing is recorded about the time before, and nothing from then is new to anybody.
#[tokio::test]
async fn events_are_recorded_from_the_upgrade_on() {
    with_database_url(async |url| {
        let mut before = PgConnection::connect(&url).await.unwrap();
        migrate_to(6, &mut before).await;
        // The home has been offline for a day.
        let add = "INSERT INTO users (username, password_hash) VALUES ('alice', ''), ('bob', '');
                   INSERT INTO sites (name, created_at) VALUES ('Home', now() - interval '9 days');
                   INSERT INTO site_members (site_id, user_id, role, created_at)
                   SELECT s.id, u.id, CASE username WHEN 'alice' THEN 'owner' ELSE 'viewer' END,
                          now() - interval '9 days'
                   FROM sites s, users u;
                   INSERT INTO collectors (site_id, name, token_hash, last_seen_at, device_state,
                                           device_state_at)
                   SELECT id, 'Pi', sha256(''), now() - interval '1 day', 'found',
                          now() - interval '2 days'
                   FROM sites";
        sqlx::raw_sql(add).execute(&mut before).await.unwrap();
        let members = "SELECT to_jsonb(m) - 'events_seen_at' - 'readings_seen_at' - 'notify_fault'
                           - 'notify_islanded' - 'notify_collector_offline' - 'notify_device_not_found'
                       FROM site_members m ORDER BY user_id";
        let of_before: Vec<Value> = sqlx::query_scalar(members)
            .fetch_all(&mut before)
            .await
            .unwrap();
        before.close().await.unwrap();

        let upgraded = Timestamp::now();
        let configure = |config: &mut ServerConfig| {
            config.event_interval = Duration::from_millis(20);
            config.event_tolerance = Duration::from_millis(100);
            config.live.start_grace = Duration::from_millis(100);
        };
        run_server(url, configure, async |server| {
            let pool = &server.pool;
            let times = async |query: &'static str| -> Vec<Timestamp> {
                let times = sqlx::query_scalar::<_, jiff_sqlx::Timestamp>(query);
                let times = times.fetch_all(pool).await.unwrap();
                times.into_iter().map(|time| time.to_jiff()).collect()
            };
            let of_after: Vec<Value> = sqlx::query_scalar(members).fetch_all(pool).await.unwrap();
            assert_eq!(of_after, of_before);
            // Those of the database and of this test are the same clock, but not equally fine.
            let upgraded = upgraded - SignedDuration::from_millis(1);
            let since = times("SELECT since FROM event_recording").await;
            assert!(since.len() == 1 && since[0] >= upgraded, "{since:?}");
            let seen = "SELECT unnest(ARRAY[events_seen_at, readings_seen_at]) FROM site_members
                        ORDER BY user_id";
            assert_eq!(times(seen).await, [since[0]; 4]);

            let event = async {
                loop {
                    let started = times("SELECT started_at FROM site_events").await;
                    if !started.is_empty() {
                        return started;
                    }
                    sleep(Duration::from_millis(10)).await;
                }
            };
            let started = timeout(PATIENCE, event).await.expect("an event");
            assert!(started.len() == 1 && started[0] >= since[0], "{started:?}");
            let recorded = times("SELECT recorded_at FROM site_events").await;
            assert!(recorded[0] > since[0], "it is new to those who were there");

            // Whoever comes later has not missed it.
            let join = "INSERT INTO users (username, password_hash) VALUES ('carol', '');
                        INSERT INTO site_members (site_id, user_id, role)
                        SELECT s.id, u.id, 'viewer' FROM sites s, users u WHERE username = 'carol'";
            sqlx::raw_sql(join).execute(pool).await.unwrap();
            let seen = times(seen).await;
            assert_eq!(seen[..4], [since[0]; 4]);
            assert!(
                seen[4..].iter().all(|seen| *seen >= recorded[0]),
                "{seen:?}"
            );

            for refused in [
                "INSERT INTO event_recording (since, checked_at) VALUES (now(), now())",
                "INSERT INTO site_events (site_id, kind, started_at, recorded_at)
                 SELECT site_id, kind, now(), now() FROM site_events",
                "INSERT INTO site_events (site_id, kind, started_at, ended_at, recorded_at)
                 SELECT site_id, kind, now(), now() - interval '1 second', now() FROM site_events",
            ] {
                assert!(
                    sqlx::raw_sql(refused).execute(pool).await.is_err(),
                    "{refused}"
                );
            }
        })
        .await;
    })
    .await;
}

/// From the version before the events, which runs in production, and from the one after.
#[tokio::test]
async fn owners_are_notified_after_the_upgrade_and_viewers_are_not() {
    for version in [6, 7] {
        with_database_url(async |url| {
            let mut before = PgConnection::connect(&url).await.unwrap();
            migrate_to(version, &mut before).await;
            let add = "INSERT INTO users (username, password_hash) VALUES ('alice', ''), ('bob', '');
                       INSERT INTO sites (name) VALUES ('First'), ('Second');
                       INSERT INTO site_members (site_id, user_id, role, created_at)
                       SELECT s.id, u.id,
                              CASE WHEN (username = 'alice') = (name = 'First') THEN 'owner' ELSE 'viewer' END,
                              now() - interval '9 days'
                       FROM sites s, users u;
                       INSERT INTO sessions (token_hash, user_id, created_at, last_used_at)
                       SELECT sha256(convert_to(repeat(CASE username WHEN 'alice' THEN 'aa' ELSE 'bb' END, 32),
                                                'UTF8')),
                              id, now() - interval '3 days', now() - interval '10 minutes'
                       FROM users;
                       INSERT INTO collectors (site_id, name, token_hash)
                       SELECT id, 'Pi', sha256(convert_to(name, 'UTF8')) FROM sites";
            sqlx::raw_sql(add).execute(&mut before).await.unwrap();
            let everything = "SELECT to_jsonb(t) FROM (
                                  SELECT site_id, user_id, role, created_at FROM site_members
                              ) t
                              UNION ALL SELECT to_jsonb(s) FROM sessions s
                              UNION ALL SELECT to_jsonb(c) FROM collectors c
                              ORDER BY 1";
            let of_before: Vec<Value> = sqlx::query_scalar(everything)
                .fetch_all(&mut before)
                .await
                .unwrap();
            assert_eq!(of_before.len(), 8);
            before.close().await.unwrap();

            run_server(url, |_| {}, async |server| {
                let of_after: Vec<Value> = sqlx::query_scalar(everything)
                    .fetch_all(&server.pool)
                    .await
                    .unwrap();
                assert_eq!(of_after, of_before, "from version {version}");
                for (letter, own) in [("a", 1), ("b", 2)] {
                    let cookie = format!("__Host-nichikon_session={}", letter.repeat(64));
                    for site in [1, 2] {
                        let path = format!("{SITES}/{site}/notifications");
                        let is_on = site == own;
                        let expected = json!({"fault": is_on, "islanded": is_on,
                                              "collector_offline": is_on, "device_not_found": is_on});
                        let answer = server.get(&path, &cookie).await;
                        assert_eq!((answer.status, answer.body), (200, expected), "{letter} {site}");
                    }
                }
            })
            .await;
        })
        .await;
    }
}

/// Who was registered before stays so, with what was told, and another browser with the same login has a place.
#[tokio::test]
async fn a_login_can_have_several_browsers_after_the_upgrade() {
    with_database_url(async |url| {
        let mut before = PgConnection::connect(&url).await.unwrap();
        migrate_to(9, &mut before).await;
        let browser = |name: &str| {
            format!(
                "INSERT INTO push_subscriptions (session_hash, address, address_hash, browser_key,
                                                 browser_secret, origin, server_key, registered_at)
                 VALUES (sha256(''), 'https://push.example.com/{name}', sha256('{name}'),
                         decode(repeat('04', 65), 'hex'), decode(repeat('05', 16), 'hex'),
                         'https://battery.example.com', 'key', now())"
            )
        };
        let add = format!(
            "INSERT INTO users (username, password_hash) VALUES ('alice', '');
             INSERT INTO sites (name) VALUES ('Home');
             INSERT INTO site_members (site_id, user_id, role) VALUES (1, 1, 'owner');
             INSERT INTO sessions (token_hash, user_id, created_at, last_used_at)
             VALUES (sha256(''), 1, now(), now());
             {};
             INSERT INTO push_messages (site_id, kind, subscription_id, user_id, event_at, decided_at,
                                        may_have_arrived)
             VALUES (1, 'fault', 1, 1, now(), now(), true)",
            browser("a")
        );
        let run = async |connection: &mut PgConnection, query: &str| {
            let query = sqlx::raw_sql(sqlx::AssertSqlSafe(query.to_owned()));
            query.execute(connection).await.map(|_| ())
        };
        run(&mut before, &add).await.unwrap();
        assert!(run(&mut before, &browser("b")).await.is_err(), "as it was then");
        let everything = "SELECT to_jsonb(p) FROM push_subscriptions p
                          UNION ALL SELECT to_jsonb(m) FROM push_messages m";
        let of_before: Vec<Value> = sqlx::query_scalar(everything)
            .fetch_all(&mut before)
            .await
            .unwrap();
        assert_eq!(of_before.len(), 2);
        before.close().await.unwrap();

        let pool = db::connect(&url).await.unwrap();
        let of_after: Vec<Value> = sqlx::query_scalar(everything)
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(of_after, of_before);
        let mut connection = pool.acquire().await.unwrap();
        run(&mut connection, &browser("b")).await.unwrap();
        // An address still belongs to one browser only.
        assert!(run(&mut connection, &browser("b")).await.is_err());
        run(&mut connection, "DELETE FROM sessions").await.unwrap();
        let left: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM push_subscriptions), (SELECT count(*) FROM push_messages)",
        )
        .fetch_one(&mut *connection)
        .await
        .unwrap();
        assert_eq!(left, (0, 0));
        drop(connection);
        pool.close().await;
    })
    .await;
}

/// Who was registered before gets what begins after the upgrade. Everything else stays as it was.
#[tokio::test]
async fn what_is_told_has_a_place_after_the_upgrade() {
    with_database_url(async |url| {
        let mut before = PgConnection::connect(&url).await.unwrap();
        migrate_to(8, &mut before).await;
        let add = "INSERT INTO users (username, password_hash) VALUES ('alice', '');
                   INSERT INTO sites (name) VALUES ('Home');
                   INSERT INTO site_members (site_id, user_id, role, notify_fault, notify_islanded,
                                             notify_collector_offline, notify_device_not_found)
                   VALUES (1, 1, 'owner', true, false, true, false);
                   INSERT INTO sessions (token_hash, user_id, created_at, last_used_at)
                   VALUES (sha256(''), 1, now(), now());
                   INSERT INTO push_subscriptions (session_hash, address, address_hash, browser_key,
                                                   browser_secret, origin, server_key, registered_at)
                   VALUES (sha256(''), 'https://push.example.com/a', sha256(''),
                           decode(repeat('04', 65), 'hex'), decode(repeat('05', 16), 'hex'),
                           'https://battery.example.com', 'key', now());
                   INSERT INTO devices (site_id, unique_id, bound_at) VALUES (1, 'x', now());
                   INSERT INTO site_events (site_id, kind, started_at, recorded_at)
                   VALUES (1, 'collector_offline', now() - interval '1 day', now())";
        sqlx::raw_sql(add).execute(&mut before).await.unwrap();
        let everything = "SELECT to_jsonb(m) FROM site_members m
                          UNION ALL SELECT to_jsonb(p) FROM push_subscriptions p
                          UNION ALL SELECT to_jsonb(e) FROM site_events e
                          UNION ALL SELECT to_jsonb(d) FROM devices d";
        let of_before: Vec<Value> = sqlx::query_scalar(everything)
            .fetch_all(&mut before)
            .await
            .unwrap();
        before.close().await.unwrap();

        let pool = db::connect(&url).await.unwrap();
        let of_after: Vec<Value> = sqlx::query_scalar(everything)
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(of_after, of_before);
        let wanted = "SELECT array_agg(wants_notification(m, kind) ORDER BY number)
                      FROM site_members m,
                           unnest(ARRAY['fault', 'islanded', 'collector_offline', 'device_not_found',
                                        'other']) WITH ORDINALITY AS kinds (kind, number)";
        let wanted: Vec<bool> = sqlx::query_scalar(wanted).fetch_one(&pool).await.unwrap();
        assert_eq!(wanted, [true, false, true, false, false]);

        let message = "INSERT INTO push_messages (site_id, kind, subscription_id, user_id, event_at,
                                                  decided_at)
                       VALUES (1, 'fault', 1, 1, now(), now())";
        for refused in [
            "INSERT INTO told_events (site_id, kind, device_id, told_at) VALUES (1, 'other', 1, now())",
            "INSERT INTO told_events (site_id, kind, told_at) VALUES (1, 'fault', now())",
            "INSERT INTO told_events (site_id, kind, device_id, told_at)
             VALUES (1, 'collector_offline', 1, now())",
            "INSERT INTO push_messages (site_id, kind, subscription_id, user_id, event_at, decided_at)
             VALUES (1, 'other', 1, 1, now(), now())",
            // Not a member.
            "INSERT INTO push_messages (site_id, kind, subscription_id, user_id, event_at, decided_at)
             VALUES (1, 'fault', 1, 2, now(), now())",
        ] {
            let result = sqlx::raw_sql(refused).execute(&pool).await;
            assert!(result.is_err(), "{refused}");
        }
        // What it depends on takes it along.
        for (ending, is_told) in [
            ("DELETE FROM sessions", true),
            ("DELETE FROM site_members", true),
            ("DELETE FROM sites", false),
        ] {
            let mut tx = pool.begin().await.unwrap();
            let told = "INSERT INTO told_events (site_id, kind, device_id, told_at)
                        VALUES (1, 'fault', 1, now())";
            for query in [told, message, ending] {
                sqlx::raw_sql(query).execute(&mut *tx).await.unwrap();
            }
            let left: (i64, i64) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM told_events), (SELECT count(*) FROM push_messages)",
            )
            .fetch_one(&mut *tx)
            .await
            .unwrap();
            assert_eq!(left, (is_told.into(), 0), "{ending}");
        }
        pool.close().await;
    })
    .await;
}

#[tokio::test]
async fn homes_from_before_have_no_postal_code_and_a_new_one_has_seven_digits() {
    with_database_url(async |url| {
        let mut before = PgConnection::connect(&url).await.unwrap();
        migrate_to(10, &mut before).await;
        sqlx::raw_sql("INSERT INTO sites (name) VALUES ('Home'), ('Cabin')")
            .execute(&mut before)
            .await
            .unwrap();
        before.close().await.unwrap();

        let pool = db::connect(&url).await.unwrap();
        let sites = async || {
            sqlx::query_as::<_, (String, Option<String>)>(
                "SELECT name, postal_code FROM sites ORDER BY id",
            )
            .fetch_all(&pool)
            .await
            .unwrap()
        };
        let named = |name: &str, code: Option<&str>| (name.to_owned(), code.map(str::to_owned));
        assert_eq!(sites().await, [named("Home", None), named("Cabin", None)]);

        let set = async |code: &str| {
            sqlx::query("UPDATE sites SET postal_code = $1 WHERE name = 'Home'")
                .bind(code)
                .execute(&pool)
                .await
        };
        for wrong in [
            "",
            "100000",
            "10000001",
            "100-0001",
            "1000001\n",
            "\n1000001",
            "100000x",
            "１０００００１",
        ] {
            assert!(set(wrong).await.is_err(), "{wrong:?}");
        }
        set("0600001").await.unwrap();
        let expected = [named("Home", Some("0600001")), named("Cabin", None)];
        assert_eq!(sites().await, expected);
        pool.close().await;
    })
    .await;
}
