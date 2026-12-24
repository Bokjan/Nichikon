//! Average and extremes of the power within a minute, from the connection of a collector to the
//! database.

use std::{ops::Range, time::Duration};

use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx as _;
use nichikon_protocol::Sample;
use nichikon_server::{Clock, ServerConfig, SiteId};
use sqlx::PgPool;
use tokio::time::{sleep, timeout};

use crate::common::{
    Client, PATIENCE, Storage, Values, at, count, hello_at, live_report, minutes, run_server,
    with_database, with_database_url, with_server,
};

/// Long enough to see that nothing happens.
const SHORT: Duration = Duration::from_millis(300);

/// The minute in question.
fn minute() -> Timestamp {
    at("2026-12-20T03:10:00Z")
}

fn seconds(seconds: i64) -> SignedDuration {
    SignedDuration::from_secs(seconds)
}

/// A server whose clock shows this much more than the start of the minute.
fn after(since: SignedDuration) -> impl Fn(&mut ServerConfig) {
    move |config| {
        config.clock = Clock::starting_at(minute() + since);
        config.rollup_interval = Duration::from_millis(50);
    }
}

/// What the house uses in this second of the minute: 300 W, and for 40 seconds a kettle.
fn with_kettle(second: i64) -> Values {
    let kettle = if (10..50).contains(&second) { 1200 } else { 0 };
    Values {
        house_power: 300 + kettle,
        grid_power: -300 - kettle,
        pv_power: 0,
        battery_power: 0,
        ..Values::default()
    }
}

/// The readings of these seconds after the start of the minute, by a clock that is this much ahead.
fn readings(range: Range<i64>, ahead: SignedDuration) -> Vec<Sample> {
    let sample = |second| {
        let ts = minute() + seconds(second) + ahead + SignedDuration::from_millis(3);
        with_kettle(second).at(ts)
    };
    range.map(sample).collect()
}

const IN_TIME: SignedDuration = SignedDuration::ZERO;

/// Number of readings, and average, minimum and maximum of the house.
type Row = (Option<i32>, Option<i32>, Option<i32>, Option<i32>);

const NOTHING: Row = (None, None, None, None);

async fn row(pool: &PgPool, site: SiteId, ts: Timestamp) -> Row {
    sqlx::query_as(
        "SELECT power_readings, house_power_avg, house_power_min, house_power_max
         FROM samples_1m WHERE site_id = $1 AND ts = $2",
    )
    .bind(site.0)
    .bind(ts.to_sqlx())
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Waits until the minute has its average.
async fn averaged(pool: &PgPool, site: SiteId) -> Row {
    let wait = async {
        loop {
            let row = row(pool, site, minute()).await;
            if row != NOTHING {
                return row;
            }
            sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(PATIENCE, wait).await.expect("an average")
}

const WHOLE: Row = (Some(60), Some(1100), Some(300), Some(1500));

#[tokio::test]
async fn a_short_load_is_in_the_average_and_the_maximum() {
    let configure = |config: &mut ServerConfig| {
        after(seconds(65))(config);
        config.rollup_interval = Duration::from_secs(1);
    };
    with_server(configure, async |server| {
        let home = server.site().await;
        let mut client = connect(server, &home.token, seconds(65)).await;
        client.store(vec![with_kettle(0).at(minute())]).await;
        let peak = async || {
            let peak =
                sqlx::query_scalar("SELECT house_power_max FROM rollup_1h WHERE site_id = $1");
            let peak: Option<i32> = peak
                .bind(home.site.0)
                .fetch_optional(&server.pool)
                .await
                .unwrap();
            peak
        };
        timeout(PATIENCE, async {
            while peak().await != Some(300) {
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the rollups without it");

        client.send(&live_report(readings(0..60, IN_TIME))).await;
        assert_eq!(averaged(&server.pool, home.site).await, WHOLE);
        // The signs are those of the readings.
        let others: (i32, i32, i32, i32, i32, i32) = sqlx::query_as(
            "SELECT grid_power_avg, grid_power_min, grid_power_max,
                    battery_power_max, pv_power_max, house_power_w
             FROM samples_1m WHERE site_id = $1",
        )
        .bind(home.site.0)
        .fetch_one(&server.pool)
        .await
        .unwrap();
        assert_eq!(others, (-1100, -1500, -300, 0, 0, 300));
        for table in ["samples_1m", "samples_raw"] {
            assert_eq!(count(&server.pool, table, home.site).await, 1, "{table}");
        }
        // The rollups follow in the same run of the job, and not only in the next one.
        sleep(SHORT).await;
        let quarter: (f64, i32, i32) = sqlx::query_as(
            "SELECT house_power_avg, house_power_min, house_power_max FROM rollup_15m
             WHERE site_id = $1",
        )
        .bind(home.site.0)
        .fetch_one(&server.pool)
        .await
        .unwrap();
        assert_eq!(quarter, (1100.0, 300, 1500));
        assert_eq!(peak().await, Some(1500));
    })
    .await;
}

async fn connect(
    server: &crate::common::TestServer,
    token: &nichikon_server::Token,
    since: SignedDuration,
) -> Client {
    let mut client = server.connect(token).await;
    client.introduce(&hello_at(minute() + since, Some(1))).await;
    client
}

/// The collector stores a reading only when everything else has been read, and it can be sent again
/// after the connection was lost.
#[tokio::test]
async fn the_stored_reading_may_come_after_the_average() {
    with_server(after(seconds(65)), async |server| {
        let home = server.site().await;
        let mut client = connect(server, &home.token, seconds(65)).await;
        client.send(&live_report(readings(0..60, IN_TIME))).await;
        client.store(vec![]).await;
        sleep(SHORT).await;
        client.store(vec![with_kettle(0).at(minute())]).await;
        assert_eq!(averaged(&server.pool, home.site).await, WHOLE);

        // The same report once more changes nothing.
        client.store(vec![with_kettle(0).at(minute())]).await;
        assert_eq!(row(&server.pool, home.site, minute()).await, WHOLE);
    })
    .await;
}

#[tokio::test]
async fn a_minute_is_not_averaged_before_it_is_over() {
    with_server(after(seconds(58)), async |server| {
        let home = server.site().await;
        let mut client = connect(server, &home.token, seconds(58)).await;
        client.store(vec![with_kettle(0).at(minute())]).await;
        client.send(&live_report(readings(0..50, IN_TIME))).await;
        sleep(SHORT).await;
        assert_eq!(row(&server.pool, home.site, minute()).await, NOTHING);
    })
    .await;
}

/// Half a minute has to be known. What was measured while the collector was offline comes as one
/// reading a minute.
#[tokio::test]
async fn with_too_few_readings_there_is_no_average() {
    with_server(after(seconds(65)), async |server| {
        let home = server.site().await;
        let mut client = connect(server, &home.token, seconds(65)).await;
        let stored = [-2, -1, 0].map(|at| with_kettle(0).at(minute() + minutes(at)));
        client.store(stored.to_vec()).await;
        client.send(&live_report(readings(0..25, IN_TIME))).await;
        client.store(vec![]).await;
        sleep(SHORT).await;
        for before in 0..3 {
            let row = row(&server.pool, home.site, minute() - minutes(before)).await;
            assert_eq!(row, NOTHING);
        }
        // One more is enough, although it is late.
        client.send(&live_report(readings(25..26, IN_TIME))).await;
        let expected = (Some(26), Some(1038), Some(300), Some(1500));
        assert_eq!(averaged(&server.pool, home.site).await, expected);
    })
    .await;
}

/// The device is read as often as the server has been told, and then a reading speaks for longer.
#[tokio::test]
async fn with_a_longer_interval_few_readings_are_enough() {
    let configure = |config: &mut ServerConfig| {
        after(seconds(65))(config);
        config.live.interval = Duration::from_secs(20);
    };
    with_server(configure, async |server| {
        let home = server.site().await;
        let mut client = connect(server, &home.token, seconds(65)).await;
        client.store(vec![with_kettle(0).at(minute())]).await;
        for second in [0, 20, 40] {
            let readings = readings(second..second + 1, IN_TIME);
            client.send(&live_report(readings)).await;
        }
        let expected = (Some(3), Some(1100), Some(300), Some(1500));
        assert_eq!(averaged(&server.pool, home.site).await, expected);
    })
    .await;
}

/// And not again and again for as long as it is in memory.
#[tokio::test]
async fn a_minute_is_stored_once() {
    with_server(after(seconds(65)), async |server| {
        let home = server.site().await;
        let mut client = connect(server, &home.token, seconds(65)).await;
        client.store(vec![with_kettle(0).at(minute())]).await;
        client.send(&live_report(readings(0..60, IN_TIME))).await;
        assert_eq!(averaged(&server.pool, home.site).await, WHOLE);
        sleep(Duration::from_millis(100)).await;
        sqlx::query(
            "UPDATE samples_1m SET power_readings = NULL, house_power_avg = NULL,
                 house_power_min = NULL, house_power_max = NULL",
        )
        .execute(&server.pool)
        .await
        .unwrap();
        sleep(SHORT).await;
        assert_eq!(row(&server.pool, home.site, minute()).await, NOTHING);
    })
    .await;
}

/// The clock of the server decides on the minute, as it does on which reading is the newest.
#[tokio::test]
async fn two_collectors_with_different_clocks_measure_the_same_minute() {
    with_server(after(seconds(65)), async |server| {
        let home = server.site().await;
        let (_, second) =
            nichikon_server::accounts::create_collector(&server.pool, home.site, "second")
                .await
                .unwrap();
        for (token, ahead) in [(&home.token, seconds(-25)), (&second, seconds(40))] {
            let mut client = connect(server, token, seconds(65) + ahead).await;
            client.send(&live_report(readings(0..60, ahead))).await;
            client.store(vec![with_kettle(0).at(minute())]).await;
            timeout(PATIENCE, async {
                let expected = if ahead.is_negative() { 60 } else { 120 };
                while row(&server.pool, home.site, minute()).await.0 != Some(expected) {
                    sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("the readings of both");
        }
        let expected = (Some(120), Some(1100), Some(300), Some(1500));
        assert_eq!(row(&server.pool, home.site, minute()).await, expected);
    })
    .await;
}

/// Of both parts of a minute in which the server was restarted, the longer one counts if it is half a
/// minute or more.
#[tokio::test]
async fn a_restart_within_a_minute_leaves_the_longer_part() {
    let part = |readings: i32, avg: i32| (Some(readings), Some(avg), Some(300), Some(1500));
    for (stopped_at, resumed_at, after_stop, expected) in [
        // 25 of 35 seconds with the kettle, then 13 of 23.
        (35, 37, part(35, 1157), part(35, 1157)),
        // Too short, and then long enough.
        (20, 22, NOTHING, part(38, 1184)),
        // Both are too short.
        (24, 36, NOTHING, NOTHING),
    ] {
        with_database_url(async |url| {
            let mut home = None;
            run_server(url.clone(), after(seconds(stopped_at)), async |server| {
                let home = home.insert(server.site().await);
                let mut client = connect(server, &home.token, seconds(stopped_at)).await;
                client.store(vec![with_kettle(0).at(minute())]).await;
                let readings = readings(0..stopped_at, IN_TIME);
                client.send(&live_report(readings)).await;
                client.store(vec![]).await;
            })
            .await;
            let home = home.unwrap();
            run_server(url, after(seconds(65)), async |server| {
                assert_eq!(row(&server.pool, home.site, minute()).await, after_stop);
                let mut client = connect(server, &home.token, seconds(65)).await;
                let readings = readings(resumed_at..60, IN_TIME);
                client.send(&live_report(readings)).await;
                client.store(vec![]).await;
                sleep(SHORT).await;
                assert_eq!(row(&server.pool, home.site, minute()).await, expected);
            })
            .await;
        })
        .await;
    }
}

/// The readings are kept in memory until the database works again.
#[tokio::test]
async fn an_average_is_not_lost_if_the_database_fails_for_a_moment() {
    with_server(
        |config| {
            after(seconds(65))(config);
            config.limits.step_timeout = Duration::from_millis(300);
        },
        async |server| {
            let home = server.site().await;
            let mut client = connect(server, &home.token, seconds(65)).await;
            client.store(vec![with_kettle(0).at(minute())]).await;
            let mut outside = server.outside().await;
            sqlx::raw_sql("BEGIN; LOCK TABLE samples_1m")
                .execute(&mut outside)
                .await
                .unwrap();
            client.send(&live_report(readings(0..60, IN_TIME))).await;
            // PostgreSQL gives up on it a few times.
            sleep(Duration::from_millis(700)).await;
            sqlx::raw_sql("ROLLBACK")
                .execute(&mut outside)
                .await
                .unwrap();
            assert_eq!(averaged(&server.pool, home.site).await, WHOLE);
        },
    )
    .await;
}

/// Its readings are neither shown nor counted.
#[tokio::test]
async fn an_unknown_device_is_not_counted() {
    with_server(after(seconds(65)), async |server| {
        let home = server.site().await;
        let mut client = server.connect(&home.token).await;
        client.send(&hello_at(minute() + seconds(65), None)).await;
        client.send(&live_report(readings(0..60, IN_TIME))).await;
        let mut client = connect(server, &home.token, seconds(65)).await;
        client.store(vec![with_kettle(0).at(minute())]).await;
        sleep(SHORT).await;
        assert_eq!(row(&server.pool, home.site, minute()).await, NOTHING);
    })
    .await;
}

/// The stored reading has left a mark already. Unless that is locked until the powers can be seen, a
/// rollup in between would take it away and calculate without them.
#[tokio::test]
async fn a_mark_that_is_there_already_is_locked() {
    with_database(async |pool| {
        let storage = Storage::new(pool, "Asia/Tokyo").await;
        storage.store(&[with_kettle(0).at(minute())]).await;
        // Conflicts with a lock on the mark, and with nothing else.
        let mut other = storage.pool.begin().await.unwrap();
        sqlx::query("SELECT FROM rollup_dirty FOR SHARE")
            .execute(&mut *other)
            .await
            .unwrap();
        let add = storage.add_powers(minute(), [None, None, None, Some([1100, 300, 1500])]);
        tokio::pin!(add);
        assert!(timeout(SHORT, &mut add).await.is_err());
        other.commit().await.unwrap();
        add.await;
        assert_eq!(storage.roll_up().await, 3, "a quarter, an hour and a day");
    })
    .await;
}

/// The clock of the collector has been set forward by half a minute since it has connected. Its
/// readings do not cover time that is still to come.
#[tokio::test]
async fn readings_from_the_future_count_as_those_of_now() {
    with_database_url(async |url| {
        let mut home = None;
        run_server(url.clone(), after(seconds(20)), async |server| {
            let home = home.insert(server.site().await);
            let mut client = connect(server, &home.token, seconds(20)).await;
            client.store(vec![with_kettle(0).at(minute())]).await;
            client.send(&live_report(readings(10..50, IN_TIME))).await;
            client.store(vec![]).await;
        })
        .await;
        // Otherwise, 40 seconds would be enough, and written when the server stops.
        let home = home.unwrap();
        run_server(url, after(seconds(20)), async |server| {
            assert_eq!(row(&server.pool, home.site, minute()).await, NOTHING);
        })
        .await;
    })
    .await;
}
