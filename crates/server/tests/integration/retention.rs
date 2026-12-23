use nichikon_server::{Retention, partitions};

use crate::common::{Bucket, Storage, Values, at, count, minutes, with_database};

const RETENTION: Retention = Retention {
    samples_1m_days: 90,
    samples_raw_days: 30,
    rollup_15m_days: 1000,
};

#[tokio::test]
async fn expired_months_are_dropped_once_their_rollups_are_done() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let last = at("2026-03-20T10:00:00Z");
        storage.store_counters(last - minutes(1), 990).await;
        storage.store_counters(last, 1000).await;
        // The newest readings lack a counter, so the one before them is the baseline for that.
        let without_pv = Values {
            pv: None,
            ..Values::counters(1005)
        };
        storage.store(&[without_pv.at(last + minutes(1))]).await;
        // For the house, that one is the last that has all four counters.
        let without_pcs = Values {
            pv: None,
            pcs_out: None,
            ..Values::counters(1008)
        };
        storage.store(&[without_pcs.at(last + minutes(2))]).await;
        let drop_at = async |now: &str| {
            partitions::drop_expired(&storage.pool, at(now), RETENTION)
                .await
                .unwrap()
        };

        let long_after = "2026-07-01T00:00:00Z";
        assert_eq!(drop_at(long_after).await, [""; 0], "marks are pending");
        assert_eq!(count(&storage.pool, "samples_1m", storage.site).await, 4);

        storage.roll_up().await;
        assert_eq!(drop_at("2026-04-29T23:00:00Z").await, [""; 0], "too early");
        assert_eq!(drop_at("2026-05-01T00:00:00Z").await, ["samples_raw_2026_03"]);
        assert_eq!(drop_at("2026-06-29T00:00:00Z").await, [""; 0], "89 days");
        assert_eq!(drop_at(long_after).await, ["samples_1m_2026_03"]);
        assert_eq!(count(&storage.pool, "samples_1m", storage.site).await, 0);
        assert_eq!(
            storage.day("2026-03-20").await.unwrap().pv,
            Some(10),
            "rollups stay"
        );

        // The collector comes back after months, and the energy since then is not lost.
        let back = at("2026-07-02T10:05:00Z");
        let values = Values {
            bought: 21_500,
            ..Values::counters(21_000)
        };
        storage.store(&[values.at(back)]).await;
        storage.roll_up().await;
        assert_eq!(
            storage.quarter(back - minutes(5)).await,
            Some(Bucket {
                gap_from: Some(last),
                ..Bucket::plain(1, 20_000).unwrap()
            })
        );
        let (bought, house): (Option<i64>, Option<i64>) = sqlx::query_as(
            "SELECT bought_wh, house_wh FROM rollup_15m WHERE site_id = $1 ORDER BY bucket_start DESC LIMIT 1",
        )
        .bind(storage.site.0)
        .fetch_one(&storage.pool)
        .await
        .unwrap();
        assert_eq!(bought, Some(21_500 - 1008));
        // The other counters have grown by the same amount and cancel each other out.
        assert_eq!(house, Some(500));
    })
    .await;
}

/// The reading at the first moment of April closes the last bucket of March.
#[tokio::test]
async fn a_month_stays_until_its_last_bucket_is_closed() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let midnight = at("2026-04-01T00:00:00Z");
        let drop_march = async || {
            partitions::drop_expired(&storage.pool, at("2026-07-15T00:00:00Z"), RETENTION)
                .await
                .unwrap()
        };
        storage.store_counters(midnight - minutes(1), 100).await;
        storage.roll_up().await;
        storage.store_counters(midnight, 107).await;
        assert_eq!(drop_march().await, [""; 0], "the last bucket is pending");
        storage.roll_up().await;
        assert_eq!(
            drop_march().await,
            [
                "samples_1m_2026_03",
                "samples_raw_2026_03",
                "samples_raw_2026_04"
            ]
        );
        let last = storage.quarter(midnight - minutes(15)).await;
        assert_eq!(last, Bucket::plain(1, 7));

        // The first bucket of April starts from the reading in its own partition, not from the
        // older one that was kept when March was dropped.
        storage.store_counters(midnight + minutes(1), 110).await;
        storage.roll_up().await;
        assert_eq!(storage.quarter(midnight).await, Bucket::plain(2, 3));
    })
    .await;
}

/// Without a reading around the boundary, the step from March ends in April, and then the reading in
/// March is needed only as a baseline.
#[tokio::test]
async fn a_pending_bucket_of_the_next_month_uses_the_baseline() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let midnight = at("2026-04-01T00:00:00Z");
        storage.store_counters(midnight - minutes(1), 100).await;
        storage.roll_up().await;
        storage.store_counters(midnight + minutes(31), 107).await;
        let dropped =
            partitions::drop_expired(&storage.pool, at("2026-07-15T00:00:00Z"), RETENTION)
                .await
                .unwrap();
        assert_eq!(
            dropped,
            ["samples_1m_2026_03", "samples_raw_2026_03"],
            "April waits for its rollups"
        );
        storage.roll_up().await;
        assert_eq!(
            storage.quarter(midnight + minutes(30)).await,
            Some(Bucket {
                gap_from: Some(midnight - minutes(1)),
                ..Bucket::plain(1, 7).unwrap()
            })
        );
    })
    .await;
}

/// Whether the last reading of March is wrong can only be told with the one before it.
#[tokio::test]
async fn a_month_stays_while_the_start_of_the_next_one_is_pending() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let midnight = at("2026-04-01T00:00:00Z");
        storage.store_counters(midnight - minutes(2), 100).await;
        storage.store_counters(midnight - minutes(1), 0).await;
        storage.roll_up().await;
        storage.store_counters(midnight + minutes(1), 107).await;
        // The bucket at the end of March is pending too, but not in this test.
        sqlx::query("DELETE FROM rollup_dirty WHERE bucket_start < $1::text::timestamptz")
            .bind(midnight.to_string())
            .execute(&storage.pool)
            .await
            .unwrap();
        let drop_march = async || {
            partitions::drop_expired(&storage.pool, at("2026-06-30T00:00:00Z"), RETENTION)
                .await
                .unwrap()
        };
        assert_eq!(drop_march().await, [""; 0]);
        storage.roll_up().await;
        assert_eq!(storage.quarter(midnight).await.unwrap().pv, Some(7));
        assert_eq!(
            drop_march().await,
            [
                "samples_1m_2026_03",
                "samples_raw_2026_03",
                "samples_raw_2026_04"
            ]
        );
    })
    .await;
}

#[test]
fn retention_must_leave_room_for_late_samples() {
    let valid = |samples_1m_days, samples_raw_days, rollup_15m_days| {
        Retention {
            samples_1m_days,
            samples_raw_days,
            rollup_15m_days,
        }
        .validate()
        .is_ok()
    };
    assert!(valid(90, 30, 1096));
    assert!(valid(8, 8, 8));
    assert!(!valid(7, 30, 1096));
    assert!(!valid(90, 7, 1096));
    assert!(!valid(90, 30, 89));
}
