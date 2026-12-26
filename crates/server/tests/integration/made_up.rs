//! The history that `nichikon-history` makes up for development.

use jiff::Timestamp;
use jiff_sqlx::ToSqlx as _;
use nichikon_history::{Options, fill, open};
use nichikon_server::{Retention, SiteId, db, partitions, rollup};
use serde_json::Value;
use sqlx::{AssertSqlSafe, PgPool, Row as _};

use crate::{
    browser::{request, site_path},
    common::{Storage, at, device_id, minutes, with_database, with_database_url},
    data::{ask, with_home},
};

/// Short enough for a test, and with all three tiers all the same.
const OPTIONS: Options = Options {
    seed: 1,
    days: 100,
    // 12:00 in Tokyo.
    now: Timestamp::constant(1_796_871_630, 0),
    retention: Retention {
        samples_1m_days: 8,
        samples_raw_days: 8,
        rollup_15m_days: 40,
    },
    next_device: None,
};

/// Everything about a site in a table, in a form that can be compared.
async fn rows(pool: &PgPool, table: &str, site: SiteId, key: &str) -> Vec<String> {
    let query = format!(
        "SELECT (to_jsonb(t) - 'site_id')::text FROM {table} t WHERE site_id = $1 ORDER BY {key}"
    );
    sqlx::query_scalar(AssertSqlSafe(query))
        .bind(site.0)
        .fetch_all(pool)
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn it_is_believable_and_what_the_server_would_have_left() {
    with_database(async |pool| {
        let site = Storage::new(pool.clone(), "Asia/Tokyo").await.site;
        let options = Options {
            next_device: Some(device_id(7)),
            ..OPTIONS
        };
        fill(&pool, site, &options).await.unwrap();
        let present = "SELECT unique_id FROM devices WHERE released_at IS NULL";
        let present: Vec<u8> = sqlx::query_scalar(present).fetch_one(&pool).await.unwrap();
        assert_eq!(present, device_id(7).as_bytes());
        check_tiers(&pool, site).await;
        check_energy(&pool, site).await;
        check_events(&pool, site).await;
        calculate_again(&pool, site).await;
    })
    .await;
}

/// Each tier begins where the server would have dropped what is older. The oldest month of the finer
/// ones is there as a whole.
async fn check_tiers(pool: &PgPool, site: SiteId) {
    assert_eq!(rollup::run_pending(pool).await.unwrap(), 0);
    for (table, key, first) in [
        // Its month begins within a gap, so the energy after that needs what was kept of November.
        ("samples_1m", "ts", "2026-12-01T02:50:00Z"),
        ("rollup_15m", "bucket_start", "2026-10-01T00:00:00Z"),
        ("rollup_1h", "bucket_start", "2026-08-31T15:00:00Z"),
        ("rollup_1d", "day_start", "2026-08-31T15:00:00Z"),
    ] {
        let query = format!("SELECT min({key}) FROM {table} WHERE site_id = $1");
        let ts: jiff_sqlx::Timestamp = sqlx::query_scalar(AssertSqlSafe(query))
            .bind(site.0)
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(ts.to_jiff(), at(first), "{table}");
    }
    let dropped = partitions::drop_expired(pool, OPTIONS.now, OPTIONS.retention).await;
    assert_eq!(dropped.unwrap(), [""; 0]);

    // It goes up to the present, and no further.
    let latest = db::latest(pool, site).await.unwrap().unwrap();
    let age = OPTIONS.now.duration_since(latest.reading.ts);
    assert!(!age.is_negative() && age < minutes(10), "{age}");
}

/// The energy of a day is the difference of the counters at its ends, and the sum of its hours.
async fn check_energy(pool: &PgPool, site: SiteId) {
    let days = sqlx::query(
        "WITH ends AS (
             SELECT (bucket_start AT TIME ZONE 'Asia/Tokyo')::date AS day,
                    (array_agg(pv_total_wh ORDER BY bucket_start DESC)
                        FILTER (WHERE pv_total_wh IS NOT NULL))[1] AS last
             FROM rollup_15m WHERE site_id = $1 GROUP BY 1
         ), steps AS (
             SELECT day, last - lag(last) OVER (ORDER BY day) AS counted FROM ends
             WHERE last IS NOT NULL
         ), hours AS (
             SELECT (bucket_start AT TIME ZONE 'Asia/Tokyo')::date AS day,
                    sum(pv_wh)::bigint AS pv, sum(house_wh)::bigint AS house,
                    sum(samples)::bigint AS samples
             FROM rollup_1h WHERE site_id = $1 GROUP BY 1
         )
         SELECT d.day, d.pv_wh, d.house_wh, d.samples::bigint AS samples,
                s.counted::bigint AS counted, h.pv, h.house, h.samples AS hour_samples,
                d.resets > 0 OR EXISTS (
                    SELECT FROM devices WHERE site_id = $1
                      AND bound_at >= d.day_start AND bound_at < d.day_end
                ) AS is_interrupted
         FROM rollup_1d d JOIN hours h USING (day) LEFT JOIN steps s USING (day)
         WHERE d.site_id = $1 ORDER BY d.day",
    )
    .bind(site.0)
    .fetch_all(pool)
    .await
    .unwrap();
    assert!(days.len() > 95, "{}", days.len());
    let mut compared = 0;
    for row in &days {
        let day = row.get::<jiff_sqlx::Date, _>("day").to_jiff();
        let value = |name: &str| row.get::<Option<i64>, _>(name);
        assert_eq!(value("pv_wh"), value("pv"), "{day}");
        assert_eq!(value("house_wh"), value("house"), "{day}");
        assert_eq!(value("samples"), value("hour_samples"), "{day}");
        // Of the first day with quarters, the counter before is not known any more.
        if !row.get::<bool, _>("is_interrupted") && value("counted").is_some() {
            assert_eq!(value("pv_wh"), value("counted"), "{day}");
            compared += 1;
        }
    }
    assert!(compared > 60, "{compared}");
}

async fn check_events(pool: &PgPool, site: SiteId) {
    for (query, expected) in [
        (
            "SELECT sum(restrained) FROM rollup_1h WHERE site_id = $1",
            90..,
        ),
        (
            "SELECT sum(islanded) FROM rollup_1h WHERE site_id = $1",
            60..,
        ),
        (
            "SELECT 1 - count(*) FROM rollup_1d
             WHERE site_id = $1 AND samples > 0 AND health_last IS NULL",
            1..,
        ),
        ("SELECT sum(faulty) FROM rollup_1h WHERE site_id = $1", 40..),
        ("SELECT sum(empty) FROM rollup_1h WHERE site_id = $1", 100..),
        ("SELECT sum(resets) FROM rollup_1h WHERE site_id = $1", 7..),
        (
            "SELECT count(DISTINCT mode_last) FROM rollup_1h WHERE site_id = $1",
            3..,
        ),
        (
            "SELECT count(gap_from) FROM rollup_1h WHERE site_id = $1",
            5..,
        ),
        (
            "SELECT count(released_at) FROM devices WHERE site_id = $1",
            2..,
        ),
        (
            "SELECT count(*) FROM samples_raw WHERE site_id = $1",
            1_440..,
        ),
        // Each minute has its average, and some a short load that the reading does not show.
        (
            "SELECT 1 - count(*) FROM samples_1m
             WHERE site_id = $1 AND power_readings IS NULL AND ts <= '2026-12-10T02:59:00Z'",
            1..,
        ),
        (
            "SELECT count(*) FROM samples_1m
             WHERE site_id = $1 AND house_power_max > house_power_w + 800",
            20..,
        ),
        (
            "SELECT max(fault_code_last)::bigint FROM rollup_1d WHERE site_id = $1",
            101..,
        ),
        (
            "SELECT 1 - sum(implausible) FROM rollup_1h WHERE site_id = $1",
            1..,
        ),
    ] {
        let found: i64 = sqlx::query_scalar(query)
            .bind(site.0)
            .fetch_one(pool)
            .await
            .unwrap();
        assert!(expected.contains(&found), "{query}: {found}");
    }
}

/// Nothing changes if the server calculates everything again for which it still has the readings.
async fn calculate_again(pool: &PgPool, site: SiteId) {
    let tables = [
        ("rollup_15m", "bucket_start"),
        ("rollup_1h", "bucket_start"),
        ("rollup_1d", "day"),
    ];
    let mut before = Vec::new();
    for (table, key) in tables {
        before.push(rows(pool, table, site, key).await);
    }
    let marked = sqlx::query(
        "INSERT INTO rollup_dirty (tier, site_id, bucket_start)
         SELECT '15m', site_id, bucket_start FROM rollup_15m
         WHERE site_id = $1 AND bucket_start >= '2026-12-01T00:00:00Z'",
    )
    .bind(site.0)
    .execute(pool)
    .await
    .unwrap();
    assert!(marked.rows_affected() > 800, "{}", marked.rows_affected());
    rollup::run_pending(pool).await.unwrap();
    for ((table, key), before) in tables.into_iter().zip(before) {
        let after = rows(pool, table, site, key).await;
        let mut changed = before.iter().zip(&after).filter(|(old, new)| old != new);
        assert_eq!(changed.next(), None, "{table}");
        assert_eq!(before.len(), after.len(), "{table}");
    }
}

/// Somebody opens the page for the first time.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_has_happened_fits_the_readings_and_some_of_it_is_new() {
    let now = OPTIONS.now.to_string();
    with_home(&now, "Asia/Tokyo", async |server, storage, cookie, _| {
        let (pool, site) = (&server.pool, storage.site);
        let options = Options {
            retention: Retention::default(),
            ..OPTIONS
        };
        fill(pool, site, &options).await.unwrap();

        let recent = ask(server, site, cookie, "events").await;
        let boundary = recent["older_before"].as_str().unwrap();
        let older = ask(server, site, cookie, &format!("events?before={boundary}")).await;
        let time = |event: &Value, name: &str| at(event[name].as_str().unwrap());
        let list = |answer: &Value| answer["events"].as_array().unwrap().clone();
        let is_recorded = |event: &Value| {
            ["collector_offline", "device_not_found"].contains(&event["kind"].as_str().unwrap())
        };

        // 58 days before the end.
        assert_eq!(recent["recorded_since"], "2026-10-12T15:00:00Z");
        let since = time(&recent, "recorded_since");
        let all = [list(&recent), list(&older)].concat();
        let recorded: Vec<_> = all.iter().filter(|event| is_recorded(event)).collect();
        assert!(recorded.iter().all(|event| time(event, "start") >= since));
        assert!(list(&older).iter().any(is_recorded));
        assert!(all.iter().all(|event| event["ending"] != "ongoing"));

        // One of everything in the last three weeks, and what is newer than a week is new.
        for kind in ["fault", "islanded", "collector_offline", "device_not_found"] {
            let is_there = |event: &Value| {
                let age = OPTIONS.now.duration_since(time(event, "start"));
                event["kind"] == kind && age < minutes(21 * 24 * 60)
            };
            assert!(all.iter().any(is_there), "{kind}");
        }
        for event in &all {
            let is_new = time(event, "start") > OPTIONS.now - minutes(7 * 24 * 60);
            assert_eq!(event["is_new"], is_new, "{event}");
        }
        let count = |kind: &str| {
            let new = all.iter().filter(|event| event["is_new"] == true);
            new.filter(|event| event["kind"] == kind).count()
        };
        for kind in ["fault", "collector_offline", "device_not_found"] {
            assert!(count(kind) > 0, "{kind}");
        }
        let unread = ask(server, site, cookie, "events/unread").await;
        assert_eq!(unread["has_new"], true);
        let path = site_path(site, "events/seen");
        let seen = request("PUT", &path, cookie, Some(recent["seen"].clone()));
        assert_eq!(server.request(seen).await.status, 204);
        let unread = ask(server, site, cookie, "events/unread").await;
        assert_eq!(unread["has_new"], false);

        // Whatever is long enough to be written down has a reason, and some disconnections have all readings.
        let silences: Vec<(jiff_sqlx::Timestamp, jiff_sqlx::Timestamp)> = sqlx::query_as(
            "SELECT * FROM (
                 SELECT lag(ts) OVER (ORDER BY ts) AS last, ts FROM samples_1m WHERE site_id = $1
             ) AS pairs WHERE ts - last > interval '6 minutes' AND last > $2",
        )
        .bind(site.0)
        .bind(since.to_sqlx())
        .fetch_all(pool)
        .await
        .unwrap();
        assert!(silences.len() >= 3, "{}", silences.len());
        let mut complete: Vec<&Value> = recorded;
        let mut silent = Vec::new();
        for (last, next) in silences {
            let is_within = |event: &&Value| {
                last.to_jiff() < time(event, "start") && time(event, "end") < next.to_jiff()
            };
            let (within, others): (Vec<_>, _) = complete.into_iter().partition(is_within);
            assert_eq!(within.len(), 1, "{last:?}");
            silent.extend(within);
            complete = others;
        }
        assert!(
            silent
                .iter()
                .any(|event| event["kind"] == "collector_offline")
        );
        assert!(!complete.is_empty());
    })
    .await;
}

/// All tables and columns, the migrations, and the content of each table.
async fn everything(pool: &PgPool) -> Vec<String> {
    let mut everything: Vec<String> = sqlx::query_scalar(
        "SELECT concat_ws(' ', c.oid, c.relname, c.relkind, a.attname, a.atttypid)
         FROM pg_class c LEFT JOIN pg_attribute a ON a.attrelid = c.oid
         WHERE c.relnamespace = 'public'::regnamespace ORDER BY 1",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT relname::text FROM pg_class
         WHERE relnamespace = 'public'::regnamespace AND relkind IN ('r', 'p') ORDER BY 1",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    for table in tables {
        let query = format!("SELECT '{table} ' || to_jsonb(t)::text FROM {table} t ORDER BY 1");
        let rows = sqlx::query_scalar(AssertSqlSafe(query)).fetch_all(pool);
        everything.extend(rows.await.unwrap() as Vec<String>);
    }
    everything
}

/// Dropping what is too old concerns all homes, so another home with data, old or new, or with a device
/// is reason enough. Nothing is changed then, not even by a migration that is due.
#[tokio::test]
async fn a_database_in_use_is_refused_and_left_alone() {
    // Each leaves only the tables behind that it names, as after a long time or an interrupted start.
    for kept in [
        &["devices"][..],
        &["site_latest"],
        &["samples_1m"],
        &["samples_raw"],
        &["energy_baselines"],
        &["rollup_15m"],
        &["rollup_1h"],
        &["rollup_1d"],
        // Its collector has never found a device.
        &["site_events"],
        // As usual.
        &[
            "devices",
            "site_latest",
            "samples_1m",
            "samples_raw",
            "rollup_15m",
            "rollup_1h",
            "rollup_1d",
        ],
    ] {
        with_database_url(async |url| {
            let pool = db::connect(&url).await.unwrap();
            let old = at("2020-05-05T03:00:00Z");
            partitions::create_upcoming(&pool, old).await.unwrap();
            let in_use = Storage::new(pool.clone(), "Asia/Tokyo").await;
            in_use.bind(old, 1).await;
            in_use.store_counters(old, 1).await;
            in_use.store_counters(old + minutes(1), 2).await;
            in_use.roll_up().await;
            sqlx::query(
                "INSERT INTO energy_baselines (site_id, series, ts, pv_total_wh)
                 VALUES ($1, 'pv', $2, 1)",
            )
            .bind(in_use.site.0)
            .bind(old.to_sqlx())
            .execute(&pool)
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO site_events (site_id, kind, started_at, recorded_at)
                 VALUES ($1, 'device_not_found', $2, $2)",
            )
            .bind(in_use.site.0)
            .bind(old.to_sqlx())
            .execute(&pool)
            .await
            .unwrap();
            for table in [
                "devices",
                "site_latest",
                "samples_1m",
                "samples_raw",
                "energy_baselines",
                "rollup_15m",
                "rollup_1h",
                "rollup_1d",
                "site_events",
            ] {
                if !kept.contains(&table) {
                    let deleted = sqlx::query(AssertSqlSafe(format!("DELETE FROM {table}")));
                    let deleted = deleted.execute(&pool).await.unwrap();
                    assert!(deleted.rows_affected() > 0, "{table}");
                }
            }
            let new = Storage::new(pool.clone(), "Asia/Tokyo").await.site;

            let check = async |what: &str| {
                let before = everything(&pool).await;
                let error = fill(&pool, new, &OPTIONS).await.unwrap_err().to_string();
                assert!(error.contains("is in use"), "{what} {kept:?}: {error}");
                let error = open(&url).await.unwrap_err().to_string();
                assert!(error.contains("is in use"), "{what} {kept:?}: {error}");
                assert!(before == everything(&pool).await, "{what} {kept:?}");
            };
            check("present version").await;
            // The tables of an older version: the last migration would be applied now, or fail.
            sqlx::raw_sql(
                "DELETE FROM _sqlx_migrations
                 WHERE version = (SELECT max(version) FROM _sqlx_migrations)",
            )
            .execute(&pool)
            .await
            .unwrap();
            check("older version").await;
            pool.close().await;
        })
        .await;
    }
}

#[tokio::test]
async fn an_empty_database_gets_its_tables() {
    with_database_url(async |url| {
        let pool = open(&url).await.unwrap();
        assert!(!everything(&pool).await.is_empty());
        let error = fill(&pool, SiteId(1), &OPTIONS).await.unwrap_err();
        assert_eq!(error.to_string(), "there is no site 1");
        pool.close().await;
        // Now they are there, but still without content.
        open(&url).await.unwrap().close().await;
    })
    .await;
}
