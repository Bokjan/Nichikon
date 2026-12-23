use std::time::Duration;

use nichikon_decoder::decode;
use nichikon_protocol::{Ack, Sample, ServerMessage};
use nichikon_server::{Clock, ingest, partitions, rollup};
use sqlx::AssertSqlSafe;

use crate::common::{
    Bucket, Storage, Values, at, count, hello_at, minutes, recent_minute, with_database,
    with_server,
};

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
            client.send(&hello_at(now, Some(1))).await;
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

/// The counters all differ, so that no two columns can be mixed up unnoticed.
#[tokio::test]
async fn every_metric_survives_storage() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let raw = serde_json::from_str(
            r#"{
                "027D01": {"88": "42", "CF": "43", "D3": "FFFFFF14", "E4": "22", "A8": "00000064",
                           "A9": "00000065", "D6": "00000066", "D8": "00000067"},
                "027901": {"88": "42", "E0": "0123", "E1": "00000068", "E3": "00000069"},
                "02A501": {"88": "42", "E0": "0000006A", "E3": "0000006B", "E7": "FFFFFF00",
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
        storage.store(std::slice::from_ref(&sample)).await;
        let latest = nichikon_server::db::latest(&storage.pool, storage.site)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(latest.metrics, decoded.metrics);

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

#[tokio::test]
async fn nothing_is_stored_for_a_revoked_collector() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        nichikon_server::accounts::revoke_collector(&storage.pool, storage.collector)
            .await
            .unwrap();
        let ts = at("2026-12-10T10:00:00Z");
        let samples = [Values::default().at(ts)];
        let result =
            ingest::store(&storage.pool, ts, storage.site, storage.collector, &samples).await;
        assert!(matches!(result, Err(ingest::StoreError::Revoked)));
        assert_eq!(count(&storage.pool, "samples_1m", storage.site).await, 0);
    })
    .await;
}
