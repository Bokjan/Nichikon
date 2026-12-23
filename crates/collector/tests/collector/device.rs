//! Finding and reading the device.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use crate::common::{Home, World, check, simulator};
use nichikon_echonet::{Eoj, Epc};
use nichikon_protocol::{
    DeviceState, REQUIRED_PROPERTIES, Status,
    properties::{self, required_for},
};
use nichikon_simulator::{BATTERY, PCS, SOLAR, made_up_id};
use tokio::time::sleep;

fn states(world: &World) -> Vec<DeviceState> {
    let state = world.server.state();
    state.statuses.iter().map(|s| s.state.clone()).collect()
}

fn last_status(world: &World) -> Status {
    world.server.state().statuses.last().unwrap().clone()
}

#[tokio::test(start_paused = true)]
async fn the_first_device_is_found_read_and_remembered() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(3, 1).await;

        assert_eq!(world.server.received(), world.minutes(1..=3));
        let sample = world.server.state().reports[0].2[0].clone();
        let mut expected: Vec<_> = REQUIRED_PROPERTIES.iter().map(|p| (p.0, p.1)).collect();
        let mut actual: Vec<_> = sample
            .raw
            .iter()
            .flat_map(|(object, values)| values.keys().map(|epc| (object.class(), *epc)))
            .collect();
        expected.sort();
        actual.sort();
        assert_eq!(actual, expected);
        // Search, product code, and three requests for each minute.
        assert_eq!(world.simulator.get_count(), 1 + 1 + 3 * 3);

        assert_eq!(states(&world), [DeviceState::Found]);
        let status = last_status(&world);
        let id = made_up_id(b"DEVICE-A-0001");
        assert_eq!(status.device_id.unwrap().as_bytes(), id.as_bytes());
        assert_eq!(status.product_code.as_deref(), Some("ESS-T6XG1"));
        assert!(status.ip.unwrap().is_loopback());
        collector.stop().await;

        // The next run knows the device from the start.
        let collector = world.start();
        world.clock.wait_until(4, 1).await;
        let hello = world.server.state().hellos.last().unwrap().clone();
        assert_eq!(hello.device_id.unwrap().as_bytes(), id.as_bytes());
        assert_eq!(states(&world), [DeviceState::Found, DeviceState::Found]);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_sample_has_the_state_of_the_battery_and_the_restraint() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(1, 5).await;
        world.simulator.set_charge_percent(100);
        world
            .simulator
            .set_operation_mode(3, [1, 1, 0, 5, 59, 6, 0, 0, 50]);
        world.simulator.set_restraint(0x41);
        world.clock.wait_until(2, 1).await;

        let values = |report: usize| {
            let raw = world.server.state().reports[report].2[0].raw.clone();
            [
                (properties::BATTERY, properties::BATTERY_DISCHARGE_CAPACITY),
                (properties::BATTERY, properties::BATTERY_CHARGEABLE),
                (properties::BATTERY, properties::BATTERY_DISCHARGEABLE),
                (properties::BATTERY, properties::BATTERY_MODE),
                (properties::BATTERY, properties::BATTERY_MODE_SCHEDULE),
                (properties::SOLAR, properties::SOLAR_RESTRAINT),
            ]
            .map(|(class, epc)| raw[&class.instance(1)][&epc].to_string())
        };
        let recorded = [
            "000032EA",
            "000025CC",
            "000010CD",
            "02",
            "020100010101020032",
            "44",
        ];
        assert_eq!(values(0), recorded);
        let changed = [
            "000032EA",
            "00000091",
            "00003267",
            "03",
            "010100053B06000032",
            "41",
        ];
        assert_eq!(values(1), changed);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_moved_device_is_found_again() {
    check(async {
        let old = simulator(b"DEVICE-A-0001").await;
        let new = simulator(b"DEVICE-B-0001").await;
        let home = Arc::new(Home::new(&[&old, &new]).await);
        new.set_online(false);
        let world = World::with(Arc::clone(&old), home);
        let collector = world.start();
        world.clock.wait_until(2, 1).await;

        old.set_online(false);
        new.set_unique_id(made_up_id(b"DEVICE-A-0001"));
        new.set_online(true);
        world.clock.wait_until(8, 1).await;
        assert_eq!(states(&world), [DeviceState::Found, DeviceState::IpChanged]);
        // Searching starts after the device has been silent for a while.
        assert_eq!(world.server.received(), world.minutes([1, 2, 6, 7, 8]));
        collector.stop().await;

        // The new address is remembered.
        let asked = old.get_count();
        let collector = world.start();
        world.clock.wait_until(9, 1).await;
        assert_eq!(old.get_count(), asked);
        assert_eq!(states(&world).last(), Some(&DeviceState::Found));
        collector.stop().await;
        vec![old, new]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_different_device_is_reported_but_not_read() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(1, 1).await;
        let own_id = world.simulator.property(Eoj::NODE, Epc::UNIQUE_ID).unwrap();

        // Unlike a moved device, this one stays silent in between, as after a replacement.
        world.simulator.set_online(false);
        world.clock.wait_until(2, 5).await;
        world.simulator.set_unique_id(made_up_id(b"DEVICE-X-0001"));
        world.simulator.set_online(true);
        world.clock.wait_until(30, 1).await;
        assert_eq!(world.server.received(), world.minutes([1]));
        assert_eq!(
            states(&world),
            [DeviceState::Found, DeviceState::OtherDeviceFound]
        );
        let status = last_status(&world);
        let other_id = status.device_id.unwrap();
        assert_ne!(other_id.as_bytes(), own_id);
        assert!(status.detail.unwrap().contains("device.json"));

        // A restart does not change that, removing the file does.
        collector.stop().await;
        let collector = world.start();
        world.clock.wait_until(32, 1).await;
        assert_eq!(world.server.received(), world.minutes([1]));
        collector.stop().await;
        std::fs::remove_file(world.dir.path().join("device.json")).unwrap();
        let collector = world.start();
        world.clock.wait_until(33, 1).await;
        assert_eq!(world.server.received(), world.minutes([1, 33]));
        assert_eq!(last_status(&world).device_id, Some(other_id));
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn several_devices_are_not_chosen_from() {
    check(async {
        let first = simulator(b"DEVICE-A-0001").await;
        let second = simulator(b"DEVICE-B-0001").await;
        let both = Arc::new(Home::new(&[&first, &second]).await);
        let mut world = World::with(Arc::clone(&first), both);
        let collector = world.start();
        world.clock.wait_until(2, 30).await;
        assert_eq!(world.server.received(), []);
        assert_eq!(states(&world), [DeviceState::NotFound]);
        assert!(last_status(&world).detail.unwrap().contains("DEVICE_IP"));
        assert!(!world.dir.path().join("device.json").exists());
        collector.stop().await;

        // DEVICE_IP limits the search to one address.
        world.home = Arc::new(Home::new(&[&second]).await);
        let collector = world.start();
        world.clock.wait_until(3, 1).await;
        assert_eq!(world.server.received(), world.minutes([3]));
        let id = last_status(&world).device_id.unwrap();
        assert_eq!(id.as_bytes(), made_up_id(b"DEVICE-B-0001").as_bytes());
        collector.stop().await;
        vec![first, second]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_device_that_is_off_is_not_searched_constantly() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(1, 1).await;
        world.simulator.set_online(false);
        let asked = world.simulator.get_count();
        world.clock.wait_until(61, 30).await;

        // The first search is at 3 minutes, the next ones 1, 2, 4, 8, 16 and 32 minutes later.
        let searches = world.home.searches.load(Ordering::Relaxed) - 1;
        assert!((4..=6).contains(&searches), "{searches}");
        // Two attempts to ask for its identity each minute.
        let asked = world.simulator.get_count() - asked;
        assert!(asked < 60 * 2 + 20, "{asked}");
        assert_eq!(states(&world), [DeviceState::Found, DeviceState::NotFound]);

        // It is noticed within a minute, without waiting for the next search.
        world.simulator.set_online(true);
        world.clock.wait_until(63, 1).await;
        assert_eq!(world.server.received(), world.minutes([1, 62, 63]));
        assert_eq!(
            states(&world),
            [
                DeviceState::Found,
                DeviceState::NotFound,
                DeviceState::Found
            ]
        );
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_short_silence_is_not_reported() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(1, 1).await;
        world.simulator.set_online(false);
        world.clock.wait_until(2, 1).await;
        world.simulator.set_online(true);
        world.clock.wait_until(4, 1).await;
        assert_eq!(world.server.received(), world.minutes([1, 3, 4]));
        assert_eq!(states(&world), [DeviceState::Found]);
        assert_eq!(world.home.searches.load(Ordering::Relaxed), 1);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn refused_properties_are_left_out() {
    check(async {
        let world = World::new().await;
        world.simulator.refuse_property(SOLAR, Epc(0xE1));
        for epc in required_for(properties::BATTERY) {
            world.simulator.refuse_property(BATTERY, Epc(epc.get()));
        }
        let collector = world.start();
        world.clock.wait_until(5, 1).await;
        let values = |index: usize| {
            let state = world.server.state();
            let raw = &state.reports[index].2[0].raw;
            raw.values().map(|values| values.len()).collect::<Vec<_>>()
        };
        let given = vec![
            required_for(properties::SOLAR).count() - 1,
            required_for(properties::PCS).count(),
        ];
        assert_eq!((values(0), values(4)), (given.clone(), given));
        // Once everything is known, there are extra requests only now and then.
        let asked = world.simulator.get_count();
        world.clock.wait_until(15, 1).await;
        assert!(world.simulator.get_count() - asked <= 3 * 10 + 6);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn lost_packets_do_not_lose_the_sample() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(1, 1).await;
        // Both attempts of the first request.
        world.simulator.drop_next(2);
        world.clock.wait_until(2, 1).await;
        let raw = world.server.state().reports[1].2[0].raw.clone();
        let count: usize = raw.values().map(|values| values.len()).sum();
        assert_eq!(count, REQUIRED_PROPERTIES.len());
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

/// Number of values in each stored sample.
fn sizes(world: &World) -> Vec<usize> {
    let state = world.server.state();
    let samples = state.reports.iter().flat_map(|(_, _, samples)| samples);
    samples
        .map(|sample| sample.raw.values().map(|values| values.len()).sum())
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_minute_without_values_costs_only_that_minute() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(2, 5).await;
        // As while the device restarts: it answers, but has no values yet.
        let restarting: Vec<_> = [(SOLAR, properties::SOLAR), (PCS, properties::PCS)]
            .into_iter()
            .flat_map(|(eoj, class)| required_for(class).map(move |epc| (eoj, Epc(epc.get()))))
            .collect();
        for (eoj, epc) in &restarting {
            world.simulator.refuse_property(*eoj, *epc);
        }
        world.clock.wait_until(3, 5).await;
        for (eoj, epc) in &restarting {
            world.simulator.restore_property(*eoj, *epc);
        }
        world.clock.wait_until(6, 5).await;
        let all = REQUIRED_PROPERTIES.len();
        let battery = required_for(properties::BATTERY).count();
        assert_eq!(sizes(&world), [all, all, battery, all, all, all]);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn sustained_packet_loss_costs_few_values_and_does_not_change_the_plan() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.simulator.set_drop_percent(20);
        world.clock.wait_until(300, 5).await;
        // A sample is missing altogether if the device seemed to be gone.
        let all = REQUIRED_PROPERTIES.len();
        let complete = sizes(&world).iter().filter(|size| **size == all).count();
        assert!(complete >= 290, "{complete}");

        // Once the network is good again, three requests are enough.
        world.simulator.set_drop_percent(0);
        world.clock.wait_until(303, 5).await;
        let asked = world.simulator.get_count();
        world.clock.wait_until(313, 5).await;
        assert_eq!(world.simulator.get_count() - asked, 3 * 10);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn slow_readings_skip_minutes() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(1, 1).await;
        // A request takes 75 seconds, so every second minute is over when it is done.
        world.home.delay_ms.store(75_000, Ordering::Relaxed);
        world.clock.wait_until(6, 50).await;
        world.home.delay_ms.store(0, Ordering::Relaxed);
        world.clock.wait_until(10, 1).await;
        let received = world.server.received();
        assert!(received.is_sorted_by(|a, b| a < b), "{received:?}");
        assert!(received.len() < 10, "{received:?}");
        assert_eq!(received.last(), Some(&world.clock.minute(10)));
        sleep(Duration::from_secs(1)).await;
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}
