//! The live state, all in memory: who is watching which site, which collectors are connected, and
//! whether a site is in live mode.
//!
//! While a site has viewers, its collectors are asked to read more often. [`Hub::subscribe`]
//! counts a viewer until the returned guard is dropped; the connections of the site's collectors
//! see the change and send the commands.

use std::{
    collections::HashMap,
    pin::Pin,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    task::{Context, Poll, ready},
};

use futures_util::Stream;
use jiff::Timestamp;
use tokio::sync::{broadcast, oneshot, watch};
use tokio_stream::wrappers::BroadcastStream;

use crate::{CollectorId, LiveTiming, Reading, SiteId};

/// Readings kept for a viewer that is slow to take them. After that it misses the oldest ones,
/// which costs nothing, because each reading replaces the one before.
const VIEWER_BUFFER: usize = 16;

/// Shared by all connections. Cloning gives another handle to the same state.
#[derive(Debug, Clone)]
pub struct Hub {
    shared: Arc<Shared>,
}

#[derive(Debug)]
struct Shared {
    timing: LiveTiming,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    sites: HashMap<SiteId, SiteState>,
    collectors: HashMap<CollectorId, Connection>,
    last_connection: u64,
}

#[derive(Debug)]
struct SiteState {
    readings: broadcast::Sender<Arc<Reading>>,
    last_ts: Option<Timestamp>,
    viewers: usize,
    /// Grows each time the last viewer leaves, so that a grace period which has been interrupted
    /// by a new viewer can be told from the current one.
    departures: u64,
    live: watch::Sender<bool>,
}

impl Default for SiteState {
    fn default() -> Self {
        Self {
            readings: broadcast::Sender::new(VIEWER_BUFFER),
            last_ts: None,
            viewers: 0,
            departures: 0,
            live: watch::Sender::new(false),
        }
    }
}

#[derive(Debug)]
struct Connection {
    number: u64,
    site: SiteId,
    accepted: bool,
    disconnect: oneshot::Sender<Disconnect>,
}

/// Why the server ends a connection that works.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Disconnect {
    /// The same collector has connected again.
    Replaced,
    /// The token has been revoked.
    Revoked,
}

impl Hub {
    /// Creates a hub without viewers and collectors.
    pub fn new(timing: LiveTiming) -> Self {
        Self {
            shared: Arc::new(Shared {
                timing,
                state: Mutex::default(),
            }),
        }
    }

    /// Starts watching a site, which puts it into live mode.
    ///
    /// The readings are those that arrive from now on; for the present state see
    /// [`db::latest`](crate::db::latest). The viewer counts as gone when the guard is dropped, so
    /// keep it as long as the client is connected. Has to be called in a tokio runtime.
    ///
    /// This does not check permissions; see [`accounts::role`](crate::accounts::role).
    pub fn subscribe(&self, site: SiteId) -> (Readings, ViewerGuard) {
        let mut state = self.state();
        let entry = state.sites.entry(site).or_default();
        entry.viewers += 1;
        entry
            .live
            .send_if_modified(|live| !std::mem::replace(live, true));
        let readings = Readings(BroadcastStream::new(entry.readings.subscribe()));
        let guard = ViewerGuard {
            hub: self.clone(),
            site,
        };
        (readings, guard)
    }

    /// Whether a collector of the site is connected.
    pub fn is_online(&self, site: SiteId) -> bool {
        self.state()
            .collectors
            .values()
            .any(|connection| connection.site == site && connection.accepted)
    }

    /// Number of viewers of the site. Those who have left do not count, even in the grace period.
    pub fn viewers(&self, site: SiteId) -> usize {
        let state = self.state();
        state.sites.get(&site).map_or(0, |entry| entry.viewers)
    }

    pub(crate) fn timing(&self) -> LiveTiming {
        self.shared.timing
    }

    /// Passes a reading to the viewers of a site, unless they have been sent a newer one.
    pub(crate) fn publish(&self, site: SiteId, reading: Reading) {
        let mut state = self.state();
        let entry = state.sites.entry(site).or_default();
        if entry.last_ts.is_none_or(|last| last < reading.ts) {
            entry.last_ts = Some(reading.ts);
            // Fails only if nobody is watching.
            let _ = entry.readings.send(Arc::new(reading));
        }
    }

    /// Registers a connection. An older one of the same collector is told to end.
    pub(crate) fn connect(&self, collector: CollectorId, site: SiteId) -> Session {
        let mut state = self.state();
        state.last_connection += 1;
        let number = state.last_connection;
        let (disconnect, disconnected) = oneshot::channel();
        let live = state.sites.entry(site).or_default().live.subscribe();
        let connection = Connection {
            number,
            site,
            accepted: false,
            disconnect,
        };
        if let Some(old) = state.collectors.insert(collector, connection) {
            let _ = old.disconnect.send(Disconnect::Replaced);
        }
        Session {
            hub: self.clone(),
            collector,
            number,
            disconnected,
            live,
        }
    }

    pub(crate) fn connected_collectors(&self) -> Vec<CollectorId> {
        self.state().collectors.keys().copied().collect()
    }

    /// Ends the connection of a collector whose token has been revoked.
    pub(crate) fn revoke(&self, collector: CollectorId) {
        if let Some(connection) = self.state().collectors.remove(&collector) {
            let _ = connection.disconnect.send(Disconnect::Revoked);
        }
    }

    fn leave(&self, site: SiteId) {
        let departure = {
            let mut state = self.state();
            let entry = state.sites.entry(site).or_default();
            entry.viewers -= 1;
            if entry.viewers > 0 {
                return;
            }
            entry.departures += 1;
            entry.departures
        };
        let hub = self.clone();
        let end = async move {
            tokio::time::sleep(hub.shared.timing.grace).await;
            let mut state = hub.state();
            let entry = state.sites.entry(site).or_default();
            if entry.viewers == 0 && entry.departures == departure {
                entry.live.send_replace(false);
            }
        };
        // Without a runtime the program is ending, and live mode ends with it.
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(end);
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // Nothing that is done under the lock leaves the state half changed.
        self.shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// The readings of one site as they arrive. Ends only when the hub is gone.
#[derive(Debug)]
pub struct Readings(BroadcastStream<Arc<Reading>>);

impl Stream for Readings {
    type Item = Arc<Reading>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        loop {
            match ready!(Pin::new(&mut self.0).poll_next(cx)) {
                Some(Ok(reading)) => return Poll::Ready(Some(reading)),
                // This viewer was too slow and has missed some.
                Some(Err(_)) => {}
                None => return Poll::Ready(None),
            }
        }
    }
}

/// Counts as one viewer until it is dropped.
#[derive(Debug)]
#[must_use = "the viewer leaves when the guard is dropped"]
pub struct ViewerGuard {
    hub: Hub,
    site: SiteId,
}

impl Drop for ViewerGuard {
    fn drop(&mut self) {
        self.hub.leave(self.site);
    }
}

/// The registration of one connection, removed when dropped.
#[derive(Debug)]
pub(crate) struct Session {
    hub: Hub,
    collector: CollectorId,
    number: u64,
    /// Fires when the connection has to end.
    pub disconnected: oneshot::Receiver<Disconnect>,
    /// Whether the site is in live mode.
    pub live: watch::Receiver<bool>,
}

impl Session {
    /// Lets the collector count as online, once its `hello` has been accepted.
    pub fn accept(&self) {
        if let Some(connection) = self.hub.state().collectors.get_mut(&self.collector)
            && connection.number == self.number
        {
            connection.accepted = true;
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let mut state = self.hub.state();
        if let Some(connection) = state.collectors.get(&self.collector)
            && connection.number == self.number
        {
            state.collectors.remove(&self.collector);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use futures_util::StreamExt as _;
    use tokio::time::{sleep, timeout};

    use super::*;

    const A: SiteId = SiteId(1);
    const B: SiteId = SiteId(2);
    const COLLECTOR: CollectorId = CollectorId(1);

    fn hub() -> Hub {
        Hub::new(LiveTiming {
            grace: Duration::from_secs(15),
            ..LiveTiming::default()
        })
    }

    fn reading(second: i64) -> Reading {
        Reading {
            ts: Timestamp::from_second(second).unwrap(),
            metrics: Default::default(),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn live_mode_ends_after_the_grace_period() {
        let hub = hub();
        let session = hub.connect(COLLECTOR, A);
        assert!(!*session.live.borrow());

        let (_, first) = hub.subscribe(A);
        let (_, second) = hub.subscribe(A);
        assert!(*session.live.borrow());
        drop(first);
        sleep(Duration::from_secs(20)).await;
        assert!(*session.live.borrow(), "one viewer is left");

        drop(second);
        sleep(Duration::from_millis(14_900)).await;
        assert!(*session.live.borrow());
        sleep(Duration::from_millis(200)).await;
        assert!(!*session.live.borrow());
    }

    #[tokio::test(start_paused = true)]
    async fn returning_within_the_grace_period_restarts_it() {
        let hub = hub();
        let mut session = hub.connect(COLLECTOR, A);
        drop(hub.subscribe(A));
        session.live.mark_unchanged();

        sleep(Duration::from_secs(10)).await;
        drop(hub.subscribe(A));
        sleep(Duration::from_secs(10)).await;
        assert!(*session.live.borrow(), "the first grace period is void");
        assert!(
            !session.live.has_changed().unwrap(),
            "and causes no command"
        );
        sleep(Duration::from_secs(6)).await;
        assert!(!*session.live.borrow());
    }

    #[tokio::test(start_paused = true)]
    async fn sites_do_not_affect_each_other() {
        let hub = hub();
        let session = hub.connect(COLLECTOR, B);
        let (mut a, _guard) = hub.subscribe(A);
        assert!(!*session.live.borrow());
        hub.publish(B, reading(1));
        assert!(timeout(Duration::from_secs(1), a.next()).await.is_err());
    }

    #[tokio::test]
    async fn a_slow_viewer_misses_the_oldest_readings() {
        let hub = hub();
        let (mut slow, _guard) = hub.subscribe(A);
        for second in 1..=100 {
            hub.publish(A, reading(second));
        }
        let first = slow.next().await.unwrap();
        assert_eq!(first.ts.as_second(), 101 - VIEWER_BUFFER as i64);
    }

    #[tokio::test]
    async fn older_readings_are_not_shown_after_newer_ones() {
        let hub = hub();
        let (mut readings, _guard) = hub.subscribe(A);
        for second in [10, 5, 10, 11] {
            hub.publish(A, reading(second));
        }
        assert_eq!(readings.next().await.unwrap().ts.as_second(), 10);
        assert_eq!(readings.next().await.unwrap().ts.as_second(), 11);
    }

    #[tokio::test]
    async fn a_new_connection_replaces_the_old_one() {
        let hub = hub();
        let mut old = hub.connect(COLLECTOR, A);
        old.accept();
        assert!(hub.is_online(A));
        let mut new = hub.connect(COLLECTOR, A);
        new.accept();
        assert_eq!(old.disconnected.try_recv(), Ok(Disconnect::Replaced));
        drop(old);
        assert!(
            hub.is_online(A),
            "the old one must not unregister the new one"
        );
        hub.revoke(COLLECTOR);
        assert_eq!(new.disconnected.try_recv(), Ok(Disconnect::Revoked));
        assert!(!hub.is_online(A));
        assert!(!hub.is_online(B));
    }
}
