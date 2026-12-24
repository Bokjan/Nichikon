//! Reads the device on schedule. This goes on whatever the connection to the server does.

use std::pin::pin;
use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use nichikon_protocol::{Sample, SwitchDevice};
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
///
/// `pending` is the sample that is being completed. If this is dropped meanwhile, the sample is
/// still there and has everything that was read until then.
pub(crate) async fn run<C: Clock, D: Device>(
    clock: &C,
    mut monitor: Monitor<'_, C, D>,
    mut live: watch::Receiver<Option<LiveMode>>,
    mut switch: watch::Receiver<Option<SwitchDevice>>,
    events: mpsc::Sender<Event>,
    pending: &mut Option<Stored>,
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
                Ok(()) = switch.changed() => {
                    let wanted = switch.borrow_and_update().clone();
                    if let Some(wanted) = wanted {
                        monitor.switch(&wanted).await;
                    }
                }
            }
            if monitor.is_eager() {
                // This may take longer than the time that is left until the next reading, but then
                // there would be nothing to read.
                monitor.reconnect().await;
            }
            continue;
        }
        let started = Instant::now();
        match purpose {
            Purpose::Minute(ts) => {
                let read_at = clock.now();
                *pending = read_minute(clock, &mut monitor, ts).await;
                // The required values are what counts here: the rest gets the time that is left
                // until the next reading, and must not put that off.
                schedule.done(purpose, started, Instant::now());
                let Some(stored) = pending.as_mut() else {
                    continue;
                };
                if live
                    .borrow()
                    .is_some_and(|mode| mode.until > Instant::now())
                {
                    // Whoever is watching should not have to wait for the rest. The time is that of
                    // the reading, so the server knows that the stored sample is not newer.
                    let raw = stored.sample.raw.clone();
                    let _ = events.try_send(Event::Live(Sample { ts: read_at, raw }));
                }
                let rest = monitor.read_rest(started, &mut stored.sample.raw);
                until_next_reading(clock, &mut schedule, &mut live, rest).await;
                // The receiver only disappears when the program ends.
                if let Ok(permit) = events.reserve().await
                    && let Some(stored) = pending.take()
                {
                    permit.send(Event::Sample(stored));
                }
                monitor.report_labels().await;
                continue;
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

/// Runs something until it is done or the next reading is due. That may be earlier than it seems at
/// first, if live mode is switched on meanwhile.
async fn until_next_reading<C: Clock>(
    clock: &C,
    schedule: &mut Schedule,
    live: &mut watch::Receiver<Option<LiveMode>>,
    task: impl Future<Output = ()>,
) {
    let mut task = pin!(task);
    loop {
        let mode = *live.borrow_and_update();
        let (_, left) = schedule.next(clock.now(), Instant::now(), mode);
        if left.is_zero() {
            return;
        }
        tokio::select! {
            () = &mut task => return,
            () = sleep(left) => return,
            Ok(()) = live.changed() => {}
        }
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
