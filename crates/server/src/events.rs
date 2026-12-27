//! Records when a home was offline, and when its device did not answer.
//!
//! The readings cannot tell this afterwards: a collector sends those of a lost connection later, and then
//! nothing is missing. So it is written down while it happens. An event is what the pages give as the
//! notices `collector` and `device` (`judge` in `web/src/present/condition.ts`), if it lasts long enough.
//!
//! [`Recorder`] looks at all homes every few seconds. What goes on is in the database, and only what has not
//! lasted long enough yet is in memory. [`Memory`] decides and knows neither the database nor the clock.
//!
//! # What is not known
//!
//! While the server is stopped, no collector can be connected, and that is not the fault of the home. The same
//! is true while the database fails, since no collector is accepted then. So after either of them,
//! collectors get the time that they need to come back. For one that does, nothing is known about the time
//! after the last look. For one that does not, the home counts as offline since the start of the server or, if
//! the server was running, since the connection was lost.
//!
//! Until that time is over, the time of the last look in the database stays as it is. Another stop or failure
//! within it would otherwise have what nobody knows count as known.

use std::{collections::HashMap, mem, time::Duration};

use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx as _;
use sqlx::PgPool;
use tokio::time::Instant;
use tracing::info;

use crate::{
    CollectorId, SiteId,
    hub::Hub,
    presence::{CollectorRow, Combined, ConnectionState, DeviceState, describe},
    server::AppState,
};

/// What is recorded. The [`notifier`](crate::notifier) has kinds of its own: it also tells what the readings
/// say, and not everything that is recorded has to be told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    CollectorOffline,
    DeviceNotFound,
}

impl Kind {
    const ALL: [Self; 2] = [Self::CollectorOffline, Self::DeviceNotFound];

    fn column(self) -> &'static str {
        match self {
            Self::CollectorOffline => "collector_offline",
            Self::DeviceNotFound => "device_not_found",
        }
    }

    /// `None` for one that this server does not know, such as one that a later version has written.
    pub fn from_column(column: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.column() == column)
    }
}

/// Something to be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Change {
    site: SiteId,
    kind: Kind,
    what: What,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum What {
    Started(Timestamp),
    /// The one that goes on has ended.
    Ended(Timestamp),
}

/// The same moment by the steady clock, which measures how long something lasts, and by the other one.
#[derive(Debug, Clone, Copy)]
struct Moment {
    at: Instant,
    ts: Timestamp,
}

impl Moment {
    /// What the clock showed at an earlier moment.
    fn ts_of(self, at: Instant) -> Timestamp {
        let ago = self.at.saturating_duration_since(at);
        let ago = SignedDuration::try_from(ago).unwrap_or(SignedDuration::MAX);
        self.ts.checked_sub(ago).unwrap_or(Timestamp::MIN)
    }
}

/// What the database knows about a home.
#[derive(Debug, Clone)]
struct Home {
    site: SiteId,
    /// Nothing can be said about it before.
    known_since: Timestamp,
    /// When the newest stored reading was taken. The device has answered then.
    newest_reading: Option<Timestamp>,
    /// When its device was released, if it had one and has none now.
    released_at: Option<Timestamp>,
    /// Start of the event of each kind that goes on.
    offline_since: Option<Timestamp>,
    missing_since: Option<Timestamp>,
    collectors: Vec<(CollectorId, CollectorRow)>,
}

/// Finds out what has begun and ended, and writes it down.
pub(crate) struct Recorder {
    memory: Memory,
}

impl Recorder {
    /// To be called when the server starts.
    pub fn new(tolerance: Duration) -> Self {
        Self {
            memory: Memory::new(Instant::now(), tolerance),
        }
    }

    /// Looks at all homes once.
    pub async fn run(&mut self, app: &AppState) -> sqlx::Result<()> {
        let result = self.try_run(app).await;
        if result.is_err() {
            self.memory.has_failed = true;
        }
        result
    }

    async fn try_run(&mut self, app: &AppState) -> sqlx::Result<()> {
        let (checked_at, homes) = load(&app.pool).await?;
        let now = Moment {
            at: Instant::now(),
            ts: app.clock.now(),
        };
        // Kept only once everything is written. Otherwise the next run has to find the same again.
        let mut memory = self.memory.clone();
        let found = memory.look(now, checked_at, homes, &app.hub);
        // The server itself closes the connections when it stops. If it has begun with that, some of them may
        // already have been missing.
        if app.shutdown.is_cancelled() {
            return Ok(());
        }
        store(&app.pool, now.ts, &found).await?;
        self.memory = memory;
        Ok(())
    }
}

/// What has been found at one look.
#[derive(Debug)]
struct Found {
    changes: Vec<Change>,
    /// Whether it was known of every home how it was.
    is_certain: bool,
}

/// What has to be remembered from one look to the next.
#[derive(Debug, Clone)]
struct Memory {
    started: Instant,
    tolerance: Duration,
    last_look: Option<Instant>,
    /// Whether an attempt since then has failed.
    has_failed: bool,
    /// Until when it was known what happens, before the last time in which it was not.
    known_until: Timestamp,
    /// Collectors have time until then to come back after it.
    grace_until: Instant,
    links: HashMap<SiteId, Link>,
    /// When a collector that was connected has last said that the device was missing.
    missing_at: HashMap<SiteId, Instant>,
}

/// How a home was at the last look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Link {
    Online,
    /// There is no collector that could be missing, and there are no readings.
    NotSetUp,
    Away {
        since: Instant,
        /// It has not come back within the time that it had for that, so it really is offline.
        is_certain: bool,
    },
}

impl Memory {
    fn new(started: Instant, tolerance: Duration) -> Self {
        Self {
            started,
            tolerance,
            last_look: None,
            has_failed: false,
            known_until: Timestamp::MIN,
            grace_until: started,
            links: HashMap::new(),
            missing_at: HashMap::new(),
        }
    }

    /// Looks at all homes. `checked_at` is up to when it was known how they were, also before the start of the
    /// server.
    ///
    /// The hub has to be asked after the database, and after `now`.
    fn look(&mut self, now: Moment, checked_at: Timestamp, homes: Vec<Home>, hub: &Hub) -> Found {
        // A shorter failure makes no difference: even with the time to come back, a collector that was not
        // accepted because of it is away for less than the tolerance.
        let grace = hub.timing().start_grace;
        let was_blind = self
            .last_look
            .is_none_or(|last| self.has_failed && now.at.duration_since(last) > grace);
        if was_blind {
            self.known_until = checked_at;
            self.grace_until = now.at + grace;
            for link in self.links.values_mut() {
                if let Link::Away { is_certain, .. } = link {
                    *is_certain = false;
                }
            }
        }
        let mut changes = Vec::new();
        let before = mem::take(&mut self.links);
        let missing_before = mem::take(&mut self.missing_at);
        for mut home in homes {
            let site = home.site;
            let collectors = mem::take(&mut home.collectors);
            let lost = collectors.iter().filter_map(|(id, _)| hub.lost_at(*id));
            let lost = lost.max();
            let combined = describe(hub, collectors);
            let has_reading = home.newest_reading.is_some() || hub.newest(site).is_some();
            let before = before.get(&site).copied();
            let link = self.link(now, &combined, has_reading, before, lost);
            self.links.insert(site, link);
            let mut add = |kind, what: Option<What>| {
                changes.extend(what.map(|what| Change { site, kind, what }));
            };
            let offline = self.offline(now, &home, before, link);
            add(Kind::CollectorOffline, offline);
            // What the database has may be what the collector said before it was away, until it has had
            // time to say something else. So this waits for the look after the one that finds it online.
            let is_settled = before == Some(Link::Online);
            let missing_at = match combined.collector.device {
                DeviceState::NotFound if link == Link::Online && is_settled => Some(now.at),
                _ => missing_before.get(&site).copied(),
            };
            self.missing_at.extend(missing_at.map(|at| (site, at)));
            let missing = self.missing(now, &home, &combined, is_settled);
            add(Kind::DeviceNotFound, missing);
        }
        self.last_look = Some(now.at);
        self.has_failed = false;
        Found {
            changes,
            is_certain: self.is_grace_over(now),
        }
    }

    /// Whether a collector that is not there is missing, and not only expected back.
    fn is_grace_over(&self, now: Moment) -> bool {
        now.at >= self.grace_until
    }

    /// `lost` is when the last of its collectors has lost its connection, if any has.
    fn link(
        &self,
        now: Moment,
        combined: &Combined,
        has_reading: bool,
        before: Option<Link>,
        lost: Option<Instant>,
    ) -> Link {
        let collector = &combined.collector;
        let is_offline = match collector.connection {
            ConnectionState::Online => return Link::Online,
            ConnectionState::Connecting => false,
            ConnectionState::Offline if collector.last_seen_at.is_none() && !has_reading => {
                return Link::NotSetUp;
            }
            ConnectionState::Offline => self.is_grace_over(now),
        };
        let (since, was_certain) = match (before, self.last_look) {
            (Some(Link::Away { since, is_certain }), _) => (since, is_certain),
            (_, None) => (self.started, false),
            // Without a lost connection since then, the token was revoked.
            (_, Some(last)) => (lost.filter(|lost| *lost >= last).unwrap_or(now.at), false),
        };
        Link::Away {
            // Later if it was back for a moment between two looks.
            since: lost.map_or(since, |lost| lost.max(since)),
            is_certain: was_certain || is_offline,
        }
    }

    fn offline(&self, now: Moment, home: &Home, before: Option<Link>, link: Link) -> Option<What> {
        match (link, home.offline_since) {
            (Link::Online | Link::NotSetUp, Some(start)) => {
                let is_known = match before {
                    Some(Link::Away { is_certain, .. }) => is_certain,
                    Some(Link::Online | Link::NotSetUp) => true,
                    None => false,
                };
                let end = if is_known { now.ts } else { self.known_until };
                Some(What::Ended(end.min(now.ts).max(start)))
            }
            (Link::Away { since, is_certain }, None) => {
                // Longer than any collector is only expected back.
                let has_lasted = now.at.saturating_duration_since(since) >= self.tolerance;
                (is_certain && has_lasted).then(|| What::Started(now.ts_of(since)))
            }
            _ => None,
        }
    }

    fn missing(
        &self,
        now: Moment,
        home: &Home,
        combined: &Combined,
        is_settled: bool,
    ) -> Option<What> {
        // The collector goes on saying that a device is missing which the home does not have any more.
        if let Some(released) = home.released_at {
            let start = home.missing_since?;
            return Some(What::Ended(released.min(now.ts).max(start)));
        }
        if combined.collector.connection != ConnectionState::Online {
            return None;
        }
        // One that has not said anything yet does not contradict what the last one has said.
        let said_at = combined.device_state_at?;
        match (combined.collector.device, home.missing_since) {
            (DeviceState::NotFound, None) => {
                // The clock of the collector may have been wrong then.
                let earliest = home.known_since.max(home.newest_reading.unwrap_or(said_at));
                let start = said_at.max(earliest).min(now.ts);
                let has_lasted = now.ts.duration_since(start).unsigned_abs() >= self.tolerance;
                (is_settled && has_lasted).then_some(What::Started(start))
            }
            (DeviceState::NotFound, Some(_)) => None,
            (_, Some(start)) => {
                // Otherwise it is another collector that has found it all the time.
                let is_news = said_at > start;
                // Or it is what one that has just come back had said long before.
                if !is_news && !is_settled {
                    return None;
                }
                let end = if is_news { said_at } else { now.ts };
                // The clock of the collector may have been wrong, but by that of the server it was still
                // missing then.
                let last = self.missing_at.get(&home.site);
                let earliest = last.map_or(start, |at| now.ts_of(*at).max(start));
                Some(What::Ended(end.max(earliest).min(now.ts.max(start))))
            }
            (_, None) => None,
        }
    }
}

/// When homes were last looked at, and all homes.
async fn load(pool: &PgPool) -> sqlx::Result<(Timestamp, Vec<Home>)> {
    let rows = sqlx::query!(
        r#"SELECT recording.checked_at, s.id AS "site?",
                  greatest(recording.since, s.created_at) AS "known_since!",
                  latest.taken_at AS "newest_reading?",
                  (SELECT max(released_at) FROM devices WHERE site_id = s.id
                   HAVING bool_and(released_at IS NOT NULL)) AS released_at,
                  offline.started_at AS "offline_since?",
                  missing.started_at AS "missing_since?",
                  c.id AS "collector?", c.last_seen_at, c.device_state, c.device_state_at
           FROM event_recording recording
           LEFT JOIN sites s ON true
           LEFT JOIN site_latest latest ON latest.site_id = s.id
           LEFT JOIN site_events offline ON offline.site_id = s.id AND offline.ended_at IS NULL
               AND offline.kind = 'collector_offline'
           LEFT JOIN site_events missing ON missing.site_id = s.id AND missing.ended_at IS NULL
               AND missing.kind = 'device_not_found'
           LEFT JOIN collectors c ON c.site_id = s.id AND c.revoked_at IS NULL
           ORDER BY s.id, c.id"#
    )
    .fetch_all(pool)
    .await?;
    let checked_at = rows.first().ok_or(sqlx::Error::RowNotFound)?.checked_at;
    let mut homes: Vec<Home> = Vec::new();
    for row in rows {
        // There is one row without a home if there are none at all.
        let Some(site) = row.site.map(SiteId) else {
            continue;
        };
        if homes.last().is_none_or(|home| home.site != site) {
            homes.push(Home {
                site,
                known_since: row.known_since.into(),
                newest_reading: row.newest_reading.map(Into::into),
                released_at: row.released_at.map(Into::into),
                offline_since: row.offline_since.map(Into::into),
                missing_since: row.missing_since.map(Into::into),
                collectors: Vec::new(),
            });
        }
        if let (Some(home), Some(collector)) = (homes.last_mut(), row.collector) {
            let known = CollectorRow {
                last_seen_at: row.last_seen_at.map(Into::into),
                device_state: row.device_state,
                device_state_at: row.device_state_at.map(Into::into),
            };
            home.collectors.push((CollectorId(collector), known));
        }
    }
    Ok((checked_at.into(), homes))
}

/// Writes all changes, and up to when it is known how the homes were. Either both or nothing.
async fn store(pool: &PgPool, now: Timestamp, found: &Found) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    for change in &found.changes {
        let (site, kind) = (change.site.0, change.kind.column());
        match change.what {
            // There is one already if another server uses the same database.
            What::Started(at) => sqlx::query!(
                "INSERT INTO site_events (site_id, kind, started_at, recorded_at)
                 VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
                site,
                kind,
                at.to_sqlx(),
                now.to_sqlx()
            ),
            What::Ended(at) => sqlx::query!(
                "UPDATE site_events SET ended_at = $3
                 WHERE site_id = $1 AND kind = $2 AND ended_at IS NULL",
                site,
                kind,
                at.to_sqlx()
            ),
        }
        .execute(&mut *tx)
        .await?;
    }
    if found.is_certain {
        sqlx::query!("UPDATE event_recording SET checked_at = $1", now.to_sqlx())
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    for change in &found.changes {
        match change.what {
            What::Started(at) => {
                info!(site = change.site.0, kind = change.kind.column(), %at, "event started")
            }
            What::Ended(at) => {
                info!(site = change.site.0, kind = change.kind.column(), %at, "event ended")
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use tokio::time::advance;

    use super::{Kind::*, *};
    use crate::{LiveTiming, ServerConfig, hub::Session};

    const HOME: SiteId = SiteId(1);
    /// All times in these tests are in seconds since this one.
    const START: i64 = 1_800_000_000;
    /// Between two looks.
    const PERIOD: i64 = 5;

    fn ts(second: i64) -> Timestamp {
        Timestamp::from_second(START + second).unwrap()
    }

    #[test]
    fn kinds_are_read_back_and_others_are_none() {
        for kind in [CollectorOffline, DeviceNotFound] {
            assert_eq!(Kind::from_column(kind.column()), Some(kind));
        }
        for other in ["", "fault", "Collector_offline"] {
            assert_eq!(Kind::from_column(other), None, "{other}");
        }
    }

    /// Start and end of an event.
    type Row = (Kind, i64, Option<i64>);

    /// A server with one home, whose database is only pretended.
    struct World {
        begun: Instant,
        hub: Hub,
        memory: Memory,
        sessions: HashMap<i64, Session>,
        home: Home,
        checked_at: Timestamp,
        is_failing: bool,
        rows: Vec<Row>,
    }

    impl World {
        /// The server has just been started. The home has these collectors, which have been connected before.
        fn new(collectors: &[i64]) -> Self {
            let known = CollectorRow {
                last_seen_at: Some(ts(-1000)),
                device_state: Some("found".to_owned()),
                device_state_at: Some(ts(-900)),
            };
            let collectors = collectors
                .iter()
                .map(|id| (CollectorId(*id), known.clone()));
            Self {
                begun: Instant::now(),
                hub: Hub::new(LiveTiming::default()),
                memory: Self::memory(),
                sessions: HashMap::new(),
                home: Home {
                    site: HOME,
                    known_since: ts(-2000),
                    newest_reading: Some(ts(-1000)),
                    released_at: None,
                    offline_since: None,
                    missing_since: None,
                    collectors: collectors.collect(),
                },
                checked_at: ts(-2000),
                is_failing: false,
                rows: Vec::new(),
            }
        }

        /// The same with collector 1, which has connected at once.
        async fn online() -> Self {
            let mut world = Self::new(&[1]);
            world.connect(1);
            world.run_until(100).await;
            world
        }

        fn memory() -> Memory {
            let config = ServerConfig::new("127.0.0.1:0".parse().unwrap(), String::new());
            Memory::new(Instant::now(), config.event_tolerance)
        }

        fn second(&self) -> i64 {
            self.begun.elapsed().as_secs().cast_signed()
        }

        async fn wait_until(&self, second: i64) {
            let left = second - self.second();
            advance(Duration::from_secs(left.try_into().expect("a later time"))).await;
        }

        /// Looks at every full 5 seconds up to this one.
        async fn run_until(&mut self, second: i64) {
            loop {
                let next = (self.second() / PERIOD + 1) * PERIOD;
                if next > second {
                    self.wait_until(second).await;
                    return;
                }
                self.wait_until(next).await;
                self.look();
            }
        }

        fn look(&mut self) {
            if self.is_failing {
                self.memory.has_failed = true;
                return;
            }
            let now = Moment {
                at: Instant::now(),
                ts: ts(self.second()),
            };
            let homes = vec![self.home.clone()];
            let found = self.memory.look(now, self.checked_at, homes, &self.hub);
            if found.is_certain {
                self.checked_at = now.ts;
            }
            for Change { site, kind, what } in found.changes {
                assert_eq!(site, HOME);
                let open = match kind {
                    CollectorOffline => &mut self.home.offline_since,
                    DeviceNotFound => &mut self.home.missing_since,
                };
                match what {
                    What::Started(at) => {
                        assert_eq!(open.replace(at), None);
                        self.rows.push((kind, at.as_second() - START, None));
                    }
                    What::Ended(at) => {
                        assert!(open.take().unwrap() <= at);
                        let is_open = |row: &&mut Row| row.0 == kind && row.2.is_none();
                        let row = self.rows.iter_mut().find(is_open).unwrap();
                        row.2 = Some(at.as_second() - START);
                    }
                }
            }
        }

        fn connect(&mut self, collector: i64) {
            let session = self.hub.connect(CollectorId(collector), HOME);
            session.accept();
            self.known(collector).last_seen_at = Some(ts(self.second()));
            self.sessions.insert(collector, session);
        }

        fn lose(&mut self, collector: i64) {
            self.sessions.remove(&collector).expect("it is connected");
        }

        fn revoke(&mut self, collector: i64) {
            self.hub.revoke(CollectorId(collector));
            self.sessions.remove(&collector);
            self.home.collectors.retain(|(id, _)| id.0 != collector);
        }

        fn known(&mut self, collector: i64) -> &mut CollectorRow {
            let mut all = self.home.collectors.iter_mut();
            &mut all.find(|(id, _)| id.0 == collector).unwrap().1
        }

        /// The collector says what it has noticed at this time.
        fn say(&mut self, collector: i64, state: &str, at: i64) {
            let known = self.known(collector);
            known.device_state = Some(state.to_owned());
            known.device_state_at = Some(ts(at));
        }

        /// The server ends in whatever way: nothing is written then.
        fn stop(&mut self) {
            self.sessions.clear();
        }

        fn start(&mut self) {
            self.hub = Hub::new(LiveTiming::default());
            self.memory = Self::memory();
            self.look();
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_home_is_offline_from_the_loss_of_the_connection_until_the_next_one() {
        let mut world = World::online().await;
        world.run_until(102).await;
        world.lose(1);
        world.run_until(281).await;
        assert_eq!(world.rows, []);
        world.run_until(285).await;
        assert_eq!(world.rows, [(CollectorOffline, 102, None)]);
        world.run_until(1001).await;
        world.connect(1);
        world.run_until(2000).await;
        assert_eq!(world.rows, [(CollectorOffline, 102, Some(1005))]);
    }

    #[tokio::test(start_paused = true)]
    async fn less_than_3_minutes_are_not_recorded() {
        let mut world = World::online().await;
        for start in [1000, 2000] {
            world.run_until(start).await;
            world.lose(1);
            world.run_until(start + 175).await;
            world.connect(1);
        }
        // Back for a moment between two looks, so it is two times.
        world.run_until(3001).await;
        world.lose(1);
        world.run_until(3101).await;
        world.connect(1);
        world.lose(1);
        world.run_until(3279).await;
        world.connect(1);
        world.run_until(4000).await;
        assert_eq!(world.rows, []);
    }

    #[tokio::test(start_paused = true)]
    async fn a_restart_is_not_recorded_if_the_collector_comes_back_in_time() {
        let mut world = World::online().await;
        world.stop();
        // However long it takes.
        world.wait_until(1000).await;
        world.start();
        world.run_until(1055).await;
        world.connect(1);
        world.run_until(2000).await;
        assert_eq!(world.rows, []);
    }

    #[tokio::test(start_paused = true)]
    async fn an_event_goes_on_after_a_restart() {
        let mut world = World::online().await;
        world.lose(1);
        world.run_until(500).await;
        world.stop();
        world.wait_until(1000).await;
        world.start();
        world.run_until(3000).await;
        assert_eq!(world.rows, [(CollectorOffline, 100, None)]);
        // The server has seen it offline since, so it knows when this ends.
        world.connect(1);
        world.run_until(3010).await;
        assert_eq!(world.rows, [(CollectorOffline, 100, Some(3005))]);
    }

    #[tokio::test(start_paused = true)]
    async fn an_event_ends_before_the_stop_if_the_collector_comes_back_after_the_start() {
        let mut world = World::online().await;
        world.lose(1);
        world.run_until(503).await;
        world.stop();
        world.wait_until(1000).await;
        world.start();
        world.run_until(1055).await;
        assert_eq!(world.rows, [(CollectorOffline, 100, None)]);
        world.connect(1);
        world.run_until(2000).await;
        assert_eq!(world.rows, [(CollectorOffline, 100, Some(500))]);
    }

    /// As after a correction in the settings. The time between the stops is no more known than before.
    #[tokio::test(start_paused = true)]
    async fn an_event_ends_before_the_first_of_two_stops_in_a_row() {
        let mut world = World::online().await;
        world.lose(1);
        world.run_until(500).await;
        for stop in [4130, 4230] {
            world.stop();
            world.wait_until(stop - 30).await;
            world.start();
            world.run_until(stop).await;
        }
        world.connect(1);
        world.run_until(5000).await;
        assert_eq!(world.rows, [(CollectorOffline, 100, Some(500))]);

        // With enough time in between, it was seen that it was still offline.
        world.lose(1);
        world.run_until(6000).await;
        world.stop();
        world.wait_until(7000).await;
        world.start();
        world.run_until(7062).await;
        world.stop();
        world.wait_until(8000).await;
        world.start();
        world.connect(1);
        world.run_until(9000).await;
        assert_eq!(world.rows[1..], [(CollectorOffline, 5000, Some(7060))]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_home_that_does_not_come_back_is_offline_since_the_start_of_the_server() {
        // Also if it was offline for a moment before.
        for lost_before in [0, 100] {
            let mut world = World::online().await;
            world.run_until(500 - lost_before).await;
            world.lose(1);
            world.run_until(500).await;
            world.stop();
            world.wait_until(1000).await;
            world.start();
            world.run_until(1175).await;
            assert_eq!(world.rows, []);
            world.run_until(1500).await;
            assert_eq!(world.rows, [(CollectorOffline, 1000, None)]);
        }
        // It was back for a moment.
        let mut world = World::new(&[1]);
        world.start();
        world.run_until(21).await;
        world.connect(1);
        world.lose(1);
        world.run_until(500).await;
        assert_eq!(world.rows, [(CollectorOffline, 21, None)]);
    }

    #[tokio::test(start_paused = true)]
    async fn one_collector_that_is_connected_is_enough() {
        let mut world = World::new(&[1, 2, 3]);
        world.connect(1);
        world.connect(2);
        world.run_until(1000).await;
        world.lose(1);
        world.run_until(2000).await;
        assert_eq!(world.rows, []);
        world.lose(2);
        world.run_until(3000).await;
        assert_eq!(world.rows, [(CollectorOffline, 2000, None)]);
        world.connect(3);
        world.run_until(4000).await;
        assert_eq!(world.rows, [(CollectorOffline, 2000, Some(3005))]);
        // The other ones were lost before, but this was the last one.
        world.revoke(3);
        world.run_until(5000).await;
        assert_eq!(world.rows[1..], [(CollectorOffline, 4005, None)]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_home_without_a_collector_is_offline_only_if_it_has_readings() {
        for (newest_reading, expected) in [
            (None, vec![]),
            (Some(ts(50)), vec![(CollectorOffline, 105, None)]),
        ] {
            let mut world = World::online().await;
            world.home.newest_reading = newest_reading;
            world.revoke(1);
            world.run_until(1000).await;
            assert_eq!(world.rows, expected);
        }
        // Nothing is left of what was offline.
        let mut world = World::online().await;
        world.home.newest_reading = None;
        world.lose(1);
        world.run_until(500).await;
        world.revoke(1);
        world.run_until(1000).await;
        assert_eq!(world.rows, [(CollectorOffline, 100, Some(505))]);

        // One that has been set up, but has never been connected.
        let mut world = World::new(&[1]);
        world.home.newest_reading = None;
        *world.known(1) = CollectorRow::default();
        world.start();
        world.run_until(1000).await;
        assert_eq!(world.rows, []);
        world.connect(1);
        world.lose(1);
        world.run_until(2000).await;
        assert_eq!(world.rows, [(CollectorOffline, 1000, None)]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_device_is_missing_from_and_until_what_the_collector_says() {
        for state in [
            "found",
            "ip_changed",
            "other_device_found",
            "several_devices_found",
            "a later version says this",
        ] {
            let mut world = World::online().await;
            world.run_until(501).await;
            world.say(1, "not_found", 499);
            world.run_until(678).await;
            assert_eq!(world.rows, []);
            world.run_until(680).await;
            assert_eq!(world.rows, [(DeviceNotFound, 499, None)]);
            world.run_until(1002).await;
            world.say(1, state, 1001);
            world.run_until(2000).await;
            assert_eq!(world.rows, [(DeviceNotFound, 499, Some(1001))], "{state}");
        }
        let mut world = World::online().await;
        world.say(1, "not_found", 100);
        world.run_until(275).await;
        world.say(1, "found", 275);
        world.run_until(1000).await;
        assert_eq!(world.rows, [], "less than 3 minutes");
    }

    #[tokio::test(start_paused = true)]
    async fn a_missing_device_stays_missing_while_the_collector_is_away() {
        let mut world = World::online().await;
        world.say(1, "not_found", 100);
        world.run_until(500).await;
        world.lose(1);
        world.run_until(1000).await;
        world.stop();
        world.wait_until(2000).await;
        world.start();
        world.run_until(3000).await;
        let offline = (CollectorOffline, 500, None);
        assert_eq!(world.rows, [(DeviceNotFound, 100, None), offline]);
        // A new one that has not said anything about the device.
        let new = (CollectorId(2), CollectorRow::default());
        world.home.collectors.push(new);
        world.connect(2);
        world.run_until(3500).await;
        let offline = (CollectorOffline, 500, Some(3005));
        assert_eq!(world.rows, [(DeviceNotFound, 100, None), offline]);
        // It was back before the server could hear of it.
        world.say(2, "found", 2500);
        world.run_until(4000).await;
        assert_eq!(world.rows, [(DeviceNotFound, 100, Some(2500)), offline]);
    }

    /// It can have started with an old clock, and does not correct what it has said by it.
    #[tokio::test(start_paused = true)]
    async fn a_missing_device_is_not_back_before_the_server_has_last_heard_that_it_was_missing() {
        // Whether the collector stays connected or was away.
        for is_lost in [false, true] {
            let mut world = World::online().await;
            world.say(1, "not_found", 100);
            world.run_until(5003).await;
            if is_lost {
                world.lose(1);
                world.run_until(5100).await;
                world.connect(1);
                // It still says what it had said before, which is no news.
                world.run_until(5105).await;
            }
            world.say(1, "found", 1500);
            world.run_until(6000).await;
            assert_eq!(world.rows, [(DeviceNotFound, 100, Some(5000))]);
        }
        // Another device is missing later. What was known of the first one does not matter then.
        let mut world = World::online().await;
        for (since, until) in [(100, 1001), (2000, 3002)] {
            world.say(1, "not_found", since);
            world.run_until(until).await;
            world.say(1, "found", until);
            world.run_until(until + 100).await;
        }
        let ends: Vec<_> = world.rows.iter().map(|(_, _, end)| *end).collect();
        assert_eq!(ends, [Some(1001), Some(3002)]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_device_is_not_found_by_what_another_collector_said_before() {
        let mut world = World::new(&[1, 2]);
        world.connect(1);
        world.run_until(100).await;
        world.say(1, "not_found", 100);
        world.run_until(500).await;
        world.lose(1);
        world.run_until(1001).await;
        world.connect(2);
        world.run_until(1006).await;
        world.say(2, "not_found", 1004);
        world.run_until(2000).await;
        let offline = (CollectorOffline, 500, Some(1005));
        assert_eq!(world.rows, [(DeviceNotFound, 100, None), offline]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_missing_device_is_recorded_only_with_a_collector_that_says_so_now() {
        let mut world = World::online().await;
        world.say(1, "not_found", 100);
        world.run_until(101).await;
        world.lose(1);
        world.run_until(1000).await;
        assert_eq!(world.rows, [(CollectorOffline, 101, None)]);
        // It connects, and says only a moment later that the device has long been back.
        world.wait_until(1004).await;
        world.connect(1);
        world.run_until(1005).await;
        world.say(1, "found", 150);
        world.run_until(2000).await;
        assert_eq!(world.rows, [(CollectorOffline, 101, Some(1005))]);

        // Or that it is still missing.
        let mut world = World::online().await;
        world.say(1, "not_found", 100);
        world.lose(1);
        world.run_until(200).await;
        world.connect(1);
        world.run_until(1000).await;
        assert_eq!(world.rows, [(DeviceNotFound, 100, None)]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_device_is_never_missing_before_anything_is_known_or_in_the_future() {
        let missing_since = async |said_at: i64, known_since: i64, reading: Option<i64>| {
            let mut world = World::online().await;
            world.home.known_since = ts(known_since);
            world.home.newest_reading = reading.map(ts);
            world.say(1, "not_found", said_at);
            world.run_until(1000).await;
            let rows = world.rows.iter();
            rows.map(|(_, start, _)| *start).collect::<Vec<_>>()
        };
        assert_eq!(missing_since(-50, -2000, Some(-1000)).await, [-50]);
        assert_eq!(missing_since(-3000, -2000, None).await, [-2000]);
        assert_eq!(missing_since(-3000, -2000, Some(60)).await, [60]);
        assert!(missing_since(5000, -2000, Some(60)).await.is_empty());

        // The end neither.
        let mut world = World::online().await;
        world.say(1, "not_found", 100);
        world.run_until(1000).await;
        world.say(1, "found", 5000);
        world.run_until(1010).await;
        assert_eq!(world.rows, [(DeviceNotFound, 100, Some(1005))]);
        // Another collector has found it all the time.
        world.say(1, "not_found", 1010);
        world.run_until(2000).await;
        world.say(1, "found", 0);
        world.run_until(2010).await;
        assert_eq!(world.rows[1..], [(DeviceNotFound, 1010, Some(2005))]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_device_that_was_released_is_not_missing() {
        let mut world = World::online().await;
        world.say(1, "not_found", 100);
        world.run_until(1001).await;
        // The collector has nothing new to say.
        world.home.released_at = Some(ts(1001));
        world.run_until(2000).await;
        assert_eq!(world.rows, [(DeviceNotFound, 100, Some(1001))]);
        // The home has another one, which is missing as well.
        world.home.released_at = None;
        world.say(1, "not_found", 2000);
        world.run_until(3000).await;
        assert_eq!(world.rows[1..], [(DeviceNotFound, 2000, None)]);
        // Also while the collector is away.
        world.lose(1);
        world.home.released_at = Some(ts(3000));
        world.run_until(3010).await;
        assert_eq!(world.rows[1..], [(DeviceNotFound, 2000, Some(3000))]);

        // The clock was set back or forward in between. An end before the start would be refused.
        for (released, end) in [(50, 100), (9000, 1005)] {
            let mut world = World::online().await;
            world.say(1, "not_found", 100);
            world.run_until(1001).await;
            world.home.released_at = Some(ts(released));
            world.run_until(1010).await;
            assert_eq!(world.rows, [(DeviceNotFound, 100, Some(end))]);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn what_begins_while_the_database_fails_is_written_afterwards() {
        for end in [150, 1000] {
            let mut world = World::online().await;
            world.is_failing = true;
            world.run_until(102).await;
            world.lose(1);
            world.say(1, "not_found", 101);
            world.run_until(end).await;
            world.is_failing = false;
            world.run_until(2000).await;
            assert_eq!(world.rows, [(CollectorOffline, 102, None)]);
            world.connect(1);
            world.run_until(3000).await;
            let offline = (CollectorOffline, 102, Some(2005));
            assert_eq!(world.rows, [offline, (DeviceNotFound, 101, None)]);
        }
    }

    /// Without the database, the server accepts no collector. That is not the fault of the home.
    #[tokio::test(start_paused = true)]
    async fn collectors_have_time_to_come_back_after_a_failure_of_the_database() {
        let mut world = World::online().await;
        world.is_failing = true;
        world.run_until(150).await;
        world.lose(1);
        world.run_until(1000).await;
        world.is_failing = false;
        world.run_until(1050).await;
        world.connect(1);
        world.run_until(2000).await;
        assert_eq!(world.rows, []);

        // One that was offline before, as after a restart.
        world.lose(1);
        world.run_until(3000).await;
        world.is_failing = true;
        world.run_until(4000).await;
        world.is_failing = false;
        world.run_until(4050).await;
        world.connect(1);
        world.run_until(5000).await;
        assert_eq!(world.rows, [(CollectorOffline, 2000, Some(3000))]);

        // It fails again and again, and never works for as long as a collector needs to come back.
        world.lose(1);
        world.run_until(6000).await;
        for start in [6000, 6100, 6200] {
            world.is_failing = true;
            world.run_until(start + 70).await;
            world.is_failing = false;
            world.run_until(start + 100).await;
        }
        world.connect(1);
        world.run_until(7000).await;
        assert_eq!(world.rows[1..], [(CollectorOffline, 5000, Some(6000))]);

        // The hub knows more than the database about a failure that was short.
        world.lose(1);
        world.run_until(8000).await;
        world.is_failing = true;
        world.run_until(8050).await;
        world.is_failing = false;
        world.run_until(8060).await;
        world.connect(1);
        world.run_until(9000).await;
        assert_eq!(world.rows[2..], [(CollectorOffline, 7000, Some(8065))]);
    }

    /// A failure up to the first of these times counts as none, and then a collector needs up to the second one
    /// to come back.
    #[test]
    fn a_failure_that_is_not_noticed_cannot_look_like_an_event() {
        let config = ServerConfig::new("127.0.0.1:0".parse().unwrap(), String::new());
        let grace = config.live.start_grace;
        assert!(grace + grace + config.event_interval < config.event_tolerance);
        // Nor can one that has only just lost its connection.
        assert!(config.live.lost_grace < config.event_tolerance);
    }

    /// The database refuses an end before the start, and then nothing would be written for any home.
    #[tokio::test(start_paused = true)]
    async fn a_clock_that_was_set_back_does_no_harm() {
        let mut world = World::online().await;
        world.lose(1);
        world.run_until(500).await;
        world.stop();
        world.home.offline_since = Some(ts(5000));
        world.checked_at = ts(6000);
        world.start();
        world.connect(1);
        world.run_until(510).await;
        assert_eq!(world.rows, [(CollectorOffline, 100, Some(5000))]);
    }
}
