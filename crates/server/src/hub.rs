//! The live state, all in memory: the newest reading of each site, and which collectors are connected.
//!
//! The hub passes readings on to the viewers of a site as they arrive. It also tells them when
//! something else than a reading has changed there, and those of a user when that user may have lost
//! access. It passes on neither what has changed nor who may see it: whoever is told looks for that in
//! the database.

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use jiff::{SignedDuration, Timestamp};
use tokio::{
    sync::{broadcast, oneshot, watch},
    time::Instant,
};
use tracing::warn;

use crate::{CollectorId, LiveTiming, Reading, SiteId, UserId};
use nichikon_protocol::{HexBytes, SerialNumber};

/// Changes of access kept for a viewer that is busy. One that misses some looks at the database as
/// if it had been meant.
const ACCESS_BUFFER: usize = 16;

/// Connections of one collector that may be replaced within [`REPLACEMENT_PERIOD`] before the log
/// has a warning. A collector that has lost its connection replaces it now and then.
const REPLACEMENT_LIMIT: u32 = 3;

/// Longer than the longest pause of a collector between two attempts.
const REFUSAL_VALIDITY: SignedDuration = SignedDuration::from_mins(60 + 5);

/// Time for which it counts what a collector has reported about devices after its connection has ended.
/// One that is refused comes back within a quarter of an hour, one that is gone does not.
const SEEN_VALIDITY: Duration = Duration::from_secs(16 * 60);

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
    /// Users who may have lost access to something.
    access: broadcast::Sender<UserId>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    sites: HashMap<SiteId, SiteState>,
    collectors: HashMap<CollectorId, Connection>,
    /// When collectors that are not connected have lost their last connection.
    lost: HashMap<CollectorId, Instant>,
    /// The device that each collector has reported last, also of those that are not connected. One that
    /// is not in use here is not in the database, so its owner can only be asked about it from here.
    devices: HashMap<CollectorId, SeenDevice>,
    replacements: HashMap<CollectorId, Replacements>,
    last_connection: u64,
}

#[derive(Debug)]
struct SiteState {
    /// The newest reading so far. Older ones are of no use to anybody, so a slow viewer just misses
    /// them.
    newest: watch::Sender<Option<Arc<TimedReading>>>,
    /// Whatever else viewers are shown has changed.
    changes: watch::Sender<()>,
    /// The device of the site may have been changed by its owner or an administrator.
    device: watch::Sender<()>,
    /// The last connection that was refused, unless one has been accepted since.
    refusal: Option<(Refusal, Timestamp)>,
}

/// What a collector has reported about devices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SeenDevice {
    /// It reads the one that the site has.
    Registered,
    /// It has found another one.
    Other(OtherDevice),
}

/// A device that the site does not have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OtherDevice {
    pub id: HexBytes,
    pub product_code: Option<String>,
    pub serial_number: Option<SerialNumber>,
    /// The collector reads this one. Otherwise it still remembers the former one, and has to be told.
    pub is_read: bool,
    /// Whether it can be told.
    pub can_switch: bool,
}

/// Why a collector could not connect, for the owner of its site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    TokenRevoked,
    /// It speaks an older version of the protocol than the server.
    CollectorTooOld,
    CollectorTooNew,
    ClockSkew,
}

impl Default for SiteState {
    fn default() -> Self {
        Self {
            newest: watch::Sender::new(None),
            changes: watch::Sender::new(()),
            device: watch::Sender::new(()),
            refusal: None,
        }
    }
}

/// A reading and when it was taken, by the steady clock of the hub.
#[derive(Debug, Clone)]
pub struct TimedReading {
    /// The reading, with the time that the clock of its collector showed.
    pub reading: Reading,
    /// Time since the start of the hub, negative before it. Never in the future.
    taken: SignedDuration,
    /// Whether it is unknown when the reading was taken. `taken` then says when it was looked at.
    is_in_doubt: bool,
}

impl TimedReading {
    /// Whether this reading was taken after the other one, whatever the clocks of their collectors
    /// showed. One of which that is not known is older than all others.
    pub(crate) fn is_newer_than(&self, other: &Self) -> bool {
        !self.is_in_doubt && (other.is_in_doubt || self.taken > other.taken)
    }
}

#[derive(Debug)]
struct Connection {
    number: u64,
    site: SiteId,
    accepted: bool,
    disconnect: oneshot::Sender<Disconnect>,
}

/// Whether a collector is connected. What is more comes later in the order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Presence {
    Offline,
    /// Not connected, but that is no reason to worry before this moment.
    Connecting {
        until: Instant,
    },
    Online,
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

    /// How far the clock of the collector is ahead of that of the server, which shows `now`.
    pub fn ahead_of(&self, now: Timestamp) -> SignedDuration {
        self.shown.duration_since(now) + signed(self.age())
    }
}

/// For times that are nowhere near the limits of either type.
fn signed(duration: Duration) -> SignedDuration {
    SignedDuration::from_nanos(duration.as_nanos() as i64)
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
    /// Creates a hub without readings and collectors.
    pub fn new(timing: LiveTiming) -> Self {
        Self {
            shared: Arc::new(Shared {
                timing,
                started: Instant::now(),
                access: broadcast::Sender::new(ACCESS_BUFFER),
                state: Mutex::default(),
            }),
        }
    }

    /// Starts watching a site.
    ///
    /// The readings are those that arrive from now on. To miss nothing, subscribe first and then look
    /// for the present state, with [`newest`](Self::newest) and
    /// [`db::latest`](crate::db::latest).
    ///
    /// This does not check permissions; see [`accounts::role`](crate::accounts::role).
    pub fn subscribe(&self, site: SiteId) -> Readings {
        let mut state = self.state();
        Readings(state.sites.entry(site).or_default().newest.subscribe())
    }

    /// The newest reading that has been published for a site since the server was started.
    pub fn newest(&self, site: SiteId) -> Option<Arc<TimedReading>> {
        let state = self.state();
        state.sites.get(&site)?.newest.borrow().clone()
    }

    /// A reading from the database that was taken this long ago, to compare it with others.
    ///
    /// A negative age means that the clock of the server has been set back since the reading was
    /// stored. Taken at its word, the reading would hide all new ones until the clock gets there.
    pub(crate) fn timed(&self, reading: Reading, age: SignedDuration) -> TimedReading {
        TimedReading {
            reading,
            taken: self.elapsed() - age.max(SignedDuration::ZERO),
            is_in_doubt: age.is_negative(),
        }
    }

    fn elapsed(&self) -> SignedDuration {
        signed(self.shared.started.elapsed())
    }

    /// How long ago a reading was taken. Never negative.
    pub(crate) fn age(&self, reading: &TimedReading) -> Duration {
        let age = self.elapsed() - reading.taken;
        age.try_into().unwrap_or_default()
    }

    /// Fires when something about a site has changed that viewers are shown, other than a reading:
    /// its collectors, its device, or the readings that are stored.
    pub(crate) fn changes(&self, site: SiteId) -> watch::Receiver<()> {
        let mut state = self.state();
        state.sites.entry(site).or_default().changes.subscribe()
    }

    /// Tells the viewers of a site to look for what has changed. Call it after the change can be
    /// seen in the database.
    pub(crate) fn changed(&self, site: SiteId) {
        self.state().changed(site);
    }

    /// Has everything that a user is watching check whether that is still allowed. To be called
    /// whenever a session has been ended or a role has been taken away, once that is committed.
    pub fn access_changed(&self, user: UserId) {
        // Fails only if nobody is watching anything.
        let _ = self.shared.access.send(user);
    }

    /// Fires when the user may have lost access to something. To miss nothing, call this first and
    /// then check the access.
    pub(crate) fn access_changes(&self, user: UserId) -> AccessChanges {
        AccessChanges {
            user,
            changes: self.shared.access.subscribe(),
        }
    }

    /// Whether a collector is connected. `was_seen` says whether it ever has been, also before the
    /// start of the server.
    ///
    /// Viewers are not told when `Connecting` runs out, so whoever shows it has to look again then.
    pub(crate) fn presence(&self, collector: CollectorId, was_seen: bool) -> Presence {
        let state = self.state();
        let connection = state.collectors.get(&collector);
        // One that has not said hello yet can still be refused.
        if connection.is_some_and(|connection| connection.accepted) {
            return Presence::Online;
        }
        let timing = self.shared.timing;
        let after_loss = state.lost.get(&collector).map(|at| *at + timing.lost_grace);
        let after_start = was_seen.then(|| self.shared.started + timing.start_grace);
        match after_loss.max(after_start) {
            Some(until) if Instant::now() < until => Presence::Connecting { until },
            _ => Presence::Offline,
        }
    }

    /// When a collector that is not connected has lost its last connection. `None` if it has not had one since
    /// the start of the server, or if that was ended by revoking its token.
    pub(crate) fn lost_at(&self, collector: CollectorId) -> Option<Instant> {
        self.state().lost.get(&collector).copied()
    }

    /// Whether a collector of the site is connected.
    pub fn is_online(&self, site: SiteId) -> bool {
        let state = self.state();
        let mut connections = state.collectors.values();
        connections.any(|connection| connection.site == site && connection.accepted)
    }

    /// Notes which device a collector has reported. `None` if it has not found any.
    pub(crate) fn saw_device(&self, collector: CollectorId, device: Option<SeenDevice>) {
        let mut state = self.state();
        match device {
            Some(device) => state.devices.insert(collector, device),
            None => state.devices.remove(&collector),
        };
    }

    /// Notes whether a collector remembers the device of its site, according to its `hello`. Until it says
    /// more, it counts as reading that one, unless it has just reported another one.
    pub(crate) fn remembers_registered(&self, collector: CollectorId, is_registered: bool) {
        let mut state = self.state();
        let seen = state.seen_device(collector);
        let is_current = matches!(seen, Some((SeenDevice::Other(_), _)));
        if is_registered && !is_current {
            state.devices.insert(collector, SeenDevice::Registered);
        } else if !is_current {
            state.devices.remove(&collector);
        }
    }

    /// What this collector has reported about devices, unless it has not found any or is gone, and whether
    /// it is connected now.
    pub(crate) fn seen_device(&self, collector: CollectorId) -> Option<(SeenDevice, bool)> {
        self.state().seen_device(collector)
    }

    /// Has the connected collectors of a site compare their device with that of the site, once a change is
    /// committed. Does no harm if nothing has changed.
    pub(crate) fn device_changed(&self, site: SiteId) {
        let mut state = self.state();
        state.sites.entry(site).or_default().device.send_replace(());
        state.changed(site);
    }

    /// Number of [`Readings`] of the site that there are, which is that of its viewers.
    pub fn viewers(&self, site: SiteId) -> usize {
        let state = self.state();
        let entry = state.sites.get(&site);
        entry.map_or(0, |entry| entry.newest.receiver_count())
    }

    pub(crate) fn timing(&self) -> LiveTiming {
        self.shared.timing
    }

    /// Passes a reading to the viewers of a site, unless they have been sent a newer one.
    ///
    /// `clock` is that of the connection from which the reading comes.
    pub(crate) fn publish(&self, site: SiteId, clock: ClockReference, reading: Reading) {
        let compared = clock.at.duration_since(self.shared.started);
        let taken = signed(compared) + reading.ts.duration_since(clock.shown);
        let reading = Arc::new(TimedReading {
            reading,
            // Later than now if the clock of the collector has been set forward since.
            taken: taken.min(self.elapsed()),
            is_in_doubt: false,
        });
        let mut state = self.state();
        let entry = state.sites.entry(site).or_default();
        entry.newest.send_if_modified(|newest| {
            let is_newer = newest.as_ref().is_none_or(|old| reading.is_newer_than(old));
            if is_newer {
                *newest = Some(reading);
            }
            is_newer
        });
    }

    /// Notes that a collector of the site was refused. Only in memory: it tries again before long.
    pub(crate) fn refused(&self, site: SiteId, refusal: Refusal, now: Timestamp) {
        let mut state = self.state();
        state.sites.entry(site).or_default().refusal = Some((refusal, now));
    }

    /// Why and when a collector of the site was last refused, if none has been accepted since. A collector
    /// that is still running has tried again within an hour, so older ones are not worth a mention.
    pub(crate) fn last_refusal(
        &self,
        site: SiteId,
        now: Timestamp,
    ) -> Option<(Refusal, Timestamp)> {
        let last = self.state().sites.get(&site)?.refusal;
        last.filter(|(_, at)| now.duration_since(*at) <= REFUSAL_VALIDITY)
    }

    /// Registers a connection. An older one of the same collector is told to end.
    pub(crate) fn connect(&self, collector: CollectorId, site: SiteId) -> Session {
        let mut state = self.state();
        state.last_connection += 1;
        let number = state.last_connection;
        let (disconnect, disconnected) = oneshot::channel();
        let device_changes = state.sites.entry(site).or_default().device.subscribe();
        let connection = Connection {
            number,
            site,
            accepted: false,
            disconnect,
        };
        if let Some(old) = state.collectors.insert(collector, connection) {
            if old.accepted {
                state.lost.insert(collector, Instant::now());
            }
            let _ = old.disconnect.send(Disconnect::Replaced);
            state.count_replacement(collector, site);
        }
        Session {
            hub: self.clone(),
            collector,
            number,
            disconnected,
            device_changes,
        }
    }

    pub(crate) fn connected_collectors(&self) -> Vec<CollectorId> {
        self.state().collectors.keys().copied().collect()
    }

    pub(crate) fn connected_sites(&self) -> HashSet<SiteId> {
        let state = self.state();
        state.collectors.values().map(|c| c.site).collect()
    }

    /// Ends the connection of a collector whose token has been revoked.
    pub(crate) fn revoke(&self, collector: CollectorId) {
        let mut state = self.state();
        state.devices.remove(&collector);
        if let Some(connection) = state.collectors.remove(&collector) {
            state.changed(connection.site);
            let _ = connection.disconnect.send(Disconnect::Revoked);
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
    fn seen_device(&self, collector: CollectorId) -> Option<(SeenDevice, bool)> {
        let device = self.devices.get(&collector)?.clone();
        let connection = self.collectors.get(&collector);
        let is_online = connection.is_some_and(|connection| connection.accepted);
        let is_recent = || {
            let lost = self.lost.get(&collector);
            lost.is_some_and(|at| at.elapsed() < SEEN_VALIDITY)
        };
        (is_online || is_recent()).then_some((device, is_online))
    }

    fn changed(&mut self, site: SiteId) {
        self.sites.entry(site).or_default().changes.send_replace(());
    }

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

/// The readings of one site as they arrive.
#[derive(Debug)]
pub struct Readings(watch::Receiver<Option<Arc<TimedReading>>>);

impl Readings {
    /// Waits for a reading that is newer than the last one. If there have been several meanwhile,
    /// this is the newest. Can be cancelled without missing one.
    pub async fn next(&mut self) -> Arc<TimedReading> {
        loop {
            // The hub keeps the sender for ever, so it can only be gone if the program is ending.
            if self.0.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
            if let Some(reading) = self.0.borrow_and_update().clone() {
                return reading;
            }
        }
    }
}

/// Tells that a user may have lost access.
#[derive(Debug)]
pub(crate) struct AccessChanges {
    user: UserId,
    changes: broadcast::Receiver<UserId>,
}

impl AccessChanges {
    /// Waits until the access has to be checked again.
    pub async fn next(&mut self) {
        loop {
            match self.changes.recv().await {
                Ok(user) if user != self.user => {}
                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => return,
                Err(broadcast::error::RecvError::Closed) => std::future::pending().await,
            }
        }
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
    /// Fires when the owner of the site has changed its device.
    pub device_changes: watch::Receiver<()>,
}

impl Session {
    /// Lets the collector count as online, once its `hello` has been accepted.
    pub fn accept(&self) {
        let mut state = self.hub.state();
        if let Some(connection) = state.collectors.get_mut(&self.collector)
            && connection.number == self.number
        {
            connection.accepted = true;
            let site = connection.site;
            state.lost.remove(&self.collector);
            state.sites.entry(site).or_default().refusal = None;
            state.changed(site);
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let mut state = self.hub.state();
        if let Some(connection) = state.collectors.get(&self.collector)
            && connection.number == self.number
        {
            let (site, accepted) = (connection.site, connection.accepted);
            state.collectors.remove(&self.collector);
            if accepted {
                state.lost.insert(self.collector, Instant::now());
            }
            state.changed(site);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use nichikon_protocol::MAX_RECONNECT_PAUSE;
    use tokio::time::{advance, timeout};
    use tracing_subscriber::fmt::MakeWriter;

    use super::*;

    const A: SiteId = SiteId(1);
    const B: SiteId = SiteId(2);
    const COLLECTOR: CollectorId = CollectorId(1);

    fn hub() -> Hub {
        Hub::new(LiveTiming::default())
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

    /// The second of the next reading, or `None` if there is none.
    async fn next(readings: &mut Readings) -> Option<i64> {
        let next = timeout(Duration::from_millis(1), readings.next()).await;
        next.ok().map(|timed| timed.reading.ts.as_second())
    }

    #[tokio::test(start_paused = true)]
    async fn sites_do_not_affect_each_other() {
        let hub = hub();
        let mut a = hub.subscribe(A);
        assert_eq!((hub.viewers(A), hub.viewers(B)), (1, 0));
        hub.publish(B, clock(1), reading(1));
        assert_eq!(next(&mut a).await, None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_viewer_gets_only_the_newest_reading() {
        let hub = hub();
        let mut slow = hub.subscribe(A);
        let clock = clock(0);
        advance(Duration::from_secs(100)).await;
        for second in 1..=100 {
            hub.publish(A, clock, reading(second));
        }
        assert_eq!(next(&mut slow).await, Some(100));
        assert_eq!(next(&mut slow).await, None);
    }

    #[tokio::test(start_paused = true)]
    async fn older_readings_are_not_shown_after_newer_ones() {
        let hub = hub();
        let mut readings = hub.subscribe(A);
        let clock = clock(10);
        advance(Duration::from_secs(1)).await;
        for (second, shown) in [(10, Some(10)), (5, None), (10, None), (11, Some(11))] {
            hub.publish(A, clock, reading(second));
            assert_eq!(next(&mut readings).await, shown);
        }
        assert_eq!(hub.newest(A).unwrap().reading, reading(11));
        assert!(hub.newest(B).is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn ages_do_not_depend_on_the_clock_of_the_collector() {
        let hub = hub();
        advance(Duration::from_secs(100)).await;
        for shown in [-50, 0, 50] {
            hub.publish(A, clock(1000 + shown), reading(1000 + shown - 3));
            advance(Duration::from_millis(2500)).await;
            let age = hub.age(&hub.newest(A).unwrap());
            assert_eq!(age, Duration::from_millis(5500), "{shown}");
        }

        // From before the start of the server.
        let stored = |age| hub.timed(reading(1), SignedDuration::from_secs(age));
        assert_eq!(hub.age(&stored(86_400)), Duration::from_secs(86_400));
        let newest = hub.newest(A).unwrap();
        assert!(stored(5).is_newer_than(&newest));
        assert!(!stored(6).is_newer_than(&newest));
    }

    #[tokio::test(start_paused = true)]
    async fn a_reading_from_the_future_hides_nothing() {
        let hub = hub();
        let clock = clock(1000);
        advance(Duration::from_secs(10)).await;
        // The clock of the server has been set back since this one was stored.
        let stored = hub.timed(reading(5000), SignedDuration::from_secs(-4000));
        assert_eq!(hub.age(&stored), Duration::ZERO);
        // This one was taken before the stored one was looked at, and is newer all the same.
        hub.publish(A, clock, reading(1005));
        let shown = hub.newest(A).unwrap();
        assert!(shown.is_newer_than(&stored));
        assert!(!stored.is_newer_than(&shown));
        advance(Duration::from_secs(3)).await;
        assert_eq!(hub.age(&stored), Duration::from_secs(3));

        // The clock of the collector has been set forward since it was compared.
        hub.publish(A, clock, reading(1050));
        assert_eq!(hub.age(&hub.newest(A).unwrap()), Duration::ZERO);
        advance(Duration::from_secs(2)).await;
        assert_eq!(
            hub.age(&hub.newest(A).unwrap()),
            Duration::from_secs(2),
            "it gets older"
        );
        // A second collector, with the right time.
        hub.publish(A, clock, reading(1015));
        assert_eq!(hub.newest(A).unwrap().reading, reading(1015));
    }

    #[tokio::test(start_paused = true)]
    async fn the_difference_of_the_clocks_does_not_grow_with_time() {
        let fast = clock(130);
        let slow = clock(70);
        advance(Duration::from_secs(500)).await;
        let now = Timestamp::from_second(600).unwrap();
        assert_eq!(fast.ahead_of(now), SignedDuration::from_secs(30));
        assert_eq!(slow.ahead_of(now), SignedDuration::from_secs(-30));
    }

    #[tokio::test]
    async fn viewers_hear_of_collectors_that_come_and_go() {
        let hub = hub();
        let mut changes = hub.changes(A);
        let other = hub.changes(B);
        let mut has_changed = || {
            let changed = changes.has_changed().unwrap();
            changes.mark_unchanged();
            changed
        };
        let session = hub.connect(COLLECTOR, A);
        assert!(!has_changed(), "it can still be refused");
        assert!(!hub.is_online(A));
        session.accept();
        assert!(has_changed());
        assert!(hub.is_online(A));
        assert!(!hub.is_online(B));
        drop(session);
        assert!(has_changed());
        assert!(!hub.is_online(A));

        let session = hub.connect(COLLECTOR, A);
        session.accept();
        assert!(has_changed());
        hub.revoke(COLLECTOR);
        assert!(has_changed());
        drop(session);
        assert!(!has_changed());
        assert!(!other.has_changed().unwrap());
    }

    #[tokio::test(start_paused = true)]
    async fn a_collector_is_expected_back_for_a_while() {
        let second = Duration::from_secs(1);
        let LiveTiming {
            lost_grace,
            start_grace,
            ..
        } = LiveTiming::default();
        let hub = hub();
        let start = Instant::now();
        let connecting = |until| Presence::Connecting { until };
        let presence = || hub.presence(COLLECTOR, true);

        // After the start of the server, if there is one to expect.
        assert_eq!(presence(), connecting(start + start_grace));
        assert_eq!(hub.presence(COLLECTOR, false), Presence::Offline);
        advance(start_grace - second).await;
        let session = hub.connect(COLLECTOR, A);
        assert_eq!(presence(), connecting(start + start_grace));
        advance(second).await;
        assert_eq!(presence(), Presence::Offline, "it can still be refused");
        session.accept();
        assert_eq!(presence(), Presence::Online);
        advance(start_grace).await;
        assert_eq!(presence(), Presence::Online);

        // After a loss.
        drop(session);
        let lost = Instant::now();
        assert_eq!(presence(), connecting(lost + lost_grace));
        assert_eq!(hub.presence(CollectorId(2), true), Presence::Offline);
        advance(lost_grace - second).await;
        assert_eq!(presence(), connecting(lost + lost_grace));
        // An attempt that fails is no new loss.
        drop(hub.connect(COLLECTOR, A));
        advance(second).await;
        assert_eq!(presence(), Presence::Offline);

        // A connection that has been replaced is lost until the new one is accepted.
        let old = hub.connect(COLLECTOR, A);
        old.accept();
        let new = hub.connect(COLLECTOR, A);
        let lost = Instant::now();
        assert_eq!(presence(), connecting(lost + lost_grace));
        advance(second).await;
        drop(old);
        assert_eq!(presence(), connecting(lost + lost_grace));
        new.accept();
        assert_eq!(presence(), Presence::Online);

        // Nobody expects one back that has been sent away.
        hub.revoke(COLLECTOR);
        drop(new);
        assert_eq!(presence(), Presence::Offline);
    }

    #[test]
    fn the_time_after_the_start_is_enough_for_the_longest_pause() {
        let timing = LiveTiming::default();
        assert!(timing.start_grace >= MAX_RECONNECT_PAUSE + Duration::from_secs(10));
    }

    #[tokio::test(start_paused = true)]
    async fn users_hear_only_of_changes_of_their_own_access() {
        let hub = hub();
        let mut changes = hub.access_changes(UserId(1));
        let mut hears = async || {
            let next = timeout(Duration::from_millis(1), changes.next()).await;
            next.is_ok()
        };
        hub.access_changed(UserId(2));
        assert!(!hears().await);
        hub.access_changed(UserId(2));
        hub.access_changed(UserId(1));
        assert!(hears().await);
        assert!(!hears().await);
        for _ in 0..=ACCESS_BUFFER {
            hub.access_changed(UserId(2));
        }
        assert!(hears().await, "one of those that were missed may have been");
    }

    #[tokio::test(start_paused = true)]
    async fn a_wrong_clock_hides_nothing() {
        let hub = hub();
        let mut readings = hub.subscribe(A);
        let mut shown = async || next(&mut readings).await;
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

    fn other() -> SeenDevice {
        SeenDevice::Other(OtherDevice {
            id: HexBytes::new([1]).unwrap(),
            product_code: None,
            serial_number: None,
            is_read: false,
            can_switch: true,
        })
    }

    /// The owner can only be asked about a device while its collector may still come back.
    #[tokio::test(start_paused = true)]
    async fn what_a_collector_has_found_is_forgotten_some_time_after_it_has_gone() {
        let hub = hub();
        let session = hub.connect(COLLECTOR, A);
        session.accept();
        assert_eq!(hub.seen_device(COLLECTOR), None);
        hub.saw_device(COLLECTOR, Some(other()));
        advance(2 * SEEN_VALIDITY).await;
        assert_eq!(hub.seen_device(COLLECTOR), Some((other(), true)));
        drop(session);
        // Longer than the pause of one that was refused.
        advance(Duration::from_secs(15 * 60 + 30)).await;
        assert_eq!(hub.seen_device(COLLECTOR), Some((other(), false)));
        advance(Duration::from_secs(60)).await;
        assert_eq!(hub.seen_device(COLLECTOR), None);

        // What it remembers counts only if it has not said anything better a moment ago.
        for (is_registered, expected) in [(true, Some(SeenDevice::Registered)), (false, None)] {
            let session = hub.connect(COLLECTOR, A);
            hub.remembers_registered(COLLECTOR, is_registered);
            session.accept();
            let seen = || hub.seen_device(COLLECTOR).map(|(device, _)| device);
            assert_eq!(seen(), expected);
            hub.saw_device(COLLECTOR, Some(other()));
            hub.remembers_registered(COLLECTOR, is_registered);
            assert_eq!(seen(), Some(other()));
            drop(session);
            advance(2 * SEEN_VALIDITY).await;
        }
        // Nor does it count as reading the device of the site after that was released.
        let session = hub.connect(COLLECTOR, A);
        session.accept();
        hub.saw_device(COLLECTOR, Some(SeenDevice::Registered));
        hub.remembers_registered(COLLECTOR, false);
        assert_eq!(hub.seen_device(COLLECTOR), None);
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

    #[test]
    fn an_old_refusal_says_nothing_about_now() {
        let hub = hub();
        let at: Timestamp = "2026-12-24T10:00:00Z".parse().unwrap();
        hub.refused(A, Refusal::ClockSkew, at);
        let shown = |minutes| hub.last_refusal(A, at + SignedDuration::from_mins(minutes));
        assert_eq!(shown(0), Some((Refusal::ClockSkew, at)));
        assert_eq!(shown(61), Some((Refusal::ClockSkew, at)));
        assert_eq!(shown(70), None);
        // The next attempt counts again.
        hub.refused(A, Refusal::ClockSkew, at + SignedDuration::from_mins(69));
        assert!(shown(70).is_some());
        assert_eq!(hub.last_refusal(B, at), None);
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
