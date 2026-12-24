//! Live mode.

use crate::common::{World, check, values_of};
use jiff::SignedDuration;
use nichikon_protocol::{Live, REQUIRED_PROPERTIES, ServerMessage};
use nichikon_simulator::{BATTERY, PCS, SOLAR};
use std::sync::atomic::Ordering;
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

        // At the full minute there was one reading only. It was shown and stored.
        assert_eq!(world.server.received(), world.minutes(1..=5));
        let minute = world.clock.minute(2);
        let near = live.iter().filter(|(_, sample)| {
            let distance = sample.ts.duration_since(minute).abs();
            distance.as_secs() < 4
        });
        let near: Vec<_> = near.map(|(_, sample)| sample).collect();
        assert_eq!(near.len(), 1);
        // The server shows only what is newer than the last one, so the stored one is not shown.
        assert!(near[0].ts >= minute);
        let stored = world.server.state().stored[&minute].raw.clone();
        for (object, values) in &near[0].raw {
            for (epc, value) in values {
                assert_eq!(stored[object].get(epc), Some(value));
            }
        }
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

/// Keeps live mode on until this many seconds after a full minute, as the server does.
async fn renew_until(world: &World, minute: i64, seconds: i64) {
    let end = world.clock.minute(minute) + SignedDuration::from_secs(seconds);
    while world.clock.truth() < end {
        world.server.send_live(1, 60);
        let left = Duration::try_from(end.duration_since(world.clock.truth())).unwrap();
        sleep(left.min(Duration::from_secs(30))).await;
    }
}

/// As it is all the time.
#[tokio::test(start_paused = true)]
async fn a_reading_every_second_misses_nothing() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(1, 10).await;
        let asked = world.simulator.get_count();
        renew_until(&world, 11, 10).await;
        assert_eq!(world.server.received(), world.minutes(1..=11));
        let gaps = world.server.live_gaps();
        // The one just before a full minute can be left out.
        assert!(gaps.iter().all(|gap| (1.0..2.05).contains(gap)), "{gaps:?}");
        assert!((585..=601).contains(&gaps.len()), "{}", gaps.len());
        // What is not required is still read once a minute only: here in up to 20 requests.
        let asked = world.simulator.get_count() - asked;
        let required = 3 * (gaps.len() as u64 + 1);
        assert!((required..required + 200).contains(&asked), "{asked}");
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_device_that_does_not_answer_is_not_asked_every_second() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(1, 10).await;
        renew_until(&world, 1, 30).await;
        let before = world.server.state().live.len();
        assert!(before >= 20, "{before}");

        world.simulator.set_online(false);
        let asked = world.simulator.get_count();
        renew_until(&world, 1, 59).await;
        // One request for values and one for the identity, each of them twice.
        assert_eq!(world.simulator.get_count() - asked, 4);
        renew_until(&world, 11, 30).await;
        // Twice a minute for its identity, and a few searches.
        let asked = world.simulator.get_count() - asked;
        assert!((20..=40).contains(&asked), "{asked}");
        assert_eq!(world.server.state().live.len(), before);

        // From the next full minute on, there is one every second again.
        world.simulator.set_online(true);
        renew_until(&world, 12, 30).await;
        let readings = world.server.state().live.len() - before;
        assert!((29..=31).contains(&readings), "{readings}");
        assert_eq!(world.server.received(), world.minutes([1, 12]));
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

/// The second attempt gets an answer, or the device at least says that it is there.
#[tokio::test(start_paused = true)]
async fn a_lost_packet_does_not_interrupt_the_readings() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(1, 10).await;
        world.server.send_live(1, 60);
        for lost in [1, 2, 3] {
            sleep(Duration::from_secs(5)).await;
            world.simulator.drop_next(lost);
        }
        sleep(Duration::from_secs(5)).await;
        let gaps = world.server.live_gaps();
        assert!(gaps.len() >= 18, "{}", gaps.len());
        assert!(gaps.iter().all(|gap| *gap < 2.05), "{gaps:?}");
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

/// The longest time between two live reports if this many requests in a row for what is not required
/// get lost, beginning at a full minute. There is time for two of them before the next live reading,
/// and a third one follows a minute later.
async fn longest_gap(lost: usize) -> f64 {
    let mut longest = 0.0;
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(1, 31).await;
        world.server.send_live(2, 60);
        world.clock.wait_until(1, 59).await;
        world.home.lose_once.store(lost, Ordering::Relaxed);
        world.clock.wait_until(2, 0).await;
        sleep(Duration::from_millis(100)).await;
        // The required values are there before the others.
        let newest = world.server.state().live.last().unwrap().1.ts;
        assert!(newest >= world.clock.minute(2));
        world.clock.wait_until(2, 20).await;
        world.server.send_live(2, 60);
        world.clock.wait_until(3, 15).await;
        assert_eq!(world.home.lose_once.load(Ordering::Relaxed), 0);
        assert_eq!(world.server.received(), world.minutes([1, 2, 3]));
        let gaps = world.server.live_gaps();
        assert!(gaps.len() >= 51, "{}", gaps.len());
        longest = gaps.into_iter().fold(0.0, f64::max);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
    longest
}

#[tokio::test(start_paused = true)]
async fn what_is_not_required_does_not_delay_live_readings() {
    for lost in [0, 1, 3] {
        let gap = longest_gap(lost).await;
        assert!((2.0..2.05).contains(&gap), "{lost} lost: {gap}");
    }
}

#[tokio::test(start_paused = true)]
async fn live_mode_can_start_while_a_sample_is_completed() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(1, 5).await;
        *world.home.silent_once.lock().unwrap() = vec![SOLAR, PCS];
        world.clock.wait_until(2, 0).await;
        sleep(Duration::from_millis(300)).await;
        assert_eq!(world.server.received(), world.minutes([1]));
        world.server.send_live(2, 60);
        world.clock.wait_until(2, 10).await;
        // As soon as the device may be read again.
        let first = world.server.state().live[0].1.ts;
        let millis = first.duration_since(world.clock.minute(2)).as_millis();
        assert!((1000..1050).contains(&millis), "{millis}");
        // What was read until then is kept.
        assert_eq!(world.server.received(), world.minutes([1, 2]));
        let counts =
            [BATTERY, SOLAR].map(|eoj| [0, 1].map(|index| values_of(&world, index, eoj).len()));
        assert_eq!(counts[0][0], counts[0][1]);
        assert!(counts[1][1] < counts[1][0]);
        assert_eq!(counts[1][1], number_of_required(SOLAR));
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

fn number_of_required(eoj: nichikon_echonet::Eoj) -> usize {
    let object = nichikon_protocol::ObjectCode::from_bytes(eoj.bytes());
    nichikon_protocol::properties::required_for(object.class()).count()
}
