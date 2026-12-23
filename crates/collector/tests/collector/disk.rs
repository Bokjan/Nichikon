//! A disk that fails, as SD cards do. Directories in the place of files stand for bad sectors,
//! since reading them fails for every user.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;

use crate::common::{Home, World, check, simulator};
use nichikon_protocol::DeviceState;
use nichikon_simulator::made_up_id;

fn spool_dir(world: &World) -> PathBuf {
    world.dir.path().join("spool")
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
    check(async {
        let own = simulator(b"DEVICE-A-0001").await;
        let other = simulator(b"DEVICE-B-0001").await;
        let home = Arc::new(Home::new(&[&own, &other]).await);
        other.set_online(false);
        let world = World::with(Arc::clone(&own), home);
        let collector = world.start();
        world.clock.wait_until(1, 5).await;
        collector.stop().await;

        // The file cannot be read, and only the device of somebody else is there.
        let file = world.dir.path().join("device.json");
        let content = fs::read(&file).unwrap();
        let allow = |mode| fs::set_permissions(&file, Permissions::from_mode(mode)).unwrap();
        allow(0o000);
        own.set_online(false);
        other.set_online(true);
        world.server.state().down = true;
        let collector = world.start();
        world.clock.wait_until(4, 5).await;
        assert_ne!(world.spool_files(), []);
        allow(0o600);
        assert_eq!(fs::read(&file).unwrap(), content);

        // When it can be read again, it counts, and what the other device said does not.
        own.set_online(true);
        world.clock.wait_until(6, 5).await;
        world.server.start();
        world.clock.wait_until(20, 5).await;
        let status = world.server.state().statuses.last().unwrap().clone();
        assert_eq!(status.state, DeviceState::Found);
        let id = made_up_id(b"DEVICE-A-0001");
        assert_eq!(status.device_id.unwrap().as_bytes(), id.as_bytes());
        assert_eq!(world.server.stored(), {
            world.minutes([1].into_iter().chain(5..=20))
        });
        collector.stop().await;
        vec![own, other]
    })
    .await;
}
