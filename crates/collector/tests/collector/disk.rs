//! A disk that fails, as SD cards do. Directories in the place of files stand for bad sectors,
//! since reading them fails for every user.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::common::{Home, World, check, simulator};
use nichikon_collector::spool;
use nichikon_echonet::Epc;
use nichikon_protocol::DeviceState;
use nichikon_simulator::{BATTERY, PCS, SOLAR, Simulator, made_up_id};

fn spool_dir(world: &World) -> PathBuf {
    spool::directory(world.dir.path())
}

/// Makes it impossible to use the spool, as if the disk had become read-only.
fn block_spool(world: &World) {
    if spool_dir(world).exists() {
        fs::rename(spool_dir(world), world.dir.path().join("saved")).unwrap();
    }
    fs::write(spool_dir(world), "").unwrap();
}

fn unblock_spool(world: &World) {
    fs::remove_file(spool_dir(world)).unwrap();
    if world.dir.path().join("saved").exists() {
        fs::rename(world.dir.path().join("saved"), spool_dir(world)).unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn an_unusable_disk_does_not_prevent_the_start() {
    check(async {
        let world = World::new().await;
        block_spool(&world);
        fs::create_dir(world.dir.path().join("device.tmp")).unwrap();
        let collector = world.start();
        world.clock.wait_until(3, 5).await;
        assert_eq!(world.server.received(), world.minutes(1..=3));
        // Without a server, the samples stay in memory.
        world.server.stop();
        world.clock.wait_until(13, 5).await;
        world.server.start();
        world.clock.wait_until(20, 5).await;
        assert_eq!(world.server.received(), world.minutes(1..=20));
        assert!(!world.dir.path().join("device.json").exists());

        // The disk is used as soon as it works again.
        unblock_spool(&world);
        fs::remove_dir(world.dir.path().join("device.tmp")).unwrap();
        world.clock.wait_until(21, 5).await;
        assert!(world.dir.path().join("device.json").is_file());
        world.server.stop();
        world.clock.wait_until(24, 5).await;
        assert_eq!(world.spooled(), 3);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_disk_that_fails_for_a_while_loses_nothing() {
    check(async {
        let world = World::new().await;
        let collector = world.start();
        world.clock.wait_until(2, 5).await;
        world.server.stop();
        world.clock.wait_until(5, 5).await;
        assert_eq!(world.spooled(), 3);
        block_spool(&world);
        world.clock.wait_until(8, 5).await;
        unblock_spool(&world);
        world.clock.wait_until(10, 5).await;
        assert_eq!(world.spooled(), 8);
        collector.stop().await;

        world.server.start();
        let collector = world.start();
        world.clock.wait_until(12, 5).await;
        assert_eq!(world.server.stored(), world.minutes(1..=12));
        assert_eq!(world.spool_files(), []);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn samples_found_late_are_delivered_too() {
    check(async {
        let world = World::new().await;
        world.server.state().down = true;
        let collector = world.start();
        world.clock.wait_until(5, 5).await;
        collector.stop().await;
        // The card is only ready some time after the start.
        block_spool(&world);
        world.server.start();
        let collector = world.start();
        world.clock.wait_until(7, 5).await;
        assert_eq!(world.server.received(), world.minutes([6, 7]));
        unblock_spool(&world);
        world.clock.wait_until(9, 5).await;
        assert_eq!(world.server.stored(), world.minutes(1..=9));
        assert_eq!(world.spool_files(), []);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn an_unreadable_file_costs_only_its_own_samples() {
    check(async {
        let world = World::new().await;
        world.server.state().down = true;
        let collector = world.start();
        world.clock.wait_until(250, 5).await;
        collector.stop().await;
        let file = spool_dir(&world).join(&world.spool_files()[1].0);
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();

        world.server.start();
        let collector = world.start();
        world.clock.wait_until(255, 5).await;
        let expected = world.minutes((1..=120).chain(241..=255));
        assert_eq!(world.server.stored(), expected);
        // It is left alone, because it may become readable again.
        assert!(file.is_dir());
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn an_unreadable_identity_is_neither_overwritten_nor_ignored() {
    for restarts in [false, true] {
        check(use_the_wrong_device_for_a_while(restarts)).await;
    }
}

/// The file with the device to use becomes readable again while the collector is running, or
/// between two runs.
async fn use_the_wrong_device_for_a_while(restarts: bool) -> Vec<Arc<Simulator>> {
    let (world, other) = two_devices().await;
    // The file cannot be read, and only the device of somebody else is there.
    let file = device_file(&world);
    let content = fs::read(&file).unwrap();
    forbid_reading(&file);
    for eoj in [PCS, SOLAR] {
        other.set_property(eoj, Epc(0x8D), b"MADE-UP-0002");
    }
    for eoj in [PCS, SOLAR, BATTERY] {
        other.set_property(eoj, Epc(0x8C), b"OTHER");
    }
    world.simulator.set_online(false);
    other.set_online(true);
    let mut collector = world.start();
    world.clock.wait_until(5, 5).await;
    assert_eq!(world.spooled(), 4);
    if restarts {
        // As long as it is not known which device is the right one, only the sample from before is
        // sent.
        collector.stop().await;
        other.set_online(false);
        world.server.start();
        collector = world.start();
        world.clock.wait_until(8, 5).await;
        assert_eq!(world.server.state().hellos.last().unwrap().device_id, None);
        assert_eq!(world.server.stored(), world.minutes([1, 2]));
        assert_eq!(world.spooled(), 3);
        world.server.stop();
        collector.stop().await;
        allow_reading(&file);
        world.simulator.set_online(true);
        collector = world.start();
    } else {
        allow_reading(&file);
        world.simulator.set_online(true);
    }
    assert_eq!(fs::read(&file).unwrap(), content);

    // When it can be read again, it counts, and what the other device said does not.
    world.clock.wait_until(10, 5).await;
    world.server.start();
    world.clock.wait_until(25, 5).await;
    let status = world.server.state().statuses.last().unwrap().clone();
    assert_eq!(status.state, DeviceState::Found);
    let id = made_up_id(b"DEVICE-A-0001");
    assert_eq!(status.device_id.unwrap().as_bytes(), id.as_bytes());
    // Nor does what the other device is called.
    let number = status.serial_number.unwrap();
    assert_eq!(number.expose(), "SIMULATED001");
    assert_eq!(status.product_code.as_deref(), Some("ESS-T6XG1"));
    let first = if restarts { 9 } else { 6 };
    let expected = world.minutes([1, 2].into_iter().chain(first..=25));
    assert_eq!(world.server.stored(), expected);
    assert_eq!(world.spool_files(), []);
    collector.stop().await;
    vec![world.simulator, other]
}

/// The own device, which has delivered minute 1, has minute 2 on the disk and is remembered, and
/// another one that is off.
async fn two_devices() -> (World, Arc<Simulator>) {
    let own = simulator(b"DEVICE-A-0001").await;
    let other = simulator(b"DEVICE-B-0001").await;
    let home = Arc::new(Home::new(&[&own, &other]).await);
    other.set_online(false);
    let world = World::with(own, home);
    let collector = world.start();
    world.clock.wait_until(1, 5).await;
    world.server.stop();
    world.clock.wait_until(2, 5).await;
    collector.stop().await;
    (world, other)
}

fn device_file(world: &World) -> PathBuf {
    world.dir.path().join("device.json")
}

#[cfg(unix)]
fn forbid_reading(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o000)).unwrap();
}

#[cfg(unix)]
fn allow_reading(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
}

/// A directory in its place, since rights are something else there. So it cannot be overwritten either.
#[cfg(windows)]
fn forbid_reading(path: &Path) {
    fs::rename(path, path.with_extension("saved")).unwrap();
    fs::create_dir(path).unwrap();
}

#[cfg(windows)]
fn allow_reading(path: &Path) {
    fs::remove_dir(path).unwrap();
    fs::rename(path.with_extension("saved"), path).unwrap();
}

#[tokio::test(start_paused = true)]
async fn samples_of_the_own_device_outlast_the_use_of_another_one() {
    check(async {
        let (world, other) = two_devices().await;
        let file = device_file(&world);
        // It is read without knowing that it is the right one.
        forbid_reading(&file);
        let collector = world.start();
        world.clock.wait_until(6, 5).await;
        collector.stop().await;
        assert_eq!(world.spooled(), 5);
        world.simulator.set_online(false);
        other.set_online(true);
        world.server.start();
        let collector = world.start();
        world.clock.wait_until(10, 5).await;
        // Samples of both are accepted here, so that this server does not hide a mistake.
        assert!(world.server.stored().contains(&world.clock.minute(10)));
        assert_eq!(world.spooled(), 4);
        collector.stop().await;

        allow_reading(&file);
        world.simulator.set_online(true);
        let collector = world.start();
        world.clock.wait_until(12, 5).await;
        assert_eq!(world.server.stored(), world.minutes(1..=12));
        assert_eq!(world.spool_files(), []);
        collector.stop().await;
        vec![world.simulator, other]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn the_file_counts_even_if_its_device_is_away() {
    check(async {
        let (world, other) = two_devices().await;
        let file = device_file(&world);
        forbid_reading(&file);
        world.simulator.set_online(false);
        other.set_online(true);
        let collector = world.start();
        world.clock.wait_until(5, 5).await;
        allow_reading(&file);
        world.clock.wait_until(7, 5).await;
        world.server.start();
        world.clock.wait_until(20, 5).await;
        let own = made_up_id(b"DEVICE-A-0001");
        let id = world
            .server
            .state()
            .hellos
            .last()
            .unwrap()
            .device_id
            .clone();
        assert_eq!(id.unwrap().as_bytes(), own.as_bytes());
        let status = world.server.state().statuses.last().unwrap().clone();
        assert_eq!(status.state, DeviceState::OtherDeviceFound);
        assert_eq!(world.server.stored(), world.minutes([1, 2]));
        collector.stop().await;
        vec![world.simulator, other]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn samples_of_a_device_that_was_replaced_are_delivered() {
    check(async {
        let (world, other) = two_devices().await;
        // The file names the device all the time, but its new address cannot be written.
        let file = device_file(&world);
        let port = world.simulator.addr().port().to_string();
        let content = fs::read_to_string(&file).unwrap().replace(&port, "9");
        fs::write(&file, &content).unwrap();
        let obstacle = world.dir.path().join("device.tmp");
        fs::create_dir(&obstacle).unwrap();
        let collector = world.start();
        world.clock.wait_until(6, 5).await;
        collector.stop().await;
        assert_eq!(fs::read_to_string(&file).unwrap(), content);

        fs::remove_file(&file).unwrap();
        fs::remove_dir(&obstacle).unwrap();
        world.simulator.set_online(false);
        other.set_online(true);
        world.server.start();
        let collector = world.start();
        world.clock.wait_until(12, 5).await;
        assert_eq!(world.server.stored(), world.minutes(1..=12));
        collector.stop().await;
        vec![world.simulator, other]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_slow_clock_is_recognised_even_if_the_disk_is_late() {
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

        // After a power cut, the clock resumes in the gap, and the disk is not ready yet.
        world.clock = world.clock.rebooted();
        world.clock.wait_until(37, 20).await;
        world.clock.set_error(-26 * 60);
        block_spool(&world);
        let collector = world.start();
        world.clock.wait_until(39, 20).await;
        unblock_spool(&world);
        world.clock.wait_until(42, 20).await;
        collector.kill().await;
        world.clock = world.clock.rebooted();
        world.clock.set_error(0);
        let collector = world.start();
        world.clock.wait_until(44, 5).await;
        world.server.start();
        world.clock.wait_until(50, 5).await;
        let expected = world.minutes((1..=7).chain(18..=27).chain(43..=50));
        assert_eq!(world.server.stored(), expected);
        collector.stop().await;
        vec![world.simulator]
    })
    .await;
}
