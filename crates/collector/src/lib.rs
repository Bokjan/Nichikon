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
mod reader;
pub mod schedule;
pub mod spool;
pub mod state;
mod uplink;

use std::io;
use std::path::{Path, PathBuf};
use std::pin::pin;

use tokio::sync::{mpsc, watch};

use clock::Clock;
use device::Device;
use link::{Network, Server};
use monitor::Monitor;
use spool::Spool;
use state::StateFile;
use uplink::{DeviceInfo, Uplink};

/// Events that may wait for the uplink. It never blocks for more than half a minute.
const EVENT_QUEUE: usize = 64;

/// The data directory cannot be used.
#[derive(Debug, thiserror::Error)]
#[error("cannot use the data directory {}", dir.display())]
pub struct StartError {
    dir: PathBuf,
    source: io::Error,
}

/// Runs the collector until `shutdown` completes. Everything undelivered is then on disk.
pub async fn run<C: Clock, D: Device, N: Network>(
    data_dir: &Path,
    clock: &C,
    device: &D,
    server: &Server<N>,
    shutdown: impl Future<Output = ()>,
) -> Result<(), StartError> {
    let spool = Spool::open(data_dir.join("spool")).map_err(|source| StartError {
        dir: data_dir.to_owned(),
        source,
    })?;
    if !spool.is_empty() {
        tracing::info!(samples = spool.len(), "found undelivered samples");
    }
    let file = StateFile::new(data_dir);
    let known = file.load().unwrap_or_else(|error| {
        tracing::error!(
            %error,
            file = %file.path().display(),
            "cannot read which device to use; choosing again as on the first run"
        );
        None
    });
    let info = known.as_ref().and_then(|device| {
        Some(DeviceInfo {
            id: monitor::device_id(device)?,
            product_code: None,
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
    let monitor = Monitor::new(clock, device, file, known, events.clone());
    let uplink = Uplink::new(clock, server, received, live, spool, info);
    let reading = async move {
        tokio::select! {
            () = shutdown => tracing::info!("stopping"),
            () = reader::run(clock, monitor, live_mode, events) => {}
        }
        // Dropping the reader closes the channel, which stops the uplink.
    };
    tokio::join!(reading, uplink.run());
    Ok(())
}
