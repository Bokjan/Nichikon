//! What happens when the device of a site changes.

use std::{
    io,
    sync::{Arc, Mutex},
};

use nichikon_server::{
    Retention,
    accounts::{SiteInfo, list_sites, release_device},
    partitions,
};

use crate::common::{Bucket, Storage, at, device_id, minutes, with_database};

/// The server refuses the new device until the operator releases the old one. The readings that the
/// collector has kept until then are older than the moment at which the device is bound.
#[tokio::test]
async fn the_counters_of_a_new_device_are_not_compared_with_those_of_the_old_one() {
    with_database(async |pool| {
        // After a day, a step of 725 kWh is plausible.
        for new in [300_000, 345_700, 900_000] {
            let storage = Storage::new(pool.clone(), "Asia/Tokyo").await;
            let start = at("2026-12-10T10:00:00Z");
            let day_after = start + minutes(24 * 60);
            assert!(storage.bind(start, 1).await);
            storage.store_counters(start, 345_690).await;
            storage.store_counters(start + minutes(2), 345_698).await;
            assert!(!storage.bind(day_after, 2).await);

            storage.rebind(day_after + minutes(90), 2).await;
            storage.store_counters(day_after, new).await;
            storage
                .store_counters(day_after + minutes(1), new + 1)
                .await;
            // Late readings of the old device.
            storage.store_counters(start + minutes(1), 345_691).await;
            storage.store_counters(start - minutes(200), 345_600).await;
            storage.roll_up().await;
            let first = storage.day("2026-12-10").await;
            assert_eq!(first, Bucket::plain(4, 98), "{new}");
            let second = storage.day("2026-12-11").await;
            assert_eq!(second, Bucket::plain(2, 1), "{new}");
            assert_eq!(storage.house().await[2], [Some(0), Some(0)], "{new}");
            release_device(&pool, storage.site).await.unwrap();
        }
    })
    .await;
}

/// The server could not be reached while the device was replaced, so the collector delivers
/// readings of both devices once the new one is bound.
#[tokio::test]
async fn kept_readings_of_both_devices_are_told_apart() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let start = at("2026-12-10T01:00:00Z");
        assert!(storage.bind(start, 1).await);
        storage.store_counters(start, 100_000).await;

        storage.rebind(start + minutes(600), 2).await;
        for minute in 1..=5 {
            let ts = start + minutes(minute.into());
            storage.store_counters(ts, 100_000 + minute).await;
            let ts = ts + minutes(300);
            storage.store_counters(ts, 90_000 + minute).await;
        }
        storage.roll_up().await;
        // Two steps are missing: the replacement, and the one from the last reading that was stored
        // before, after which it could have happened just as well.
        let day = storage.day("2026-12-10").await;
        assert_eq!(day, Bucket::plain(11, 4 + 4));
    })
    .await;
}

#[tokio::test]
async fn the_same_device_bound_again_loses_no_energy() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        let start = at("2026-12-10T01:00:00Z");
        assert!(storage.bind(start, 1).await);
        storage.store_counters(start, 1000).await;
        storage.rebind(start + minutes(60), 1).await;
        storage.store_counters(start + minutes(61), 1500).await;
        // Bound by mistake, without a single reading.
        storage.rebind(start + minutes(70), 2).await;
        storage.rebind(start + minutes(80), 1).await;
        storage.store_counters(start + minutes(120), 2000).await;
        storage.roll_up().await;
        let day = storage.day("2026-12-10").await;
        assert_eq!(day, Bucket::plain(3, 1000));
    })
    .await;
}

#[tokio::test]
async fn a_new_device_does_not_count_from_the_baseline_of_the_old_one() {
    with_database(async |pool| {
        let retention = Retention {
            samples_1m_days: 8,
            samples_raw_days: 8,
            rollup_15m_days: 1000,
        };
        for (device, energy) in [(1, Some(5000)), (2, None)] {
            let storage = Storage::new(pool.clone(), "Asia/Tokyo").await;
            let start = at("2026-03-20T01:00:00Z");
            assert!(storage.bind(start, 1).await);
            storage.store_counters(start, 1000).await;
            storage.roll_up().await;
            let back = at("2026-05-20T01:00:00Z");
            let dropped = partitions::drop_expired(&pool, back, retention).await;
            assert_eq!(dropped.unwrap()[0], "samples_1m_2026_03");

            storage.rebind(back, device).await;
            storage.store_counters(back + minutes(1), 6000).await;
            storage.roll_up().await;
            let day = storage.day("2026-05-20").await.unwrap();
            assert_eq!(day.pv, energy, "device {device}");
            release_device(&pool, storage.site).await.unwrap();
        }
    })
    .await;
}

/// The operator needs the number of the site that has the device, to release it there.
#[tokio::test]
async fn the_operator_can_find_the_site_that_has_a_refused_device() {
    with_database(async |pool| {
        let logged = Arc::new(Mutex::new(Vec::new()));
        let writer = logged.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || Log(writer.clone()))
            .finish();
        // Holds for this thread, on which the whole test runs.
        let _guard = tracing::subscriber::set_default(subscriber);

        let test_site = Storage::new(pool.clone(), "Asia/Tokyo").await;
        let real_site = Storage::new(pool.clone(), "Asia/Tokyo").await;
        let refused = async |storage: &Storage| {
            let sites = list_sites(&pool).await.unwrap();
            let is_this = |site: &SiteInfo| site.id == storage.site.0;
            let site = sites.into_iter().find(is_this).unwrap();
            (
                site.has_device,
                site.device_refused,
                site.refused_device_site,
            )
        };
        let now = at("2026-12-10T01:00:00Z");
        assert!(test_site.bind(now, 1).await);
        assert_eq!(refused(&real_site).await, (false, false, None));
        assert!(!real_site.bind(now, 1).await);
        let owner = Some(test_site.site.0);
        assert_eq!(refused(&real_site).await, (false, true, owner));
        assert_eq!(refused(&test_site).await, (true, false, None));

        release_device(&pool, test_site.site).await.unwrap();
        assert!(real_site.bind(now, 1).await);
        assert_eq!(refused(&real_site).await, (true, false, None));
        assert_eq!(refused(&test_site).await, (false, false, None));

        assert!(!real_site.bind(now, 2).await);
        assert_eq!(refused(&real_site).await, (true, true, None));

        let log = String::from_utf8(logged.lock().unwrap().clone()).unwrap();
        let line = format!(
            "the device belongs to another site site={} owner={}",
            real_site.site.0, test_site.site.0
        );
        assert!(log.contains(&line), "{log}");
        for device in [1, 2] {
            let id = device_id(device).to_string();
            assert!(!log.to_uppercase().contains(&id.to_uppercase()), "{log}");
        }
    })
    .await;
}

struct Log(Arc<Mutex<Vec<u8>>>);

impl io::Write for Log {
    fn write(&mut self, text: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(text)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
