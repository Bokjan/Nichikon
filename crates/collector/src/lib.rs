//! Reads a Nichicon energy storage system in the home network and delivers the raw values to the
//! server.
//!
//! Two parts run side by side and are connected by channels:
//!
//! * The **reader** finds the device and reads it: every full minute, and more often in live mode.
//!   It does not know whether there is a connection.
//! * The **uplink** keeps a connection to the server, sends samples, and stores on disk what it
//!   cannot deliver.
//!
//! What lies outside can be replaced for tests: the time of day ([`Clock`]), the home network
//! ([`Device`]) and the way to the server ([`Network`]). Intervals use tokio's clock, which tests
//! can pause.
//!
//! The program can only read from the device, because the ECHONET Lite library has no other
//! operation.

pub mod clock;
pub mod config;
pub mod device;
pub mod link;
mod monitor;
mod plan;
pub mod program;
mod reader;
mod rest;
pub mod schedule;
pub mod service;
pub mod spool;
pub mod state;
mod uplink;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::pin::pin;

use tokio::sync::{mpsc, watch};

use clock::{Clock, Evidence};
use device::Device;
use link::{Network, Server};
use monitor::Monitor;
use spool::Spool;
use state::StateFile;
use uplink::{Commands, DeviceInfo, Event, Uplink};

/// Events that may wait for the uplink. It never blocks for more than half a minute.
const EVENT_QUEUE: usize = 64;

/// There is no data directory, and none can be created.
#[derive(Debug, thiserror::Error)]
#[error("cannot create the data directory {}", dir.display())]
pub struct StartError {
    dir: PathBuf,
    source: io::Error,
}

/// Makes sure that the data directory exists.
///
/// If it does not and cannot be created, the setting is wrong or a volume is missing. Nothing is
/// lost by stopping then, and it is noticed at once. Anything else may be a disk that is failing,
/// and then a collector that runs from memory is better than none.
fn create_data_dir(dir: &Path) -> Result<(), StartError> {
    let Err(source) = fs::create_dir_all(dir) else {
        return Ok(());
    };
    let is_missing = match fs::metadata(dir) {
        Ok(metadata) => !metadata.is_dir(),
        Err(error) => matches!(
            error.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
        ),
    };
    if is_missing {
        let dir = dir.to_owned();
        return Err(StartError { dir, source });
    }
    Ok(())
}

/// Runs the collector until `shutdown` completes. Everything undelivered is then on disk.
pub async fn run<C: Clock, D: Device, N: Network>(
    data_dir: &Path,
    clock: &C,
    device: &D,
    server: &Server<N>,
    shutdown: impl Future<Output = ()>,
) -> Result<(), StartError> {
    create_data_dir(data_dir)?;
    let mut spool = Spool::new(spool::directory(data_dir));
    if let Err(error) = spool.check() {
        tracing::error!(
            %error,
            dir = %data_dir.display(),
            "cannot write to the data directory. Samples that cannot be delivered are only kept \
             in memory, and are lost when this program ends"
        );
    }
    if !spool.is_empty() {
        tracing::info!(samples = spool.len(), "found undelivered samples");
    }
    let file = StateFile::new(data_dir);
    let known = file.load().unwrap_or_else(|error| {
        let consequence = match error.kind() {
            io::ErrorKind::InvalidData => "choosing again as on the first run",
            _ => "using any device for now, if there is only one, and trying again",
        };
        tracing::error!(
            %error,
            file = %file.path().display(),
            "cannot read which device to use; {consequence}"
        );
        None
    });
    let info = known.as_ref().and_then(|device| {
        Some(DeviceInfo {
            id: monitor::device_id(device)?,
            product_code: None,
            serial_number: None,
            is_certain: true,
        })
    });

    let mut shutdown = pin!(shutdown);
    tokio::select! {
        () = &mut shutdown => return Ok(()),
        // Before that, no sample could have a true time, and no certificate would be valid.
        () = clock::wait_until_plausible(clock) => {}
    }

    let (events, received) = mpsc::channel(EVENT_QUEUE);
    let (live, live_mode) = watch::channel(None);
    let (switch, wanted_device) = watch::channel(None);
    let monitor = Monitor::new(clock, device, file, known, events.clone());
    let evidence = Evidence::load(data_dir);
    let commands = Commands { live, switch };
    let uplink = Uplink::new(clock, server, received, commands, spool, evidence, info);
    let reading = async move {
        let mut pending = None;
        tokio::select! {
            () = shutdown => tracing::info!("stopping"),
            () = reader::run(clock, monitor, live_mode, wanted_device, events.clone(), &mut pending) => {}
        }
        if let Some(stored) = pending {
            // The uplink is there until all senders are gone.
            let _ = events.send(Event::Sample(stored)).await;
        }
        // Dropping the reader closes the channel, which stops the uplink.
    };
    tokio::join!(reading, uplink.run());
    Ok(())
}
