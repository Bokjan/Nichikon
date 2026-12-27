use std::time::Duration;

use jiff::SignedDuration;
use nichikon_decoder::decode;
use nichikon_protocol::{Ack, RawValues, Sample, ServerMessage};
use nichikon_server::{Clock, Server, ServerConfig, ingest, partitions, rollup};
use sqlx::{AssertSqlSafe, ConnectOptions as _, Connection as _, PgConnection, Transaction};
use tokio::{
    task::JoinSet,
    time::{Instant, sleep, timeout},
};

use crate::common::{
    Bucket, Log, PATIENCE, Storage, Values, at, count, hello_at, minutes, recent_minute,
    with_database, with_server,
};

/// Keeps the server from finishing a transaction that stores something new.
async fn block_storage(connection: &mut PgConnection) -> Transaction<'_, sqlx::Postgres> {
    let mut blocker = connection.begin().await.unwrap();
    sqlx::query("LOCK TABLE site_latest IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *blocker)
        .await
        .unwrap();
    blocker
}

/// Waits until somebody waits for a lock.
async fn wait_for_blocked(pool: &sqlx::PgPool) {
    let query = "SELECT count(*) FROM pg_stat_activity
                 WHERE datname = current_database() AND wait_event_type = 'Lock'";
    while sqlx::query_scalar::<_, i64>(query)
        .fetch_one(pool)
        .await
        .unwrap()
        == 0
    {
        sleep(Duration::from_millis(5)).await;
    }
}

/// More connections than the pool has wait for a lock on one site that is never released.
#[tokio::test]
async fn a_stuck_lock_of_one_site_does_not_affect_another() {
    with_server(
        |config| config.limits.step_timeout = Duration::from_millis(1500),
        async |server| {
            let stuck = server.site().await;
            let other = server.site().await;
            let mut clients = Vec::new();
            for _ in 0..12 {
                // More than a site can have, so each comes from another one.
                let extra = server.site().await;
                sqlx::query("UPDATE collectors SET site_id = $1 WHERE id = $2")
                    .bind(stuck.site.0)
                    .bind(extra.collector.0)
                    .execute(&server.pool)
                    .await
                    .unwrap();
                let mut client = server.connect_device(&extra.token, 1).await;
                client.store(vec![]).await;
                clients.push(client);
            }
            let mut outside = server.outside().await;
            let mut blocker = outside.begin().await.unwrap();
            sqlx::query("SELECT FROM sites WHERE id = $1 FOR UPDATE")
                .bind(stuck.site.0)
                .execute(&mut *blocker)
                .await
                .unwrap();

            let mut attempts = JoinSet::new();
            for mut client in clients {
                attempts.spawn(async move {
                    client
                        .report(vec![Values::default().at(recent_minute(-1))])
                        .await;
                    client.closed().await
                });
            }
            while let Some(end) = attempts.join_next().await {
                assert_eq!(end.unwrap(), (1011, "storage failure".to_owned()));
            }
            let mut client = server.connect_device(&other.token, 2).await;
            client
                .store(vec![Values::default().at(recent_minute(-1))])
                .await;
            blocker.rollback().await.unwrap();
        },
    )
    .await;
}

/// Only what a collector waits for has to be quick.
#[tokio::test]
async fn migrations_and_jobs_may_take_longer_than_a_collector_waits() {
    let step_timeout = Duration::from_secs(1);
    with_server(
        |config| {
            config.limits.step_timeout = step_timeout;
            config.rollup_interval = Duration::from_millis(100);
        },
        async |server| {
            sqlx::raw_sql(
                "CREATE FUNCTION slow() RETURNS trigger LANGUAGE plpgsql AS
                     $$ BEGIN PERFORM pg_sleep(1.2); RETURN OLD; END $$;
                 CREATE TRIGGER slow BEFORE DELETE ON rollup_dirty FOR EACH ROW EXECUTE FUNCTION slow()",
            )
            .execute(&mut server.outside().await)
            .await
            .unwrap();
            let site = server.site().await;
            let mut client = server.connect_device(&site.token, 1).await;
            client
                .store(vec![Values::default().at(recent_minute(-1))])
                .await;
            let rolled_up = async {
                while count(&server.pool, "rollup_15m", site.site).await == 0 {
                    sleep(Duration::from_millis(20)).await;
                }
            };
            timeout(PATIENCE, rolled_up).await.expect("a rollup");

            // Another server is started while a migration is running.
            let mut outside = server.outside().await;
            sqlx::raw_sql("BEGIN; LOCK TABLE _sqlx_migrations IN ACCESS EXCLUSIVE MODE")
                .execute(&mut outside)
                .await
                .unwrap();
            let url = server.pool.connect_options().to_url_lossy().to_string();
            let mut config = ServerConfig::new("127.0.0.1:0".parse().unwrap(), url);
            config.limits.step_timeout = step_timeout;
            let (second, ()) = tokio::join!(Server::bind(config), async {
                sleep(step_timeout).await;
                sqlx::raw_sql("ROLLBACK")
                    .execute(&mut outside)
                    .await
                    .unwrap();
            });
            second
                .expect("the second server starts")
                .pool()
                .close()
                .await;
        },
    )
    .await;
}

/// Neither a report nor a rollup that is stuck may keep the process alive.
#[tokio::test]
async fn a_stuck_lock_does_not_keep_the_server_from_stopping() {
    let mut outside = None;
    let mut stopped = None;
    with_server(
        |config| {
            config.shutdown_timeout = Duration::from_millis(500);
            config.rollup_interval = Duration::from_millis(100);
        },
        async |server| {
            let site = server.site().await;
            let mut client = server.connect_device(&site.token, 1).await;
            client.store(vec![]).await;
            let mut connection = server.outside().await;
            sqlx::raw_sql("BEGIN; LOCK TABLE rollup_dirty, site_latest IN ACCESS EXCLUSIVE MODE")
                .execute(&mut connection)
                .await
                .unwrap();
            outside = Some(connection);
            client
                .report(vec![Values::default().at(recent_minute(-1))])
                .await;
            wait_for_blocked(&server.pool).await;
            stopped = Some(Instant::now());
        },
    )
    .await;
    // PostgreSQL itself gives up on the lock only later.
    if let Some(stopped) = stopped {
        assert!(stopped.elapsed() < Duration::from_secs(4));
    }
    drop(outside);
}

#[tokio::test]
async fn a_failed_report_can_be_sent_again() {
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            let sample = || vec![Values::default().at(recent_minute(-1))];
            let rename = async |from: &str, to: &str| {
                sqlx::query(AssertSqlSafe(format!("ALTER TABLE {from} RENAME TO {to}")))
                    .execute(&server.pool)
                    .await
                    .unwrap();
            };
            let mut client = server.connect_device(&site.token, 1).await;
            client.store(vec![]).await;

            rename("site_latest", "elsewhere").await;
            client.report(sample()).await;
            // The next message would be the ack.
            assert_eq!(client.receive_end().await.0, 1011);
            assert_eq!(count(&server.pool, "samples_1m", site.site).await, 0);

            rename("elsewhere", "site_latest").await;
            let mut client = server.connect_device(&site.token, 1).await;
            client.store(sample()).await;
            assert_eq!(count(&server.pool, "samples_1m", site.site).await, 1);
        },
    )
    .await;
}

#[tokio::test]
async fn a_replaced_connection_finishes_its_report() {
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            let sample = || vec![Values::default().at(recent_minute(-1))];
            let mut first = server.connect_device(&site.token, 1).await;
            first.store(vec![]).await;
            let mut outside = server.outside().await;
            let blocker = block_storage(&mut outside).await;
            let seq = first.report(sample()).await;
            wait_for_blocked(&server.pool).await;

            let mut second = server.connect_device(&site.token, 1).await;
            blocker.rollback().await.unwrap();
            assert_eq!(first.receive().await, ServerMessage::Ack(Ack { seq }));
            assert_eq!(first.receive_end().await.0, 1008);
            second.store(sample()).await;
            assert_eq!(count(&server.pool, "samples_1m", site.site).await, 1);
        },
    )
    .await;
}

#[tokio::test]
async fn a_server_that_stops_finishes_the_report_it_has() {
    let mut collector = None;
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            let mut client = server.connect_device(&site.token, 1).await;
            client.store(vec![]).await;
            let mut outside = server.outside().await;
            let (blocked, is_blocked) = tokio::sync::oneshot::channel();
            tokio::spawn(async move {
                let blocker = block_storage(&mut outside).await;
                blocked.send(()).unwrap();
                // Until the server is stopping, and well within the time it has for that.
                sleep(Duration::from_millis(500)).await;
                blocker.rollback().await.unwrap();
            });
            is_blocked.await.unwrap();
            let seq = client
                .report(vec![Values::default().at(recent_minute(-1))])
                .await;
            wait_for_blocked(&server.pool).await;
            collector = Some(tokio::spawn(async move {
                assert_eq!(client.receive().await, ServerMessage::Ack(Ack { seq }));
                client.receive_end().await
            }));
        },
    )
    .await;
    if let Some(collector) = collector {
        assert_eq!(collector.await.unwrap().0, 1001);
    }
}

#[tokio::test]
async fn an_ack_follows_the_commit() {
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            let mut client = server.connect_device(&site.token, 1).await;

            // Keeps the server from finishing its transaction.
            let mut blocker = server.pool.begin().await.unwrap();
            sqlx::query("LOCK TABLE site_latest IN ACCESS EXCLUSIVE MODE")
                .execute(&mut *blocker)
                .await
                .unwrap();
            let seq = client
                .report(vec![Values::default().at(recent_minute(-1))])
                .await;
            assert_eq!(
                client.receive_within(Duration::from_millis(500)).await,
                None
            );
            assert_eq!(count(&server.pool, "samples_1m", site.site).await, 0);

            blocker.rollback().await.unwrap();
            assert_eq!(client.receive().await, ServerMessage::Ack(Ack { seq }));
            assert_eq!(count(&server.pool, "samples_1m", site.site).await, 1);
            assert_eq!(count(&server.pool, "samples_raw", site.site).await, 1);
        },
    )
    .await;
}

#[tokio::test]
async fn samples_sent_again_after_a_lost_connection_are_stored_once() {
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            let samples: Vec<Sample> = (0..5)
                .map(|n| Values::counters(100 + n).at(recent_minute(i64::from(n) - 10)))
                .collect();
            let mut client = server.connect_device(&site.token, 1).await;
            client.report(samples[..3].to_vec()).await;
            // The connection breaks after the commit, and the ack is never read.
            while count(&server.pool, "samples_1m", site.site).await == 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            drop(client);

            let mut client = server.connect_device(&site.token, 1).await;
            client.store(samples.clone()).await;
            client.store(samples).await;
            assert_eq!(count(&server.pool, "samples_1m", site.site).await, 5);
            rollup::run_pending(&server.pool).await.unwrap();
            let energy: Option<i64> =
                sqlx::query_scalar("SELECT sum(pv_wh)::bigint FROM rollup_1d WHERE site_id = $1")
                    .bind(site.site.0)
                    .fetch_one(&server.pool)
                    .await
                    .unwrap();
            assert_eq!(energy, Some(4));
        },
    )
    .await;
}

#[tokio::test]
async fn backfill_reaches_into_last_month() {
    let now = at("2027-01-03T12:00:20Z");
    with_server(
        |config| config.clock = Clock::starting_at(now),
        async |server| {
            let site = server.site().await;
            let mut client = server.connect(&site.token).await;
            client.introduce(&hello_at(now, Some(1))).await;
            let first = at("2026-12-31T23:50:00Z");
            let samples = (0..20)
                .map(|n| Values::counters(1000 + n * 10).at(first + minutes(n.into())))
                .collect();
            client.store(samples).await;

            for (partition, expected) in [
                ("samples_1m_2026_12", 10),
                ("samples_1m_2027_01", 10),
                ("samples_raw_2026_12", 10),
                ("samples_raw_2027_01", 10),
            ] {
                let rows = count(&server.pool, partition, site.site).await;
                assert_eq!(rows, expected, "{partition}");
            }
            rollup::run_pending(&server.pool).await.unwrap();
            let storage = Storage {
                pool: server.pool.clone(),
                site: site.site,
                collector: site.collector,
            };
            let before = storage.quarter(at("2026-12-31T23:45:00Z")).await;
            assert_eq!(before, Bucket::plain(10, 100));
            let after = storage.quarter(at("2027-01-01T00:00:00Z")).await;
            assert_eq!(after, Bucket::plain(10, 90));
            assert_eq!(storage.day("2027-01-01").await, Bucket::plain(20, 190));
        },
    )
    .await;
}

#[tokio::test]
async fn partitions_are_cut_in_utc_whatever_the_session_says() {
    with_database(async |pool| {
        let mut connection = pool.acquire().await.unwrap();
        for zone in ["America/New_York", "Asia/Tokyo"] {
            sqlx::query(AssertSqlSafe(format!("SET timezone = '{zone}'")))
                .execute(&mut *connection)
                .await
                .unwrap();
            // Months in which the clocks change in New York.
            sqlx::query("SELECT create_month_partition('samples_1m', '2028-03-01 00:30:00Z')")
                .execute(&mut *connection)
                .await
                .unwrap();
            sqlx::query("SET timezone = 'UTC'")
                .execute(&mut *connection)
                .await
                .unwrap();
            let bounds: String = sqlx::query_scalar(
                "SELECT pg_get_expr(relpartbound, oid) FROM pg_class
                 WHERE relname = 'samples_1m_2028_03'",
            )
            .fetch_one(&mut *connection)
            .await
            .unwrap();
            assert_eq!(
                bounds,
                "FOR VALUES FROM ('2028-03-01 00:00:00+00') TO ('2028-04-01 00:00:00+00')"
            );
            sqlx::query("DROP TABLE samples_1m_2028_03")
                .execute(&mut *connection)
                .await
                .unwrap();
        }
    })
    .await;
}

#[tokio::test]
async fn partitions_can_be_created_by_several_at_once() {
    with_database(async |pool| {
        let now = at("2030-05-05T00:00:00Z");
        let create = || partitions::create_upcoming(&pool, now);
        let (a, b, c, d) = tokio::join!(create(), create(), create(), create());
        for result in [a, b, c, d] {
            result.unwrap();
        }
    })
    .await;
}

/// Also if the partition for the reading exists. One that has just been committed can be seen a moment before
/// the session hears that the parent has changed, and the reading would find no partition then. That moment
/// cannot be made longer for a test, but whoever waits for the lock is never in it.
#[tokio::test]
async fn a_reading_waits_while_somebody_else_creates_a_partition() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let ts = at("2026-12-10T10:00:00Z");
        for parent in ["samples_1m", "samples_raw", "rollup_15m"] {
            storage.store_counters(ts, 100).await;
            let mut other = storage.pool.begin().await.unwrap();
            sqlx::query("SELECT create_month_partition($1, '2031-06-01 00:00:00Z')")
                .bind(parent)
                .execute(&mut *other)
                .await
                .unwrap();
            let commit = async {
                let waiting = wait_for_blocked(&storage.pool);
                timeout(PATIENCE, waiting).await.expect("the reading waits");
                other.commit().await.unwrap();
            };
            tokio::join!(storage.store_counters(ts + minutes(1), 101), commit);
        }
    })
    .await;
}

#[tokio::test]
async fn the_latest_reading_is_replaced_only_by_newer_ones() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let ts = at("2026-12-10T10:00:00Z");
        let latest = async || {
            nichikon_server::db::latest(&storage.pool, storage.site)
                .await
                .unwrap()
                .unwrap()
                .reading
        };
        storage.store_counters(ts, 100).await;
        storage.store_counters(ts - minutes(5), 50).await;
        assert_eq!(latest().await.metrics.pv_total_wh, Some(100));
        storage.store_counters(ts + minutes(1), 101).await;
        assert_eq!(latest().await.ts, ts + minutes(1));
        assert_eq!(latest().await.metrics.pv_total_wh, Some(101));
    })
    .await;
}

/// The partition of the month before may not exist yet, although the reading belongs to the new one.
#[tokio::test]
async fn the_first_reading_of_a_month_closes_the_month_before() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let midnight = at("2025-06-01T00:00:00Z");
        storage.store_counters(midnight, 107).await;
        storage.roll_up().await;
        assert_eq!(storage.quarter(midnight - minutes(15)).await, None);
        storage.store_counters(midnight - minutes(20), 100).await;
        storage.roll_up().await;
        assert_eq!(
            storage.quarter(midnight - minutes(15)).await,
            Some(Bucket {
                gap_from: Some(midnight - minutes(20)),
                ..Bucket::plain(0, 7).unwrap()
            })
        );
    })
    .await;
}

/// The powers within a minute, which are calculated and added when it is over.
const ADDED_LATER: [&str; 13] = [
    "battery_power_avg",
    "battery_power_max",
    "battery_power_min",
    "grid_power_avg",
    "grid_power_max",
    "grid_power_min",
    "house_power_avg",
    "house_power_max",
    "house_power_min",
    "power_readings",
    "pv_power_avg",
    "pv_power_max",
    "pv_power_min",
];

/// The names of the columns that are NULL in the only row of a table, in alphabetical order.
async fn empty_columns(storage: &Storage, table: &str) -> Vec<String> {
    let query = format!(
        "SELECT name FROM {table} stored, jsonb_each(to_jsonb(stored)) AS columns (name, value)
         WHERE value = 'null' ORDER BY name COLLATE \"C\""
    );
    sqlx::query_scalar(AssertSqlSafe(query))
        .fetch_all(&storage.pool)
        .await
        .unwrap()
}

/// The sample has every property that is decoded, so nothing may be missing anywhere: a value that
/// somebody forgot to decode, to store or to copy would be. The counters all differ, so that no two
/// columns can be mixed up unnoticed.
#[tokio::test]
async fn every_metric_survives_storage() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let raw = serde_json::from_str(
            r#"{
                "027D01": {"88": "42", "89": "0000", "CF": "43", "D3": "FFFFFF14", "E4": "22", "A8": "00000064",
                           "A9": "00000065", "D6": "00000066", "D8": "00000067", "A3": "0000006E",
                           "A4": "0000006F", "A5": "00000070", "E5": "62", "F0": "03",
                           "F8": "010203040506070809"},
                "027901": {"88": "42", "89": "FFFE", "E0": "0123", "E1": "00000068", "E3": "00000069",
                           "D1": "42"},
                "02A501": {"88": "42", "89": "0000", "D0": "02", "E0": "0000006A", "E3": "0000006B", "E7": "FFFFFF00",
                           "F5": "FFFFFFE10000010B000000007FFFFFFF",
                           "F6": "0000006C0000006D000000000000000000000000000000000000000000000000"}
            }"#,
        )
        .unwrap();
        let sample = Sample {
            ts: at("2026-12-10T10:00:00Z"),
            raw,
        };
        let decoded = decode(&sample.raw);
        assert_eq!(decoded.problems, []);
        let metrics = format!("{:#?}", decoded.metrics);
        assert!(!metrics.contains("None"), "{metrics}");
        storage.store(std::slice::from_ref(&sample)).await;
        assert_eq!(empty_columns(&storage, "samples_1m").await, ADDED_LATER);
        assert_eq!(empty_columns(&storage, "site_latest").await, [""; 0]);
        let latest = nichikon_server::db::latest(&storage.pool, storage.site)
            .await
            .unwrap()
            .unwrap()
            .reading;
        assert_eq!(latest.metrics, decoded.metrics);
        let code: Option<i32> = sqlx::query_scalar("SELECT fault_code FROM samples_1m")
            .fetch_one(&storage.pool)
            .await
            .unwrap();
        assert_eq!(code, Some(0xFFFE));

        let stored: sqlx::types::Json<nichikon_protocol::RawValues> =
            sqlx::query_scalar("SELECT raw FROM samples_raw WHERE site_id = $1")
                .bind(storage.site.0)
                .fetch_one(&storage.pool)
                .await
                .unwrap();
        assert_eq!(stored.0, sample.raw);
    })
    .await;
}

/// All of them differ, so that no two columns can be mixed up unnoticed.
#[tokio::test]
async fn the_powers_within_a_minute_go_into_their_own_columns() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let minute = at("2026-12-10T10:00:00Z");
        for offset in 0..3 {
            storage.store_counters(minute + minutes(offset), 1).await;
        }
        storage
            .add_powers(
                minute + minutes(1),
                [
                    Some([-2, -3, -1]),
                    Some([12, 11, 13]),
                    None,
                    Some([32, 31, 33]),
                ],
            )
            .await;
        let columns = ["battery", "pv", "grid", "house"].map(|name| {
            ["avg", "min", "max"].map(|what| format!("coalesce({name}_power_{what}, 0)"))
        });
        let query = format!(
            "SELECT ARRAY[coalesce(power_readings, 0), {}] FROM samples_1m ORDER BY ts",
            columns.concat().join(", ")
        );
        let rows: Vec<Vec<i32>> = sqlx::query_scalar(AssertSqlSafe(query))
            .fetch_all(&storage.pool)
            .await
            .unwrap();
        let added = [60, -2, -3, -1, 12, 11, 13, 0, 0, 0, 32, 31, 33];
        assert_eq!(rows, [[0; 13], added, [0; 13]]);
    })
    .await;
}

/// What a collector reads is not limited to what this server knows.
#[tokio::test]
async fn everything_is_stored_but_what_identifies_the_device() {
    with_database(async |pool| {
        let log = Log::capture();
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let parse = |text| serde_json::from_str::<RawValues>(text).unwrap();
        let sample = Sample {
            ts: at("2026-12-10T10:00:00Z"),
            raw: parse(
                r#"{
                    "013001": {"80": "30", "83": "FE0102", "8D": "4D414445", "BB": "15"},
                    "027D01": {"83": "FE0102", "8D": "2D2D2D2D", "E4": "22", "FE": "01"},
                    "027901": {"8D": "4D414445", "B0": "0102"},
                    "02A501": {"83": "FE0102"}
                }"#,
            ),
        };
        storage.store(&[sample]).await;
        let stored: sqlx::types::Json<RawValues> =
            sqlx::query_scalar("SELECT raw FROM samples_raw WHERE site_id = $1")
                .bind(storage.site.0)
                .fetch_one(&storage.pool)
                .await
                .unwrap();
        let expected = parse(
            r#"{
                "013001": {"80": "30", "BB": "15"},
                "027D01": {"E4": "22", "FE": "01"},
                "027901": {"B0": "0102"},
                "02A501": {}
            }"#,
        );
        assert_eq!(stored.0, expected);
        let log = log.text();
        assert!(log.contains("incomplete sample"), "{log}");
        assert!(!log.contains(" WARN "), "{log}");
    })
    .await;
}

/// The first reading has a mode that nobody knows. The second one replaces every value by none: one
/// is missing, and the others cannot be used.
#[tokio::test]
async fn unknown_modes_and_missing_values_survive_storage() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let ts = at("2026-12-10T10:00:00Z");
        for (minute, raw, is_known) in [
            (
                0,
                r#"{"027D01": {"A3": "00000001", "A4": "00000002", "A5": "00000003", "F0": "FE",
                               "89": "0001", "E5": "00",
                               "F8": "FD0000173B173B0000"},
                    "027901": {"D1": "44"}, "02A501": {"D0": "00"}}"#,
                true,
            ),
            (
                1,
                r#"{"027D01": {"A4": "FFFFFFFF", "A5": "FFFFFFFF", "F0": "0101",
                               "89": "0000", "E5": "65",
                               "F8": "021800010101020032"},
                    "027901": {"D1": "45"}, "02A501": {"D0": "03"}}"#,
                false,
            ),
        ] {
            let sample = Sample {
                ts: ts + minutes(minute),
                raw: serde_json::from_str(raw).unwrap(),
            };
            storage.store(std::slice::from_ref(&sample)).await;
            let latest = nichikon_server::db::latest(&storage.pool, storage.site)
                .await
                .unwrap()
                .unwrap()
                .reading;
            assert_eq!(latest.ts, sample.ts);
            let m = latest.metrics;
            assert_eq!(m, decode(&sample.raw).metrics);
            let known = [
                m.discharge_capacity_wh.is_some(),
                m.chargeable_wh.is_some(),
                m.dischargeable_wh.is_some(),
                m.operation_mode.is_some(),
                m.mode_schedule.is_some(),
                m.output_restraint.is_some(),
                m.fault_code.is_some(),
                m.health_percent.is_some(),
                m.grid_connection.is_some(),
            ];
            assert_eq!(known, [is_known; 9]);
        }
    })
    .await;
}

#[tokio::test]
async fn a_schedule_has_nine_bytes_in_both_tables() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        storage.store_counters(at("2026-12-10T10:00:00Z"), 1).await;
        for table in ["samples_1m", "site_latest"] {
            for (length, is_accepted) in [(8, false), (9, true), (10, false)] {
                let query = format!("UPDATE {table} SET mode_schedule = $1");
                let result = sqlx::query(AssertSqlSafe(query))
                    .bind(vec![0_u8; length])
                    .execute(&storage.pool)
                    .await;
                assert_eq!(result.is_ok(), is_accepted, "{table} {length}");
            }
        }
    })
    .await;
}

#[tokio::test]
async fn nothing_is_stored_for_a_revoked_collector() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        nichikon_server::accounts::revoke_collector(&storage.pool, storage.collector)
            .await
            .unwrap();
        let ts = at("2026-12-10T10:00:00Z");
        let samples = [Values::default().at(ts)];
        let (site, collector) = (storage.site, storage.collector);
        let ahead = SignedDuration::ZERO;
        let result = ingest::store(&storage.pool, ts, site, collector, ahead, &samples).await;
        assert!(matches!(result, Err(ingest::StoreError::Revoked)));
        assert_eq!(count(&storage.pool, "samples_1m", storage.site).await, 0);
    })
    .await;
}
