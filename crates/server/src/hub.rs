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
    time::Duration,
};

use futures_util::Stream;
use jiff::{SignedDuration, Timestamp};
use tokio::{
    sync::{broadcast, oneshot, watch},
    time::Instant,
};
use tokio_stream::wrappers::BroadcastStream;
use tracing::warn;

use crate::{CollectorId, LiveTiming, Reading, SiteId};

/// Readings kept for a viewer that is slow to take them. After that it misses the oldest ones,
/// which costs nothing, because each reading replaces the one before.
const VIEWER_BUFFER: usize = 16;

/// Connections of one collector that may be replaced within [`REPLACEMENT_PERIOD`] before the log
/// has a warning. A collector that has lost its connection replaces it now and then.
const REPLACEMENT_LIMIT: u32 = 3;

/// Period in which replaced connections are counted, and in which there is one warning at most.
const REPLACEMENT_PERIOD: Duration = Duration::from_secs(60 * 60);

/// Shared by all connections. Cloning gives another handle to the same state.
#[derive(Debug, Clone)]
pub struct Hub {
    shared: Arc<Shared>,
}

#[derive(Debug)]
struct Shared {
    timing: LiveTiming,
    started: Instant,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    sites: HashMap<SiteId, SiteState>,
    collectors: HashMap<CollectorId, Connection>,
    replacements: HashMap<CollectorId, Replacements>,
    last_connection: u64,
}

#[derive(Debug)]
struct SiteState {
    readings: broadcast::Sender<Arc<Reading>>,
    /// When the newest reading so far was taken, as time since the start of the hub.
    last_taken: Option<SignedDuration>,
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
            last_taken: None,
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

/// How often connections of one collector have been replaced lately.
#[derive(Debug, Clone, Copy)]
struct Replacements {
    since: Instant,
    count: u32,
}

/// What the clock of a collector showed at a moment that the server knows by its own steady clock.
///
/// The readings of a connection are put in order by it. Their times alone would not do: clocks may
/// differ by up to a minute, so once a fast clock has been corrected, or beside a second collector
/// with a fast clock, every reading would look older than the last one.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ClockReference {
    shown: Timestamp,
    at: Instant,
}

impl ClockReference {
    /// The clock of the collector shows this now.
    pub fn new(shown: Timestamp) -> Self {
        Self {
            shown,
            at: Instant::now(),
        }
    }

    /// Time since the clocks were compared.
    pub fn age(&self) -> Duration {
        self.at.elapsed()
    }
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
                started: Instant::now(),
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
    ///
    /// `clock` is that of the connection from which the reading comes.
    pub(crate) fn publish(&self, site: SiteId, clock: ClockReference, reading: Reading) {
        let compared = clock.at.duration_since(self.shared.started);
        let taken = SignedDuration::from_micros(compared.as_micros() as i64)
            + reading.ts.duration_since(clock.shown);
        let mut state = self.state();
        let entry = state.sites.entry(site).or_default();
        if entry.last_taken.is_none_or(|last| last < taken) {
            entry.last_taken = Some(taken);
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
            state.count_replacement(collector, site);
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

impl State {
    /// Warns if a collector's connections are replaced again and again. Two collectors with the
    /// same token do that to each other, and then neither of them works properly.
    fn count_replacement(&mut self, collector: CollectorId, site: SiteId) {
        let now = Instant::now();
        let none = Replacements {
            since: now,
            count: 0,
        };
        let entry = self.replacements.entry(collector).or_insert(none);
        if now.duration_since(entry.since) > REPLACEMENT_PERIOD {
            *entry = none;
        }
        entry.count += 1;
        if entry.count == REPLACEMENT_LIMIT {
            warn!(
                site = site.0,
                collector = collector.0,
                "connections of this collector are replaced again and again; is its token used by \
                 two collectors, or is its network unreliable?"
            );
        }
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
    use std::io::Write;

    use futures_util::StreamExt as _;
    use tokio::time::{advance, sleep, timeout};
    use tracing_subscriber::fmt::MakeWriter;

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

    /// A clock that shows this second now.
    fn clock(second: i64) -> ClockReference {
        ClockReference::new(Timestamp::from_second(second).unwrap())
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
        hub.publish(B, clock(1), reading(1));
        assert!(timeout(Duration::from_secs(1), a.next()).await.is_err());
    }

    #[tokio::test]
    async fn a_slow_viewer_misses_the_oldest_readings() {
        let hub = hub();
        let (mut slow, _guard) = hub.subscribe(A);
        let clock = clock(0);
        for second in 1..=100 {
            hub.publish(A, clock, reading(second));
        }
        let first = slow.next().await.unwrap();
        assert_eq!(first.ts.as_second(), 101 - VIEWER_BUFFER as i64);
    }

    #[tokio::test]
    async fn older_readings_are_not_shown_after_newer_ones() {
        let hub = hub();
        let (mut readings, _guard) = hub.subscribe(A);
        let clock = clock(10);
        for second in [10, 5, 10, 11] {
            hub.publish(A, clock, reading(second));
        }
        assert_eq!(readings.next().await.unwrap().ts.as_second(), 10);
        assert_eq!(readings.next().await.unwrap().ts.as_second(), 11);
    }

    #[tokio::test(start_paused = true)]
    async fn a_wrong_clock_hides_nothing() {
        let hub = hub();
        let (mut readings, _guard) = hub.subscribe(A);
        let mut shown = async || {
            let next = timeout(Duration::from_millis(1), readings.next()).await;
            next.ok().map(|reading| reading.unwrap().ts.as_second())
        };
        let fast = clock(1055);
        hub.publish(A, fast, reading(1055));
        assert_eq!(shown().await, Some(1055));
        advance(Duration::from_secs(2)).await;

        // The clock has been corrected, or this is a second collector.
        let right = clock(1002);
        hub.publish(A, right, reading(1002));
        assert_eq!(shown().await, Some(1002));
        advance(Duration::from_secs(2)).await;
        hub.publish(A, fast, reading(1059));
        assert_eq!(shown().await, Some(1059));

        // These are late, whichever clock they have their time from.
        hub.publish(A, fast, reading(1058));
        hub.publish(A, right, reading(1003));
        assert_eq!(shown().await, None);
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
    /// Keeps what is logged.
    #[derive(Debug, Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);

    impl Write for Log {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().write(bytes)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl MakeWriter<'_> for Log {
        type Writer = Self;

        fn make_writer(&self) -> Self {
            self.clone()
        }
    }

    #[tokio::test(start_paused = true)]
    async fn connections_that_keep_replacing_each_other_cause_one_warning_an_hour() {
        let log = Log::default();
        let subscriber = tracing_subscriber::fmt().with_writer(log.clone()).finish();
        let _logging = tracing::subscriber::set_default(subscriber);
        let warnings = || {
            let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
            log.lines().filter(|line| line.contains("WARN")).count()
        };
        let hub = hub();
        let mut session = hub.connect(COLLECTOR, A);
        for _ in 0..2 {
            session = hub.connect(COLLECTOR, A);
        }
        assert_eq!(warnings(), 0, "this happens when a connection gets lost");
        for _ in 0..1000 {
            advance(Duration::from_secs(1)).await;
            session = hub.connect(COLLECTOR, A);
        }
        assert_eq!(warnings(), 1);
        for _ in 0..3600 {
            advance(Duration::from_secs(1)).await;
            session = hub.connect(COLLECTOR, A);
        }
        assert_eq!(warnings(), 2);

        // A connection that has ended before the next one is not replaced.
        for _ in 0..10 {
            advance(REPLACEMENT_PERIOD).await;
            drop(session);
            session = hub.connect(COLLECTOR, A);
        }
        assert_eq!(warnings(), 2);
    }
}
