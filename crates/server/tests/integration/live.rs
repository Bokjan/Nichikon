use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use nichikon_protocol::{LIVE_INTERVAL, LIVE_TTL, Live};
use nichikon_server::hub::Readings;
use tokio::time::{Instant, sleep, timeout};

use crate::common::{
    PATIENCE, Values, count, hello_at, live_report, minutes, recent_minute, with_server,
};

const RENEWAL: Duration = Duration::from_millis(400);

fn start() -> Live {
    Live::Start {
        interval_secs: LIVE_INTERVAL.as_secs() as u32,
        ttl_secs: LIVE_TTL.as_secs() as u32,
    }
}

async fn next_ts(readings: &mut Readings) -> Timestamp {
    timeout(PATIENCE, readings.next())
        .await
        .expect("a reading")
        .reading
        .ts
}

#[tokio::test]
async fn live_mode_is_kept_on_for_every_collector() {
    with_server(
        |config| config.live.renewal = RENEWAL,
        async |server| {
            let site = server.site().await;
            // Nobody is watching.
            let mut client = server.connect_device(&site.token, 1).await;
            assert_eq!(client.receive_live(RENEWAL / 2).await, Some(start()));
            let started = Instant::now();
            for _ in 0..3 {
                assert_eq!(client.receive_live(PATIENCE).await, Some(start()));
            }
            let elapsed = started.elapsed();
            assert!(elapsed >= RENEWAL * 5 / 2, "{elapsed:?}");
            // Viewers make no difference.
            let readings = server.hub.subscribe(site.site);
            assert_eq!(client.receive_live(PATIENCE).await, Some(start()));
            drop(readings);
            assert_eq!(client.receive_live(PATIENCE).await, Some(start()));
        },
    )
    .await;
}

#[tokio::test]
async fn the_interval_is_a_setting_of_the_server() {
    for (interval, expected) in [(5, Some(5)), (59, Some(59)), (60, None)] {
        with_server(
            |config| {
                config.live.interval = Duration::from_secs(interval);
                config.live.renewal = RENEWAL;
            },
            async |server| {
                let site = server.site().await;
                let mut client = server.connect_device(&site.token, 1).await;
                client.send(&live_report(vec![])).await;
                let expected = expected.map(|interval_secs| Live::Start {
                    interval_secs,
                    ttl_secs: LIVE_TTL.as_secs() as u32,
                });
                for _ in 0..2 {
                    assert_eq!(client.receive_live(RENEWAL * 2).await, expected);
                }
            },
        )
        .await;
    }
}

#[tokio::test]
async fn viewers_get_live_and_fresh_stored_readings() {
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            let other = server.site().await;
            let mut readings = server.hub.subscribe(site.site);
            let mut other_readings = server.hub.subscribe(other.site);
            let mut client = server.connect_device(&site.token, 1).await;

            let values = Values::default();
            let old = recent_minute(-30);
            client
                .store(vec![values.at(old), values.at(old + minutes(1))])
                .await;
            let stored = recent_minute(0);
            client.store(vec![values.at(stored)]).await;
            assert_eq!(next_ts(&mut readings).await, stored);

            let now = Timestamp::now();
            client.send(&live_report(vec![values.at(old)])).await;
            client.send(&live_report(vec![values.at(now)])).await;
            assert_eq!(next_ts(&mut readings).await, now);

            // Sent again, but the viewers have seen it.
            client.store(vec![values.at(stored)]).await;
            assert!(
                timeout(Duration::from_millis(200), readings.next())
                    .await
                    .is_err()
            );
            assert!(
                timeout(Duration::from_millis(50), other_readings.next())
                    .await
                    .is_err()
            );
        },
    )
    .await;
}

/// The collector sends the reading of a full minute at once as a live one, and stores it when it is
/// complete. By then there may be a newer one.
#[tokio::test]
async fn a_reading_that_was_shown_live_is_not_shown_again_when_it_is_stored() {
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            let mut readings = server.hub.subscribe(site.site);
            let mut client = server.connect_device(&site.token, 1).await;
            let values = Values::default();
            for minute in [-1, 0] {
                let minute = recent_minute(minute);
                let shown = minute + SignedDuration::from_millis(1);
                client.send(&live_report(vec![values.at(shown)])).await;
                assert_eq!(next_ts(&mut readings).await, shown);
                client.store(vec![values.at(minute)]).await;
                let next = timeout(Duration::from_millis(100), readings.next()).await;
                assert!(next.is_err());
            }
            assert_eq!(count(&server.pool, "samples_1m", site.site).await, 2);
        },
    )
    .await;
}

#[tokio::test]
async fn a_corrected_clock_shows_at_once() {
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            let mut readings = server.hub.subscribe(site.site);
            for ahead in [55, 0].map(SignedDuration::from_secs) {
                let mut client = server.connect(&site.token).await;
                client
                    .send(&hello_at(Timestamp::now() + ahead, Some(1)))
                    .await;
                let ts = Timestamp::now() + ahead;
                client
                    .send(&live_report(vec![Values::default().at(ts)]))
                    .await;
                assert_eq!(next_ts(&mut readings).await, ts);
            }
        },
    )
    .await;
}

/// Nobody takes the readings here, and the acks have to arrive all the same.
#[tokio::test]
async fn a_slow_viewer_does_not_hold_up_the_collector() {
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            let mut client = server.connect_device(&site.token, 1).await;
            client.store(vec![]).await;
            let _readings = server.hub.subscribe(site.site);
            for _ in 0..50 {
                let sample = Values::default().at(Timestamp::now());
                client.send(&live_report(vec![sample])).await;
            }
            client
                .store(vec![Values::default().at(recent_minute(0))])
                .await;
        },
    )
    .await;
}

#[tokio::test]
async fn stopping_the_server_closes_connections() {
    let mut client = None;
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            let mut connected = server.connect_device(&site.token, 1).await;
            connected.store(vec![]).await;
            client = Some(tokio::spawn(async move { connected.closed().await }));
            sleep(Duration::from_millis(50)).await;
        },
    )
    .await;
    if let Some(client) = client {
        assert_eq!(client.await.unwrap().0, 1001);
    }
}
