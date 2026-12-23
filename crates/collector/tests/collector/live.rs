//! Live mode.

use crate::common::{World, check};
use nichikon_protocol::{Live, REQUIRED_PROPERTIES, ServerMessage};
use std::time::Duration;
use tokio::time::{Instant, sleep};

#[tokio::test(start_paused = true)]
async fn live_mode_starts_at_once_and_stops() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(1, 10).await;
        let asked = Instant::now();
        world.server.send_live(5, 60);
        world.clock.wait_until(1, 31).await;
        assert!(world.server.state().live[0].0 - asked < Duration::from_millis(100));
        assert_eq!(world.server.live_gaps(), [5.0; 4]);
        world.server.send(ServerMessage::Live(Live::Stop));
        world.clock.wait_until(4, 1).await;
        assert_eq!(world.server.state().live.len(), 5);
        assert_eq!(world.server.received(), world.minutes(1..=4));
        // They have only what the server needs at once.
        let count = |sample: &nichikon_protocol::Sample| -> usize {
            sample.raw.values().map(|values| values.len()).sum()
        };
        for (_, sample) in &world.server.state().live {
            assert_eq!(count(sample), REQUIRED_PROPERTIES.len());
        }
        assert!(count(&world.server.state().reports[0].2[0]) > REQUIRED_PROPERTIES.len());
        // Live samples carry the time of the reading.
        let first = world.server.state().live[0].1.ts;
        let minute = world.clock.minute(1);
        assert_eq!(first.duration_since(minute).as_secs(), 10);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn live_mode_is_renewed_and_expires() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(1, 10).await;
        // The server asks for more than the collector grants.
        world.server.send_live(5, 3600);
        sleep(Duration::from_secs(30)).await;
        world.server.send_live(5, 3600);
        world.clock.wait_until(5, 1).await;
        let live = world.server.state().live.clone();
        let end = live.last().unwrap().1.ts;
        let seconds = end.duration_since(world.clock.minute(1)).as_secs();
        assert!((90..100).contains(&seconds), "{seconds}");

        // At the full minute there was one reading only, and it was stored.
        assert_eq!(world.server.received(), world.minutes(1..=5));
        let close = |ts: jiff::Timestamp| ts.duration_since(world.clock.minute(2)).abs().as_secs();
        assert!(live.iter().all(|(_, sample)| close(sample.ts) >= 4));
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn the_device_is_not_read_faster_than_allowed() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(1, 10).await;
        let asked = world.simulator.get_count();
        // Neither a short interval nor starting over and over again gets around the limit.
        for _ in 0..600 {
            world.server.send(ServerMessage::Live(Live::Stop));
            sleep(Duration::from_millis(20)).await;
            world.server.send_live(0, 60);
            sleep(Duration::from_millis(80)).await;
        }
        let gaps = world.server.live_gaps();
        assert!(gaps.len() > 50);
        assert!(gaps.iter().all(|gap| *gap >= 1.0), "{gaps:?}");
        let readings = (world.simulator.get_count() - asked) / 3;
        assert!((55..=61).contains(&readings), "{readings}");
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn live_mode_ends_with_the_connection() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(1, 10).await;
        world.server.send_live(2, 60);
        world.clock.wait_until(1, 20).await;
        world.server.stop();
        sleep(Duration::from_millis(100)).await;
        let asked = world.simulator.get_count();
        world.clock.wait_until(1, 59).await;
        assert_eq!(world.simulator.get_count(), asked);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}
