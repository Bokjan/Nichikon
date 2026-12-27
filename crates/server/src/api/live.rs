//! The stream of a site for one viewer, as Server-Sent Events.
//!
//! A task of its own feeds the stream. The answer only passes on what the
//! task has written, and nothing depends on it being read: hyper asks for more only while it can
//! send, and if a phone has vanished without a word, that ends long before anybody notices. The
//! task ends all the same when its time is up. What is left of the connection is then closed by
//! [`ConnectionEnd`].

use std::{convert::Infallible, time::Duration};

use axum::{
    Extension,
    extract::State,
    http::{HeaderName, HeaderValue, header},
    response::{IntoResponse, Response, Sse, sse::Event},
};
use futures_util::StreamExt as _;
use serde::Serialize;
use tokio::{
    sync::{mpsc, watch},
    time::{Instant, Interval, MissedTickBehavior, interval_at, sleep, sleep_until},
};
use tokio_stream::wrappers::ReceiverStream;
use tokio_util::sync::CancellationToken;
use tracing::error;
use utoipa::ToSchema;

use super::{
    access::SiteAccess,
    current::{Condition, Reading, Snapshot, snapshot},
    error::{ApiError, ErrorBody, ErrorCode},
    estimate::Estimate,
};
use crate::{
    SiteId, UserId,
    hub::{AccessChanges, Hub, Readings, TimedReading},
    presence::Collector,
    server::{AppState, ConnectionEnd},
};

/// Time after which the browser connects again when the stream has ended.
const RETRY: Duration = Duration::from_secs(1);

/// An event of the stream. `event` is its name, and `data` is sent as JSON.
#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "event", content = "data", rename_all = "snake_case")]
pub enum LiveEvent {
    State(LiveState),
    Reading(Reading),
    Ping(Ping),
}

/// The state of a site apart from its readings.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct LiveState {
    collector: Collector,
    /// `null` if nothing sensible can be said.
    #[schema(required)]
    estimate: Option<Estimate>,
    #[serde(flatten)]
    condition: Condition,
}

/// Says only that the connection works.
#[derive(Debug, Serialize, ToSchema)]
pub struct Ping {}

impl LiveState {
    fn new(snapshot: &Snapshot) -> Self {
        Self {
            collector: snapshot.collector.clone(),
            estimate: snapshot.estimate,
            condition: snapshot.condition,
        }
    }

    /// Whether viewers have to hear of this state after the other one. `last_seen_at` alone is no
    /// reason: it changes every minute, and matters only once the collector is gone.
    fn differs_from(&self, other: &Self) -> bool {
        let key = |state: &Self| {
            let Collector {
                connection, device, ..
            } = state.collector;
            (connection, device, state.estimate, state.condition)
        };
        key(self) != key(other)
    }
}

impl From<LiveEvent> for Event {
    fn from(event: LiveEvent) -> Self {
        let sent = match event {
            // Said more often than necessary, but only a few bytes.
            LiveEvent::State(state) => Self::default().event("state").retry(RETRY).json_data(state),
            LiveEvent::Reading(reading) => Self::default().event("reading").json_data(reading),
            LiveEvent::Ping(ping) => Self::default().event("ping").json_data(ping),
        };
        sent.expect("these types can be written as JSON")
    }
}

/// Watch a site
///
/// A stream of Server-Sent Events. The device is read every second, unless the server is told to do
/// it less often, whether or not somebody is watching. Close the stream when nobody is looking: it
/// takes some power of a phone.
///
/// The schema describes one event: its name as `event` and its content, which is JSON, as `data`.
///
/// * `state` comes first, and again whenever something in it changes other than `last_seen_at`.
/// * `reading` follows if there is one, and then for each new one. It is never older than the one
///   before. If the client is slow, readings are left out.
/// * `ping` comes every 15 seconds. If it stays away, the connection is dead.
///
/// The server ends the stream after 5 minutes, and at once if the session ends or the user may not
/// see the site any more. `EventSource` then connects again by itself after a second, but not if it
/// gets an error for an answer. A user can have 20 streams open.
#[utoipa::path(
    get,
    path = "/sites/{id}/live",
    params(("id" = i64, Path, description = "Number of the site")),
    responses(
        (status = 200, description = "The stream", body = LiveEvent, content_type = "text/event-stream"),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if the user may not see the site", body = ErrorBody),
        (status = 429, description = "`too_many_streams` of this user are open", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn get_live(
    State(app): State<AppState>,
    access: SiteAccess,
    Extension(connection): Extension<ConnectionEnd>,
) -> Result<Response, ApiError> {
    let place = app.streams.place(access.user.id).await;
    let place = place.ok_or(ErrorCode::TooManyStreams)?;
    // Before anything is looked up, so that no change gets lost in between.
    let watched = Watched::new(&app.hub, access.site, access.user.id);
    // The session may have ended after it was checked and before this was listening.
    access.check(&app).await?;
    let first = snapshot(&app, access.site).await?;

    // Room for one, so that what waits for a slow client is not old when it is sent.
    let (events, received) = mpsc::channel(1);
    let hub = app.hub.clone();
    let shutdown = app.shutdown.clone();
    let source = Database {
        app: app.clone(),
        access,
    };
    app.tasks.spawn(async move {
        let _place = place;
        // When this returns, the answer ends. Only a client that still reads can notice that.
        let feed = Feed { hub, events };
        feed.run(watched, first, &source, &shutdown).await;
        connection.announce();
    });

    let events = ReceiverStream::new(received).map(|event| Ok::<_, Infallible>(Event::from(event)));
    let headers = [
        // nginx would collect the events otherwise.
        (
            HeaderName::from_static("x-accel-buffering"),
            HeaderValue::from_static("no"),
        ),
        // Nothing else may be sent on a connection that is about to be closed.
        (header::CONNECTION, HeaderValue::from_static("close")),
    ];
    Ok((headers, Sse::new(events)).into_response())
}

/// What a stream hears of from the hub.
struct Watched {
    readings: Readings,
    changes: watch::Receiver<()>,
    access: AccessChanges,
}

impl Watched {
    fn new(hub: &Hub, site: SiteId, user: UserId) -> Self {
        Self {
            readings: hub.subscribe(site),
            changes: hub.changes(site),
            access: hub.access_changes(user),
        }
    }
}

/// Where a stream looks for what the hub only says has changed.
trait Source: Sync {
    /// The present state. `None` if it cannot be found out right now.
    fn state(&self) -> impl Future<Output = Option<Snapshot>> + Send;
    /// Whether the user may still see the site.
    fn is_allowed(&self) -> impl Future<Output = bool> + Send;
}

struct Database {
    app: AppState,
    access: SiteAccess,
}

impl Source for Database {
    async fn state(&self) -> Option<Snapshot> {
        match snapshot(&self.app, self.access.site).await {
            Ok(snapshot) => Some(snapshot),
            Err(error) => {
                error!(%error, "database failure while serving a viewer");
                None
            }
        }
    }

    async fn is_allowed(&self) -> bool {
        // Also ends the stream if the database fails. The browser then asks again.
        self.access.check(&self.app).await.is_ok()
    }
}

/// Returns once the user may not see the site any more.
async fn access_lost(changes: &mut AccessChanges, source: &impl Source) {
    loop {
        changes.next().await;
        if !source.is_allowed().await {
            return;
        }
    }
}

/// Waits for this moment, or for ever if there is none.
async fn reached(moment: Option<Instant>) {
    match moment {
        Some(moment) => sleep_until(moment).await,
        None => std::future::pending().await,
    }
}

/// Writes the events of one stream.
struct Feed {
    hub: Hub,
    events: mpsc::Sender<LiveEvent>,
}

/// The client is gone.
struct Gone;

impl Feed {
    /// Feeds the stream until it has to end, whether or not anybody takes the events.
    async fn run(
        self,
        mut watched: Watched,
        first: Snapshot,
        source: &impl Source,
        shutdown: &CancellationToken,
    ) {
        let Watched {
            readings,
            changes,
            access,
        } = &mut watched;
        tokio::select! {
            Err(Gone) = self.write(&first, readings, changes, source) => {}
            // The client is gone, and there has been nothing to send since.
            () = self.events.closed() => {}
            () = access_lost(access, source) => {}
            () = sleep(self.hub.timing().stream_limit) => {}
            () = shutdown.cancelled() => {}
        }
    }

    async fn write(
        &self,
        first: &Snapshot,
        readings: &mut Readings,
        changes: &mut watch::Receiver<()>,
        source: &impl Source,
    ) -> Result<Infallible, Gone> {
        let state = LiveState::new(first);
        self.send(|| LiveEvent::State(state.clone())).await?;
        if let Some(newest) = &first.newest {
            self.send_reading(newest).await?;
        }
        // Side by side, so that readings do not wait for the database.
        tokio::select! {
            gone = self.pass_readings(first.newest.as_deref(), readings) => gone,
            gone = self.watch_state(state, first.expires_at, changes, source) => gone,
        }
    }

    /// Passes readings on as they come, with pings in between.
    async fn pass_readings(
        &self,
        first: Option<&TimedReading>,
        readings: &mut Readings,
    ) -> Result<Infallible, Gone> {
        let mut last = first.cloned();
        let mut ping = self.regularly();
        loop {
            tokio::select! {
                reading = readings.next() => {
                    // The first one may have come from the database, of which the hub knows nothing.
                    if last.as_ref().is_none_or(|last| reading.is_newer_than(last)) {
                        self.send_reading(&reading).await?;
                        last = Some(TimedReading::clone(&reading));
                    }
                }
                _ = ping.tick() => self.send(|| LiveEvent::Ping(Ping {})).await?,
            }
        }
    }

    /// Sends the state again whenever it has changed.
    async fn watch_state(
        &self,
        mut last: LiveState,
        mut expires_at: Option<Instant>,
        changes: &mut watch::Receiver<()>,
        source: &impl Source,
    ) -> Result<Infallible, Gone> {
        // An estimate also ends because nothing happens any more. And if the database has failed,
        // this is the next attempt.
        let mut check = self.regularly();
        loop {
            tokio::select! {
                Ok(()) = changes.changed() => {}
                _ = check.tick() => {}
                () = reached(expires_at) => {}
            }
            // If the database fails now, the regular check is the next attempt.
            expires_at = None;
            let Some(snapshot) = source.state().await else {
                continue;
            };
            expires_at = snapshot.expires_at;
            let state = LiveState::new(&snapshot);
            if state.differs_from(&last) {
                self.send(|| LiveEvent::State(state.clone())).await?;
                last = state;
            }
        }
    }

    fn regularly(&self) -> Interval {
        let period = self.hub.timing().stream_ping;
        let mut interval = interval_at(Instant::now() + period, period);
        interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
        interval
    }

    async fn send_reading(&self, reading: &TimedReading) -> Result<(), Gone> {
        self.send(|| LiveEvent::Reading(Reading::new(reading, &self.hub)))
            .await
    }

    /// Waits until there is room and only then creates the event, so that the age of a reading is
    /// right.
    async fn send(&self, event: impl FnOnce() -> LiveEvent) -> Result<(), Gone> {
        let room = self.events.reserve().await.map_err(|_| Gone)?;
        room.send(event());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    };

    use jiff::Timestamp;
    use tokio::{
        task::JoinHandle,
        time::{advance, timeout},
    };

    use super::*;
    use crate::{
        LiveTiming,
        api::{
            current::Grid,
            estimate::{Estimate, EstimateKind},
        },
        hub::ClockReference,
        presence::{ConnectionState, DeviceState},
    };

    use ConnectionState::{Connecting, Offline, Online};

    const SITE: SiteId = SiteId(1);
    const USER: UserId = UserId(1);
    const PING: Duration = Duration::from_secs(15);
    const LIMIT: Duration = Duration::from_secs(300);

    /// What the database would say.
    struct Fake {
        /// `None` if the database fails.
        state: Mutex<Option<Snapshot>>,
        is_stuck: AtomicBool,
        is_allowed: AtomicBool,
    }

    impl Source for Arc<Fake> {
        async fn state(&self) -> Option<Snapshot> {
            if self.is_stuck.load(Ordering::Relaxed) {
                std::future::pending::<()>().await;
            }
            self.state.lock().unwrap().clone()
        }

        async fn is_allowed(&self) -> bool {
            self.is_allowed.load(Ordering::Relaxed)
        }
    }

    fn state(connection: ConnectionState, seen: i64, minutes: Option<u32>) -> Snapshot {
        Snapshot {
            collector: Collector {
                connection,
                last_seen_at: Some(second(seen)),
                device: DeviceState::Found,
            },
            estimate: minutes.map(|minutes| Estimate {
                kind: EstimateKind::Empty,
                minutes,
            }),
            newest: None,
            condition: Condition::default(),
            expires_at: None,
        }
    }

    fn second(second: i64) -> Timestamp {
        Timestamp::from_second(second).unwrap()
    }

    /// A stream with a client that reads only when it is told to.
    struct World {
        hub: Hub,
        source: Arc<Fake>,
        shutdown: CancellationToken,
        /// The clock of the collector shows 1000 at the start.
        clock: ClockReference,
        events: mpsc::Receiver<LiveEvent>,
        feed: JoinHandle<()>,
    }

    impl World {
        /// The newest reading at the start is this one, if any.
        fn new(newest: Option<i64>) -> Self {
            Self::starting_with(state(Online, 0, None), newest)
        }

        fn starting_with(first: Snapshot, newest: Option<i64>) -> Self {
            let hub = Hub::new(LiveTiming::default());
            let clock = ClockReference::new(second(1000));
            let source = Arc::new(Fake {
                state: Mutex::new(Some(first.clone())),
                is_stuck: AtomicBool::new(false),
                is_allowed: AtomicBool::new(true),
            });
            let newest = newest.map(|at| {
                // From the database, so that the hub itself does not know it.
                let age = second(1000).duration_since(second(at));
                Arc::new(hub.timed(reading(at), age))
            });
            let first = Snapshot { newest, ..first };
            let (sender, events) = mpsc::channel(1);
            let shutdown = CancellationToken::new();
            let feed = Feed {
                hub: hub.clone(),
                events: sender,
            };
            let watched = Watched::new(&hub, SITE, USER);
            let (its_source, its_shutdown) = (source.clone(), shutdown.clone());
            let feed = tokio::spawn(async move {
                feed.run(watched, first, &its_source, &its_shutdown).await;
            });
            Self {
                hub,
                source,
                shutdown,
                clock,
                events,
                feed,
            }
        }

        fn publish(&self, at: i64) {
            self.hub.publish(SITE, self.clock, reading(at));
        }

        fn set_state(&self, state: Option<Snapshot>) {
            *self.source.state.lock().unwrap() = state;
        }

        /// What comes within a moment: `S` for a state, `P` for a ping and the time of a reading.
        async fn received(&mut self) -> Vec<String> {
            let mut received = Vec::new();
            while let Ok(Some(event)) = timeout(Duration::from_millis(1), self.events.recv()).await
            {
                received.push(match event {
                    LiveEvent::State(_) => "S".to_owned(),
                    LiveEvent::Ping(_) => "P".to_owned(),
                    LiveEvent::Reading(reading) => reading.ts.as_second().to_string(),
                });
            }
            received
        }

        /// Whether the stream has ended and nothing is kept for it any more.
        async fn has_ended(&self) -> bool {
            sleep(Duration::from_millis(1)).await;
            assert_eq!(self.feed.is_finished(), self.hub.viewers(SITE) == 0);
            self.feed.is_finished()
        }
    }

    fn reading(at: i64) -> crate::Reading {
        crate::Reading {
            ts: second(at),
            metrics: Default::default(),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn it_begins_with_the_state_and_the_newest_reading() {
        let mut world = World::new(Some(990));
        assert_eq!(world.received().await, ["S", "990"]);
        let mut world = World::new(None);
        assert_eq!(world.received().await, ["S"]);
    }

    #[tokio::test(start_paused = true)]
    async fn an_older_reading_never_follows_a_newer_one() {
        let mut world = World::new(Some(990));
        world.received().await;
        // The hub takes them for new, since it does not know the one from the database.
        for (published, shown) in [(980, None), (989, None), (991, Some("991")), (985, None)] {
            world.publish(published);
            let received = world.received().await;
            assert_eq!(received.first().map(String::as_str), shown, "{published}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_ping_comes_every_15_seconds() {
        let mut world = World::new(None);
        world.received().await;
        for _ in 0..3 {
            advance(PING - Duration::from_millis(100)).await;
            assert_eq!(world.received().await, [""; 0]);
            advance(Duration::from_millis(100)).await;
            assert_eq!(world.received().await, ["P"]);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_client_misses_readings_but_gets_the_present_ages() {
        let mut world = World::new(None);
        // The state waits to be taken all the time.
        for at in 1000..1005 {
            world.publish(at);
            sleep(Duration::from_secs(1)).await;
        }
        sleep(Duration::from_secs(5)).await;
        assert!(matches!(
            world.events.recv().await,
            Some(LiveEvent::State(_))
        ));
        let mut readings = Vec::new();
        while let Ok(Some(LiveEvent::Reading(reading))) =
            timeout(Duration::from_millis(1), world.events.recv()).await
        {
            readings.push((reading.ts.as_second(), reading.age_s));
        }
        // The one that was waiting for room, and then the newest.
        assert_eq!(readings, [(1000, 10), (1004, 6)]);
    }

    #[tokio::test(start_paused = true)]
    async fn the_state_is_sent_again_when_it_has_changed() {
        let mut world = World::new(None);
        world.received().await;
        let mut after = async |state: Option<Snapshot>| {
            world.set_state(state);
            world.hub.changed(SITE);
            world.received().await
        };
        let nothing = [""; 0];
        assert_eq!(after(Some(state(Online, 0, None))).await, nothing);
        assert_eq!(after(Some(state(Online, 60, None))).await, nothing);
        assert_eq!(after(Some(state(Online, 60, Some(30)))).await, ["S"]);
        assert_eq!(after(Some(state(Online, 60, Some(30)))).await, nothing);
        assert_eq!(after(Some(state(Offline, 60, Some(30)))).await, ["S"]);
        // The database fails, and then there is the same as before.
        assert_eq!(after(None).await, nothing);
        assert_eq!(after(Some(state(Offline, 60, Some(30)))).await, nothing);
        assert_eq!(after(Some(state(Online, 60, Some(30)))).await, ["S"]);
        assert_eq!(after(Some(state(Connecting, 60, None))).await, ["S"]);
        assert_eq!(after(Some(state(Offline, 60, None))).await, ["S"]);
        let with = |health_percent, grid| {
            Some(Snapshot {
                condition: Condition {
                    health_percent,
                    grid,
                },
                ..state(Offline, 60, None)
            })
        };
        let (connected, islanded) = (Some(Grid::Connected), Some(Grid::Islanded));
        assert_eq!(after(with(Some(100), connected)).await, ["S"]);
        assert_eq!(after(with(Some(100), connected)).await, nothing);
        assert_eq!(after(with(Some(99), connected)).await, ["S"]);
        assert_eq!(after(with(Some(99), islanded)).await, ["S"]);
        assert_eq!(after(with(None, None)).await, ["S"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_state_that_runs_out_is_followed_by_the_next_one_at_once() {
        const SOON: Duration = Duration::from_secs(4);
        let connecting = || Snapshot {
            expires_at: Some(Instant::now() + SOON),
            ..state(Connecting, 0, None)
        };
        let nothing = [""; 0];
        // From the beginning.
        let mut world = World::starting_with(connecting(), None);
        assert_eq!(world.received().await, ["S"]);
        world.set_state(Some(state(Offline, 0, None)));
        advance(SOON - Duration::from_millis(100)).await;
        assert_eq!(world.received().await, nothing);
        advance(Duration::from_millis(100)).await;
        assert_eq!(world.received().await, ["S"]);

        // Later on.
        world.set_state(Some(connecting()));
        world.hub.changed(SITE);
        assert_eq!(world.received().await, ["S"]);
        world.set_state(Some(state(Offline, 0, None)));
        advance(SOON).await;
        assert_eq!(world.received().await, ["S"]);

        // Again, and the database fails just then.
        world.set_state(Some(connecting()));
        world.hub.changed(SITE);
        assert_eq!(world.received().await, ["S"]);
        world.set_state(None);
        advance(SOON).await;
        assert_eq!(world.received().await, nothing);
        world.set_state(Some(state(Offline, 0, None)));
        assert_eq!(
            world.received().await,
            nothing,
            "it does not ask all the time"
        );
        advance(PING - SOON * 2).await;
        assert!(world.received().await.contains(&"S".to_owned()));
    }

    #[tokio::test(start_paused = true)]
    async fn the_state_is_also_checked_when_nothing_happens() {
        let mut world = World::new(None);
        world.received().await;
        world.set_state(Some(state(Online, 0, Some(30))));
        assert_eq!(world.received().await, [""; 0]);
        advance(PING).await;
        let mut received = world.received().await;
        received.sort();
        assert_eq!(received, ["P", "S"]);
    }

    #[tokio::test(start_paused = true)]
    async fn readings_and_pings_do_not_wait_for_the_database() {
        let mut world = World::new(None);
        world.received().await;
        world.source.is_stuck.store(true, Ordering::Relaxed);
        world.hub.changed(SITE);
        assert_eq!(world.received().await, [""; 0]);
        world.publish(1000);
        assert_eq!(world.received().await, ["1000"]);
        advance(PING).await;
        assert_eq!(world.received().await, ["P"]);
    }

    #[tokio::test(start_paused = true)]
    async fn it_ends_after_5_minutes_although_nobody_reads() {
        let world = World::new(Some(990));
        for at in 1000..1299 {
            world.publish(at);
            sleep(Duration::from_secs(1)).await;
        }
        assert!(!world.has_ended().await);
        assert_eq!(world.hub.viewers(SITE), 1);
        sleep(LIMIT - Duration::from_secs(299)).await;
        assert!(world.has_ended().await);
        // The client may still be there. It gets what was on the way and then the end.
        assert_eq!(world.events.len(), 1);
        assert!(world.events.is_closed());
    }

    #[tokio::test(start_paused = true)]
    async fn it_ends_when_the_client_is_gone() {
        let mut world = World::new(None);
        world.received().await;
        assert!(!world.has_ended().await);
        world.events.close();
        assert!(world.has_ended().await);
    }

    #[tokio::test(start_paused = true)]
    async fn it_ends_when_the_server_stops() {
        // Also if the client does not take anything.
        let world = World::new(None);
        assert!(!world.has_ended().await);
        world.shutdown.cancel();
        assert!(world.has_ended().await);
    }

    #[tokio::test(start_paused = true)]
    async fn it_ends_when_the_user_may_not_see_the_site_any_more() {
        let world = World::new(None);
        world.hub.access_changed(USER);
        assert!(!world.has_ended().await, "it is still allowed");
        world.source.is_allowed.store(false, Ordering::Relaxed);
        world.hub.access_changed(UserId(2));
        assert!(!world.has_ended().await, "somebody else");
        world.hub.access_changed(USER);
        assert!(world.has_ended().await);
    }
}
