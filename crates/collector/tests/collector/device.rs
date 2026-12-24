//! Finding and reading the device.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use crate::common::{Home, World, check, simulator, values_of};
use nichikon_echonet::{Eoj, Epc, decode_property_map};
use nichikon_protocol::{
    DeviceState, HexBytes, ObjectClass, REQUIRED_PROPERTIES, Sample, SerialNumber, ServerMessage,
    Status, SwitchDevice,
    properties::{self, required_for},
};
use nichikon_simulator::{BATTERY, PCS, SOLAR, made_up_id};
use tokio::time::{Instant, sleep};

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
        // Search, product code with serial number, three property maps, and six requests for each
        // minute.
        assert_eq!(world.simulator.get_count(), 1 + 1 + 3 + 3 * 6);

        assert_eq!(states(&world), [DeviceState::Found]);
        let status = last_status(&world);
        let id = made_up_id(b"DEVICE-A-0001");
        assert_eq!(status.device_id.unwrap().as_bytes(), id.as_bytes());
        assert_eq!(status.product_code.as_deref(), Some("ESS-T6XG1"));
        assert_eq!(status.serial_number.unwrap().expose(), "SIMULATED001");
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

/// Codes of the properties that an object of the simulator announces as readable.
fn announced(world: &World, eoj: Eoj) -> Vec<u8> {
    let map = world.simulator.property(eoj, Epc::GET_MAP).unwrap();
    let epcs = decode_property_map(&map).unwrap();
    epcs.into_iter().map(|epc| epc.0).collect()
}

#[tokio::test(start_paused = true)]
async fn a_sample_has_everything_that_can_be_read_but_what_identifies_the_device() {
    check(async {
        let other = Eoj::new(0x0130, 1);
        let world = World::new().await;
        let own: &[(Epc, &[u8])] = &[
            (Epc(0x80), &[0x30]),
            (Epc(0x83), b"MADE UP"),
            (Epc(0x8D), b"MADE UP"),
            (Epc(0xBB), &[21]),
        ];
        world.simulator.add_object(other, own);
        let collector = world.start();
        world.clock.wait_until(1, 5).await;

        let raw = world.server.state().reports[0].2[0].raw.clone();
        assert_eq!(raw.len(), 4, "the node profile is not included");
        let expected = BTreeMap::from([(0x80, vec![0x30]), (0xBB, vec![21])]);
        assert_eq!(values_of(&world, 0, other), expected);
        for (eoj, count) in [(BATTERY, 47), (SOLAR, 30), (PCS, 17)] {
            let mut expected = announced(&world, eoj);
            for excluded in [0x83, 0x8D, 0x9D, 0x9E, 0x9F] {
                assert!(expected.contains(&excluded), "{eoj} {excluded:02X}");
                expected.retain(|epc| *epc != excluded);
            }
            assert_eq!(expected.len(), count);
            expected.sort();
            let values = values_of(&world, 0, eoj);
            assert!(values.keys().eq(&expected), "{eoj}: {values:02X?}");
            for (epc, value) in values {
                assert_eq!(world.simulator.property(eoj, Epc(epc)), Some(value));
            }
        }
        assert_eq!(values_of(&world, 0, SOLAR)[&0xB0].len(), 100);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn the_property_maps_are_read_again_after_an_outage() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(1, 5).await;
        let new_map = [2, 0x80, 0xE0];
        world.simulator.set_property(SOLAR, Epc::GET_MAP, new_map);
        world.clock.wait_until(2, 5).await;
        world.simulator.set_online(false);
        world.clock.wait_until(3, 5).await;
        world.simulator.set_online(true);
        world.clock.wait_until(4, 5).await;
        assert_eq!(world.server.received(), world.minutes([1, 2, 4]));
        let counts = [0, 1, 2].map(|index| values_of(&world, index, SOLAR).len());
        let required = required_for(properties::SOLAR).count();
        assert_eq!(counts, [30, 30, required + 1]);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn the_serial_number_is_taken_from_the_first_object_that_has_one() {
    // The values of the PCS, the solar object and the battery, and what becomes of them.
    let hyphens: &[u8] = b"------------";
    let cases: [([Option<&[u8]>; 3], _); 6] = [
        (
            [Some(b"MADE-UP-P\0\0 "), Some(b"MADE-UP-S"), Some(hyphens)],
            Some("MADE-UP-P"),
        ),
        (
            [Some(hyphens), Some(b"MADE-UP-S"), Some(b"MADE-UP-B")],
            Some("MADE-UP-S"),
        ),
        ([Some(b" \0"), None, Some(b"MADE-UP-B")], Some("MADE-UP-B")),
        (
            [Some(b"MADE\nUP"), Some(b"MADE UP\xFF"), Some(hyphens)],
            None,
        ),
        ([None, Some(b"\0\0"), Some(hyphens)], None),
        ([None, None, Some(b" MADE UP")], Some("MADE UP")),
    ];
    for (values, expected) in cases {
        check(async {
            let world = World::new().await;
            for (eoj, value) in [PCS, SOLAR, BATTERY].into_iter().zip(values) {
                match value {
                    Some(value) => world.simulator.set_property(eoj, Epc(0x8D), value),
                    None => world.simulator.refuse_property(eoj, Epc(0x8D)),
                }
            }
            let collector = world.start();
            world.clock.wait_until(1, 5).await;
            let status = last_status(&world);
            let number = status.serial_number.as_ref();
            assert_eq!(number.map(SerialNumber::expose), expected);
            assert_eq!(status.product_code.as_deref(), Some("ESS-T6XG1"));
            // It is also in the introduction on the next connection.
            world.server.cut();
            world.clock.wait_until(2, 5).await;
            let hello = world.server.state().hellos.last().unwrap().clone();
            assert_eq!(world.server.state().hellos.len(), 2);
            assert_eq!(hello.serial_number, status.serial_number);
            collector.stop().await;
            vec![world.simulator]
        })
        .await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_lost_packet_does_not_cost_the_serial_number() {
    check(async {
        let world = World::new().await;
        // Only the battery is left to answer at first, and it has no number.
        world.simulator.refuse_property(SOLAR, Epc(0x8D));
        world.home.lose_once.store(1, Ordering::Relaxed);
        let collector = world.start();
        world.clock.wait_until(1, 5).await;
        assert_eq!(world.home.lose_once.load(Ordering::Relaxed), 0);
        let status = last_status(&world);
        assert_eq!(status.serial_number.unwrap().expose(), "SIMULATED001");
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
        // For the owner, who has to tell it from a device of the neighbours.
        assert_eq!(status.product_code.as_deref(), Some("ESS-T6XG1"));
        assert_eq!(status.serial_number.unwrap().expose(), "SIMULATED001");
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

fn id(name: &[u8; 13]) -> HexBytes {
    HexBytes::new(made_up_id(name).as_bytes()).unwrap()
}

fn switch(from: &[u8; 13], to: &[u8; 13]) -> ServerMessage {
    ServerMessage::SwitchDevice(SwitchDevice {
        from: id(from),
        to: Some(id(to)),
    })
}

/// Tells the collector not to use a device.
fn bar(device: &[u8; 13]) -> ServerMessage {
    ServerMessage::SwitchDevice(SwitchDevice {
        from: id(device),
        to: None,
    })
}

/// Number of searches so far.
fn searches(world: &World) -> usize {
    world.home.searches.load(Ordering::Relaxed)
}

#[tokio::test(start_paused = true)]
async fn the_owner_can_have_a_replaced_device_forgotten() {
    check(async {
        let old = simulator(b"DEVICE-A-0001").await;
        let new = simulator(b"DEVICE-B-0001").await;
        let neighbour = simulator(b"DEVICE-C-0001").await;
        for eoj in [PCS, SOLAR] {
            new.set_property(eoj, Epc(0x8D), *b"MADE-UP-0002");
        }
        new.set_online(false);
        neighbour.set_online(false);
        let home = Arc::new(Home::new(&[&old, &neighbour, &new]).await);
        let world = World::with(Arc::clone(&old), home);
        let collector = world.start();
        world.clock.wait_until(1, 1).await;

        old.set_online(false);
        new.set_online(true);
        world.clock.wait_until(20, 30).await;
        let status = last_status(&world);
        assert_eq!(status.state, DeviceState::OtherDeviceFound);
        assert_eq!(status.device_id, Some(id(b"DEVICE-B-0001")));
        // Another one does not take its place while its owner may be looking at it.
        neighbour.set_online(true);
        world.clock.wait_until(60, 30).await;
        let status = last_status(&world);
        assert!(status.detail.unwrap().contains(", "), "both answer");
        assert_eq!(status.device_id, Some(id(b"DEVICE-B-0001")));

        // Without a file to delete, a restart, or a choice between several devices, and also if the old
        // one is on again at that moment. The next search would be up to an hour later.
        old.set_online(true);
        let before = searches(&world);
        world
            .server
            .send(switch(b"DEVICE-A-0001", b"DEVICE-B-0001"));
        world.clock.wait_until(60, 45).await;
        assert_eq!(searches(&world), before + 1);
        let status = last_status(&world);
        assert_eq!(status.state, DeviceState::Found);
        assert_eq!(status.device_id, Some(id(b"DEVICE-B-0001")));
        assert_eq!(status.serial_number.unwrap().expose(), "MADE-UP-0002");
        world.clock.wait_until(62, 1).await;
        assert_eq!(world.server.received(), world.minutes([1, 61, 62]));

        // Late or repeated messages do not take the new one away.
        for (minute, message) in [
            (63, switch(b"DEVICE-A-0001", b"DEVICE-B-0001")),
            (64, switch(b"DEVICE-A-0001", b"DEVICE-C-0001")),
            (65, switch(b"DEVICE-B-0001", b"DEVICE-B-0001")),
        ] {
            world.server.send(message);
            world.clock.wait_until(minute, 1).await;
        }
        assert_eq!(searches(&world), before + 1);
        let expected = world.minutes([1].into_iter().chain(61..=65));
        assert_eq!(world.server.received(), expected);

        // It stays so after a restart, although the old one still answers.
        collector.stop().await;
        let collector = world.start();
        world.clock.wait_until(66, 1).await;
        let hello = world.server.state().hellos.last().unwrap().clone();
        assert_eq!(hello.device_id, Some(id(b"DEVICE-B-0001")));
        assert!(hello.can_switch_device);
        assert_eq!(last_status(&world).device_id, Some(id(b"DEVICE-B-0001")));
        collector.stop().await;
        vec![old, new, neighbour]
    })
    .await;
}

/// The way back from the device of a neighbour, also while that one answers.
#[tokio::test(start_paused = true)]
async fn a_device_that_is_not_that_of_the_site_is_not_used() {
    check(async {
        let own = simulator(b"DEVICE-A-0001").await;
        let foreign = simulator(b"DEVICE-B-0001").await;
        own.set_online(false);
        let home = Arc::new(Home::new(&[&foreign, &own]).await);
        let world = World::with(Arc::clone(&foreign), home);
        let collector = world.start();
        world.clock.wait_until(1, 1).await;
        let other = |name| (DeviceState::OtherDeviceFound, Some(id(name)));
        let last = |world: &World| {
            let status = last_status(world);
            (status.state, status.device_id)
        };
        assert_eq!(
            last(&world),
            (DeviceState::Found, Some(id(b"DEVICE-B-0001")))
        );

        // A message about another device means nothing.
        world.server.send(bar(b"DEVICE-A-0001"));
        world.clock.wait_until(2, 1).await;
        assert_eq!(world.server.received(), world.minutes([1, 2]));

        // There is no other one yet, so this one is reported with all that its owner can tell it by.
        world.server.send(bar(b"DEVICE-B-0001"));
        world.clock.wait_until(2, 30).await;
        assert_eq!(last(&world), other(b"DEVICE-B-0001"));
        let status = last_status(&world);
        assert_eq!(status.serial_number.unwrap().expose(), "SIMULATED001");
        assert!(!status.detail.unwrap().contains("delete"));
        // Saying it again does not start another search.
        let before = searches(&world);
        world.server.send(bar(b"DEVICE-B-0001"));
        world.clock.wait_until(2, 50).await;
        assert_eq!(searches(&world), before);

        // It is not used, although it answers at its last address.
        world.clock.wait_until(5, 1).await;
        assert_eq!(world.server.received(), world.minutes([1, 2]));
        // The own one is noticed beside it.
        own.set_online(true);
        world.clock.wait_until(7, 1).await;
        assert_eq!(last(&world), other(b"DEVICE-A-0001"));

        // Its owner may have been wrong as well.
        world
            .server
            .send(switch(b"DEVICE-B-0001", b"DEVICE-B-0001"));
        world.clock.wait_until(8, 1).await;
        assert_eq!(last(&world).0, DeviceState::Found);
        assert_eq!(world.server.received(), world.minutes([1, 2, 8]));
        world.server.send(bar(b"DEVICE-B-0001"));
        world.clock.wait_until(9, 1).await;
        assert_eq!(last(&world), other(b"DEVICE-A-0001"));

        world
            .server
            .send(switch(b"DEVICE-B-0001", b"DEVICE-A-0001"));
        world.clock.wait_until(10, 1).await;
        assert_eq!(last(&world).1, Some(id(b"DEVICE-A-0001")));
        assert_eq!(world.server.received(), world.minutes([1, 2, 8, 10]));

        // What was said before about the other one does not count any more.
        world
            .server
            .send(switch(b"DEVICE-A-0001", b"DEVICE-B-0001"));
        world.clock.wait_until(11, 1).await;
        assert_eq!(last(&world).1, Some(id(b"DEVICE-B-0001")));
        assert_eq!(world.server.received(), world.minutes([1, 2, 8, 10, 11]));
        collector.stop().await;
        vec![own, foreign]
    })
    .await;
}

/// What the server has said is not kept, so that a restart is always a way out.
#[tokio::test(start_paused = true)]
async fn a_barred_device_is_used_again_after_a_restart() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(1, 1).await;
        world.server.send(bar(b"DEVICE-A-0001"));
        world.clock.wait_until(1, 30).await;
        world.simulator.set_online(false);
        world.clock.wait_until(4, 1).await;
        assert_eq!(last_status(&world).state, DeviceState::NotFound);
        assert_eq!(world.server.received(), world.minutes([1]));
        world.simulator.set_online(true);
        collector.stop().await;

        let collector = world.start();
        world.clock.wait_until(6, 1).await;
        let hello = world.server.state().hellos.last().unwrap().clone();
        assert_eq!(hello.device_id, Some(id(b"DEVICE-A-0001")));
        assert_eq!(last_status(&world).state, DeviceState::Found);
        assert_eq!(world.server.received().last(), Some(&world.minutes([6])[0]));
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

/// Otherwise the old device would come back with the next start.
#[tokio::test(start_paused = true)]
async fn a_switch_that_cannot_be_stored_is_not_made() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(1, 1).await;
        // The file is replaced by way of this one.
        let temporary = world.dir.path().join("device.tmp");
        std::fs::create_dir(&temporary).unwrap();
        world
            .server
            .send(switch(b"DEVICE-A-0001", b"DEVICE-B-0001"));
        world.clock.wait_until(3, 1).await;
        assert_eq!(world.server.received(), world.minutes([1, 2, 3]));

        // The server says it only once.
        std::fs::remove_dir(&temporary).unwrap();
        world.clock.wait_until(4, 1).await;
        assert_eq!(world.server.received(), world.minutes([1, 2, 3]));
        assert_eq!(last_status(&world).state, DeviceState::OtherDeviceFound);
        // And back again.
        world
            .server
            .send(switch(b"DEVICE-B-0001", b"DEVICE-A-0001"));
        world.clock.wait_until(5, 1).await;
        assert_eq!(world.server.received(), world.minutes([1, 2, 3, 5]));
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

/// Otherwise the collector would change to a device that its owner does not want any more.
#[tokio::test(start_paused = true)]
async fn a_newer_message_replaces_a_switch_that_could_not_be_stored() {
    check(async {
        let old = simulator(b"DEVICE-A-0001").await;
        let new = simulator(b"DEVICE-B-0001").await;
        let home = Arc::new(Home::new(&[&old, &new]).await);
        new.set_online(false);
        let world = World::with(Arc::clone(&old), home);
        let collector = world.start();
        world.clock.wait_until(1, 1).await;
        new.set_online(true);
        let temporary = world.dir.path().join("device.tmp");
        std::fs::create_dir(&temporary).unwrap();
        world
            .server
            .send(switch(b"DEVICE-A-0001", b"DEVICE-B-0001"));
        world.clock.wait_until(2, 1).await;
        // Nothing has to be done for this, but it is newer.
        world
            .server
            .send(switch(b"DEVICE-A-0001", b"DEVICE-A-0001"));
        world.clock.wait_until(2, 30).await;
        std::fs::remove_dir(&temporary).unwrap();
        world.clock.wait_until(4, 1).await;
        assert_eq!(world.server.received(), world.minutes([1, 2, 3, 4]));
        assert_eq!(last_status(&world).device_id, Some(id(b"DEVICE-A-0001")));
        collector.stop().await;
        vec![old, new]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_device_that_was_never_found_is_searched_for_every_minute_at_first() {
    check(async {
        let world = World::new().await;
        world.simulator.set_online(false);
        let collector = world.start();
        // At once, and then each minute for a quarter of an hour. This counts from the start, which is
        // five seconds after a full minute.
        world.clock.wait_until(14, 50).await;
        let eager = searches(&world);
        assert!((14..=15).contains(&eager), "{eager}");
        // After that 1, 2, 4, 8 and 16 minutes later, or up to one more.
        world.clock.wait_until(50, 1).await;
        let later = searches(&world) - eager;
        assert!((4..=6).contains(&later), "{later}");
        assert_eq!(states(&world), [DeviceState::NotFound]);

        // After a change of the device, the same begins again. The new one is not there yet.
        collector.stop().await;
        world.simulator.set_online(true);
        let collector = world.start();
        world.clock.wait_until(51, 1).await;
        world.simulator.set_online(false);
        let before = searches(&world);
        world
            .server
            .send(switch(b"DEVICE-A-0001", b"DEVICE-B-0001"));
        world.clock.wait_until(61, 1).await;
        let eager = searches(&world) - before;
        assert!((9..=11).contains(&eager), "{eager}");
        world.simulator.set_unique_id(made_up_id(b"DEVICE-B-0001"));
        world.simulator.set_online(true);
        world.clock.wait_until(63, 1).await;
        let ts = world.minutes([62, 63]);
        assert!(world.server.received().ends_with(&ts));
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
        assert_eq!(states(&world), [DeviceState::SeveralDevicesFound]);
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
            required_values(&state.reports[index].2[0])
        };
        let of_solar = required_for(properties::SOLAR).count() - 1;
        let given = of_solar + required_for(properties::PCS).count();
        assert_eq!((values(0), values(4)), (given, given));
        // Once everything is known, there are extra requests only now and then.
        let asked = world.simulator.get_count();
        world.clock.wait_until(15, 1).await;
        assert!(world.simulator.get_count() - asked <= 6 * 10 + 6);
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
        let count = required_values(&world.server.state().reports[1].2[0]);
        assert_eq!(count, REQUIRED_PROPERTIES.len());
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

/// Number of required values in a sample.
fn required_values(sample: &Sample) -> usize {
    let is_given = |(class, epc): &&(ObjectClass, nichikon_protocol::Epc)| {
        let values = sample.raw.get(&class.instance(1));
        values.is_some_and(|values| values.contains_key(epc))
    };
    REQUIRED_PROPERTIES.iter().filter(is_given).count()
}

/// Number of required values in each stored sample.
fn sizes(world: &World) -> Vec<usize> {
    let state = world.server.state();
    let samples = state.reports.iter().flat_map(|(_, _, samples)| samples);
    samples.map(required_values).collect()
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

        // Once the network is good again, and the pauses for what is not required are over, six
        // requests are enough.
        world.simulator.set_drop_percent(0);
        world.clock.wait_until(362, 5).await;
        let asked = world.simulator.get_count();
        world.clock.wait_until(372, 5).await;
        assert_eq!(world.simulator.get_count() - asked, 6 * 10);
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

#[tokio::test(start_paused = true)]
async fn a_stop_does_not_lose_the_sample_that_is_being_completed() {
    for is_online in [true, false] {
        check(async {
            let world = World::new().await;
            let collector = world.start();
            world.clock.wait_until(1, 5).await;
            let all = values_of(&world, 0, BATTERY).len();
            if !is_online {
                world.server.stop();
            }
            // Only the battery, which is first, gives what is not required.
            *world.home.silent_once.lock().unwrap() = vec![SOLAR, PCS];
            world.clock.wait_until(2, 0).await;
            sleep(Duration::from_millis(300)).await;
            assert_eq!(world.server.received(), world.minutes([1]));
            assert_eq!(world.spooled(), 0);
            let begin = Instant::now();
            collector.stop().await;
            assert!(begin.elapsed() < Duration::from_millis(100));
            // The server may have it, but if it did not say so, it is on the disk as well.
            assert_eq!(world.spooled(), 1);
            *world.home.silent_once.lock().unwrap() = Vec::new();

            if !is_online {
                world.server.start();
            }
            let collector = world.start();
            world.clock.wait_until(3, 5).await;
            assert_eq!(world.server.stored(), world.minutes([1, 2, 3]));
            let sample = world.server.state().stored[&world.clock.minute(2)].clone();
            assert_eq!(required_values(&sample), REQUIRED_PROPERTIES.len());
            assert_eq!(sample.raw[&properties::BATTERY.instance(1)].len(), all);
            let solar = &sample.raw[&properties::SOLAR.instance(1)];
            assert_eq!(solar.len(), required_for(properties::SOLAR).count());
            collector.stop().await;
            vec![world.simulator]
        })
        .await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_missing_number_or_code_is_asked_for_every_hour() {
    for (epc, is_missing) in [
        (0x8D, (|s| s.serial_number.is_none()) as fn(&Status) -> bool),
        (0x8C, |s| s.product_code.is_none()),
    ] {
        check(async {
            let world = World::new().await;
            for eoj in [PCS, SOLAR, BATTERY] {
                world.simulator.refuse_property(eoj, Epc(epc));
            }
            let collector = world.start();
            world.clock.wait_until(0, 30).await;
            assert!(is_missing(&last_status(&world)));
            let asked = world.simulator.get_count();
            world.clock.wait_until(120, 5).await;
            // Beside the maps and the usual ones.
            let further = world.simulator.get_count() - asked - 3 - 120 * 6;
            assert_eq!(states(&world), [DeviceState::Found]);
            for eoj in [PCS, SOLAR, BATTERY] {
                world.simulator.restore_property(eoj, Epc(epc));
            }
            world.clock.wait_until(120, 55).await;
            assert_eq!(states(&world), [DeviceState::Found]);
            world.clock.wait_until(121, 5).await;
            // The server is told, now and on the next connection.
            assert_eq!(states(&world), [DeviceState::Found, DeviceState::Found]);
            let status = last_status(&world);
            assert_eq!(
                status.serial_number.as_ref().unwrap().expose(),
                "SIMULATED001"
            );
            assert_eq!(status.product_code.as_deref(), Some("ESS-T6XG1"));
            // The state is not new.
            assert_eq!(status.ts, world.server.state().statuses[0].ts);
            world.server.cut();
            world.clock.wait_until(122, 5).await;
            let hello = world.server.state().hellos.last().unwrap().clone();
            assert_eq!(hello.serial_number, status.serial_number);
            assert_eq!(hello.product_code, status.product_code);
            // One request for each object after an hour. The product code is also in the property
            // maps, so there are some more for a property without a value.
            let others = if epc == 0x8C { 3 * 5 } else { 0 };
            assert_eq!(further, 3 + others);
            // Then it is not asked for any more.
            let asked = world.simulator.get_count();
            world.clock.wait_until(186, 5).await;
            let further = world.simulator.get_count() - asked - 64 * 6;
            assert!(further <= 2 * others, "{further}");
            collector.stop().await;
            vec![world.simulator]
        })
        .await;
    }
}

#[tokio::test(start_paused = true)]
async fn asking_for_the_number_does_not_cost_the_minute() {
    check(async {
        let world = World::new().await;
        // One that is known is only looked for at the full minute, right before it is read.
        let collector = world.start();
        world.clock.wait_until(1, 1).await;
        collector.stop().await;
        world.simulator.set_online(false);
        let others: Vec<_> = (1..=13).map(|number| Eoj::new(0x0130, number)).collect();
        for eoj in &others {
            world.simulator.add_object(*eoj, &[(Epc(0x80), &[0x30])]);
        }
        *world.home.silent_once.lock().unwrap() = [&others[..], &[BATTERY, SOLAR, PCS]].concat();
        let collector = world.start();
        world.clock.wait_until(3, 55).await;
        world.simulator.set_online(true);
        world.clock.wait_until(6, 30).await;
        let received = world.server.received();
        assert!(
            received.starts_with(&world.minutes([1, 4, 5])),
            "{received:?}"
        );
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}
