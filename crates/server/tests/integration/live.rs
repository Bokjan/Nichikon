use std::time::Duration;

use futures_util::StreamExt as _;
use jiff::{SignedDuration, Timestamp};
use nichikon_protocol::{LIVE_INTERVAL, LIVE_TTL, Live, ServerMessage};
use nichikon_server::{ServerConfig, hub::Readings};
use tokio::time::{Instant, sleep, timeout};

use crate::common::{
    PATIENCE, Values, count, hello_at, live_report, minutes, recent_minute, with_server,
};

const RENEWAL: Duration = Duration::from_millis(400);
const GRACE: Duration = Duration::from_millis(600);

fn short_times(config: &mut ServerConfig) {
    config.live.renewal = RENEWAL;
    config.live.grace = GRACE;
}

fn start() -> ServerMessage {
    ServerMessage::Live(Live::Start {
        interval_secs: LIVE_INTERVAL.as_secs() as u32,
        ttl_secs: LIVE_TTL.as_secs() as u32,
    })
}

async fn next_ts(readings: &mut Readings) -> Timestamp {
    timeout(PATIENCE, readings.next())
        .await
        .expect("a reading")
        .unwrap()
        .ts
}

#[tokio::test]
async fn live_mode_is_started_renewed_and_stopped() {
    with_server(short_times, async |server| {
        let site = server.site().await;
        let mut client = server.connect_device(&site.token, 1).await;
        client.store(vec![]).await;
        assert_eq!(client.receive_within(RENEWAL * 2).await, None);

        let (_readings, guard) = server.hub.subscribe(site.site);
        assert_eq!(client.receive().await, start());
        let started = Instant::now();
        let (_more_readings, second_guard) = server.hub.subscribe(site.site);
        assert_eq!(client.receive().await, start());
        let renewed = started.elapsed();
        assert!(renewed >= RENEWAL / 2, "a second viewer sends nothing");
        drop(guard);
        assert_eq!(client.receive().await, start(), "one viewer is left");

        drop(second_guard);
        let left = Instant::now();
        loop {
            match client.receive().await {
                ServerMessage::Live(Live::Stop) => break,
                other => assert_eq!(other, start()),
            }
        }
        assert!(left.elapsed() >= GRACE);
        assert_eq!(client.receive_within(RENEWAL * 2).await, None);
    })
    .await;
}

#[tokio::test]
async fn a_collector_that_connects_later_starts_at_once() {
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            let (_readings, _guard) = server.hub.subscribe(site.site);
            let mut client = server.connect_device(&site.token, 1).await;
            assert_eq!(client.receive().await, start());
        },
    )
    .await;
}

#[tokio::test]
async fn viewers_get_live_and_fresh_stored_readings() {
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            let other = server.site().await;
            let (mut readings, _guard) = server.hub.subscribe(site.site);
            let (mut other_readings, _other_guard) = server.hub.subscribe(other.site);
            let mut client = server.connect_device(&site.token, 1).await;
            assert_eq!(client.receive().await, start());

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
            let (mut readings, _guard) = server.hub.subscribe(site.site);
            let mut client = server.connect_device(&site.token, 1).await;
            assert_eq!(client.receive().await, start());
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
            let (mut readings, _guard) = server.hub.subscribe(site.site);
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
            let (_readings, _guard) = server.hub.subscribe(site.site);
            assert_eq!(client.receive().await, start());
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
