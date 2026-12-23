//! Reads the device on schedule. This goes on whatever the connection to the server does.

use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use nichikon_protocol::Sample;
use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, sleep};

use crate::clock::{Clock, is_plausible};
use crate::device::Device;
use crate::monitor::Monitor;
use crate::schedule::{LiveMode, MAX_DELAY, Purpose, Schedule};
use crate::spool::Stored;
use crate::uplink::Event;

/// Longest sleep before looking at the wall clock again. It may be changed, and timers stand
/// still while the host sleeps.
const NAP: Duration = Duration::from_secs(10);

/// Reads until it is dropped. There is only one place that reads, so readings never overlap.
pub(crate) async fn run<C: Clock, D: Device>(
    clock: &C,
    mut monitor: Monitor<'_, C, D>,
    mut live: watch::Receiver<Option<LiveMode>>,
    events: mpsc::Sender<Event>,
) {
    let mut schedule = Schedule::new(clock.now());
    monitor.reconnect().await;
    loop {
        let mode = *live.borrow_and_update();
        let (purpose, wait) = schedule.next(clock.now(), Instant::now(), mode);
        if !wait.is_zero() {
            tokio::select! {
                () = sleep(wait.min(NAP)) => {}
                Ok(()) = live.changed() => {}
            }
            continue;
        }
        let started = Instant::now();
        match purpose {
            Purpose::Minute(ts) => {
                if let Some(sample) = read_minute(clock, &mut monitor, ts).await {
                    // The receiver only disappears when the program ends.
                    let _ = events.send(Event::Sample(sample)).await;
                }
            }
            Purpose::Live if monitor.is_up() => {
                let ts = clock.now();
                if let Some(raw) = monitor.read(purpose).await {
                    // A live sample that cannot be passed on at once is worthless.
                    let _ = events.try_send(Event::Live(Sample { ts, raw }));
                }
            }
            Purpose::Live => {}
        }
        schedule.done(purpose, started, Instant::now());
    }
}

async fn read_minute<C: Clock, D: Device>(
    clock: &C,
    monitor: &mut Monitor<'_, C, D>,
    ts: Timestamp,
) -> Option<Stored> {
    if !is_plausible(ts) {
        tracing::warn!(time = %ts, "the clock is wrong; not storing anything");
        return None;
    }
    let before = clock.stamp();
    monitor.reconnect().await;
    let delay = clock.now().duration_since(ts);
    if delay > SignedDuration::try_from(MAX_DELAY).unwrap_or_default() {
        tracing::debug!(minute = %ts, "skipping a minute, because the search took too long");
        return None;
    }
    let raw = monitor.read(Purpose::Minute(ts)).await?;
    let stamp = clock.stamp();
    if !stamp.agrees_with(&before) {
        tracing::warn!(minute = %ts, "dropping a sample, because the clock was changed meanwhile");
        return None;
    }
    Some(Stored {
        sample: Sample { ts, raw },
        too_early: false,
        device: monitor.device_id(),
        clock: Some(stamp),
    })
}
