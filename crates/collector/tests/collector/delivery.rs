//! Getting samples to the server whatever happens on the way.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use crate::common::{Collector, World, check};
use nichikon_collector::spool::{self, Stored};
use nichikon_echonet::Epc;
use nichikon_protocol::{
    DeviceState, HexBytes, MAX_OBJECTS_PER_SAMPLE, MAX_RECONNECT_PAUSE, REQUIRED_PROPERTIES,
    Sample, properties,
};
use nichikon_simulator::SOLAR;
use tokio::time::{Instant, sleep};

fn sorted_without_repetition<T: Ord>(items: &[T]) -> bool {
    items.is_sorted_by(|a, b| a < b)
}

#[tokio::test(start_paused = true)]
async fn nothing_is_written_while_connected() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        for minute in 1..=30 {
            world.clock.wait_until(minute, 5).await;
            assert_eq!(world.spool_files(), []);
        }
        assert_eq!(world.server.received(), world.minutes(1..=30));
        assert_eq!(world.server.state().hellos.len(), 1);
        collector.stop().await;
        assert_eq!(world.spool_files(), []);
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn an_hour_without_server_leaves_no_gap() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(5, 10).await;
        world.server.stop();
        world.clock.wait_until(35, 5).await;
        assert_eq!(world.spooled(), 30);
        world.clock.wait_until(65, 10).await;
        assert_eq!(world.spooled(), 60);
        world.server.start();
        // Until then, the server expects it back and does not alarm anybody.
        sleep(MAX_RECONNECT_PAUSE).await;
        assert_eq!(world.server.state().hellos.len(), 2);
        world.clock.wait_until(75, 5).await;

        // In order, complete and without repetition.
        assert_eq!(world.server.received(), world.minutes(1..=75));
        assert_eq!(world.spool_files(), []);
        // The state of the device is told again after connecting.
        let states = world.server.state().statuses.len();
        assert_eq!(states, 2);
        // The pauses became longer: 45 seconds at most, and half of that at least.
        let dialed = world.server.state().dialed.len();
        assert!((80..170).contains(&dialed), "{dialed}");
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_long_backlog_does_not_delay_current_samples() {
    check(async {
        let world = World::new().await;
        world.server.state().down = true;
        let collector = world.start();
        world.clock.wait_until(400, 30).await;
        world.server.start();
        world.clock.wait_until(407, 5).await;
        assert_eq!(world.server.received(), world.minutes(1..=407));
        let sizes: Vec<_> = {
            let state = world.server.state();
            state.reports.iter().map(|report| report.2.len()).collect()
        };
        assert_eq!(sizes[..3], [120, 120, 120]);

        // If the server is slow, new samples are sent between the parts of the backlog.
        world.server.stop();
        world.clock.wait_until(800, 30).await;
        world.server.state().delay = Duration::from_secs(25);
        world.server.start();
        world.clock.wait_until(815, 58).await;
        assert_eq!(world.server.stored(), world.minutes(1..=815));
        let reports = world.server.state().reports.clone();
        let first = reports
            .iter()
            .position(|r| r.2[0].ts == world.clock.minute(408));
        let sizes: Vec<_> = reports[first.unwrap()..]
            .iter()
            .map(|r| r.2.len())
            .collect();
        let last_part = sizes.iter().rposition(|size| *size > 1).unwrap();
        assert!(sizes[..last_part].contains(&1), "{sizes:?}");
        assert_eq!(world.spool_files(), []);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn samples_without_ack_are_sent_again() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(2, 10).await;
        world.server.state().lose_acks = true;
        world.clock.wait_until(3, 5).await;
        assert_eq!(world.spool_files(), []);
        // The connection breaks before the ack. The sample goes to disk at once.
        world.server.stop();
        sleep(Duration::from_millis(1)).await;
        assert_eq!(world.spooled(), 1);
        world.server.state().lose_acks = false;
        world.server.start();
        world.clock.wait_until(4, 5).await;

        assert_eq!(world.server.received(), world.minutes([1, 2, 3, 3, 4]));
        let reports = world.server.state().reports.clone();
        let numbers: Vec<_> = reports.iter().map(|r| (r.0, r.1)).collect();
        assert_eq!(numbers, [(0, 1), (0, 2), (0, 3), (1, 1), (1, 2)]);
        assert_eq!(world.spool_files(), []);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_dead_connection_is_noticed() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(1, 10).await;
        world.server.state().frozen = true;
        world.clock.wait_until(2, 30).await;
        assert!(world.server.state().dialed.len() > 1);
        assert_eq!(world.spooled(), 1);
        world.server.state().frozen = false;
        world.clock.wait_until(6, 5).await;
        assert_eq!(world.server.stored(), world.minutes(1..=6));

        // A server that answers pings but does not store anything is no better.
        world.server.state().ignore_reports = true;
        world.clock.wait_until(9, 50).await;
        assert!(world.spooled() >= 3, "{}", world.spooled());
        world.server.state().ignore_reports = false;
        world.clock.wait_until(16, 5).await;
        assert_eq!(world.server.stored(), world.minutes(1..=16));
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_torn_spool_file_loses_one_sample_only() {
    check(async {
        let world = World::new().await;
        world.server.state().down = true;
        let collector = world.start();
        world.clock.wait_until(5, 5).await;
        collector.kill().await;
        let (name, text) = world.spool_files().remove(0);
        let path = spool::directory(world.dir.path()).join(name);
        std::fs::write(path, &text[..text.len() - 30]).unwrap();

        let collector = world.start();
        world.clock.wait_until(8, 5).await;
        world.server.start();
        world.clock.wait_until(14, 5).await;
        assert_eq!(
            world.server.received(),
            world.minutes((1..=4).chain(6..=14))
        );
        assert_eq!(world.spool_files(), []);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn samples_older_than_seven_days_are_not_sent() {
    check(async {
        let world = World::new().await;
        world.server.state().down = true;
        let collector = world.start();
        world.clock.wait_until(30, 5).await;
        collector.stop().await;
        assert_eq!(world.spooled(), 30);

        // Minute 15 is exactly seven days old when the server is back.
        const WEEK: i64 = 7 * 24 * 60;
        world.clock.wait_until(WEEK + 15, 5).await;
        world.server.start();
        let collector = world.start();
        world.clock.wait_until(WEEK + 17, 5).await;
        // Some more are left out, because they could become too old on the way.
        let expected = world.minutes((21..=30).chain([WEEK + 16, WEEK + 17]));
        assert_eq!(world.server.received(), expected);
        assert_eq!(world.spool_files(), []);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_refused_report_is_dropped_alone() {
    check(async {
        let world = World::new().await;
        world.server.state().reject = HashSet::from([2]);
        let collector = world.start();
        world.clock.wait_until(4, 5).await;
        assert_eq!(world.server.state().rejects_sent, 1);
        assert_eq!(world.server.received(), world.minutes([1, 3, 4]));
        assert_eq!(world.server.state().hellos.len(), 1);

        // Also from the backlog, and it does not come back on the next connection.
        world.server.stop();
        world.clock.wait_until(8, 5).await;
        world.server.state().reject = HashSet::from([1]);
        world.server.start();
        world.clock.wait_until(14, 5).await;
        world.server.state().reject.clear();
        world.server.cut();
        world.clock.wait_until(16, 5).await;
        assert_eq!(world.server.state().rejects_sent, 2);
        let received = world.server.received();
        assert!(!received.contains(&world.clock.minute(6)));
        assert!(sorted_without_repetition(&received));
        assert_eq!(received.last(), Some(&world.clock.minute(16)));
        assert_eq!(world.spool_files(), []);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn samples_from_a_wrong_clock_are_not_uploaded() {
    check(async {
        let world = World::new().await;
        // Two hours behind, as after a power cut without a battery-backed clock.
        world.clock.set_error(-7200);
        let collector = world.start();
        world.clock.wait_until(20, 20).await;
        assert_eq!(world.server.received(), []);
        let refused = world.server.state().rejects_sent;
        assert!((2..8).contains(&refused), "{refused}");
        assert_eq!(world.spooled(), 20);

        // The collector does not wait for the end of its pause.
        world.clock.set_error(0);
        world.clock.wait_until(21, 5).await;
        assert_eq!(world.server.received(), world.minutes([21]));
        assert_eq!(world.spool_files(), []);
        world.clock.wait_until(23, 5).await;
        assert_eq!(world.server.received(), world.minutes(21..=23));
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_clock_corrected_while_offline_only_costs_the_wrong_samples() {
    check(async {
        let mut world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(3, 5).await;
        // These are known to be right, because the server has accepted the clock before.
        world.server.stop();
        world.clock.wait_until(6, 5).await;
        collector.kill().await;

        // Then the power fails, and the clock is wrong until NTP is reached.
        world.clock = world.clock.rebooted();
        world.clock.set_error(-600);
        let collector = world.start();
        world.clock.wait_until(16, 20).await;
        world.clock.set_error(0);
        world.clock.wait_until(20, 5).await;
        // A restart of the program alone does not put its samples in doubt.
        collector.stop().await;
        let collector = world.start();
        world.clock.wait_until(23, 5).await;
        world.server.start();
        world.clock.wait_until(30, 5).await;
        let expected = world.minutes((1..=6).chain(17..=30));
        assert_eq!(world.server.received(), expected);
        assert_eq!(world.spool_files(), []);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_restart_of_the_computer_while_offline_loses_nothing() {
    check(async {
        let mut world = World::new().await;
        world.server.state().down = true;
        let collector = world.start();
        world.clock.wait_until(300, 5).await;
        collector.kill().await;
        world.clock = world.clock.rebooted();
        let collector = world.start();
        world.clock.wait_until(310, 5).await;
        world.server.start();
        world.clock.wait_until(320, 5).await;
        assert_eq!(world.server.received(), world.minutes(1..=320));
        assert_eq!(world.spool_files(), []);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

/// The price of the test above: nobody can tell any more that the clock was wrong. The samples
/// then lie in the time without power, which is better than losing days of good ones.
#[tokio::test(start_paused = true)]
async fn samples_whose_time_nobody_can_check_are_sent() {
    check(async {
        let mut world = World::new().await;
        world.server.state().down = true;
        // After a power cut, the time is from before it, until NTP is reached.
        world.clock.set_error(-6000);
        let collector = world.start();
        world.clock.wait_until(12, 20).await;
        world.clock.set_error(0);
        world.clock.wait_until(15, 5).await;
        collector.kill().await;

        world.clock = world.clock.rebooted();
        let collector = world.start();
        world.clock.wait_until(17, 5).await;
        world.server.start();
        world.clock.wait_until(25, 5).await;
        let expected = world.minutes((-99..=-88).chain(13..=25));
        assert_eq!(world.server.received(), expected);
        assert_eq!(world.spool_files(), []);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn what_the_server_has_confirmed_is_still_known_after_a_restart() {
    check(async {
        let mut world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(2, 5).await;
        world.server.stop();
        world.clock.wait_until(4, 5).await;
        // Somebody sets the clock.
        world.clock.set_error(-1800);
        world.clock.wait_until(9, 20).await;
        collector.kill().await;

        world.clock = world.clock.rebooted();
        world.clock.set_error(0);
        let collector = world.start();
        world.clock.wait_until(11, 5).await;
        world.server.start();
        world.clock.wait_until(20, 5).await;
        let expected = world.minutes((1..=4).chain(10..=20));
        assert_eq!(world.server.received(), expected);
        assert_eq!(world.spool_files(), []);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

/// The server would have accepted this clock, so nothing may be deleted because of it.
#[tokio::test(start_paused = true)]
async fn a_small_correction_of_the_clock_costs_no_samples() {
    check(async {
        let mut simulators = Vec::new();
        for error in [-50, -8, 7] {
            let world = World::new().await;
            world.server.state().down = true;
            world.clock.set_error(error);
            let collector = world.start();
            world.clock.wait_until(200, 55).await;
            world.clock.set_error(0);
            world.clock.wait_until(203, 5).await;
            world.server.start();
            world.clock.wait_until(215, 5).await;
            let received = world.server.received();
            let expected = world.minutes(2..=215);
            let lost = expected.iter().filter(|ts| !received.contains(ts)).count();
            assert_eq!(lost, 0, "{error}");
            assert_eq!(world.spool_files(), []);
            collector.stop().await;
            simulators.push(world.simulator);
        }
        simulators
    })
    .await;
}

/// They would fall into a gap among older samples, and make the counters jump up and down.
#[tokio::test(start_paused = true)]
async fn samples_older_than_a_confirmed_time_are_known_to_be_wrong() {
    check(async {
        let mut world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(3, 5).await;
        collector.stop().await;
        world.clock.wait_until(10, 30).await;
        let collector = world.start();
        world.clock.wait_until(20, 5).await;
        collector.kill().await;

        // After a power cut, the clock resumes in the gap. The computer restarts once more
        // before the server is reached.
        world.server.state().down = true;
        world.clock = world.clock.rebooted();
        world.clock.wait_until(30, 20).await;
        world.clock.set_error(-26 * 60);
        let collector = world.start();
        world.clock.wait_until(33, 20).await;
        collector.kill().await;
        world.clock = world.clock.rebooted();
        world.clock.set_error(0);
        let collector = world.start();
        world.clock.wait_until(35, 5).await;
        world.server.start();
        world.clock.wait_until(45, 5).await;
        let expected = world.minutes((1..=3).chain(11..=20).chain(34..=45));
        assert_eq!(world.server.received(), expected);
        assert_eq!(world.spool_files(), []);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn that_also_holds_if_the_power_cut_comes_during_an_outage() {
    check(async {
        let mut world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(3, 5).await;
        world.server.stop();
        world.clock.wait_until(7, 5).await;
        collector.stop().await;
        world.clock.wait_until(17, 30).await;
        let collector = world.start();
        world.clock.wait_until(27, 5).await;
        collector.kill().await;

        // The clock resumes in the gap, long after the last contact with the server.
        world.clock = world.clock.rebooted();
        world.clock.wait_until(37, 20).await;
        world.clock.set_error(-26 * 60);
        let collector = world.start();
        world.clock.wait_until(40, 20).await;
        collector.kill().await;
        world.clock = world.clock.rebooted();
        world.clock.set_error(0);
        let collector = world.start();
        world.clock.wait_until(42, 5).await;
        world.server.start();
        world.clock.wait_until(50, 5).await;
        let expected = world.minutes((1..=7).chain(18..=27).chain(41..=50));
        assert_eq!(world.server.received(), expected);
        assert_eq!(world.spool_files(), []);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn samples_from_the_future_are_known_to_be_wrong() {
    check(async {
        let mut world = World::new().await;
        world.server.state().down = true;
        world.clock.set_error(1200);
        let collector = world.start();
        world.clock.wait_until(10, 20).await;
        collector.stop().await;

        world.clock = world.clock.rebooted();
        world.clock.set_error(0);
        world.server.start();
        world.clock.wait_until(13, 30).await;
        let collector = world.start();
        world.clock.wait_until(40, 5).await;
        assert_eq!(world.server.received(), world.minutes(14..=40));
        assert_eq!(world.spool_files(), []);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_report_refused_because_of_the_clocks_is_not_dropped() {
    check(async {
        let world = World::new().await;
        world.server.state().down = true;
        let collector = world.start();
        world.clock.wait_until(5, 5).await;
        // Both a report from the disk and one from memory.
        world.server.state().reject = HashSet::from([1, 2]);
        world.server.state().reject_for_clock = true;
        world.server.start();
        world.clock.wait_until(20, 5).await;
        assert!(world.server.state().rejects_sent > 1);
        assert_eq!(world.server.received(), []);
        assert_eq!(world.spooled(), 20);
        world.server.state().reject.clear();
        world.clock.wait_until(40, 5).await;
        assert_eq!(world.server.received(), world.minutes(1..=40));
        assert_eq!(world.spool_files(), []);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_wrong_clock_of_the_server_loses_nothing() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(2, 5).await;
        // Seen from the collector it makes no difference which clock is wrong. Here it stays the
        // same, so when the server accepts it again, everything was right.
        world.server.state().reject_clock = true;
        world.server.cut();
        world.clock.wait_until(12, 5).await;
        assert_eq!(world.server.received(), world.minutes([1, 2]));
        world.server.state().reject_clock = false;
        world.clock.wait_until(30, 5).await;
        assert_eq!(world.server.received(), world.minutes(1..=30));
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_change_of_the_clock_leads_to_a_new_connection() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(2, 5).await;
        world.clock.set_error(3600);
        world.clock.wait_until(5, 5).await;
        world.clock.set_error(0);
        world.clock.wait_until(20, 5).await;
        let received = world.server.received();
        assert!(sorted_without_repetition(&received), "{received:?}");
        assert!(received.iter().all(|ts| *ts <= world.clock.minute(20)));
        assert_eq!(received.last(), Some(&world.clock.minute(20)));
        assert!(received.len() >= 16, "{received:?}");
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn an_impossible_clock_stops_everything_but_waiting() {
    check(async {
        let world = World::new().await;
        world.clock.set_error(-20 * 365 * 86_400);
        let collector = world.start();
        world.clock.wait_until(10, 5).await;
        assert_eq!(world.simulator.get_count(), 0);
        assert_eq!(world.spool_files(), []);
        world.clock.set_error(0);
        world.clock.wait_until(12, 5).await;
        assert_eq!(world.server.received(), world.minutes([11, 12]));
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_refused_token_is_not_tried_often() {
    check(async {
        let world = World::new().await;
        world.server.state().refuse = Some(401);
        let collector = world.start();
        world.clock.wait_until(240, 5).await;
        let dialed = world.server.state().dialed.clone();
        assert!((4..=12).contains(&dialed.len()), "{}", dialed.len());
        assert!(dialed[1] - dialed[0] >= Duration::from_secs(150));
        assert_eq!(world.spooled(), 240);

        // Nothing is lost if the server accepts the token again.
        world.server.state().refuse = None;
        world.clock.wait_until(305, 5).await;
        assert_eq!(world.server.received(), world.minutes(1..=305));
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn shutdown_keeps_what_is_not_acked() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(1, 5).await;
        world.server.state().ignore_reports = true;
        world.clock.wait_until(2, 5).await;
        assert_eq!(world.spool_files(), []);
        let begin = Instant::now();
        collector.stop().await;
        assert!(begin.elapsed() < Duration::from_secs(5));
        assert_eq!(world.spooled(), 1);

        world.server.state().ignore_reports = false;
        let collector = world.start();
        world.clock.wait_until(3, 5).await;
        assert_eq!(world.server.received(), world.minutes([1, 2, 3]));
        assert_eq!(world.spool_files(), []);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn reading_goes_on_without_device_or_server() {
    check(async {
        let world = World::new().await;
        world.simulator.set_online(false);
        world.server.state().down = true;
        let collector = world.start();
        world.clock.wait_until(10, 5).await;
        world.simulator.set_online(true);
        world.clock.wait_until(40, 5).await;
        world.server.start();
        world.clock.wait_until(50, 5).await;
        let received = world.server.received();
        assert!(sorted_without_repetition(&received));
        assert_eq!(received.last(), Some(&world.clock.minute(50)));
        // Only the last of the states that nobody saw is told.
        let states: Vec<_> = {
            let state = world.server.state();
            state.statuses.iter().map(|s| s.state.clone()).collect()
        };
        assert_eq!(states, [DeviceState::Found]);
        collector.stop().await;
        vec![Arc::clone(&world.simulator)]
    })
    .await;
}

/// Writes the first file of the spool. Its samples are for the minutes from 1 on.
fn write_spool(world: &World, raws: impl IntoIterator<Item = nichikon_protocol::RawValues>) {
    let lines = (1..).zip(raws).map(|(minute, raw)| {
        let ts = world.clock.minute(minute);
        let sample = Sample { ts, raw };
        serde_json::to_string(&Stored {
            sample,
            too_early: false,
            device: None,
            clock: None,
        })
        .unwrap()
            + "\n"
    });
    let dir = spool::directory(world.dir.path());
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("0000000001.jsonl"), lines.collect::<String>()).unwrap();
}

fn raw(bytes: usize) -> nichikon_protocol::RawValues {
    let mut raw = nichikon_protocol::RawValues::new();
    for (class, epc) in REQUIRED_PROPERTIES {
        let value = HexBytes::new(vec![0xFF; bytes]).unwrap();
        raw.entry(class.instance(1))
            .or_default()
            .insert(*epc, value);
    }
    raw
}

#[tokio::test(start_paused = true)]
async fn a_file_that_is_too_large_for_one_report_is_split() {
    // Too many samples, or too many bytes. The first file is sent before anything else.
    for (count, bytes, reports) in [(130, 4, 2), (120, 255, 2), (250, 255, 4)] {
        check(async {
            let world = World::new().await;
            write_spool(&world, vec![raw(bytes); count]);
            world.clock.wait_until(300, 30).await;
            let collector = world.start();
            world.clock.wait_until(301, 5).await;
            let expected = world.minutes((1..=count as i64).chain([301]));
            assert_eq!(world.server.stored(), expected);
            assert_eq!(world.server.state().hellos.len(), 1);
            assert_eq!(world.server.state().reports.len(), reports + 1);
            assert_eq!(world.spool_files(), []);
            collector.stop().await;
            vec![world.simulator]
        })
        .await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_sample_that_fits_nowhere_is_dropped_alone() {
    check(async {
        let world = World::new().await;
        let mut raws = vec![raw(4); 5];
        for number in 1..=MAX_OBJECTS_PER_SAMPLE as u8 {
            let object = properties::BATTERY.instance(number);
            raws[2].insert(object, Default::default());
        }
        write_spool(&world, raws);
        world.clock.wait_until(10, 30).await;
        let collector = world.start();
        world.clock.wait_until(12, 5).await;
        assert_eq!(world.server.stored(), world.minutes([1, 2, 4, 5, 11, 12]));
        assert_eq!(world.server.state().hellos.len(), 1);
        assert_eq!(world.spool_files(), []);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn absurdly_long_values_are_not_taken() {
    check(async {
        let world = World::new().await;
        world.simulator.set_property(SOLAR, Epc(0xE0), [0xFF; 255]);
        let collector = world.start();
        world.clock.wait_until(2, 5).await;
        for (_, _, samples) in &world.server.state().reports {
            let solar = &samples[0].raw[&properties::SOLAR.instance(1)];
            assert!(!solar.contains_key(&properties::SOLAR_POWER));
            let mut others = properties::required_for(properties::SOLAR);
            assert!(others.all(|e| e == properties::SOLAR_POWER || solar.contains_key(&e)));
        }
        assert_eq!(world.server.received(), world.minutes([1, 2]));
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn two_collectors_with_one_token_do_not_fight() {
    check(async {
        let world = World::new().await;
        world.server.state().replace = true;
        let first = world.start();
        let dir = tempfile::tempdir().unwrap();
        let second = Collector::start(dir.path(), &world.clock, &world.home, &world.server);
        world.clock.wait_until(12 * 60, 5).await;
        let dialed = world.server.state().dialed.len();
        assert!((10..40).contains(&dialed), "{dialed}");
        // Nothing is lost, and when one is gone, the other goes on in peace.
        second.stop().await;
        world.clock.wait_until(13 * 60 + 5, 5).await;
        let stored = world.server.stored();
        assert_eq!(stored, world.minutes(1..=13 * 60 + 5));
        let dialed = world.server.state().dialed.len();
        world.clock.wait_until(16 * 60, 5).await;
        assert_eq!(world.server.state().dialed.len(), dialed);
        first.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_collector_that_replaces_its_own_dead_connection_is_back_at_once() {
    check(async {
        let world = World::new().await;
        world.server.state().replace = true;
        let collector = world.start();
        for minute in [2, 4, 6] {
            world.clock.wait_until(minute, 5).await;
            // The network fails for both sides, and only the collector notices it.
            world.server.state().frozen = true;
            world.clock.wait_until(minute + 1, 15).await;
            world.server.state().frozen = false;
        }
        world.clock.wait_until(9, 5).await;
        assert_eq!(world.server.stored(), world.minutes(1..=9));
        assert!(world.server.state().hellos.len() > 1);
        assert_eq!(world.spool_files(), []);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}
