//! Sends the messages that are written down, until each is sent or given up.
//!
//! * A browser gets one message at a time. So the end cannot overtake a start that is still on its way.
//! * A push service that hangs holds up only itself, because each has [turns](Sender::turn) of its own. All of
//!   them together use one connection to the database, so that those for the collectors stay free.
//! * That a message may have arrived is written down before it is sent, and what became of it afterwards. If the
//!   program ends in between, it is sent again after the next start.
//! * That a collector is offline is not said while one is there, see [`Courier::is_held_back`].

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx as _;
use tokio::{
    select,
    sync::{Mutex, Notify},
    task::{Id, JoinError, JoinSet},
    time::{sleep, timeout},
};
use tracing::{error, info, warn};

use super::{
    Kind,
    texts::{Facts, Text},
};
use crate::{
    NotificationTiming, SiteId,
    presence::{self, ConnectionState},
    push::{Address, BrowserKeys, Message, Notification, Outcome, Sender, Subscription},
    rollup::calendar,
    server::AppState,
    subscriptions,
    token::sessions_used_after,
};

/// Sends what the [`Teller`](super::Teller) has written down.
pub(crate) struct Courier {
    app: AppState,
    sender: Arc<Sender>,
    timing: NotificationTiming,
    /// Time for what is on its way when the server stops.
    farewell: Duration,
    /// Lets only one message at a time use the database.
    database: Mutex<()>,
}

/// A message that is to be sent now.
struct Due {
    id: i64,
    subscription: i64,
    site: SiteId,
    kind: Kind,
    is_end: bool,
    decided_at: Timestamp,
    first_attempt_at: Option<Timestamp>,
    attempts: i32,
    /// Because of an earlier attempt.
    may_have_arrived: bool,
    address: String,
}

/// A message that may be sent, and all that it takes.
struct Permitted {
    to: Subscription,
    message: Message,
}

/// What an attempt has left behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Attempt {
    /// It is written down what became of the message, so it is not due now, or it is gone.
    Over,
    /// Nothing is written down, so the message is still due.
    Nothing,
}

/// What is done with a message after an attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    /// Nothing more is sent. If it was a start and may have arrived, the end is told later.
    Done { may_have_arrived: bool },
    Again {
        at: Timestamp,
        may_have_arrived: bool,
    },
}

impl Courier {
    pub fn new(
        app: AppState,
        sender: Arc<Sender>,
        timing: NotificationTiming,
        farewell: Duration,
    ) -> Self {
        Self {
            app,
            sender,
            timing,
            farewell,
            database: Mutex::default(),
        }
    }

    /// Runs until the server stops. `new` says that there are new messages.
    pub async fn run(self, new: Arc<Notify>) {
        let courier = Arc::new(self);
        let shutdown = courier.app.shutdown.clone();
        let mut running = JoinSet::new();
        // The browsers to which something is on its way.
        let mut busy: HashMap<Id, i64> = HashMap::new();
        while let Some(due) = shutdown.run_until_cancelled(courier.due()).await {
            match due {
                Ok(due) => {
                    let mut taken: HashSet<i64> = busy.values().copied().collect();
                    for due in due {
                        let subscription = due.subscription;
                        if taken.insert(subscription) {
                            let courier = Arc::clone(&courier);
                            let task = running.spawn(async move { courier.attempt(due).await });
                            busy.insert(task.id(), subscription);
                        }
                    }
                }
                Err(error) => error!(%error, "cannot look for notifications to be sent"),
            }
            select! {
                () = shutdown.cancelled() => break,
                () = new.notified() => {}
                () = sleep(courier.timing.interval) => {}
                Some(ended) = running.join_next_with_id() => {
                    courier.free(&mut running, &mut busy, ended);
                }
            }
            while let Some(ended) = running.try_join_next_with_id() {
                courier.free(&mut running, &mut busy, ended);
            }
        }
        // Whatever is sent and not written down is sent again. What waits for its turn ends by itself.
        let rest = async { while running.join_next().await.is_some() {} };
        if timeout(courier.farewell, rest).await.is_err() {
            info!("some notifications are sent again after the next start");
        }
    }

    /// The browser of an attempt that has ended can get the next message.
    ///
    /// If the attempt has written nothing, for whatever reason, the message is still due and would be tried again
    /// at once, and so on without a pause. So the browser stays busy for a while then.
    fn free(
        self: &Arc<Self>,
        running: &mut JoinSet<Attempt>,
        busy: &mut HashMap<Id, i64>,
        ended: Result<(Id, Attempt), JoinError>,
    ) {
        let (id, attempt) = ended.unwrap_or_else(|error| (error.id(), Attempt::Nothing));
        let Some(subscription) = busy.remove(&id) else {
            return;
        };
        if attempt == Attempt::Nothing {
            let courier = Arc::clone(self);
            let pause = running.spawn(async move {
                let pause = sleep(courier.timing.interval);
                courier.app.shutdown.run_until_cancelled(pause).await;
                Attempt::Over
            });
            busy.insert(pause.id(), subscription);
        }
    }

    /// All that has to be sent now, in the order in which it was decided. Also what is too old.
    async fn due(&self) -> sqlx::Result<Vec<Due>> {
        let now = self.app.clock.now();
        let rows = sqlx::query!(
            "SELECT message.id, subscription_id, site_id, kind, is_end, decided_at, first_attempt_at,
                    attempts, may_have_arrived, browser.address
             FROM push_messages message
             JOIN push_subscriptions browser ON browser.id = message.subscription_id
             WHERE next_attempt_at IS NOT NULL AND (next_attempt_at <= $1 OR decided_at <= $2)
             ORDER BY message.id",
            now.to_sqlx(),
            before(now, self.timing.validity).to_sqlx()
        )
        .fetch_all(&self.app.pool)
        .await?;
        let all = rows.into_iter().filter_map(|row| {
            Some(Due {
                id: row.id,
                subscription: row.subscription_id,
                site: SiteId(row.site_id),
                kind: Kind::from_column(&row.kind)?,
                is_end: row.is_end,
                decided_at: row.decided_at.into(),
                first_attempt_at: row.first_attempt_at.map(Into::into),
                attempts: row.attempts,
                may_have_arrived: row.may_have_arrived,
                address: row.address,
            })
        });
        // What is held back must not keep the same browser from getting something else.
        let mut due = Vec::new();
        for one in all {
            if !self.is_held_back(&one).await? {
                due.push(one);
            }
        }
        Ok(due)
    }

    /// Whether a message says that a collector is offline although one is connected or expected back. If the
    /// internet of the server itself had failed, every home would be reported otherwise, once it is back.
    ///
    /// It waits until the collector is offline again, or until it is decided that this is over, which removes it.
    /// One that may have arrived is not held back, because its end is told as well.
    async fn is_held_back(&self, due: &Due) -> sqlx::Result<bool> {
        if due.kind != Kind::CollectorOffline || due.is_end || due.may_have_arrived {
            return Ok(false);
        }
        let _turn = self.database.lock().await;
        let known = presence::collector(&self.app, due.site).await?;
        Ok(known.collector.connection != ConnectionState::Offline)
    }

    /// Makes one attempt.
    async fn attempt(&self, due: Due) -> Attempt {
        let given_up = Next::Done {
            may_have_arrived: due.may_have_arrived,
        };
        let Ok(address) = self.sender.address(&due.address) else {
            due.warn(
                "a notification is given up, because its push service is not accepted any more",
            );
            return self.settle(&due, given_up).await;
        };
        // It can be a long time until then, so everything else comes after it.
        let turn = select! {
            biased;
            () = self.app.shutdown.cancelled() => return Attempt::Nothing,
            turn = self.sender.turn(&address) => turn,
        };
        let now = self.app.clock.now();
        let Some(ttl) = left(self.timing.validity, due.decided_at, now) else {
            due.warn("a notification is given up, because it is too old");
            return self.settle(&due, given_up).await;
        };
        match self.is_held_back(&due).await {
            Ok(false) => {}
            Ok(true) => return Attempt::Nothing,
            Err(error) => {
                error!(id = due.id, %error, "cannot find out whether a collector is back");
                return Attempt::Nothing;
            }
        }
        let permitted = match self.permit(&due, now, ttl).await {
            Ok(Some(Ok(permitted))) => permitted,
            Ok(Some(Err(error))) => {
                let (id, site) = (due.id, due.site.0);
                error!(id, site, %error, "a notification is given up, because it cannot be made");
                return self.settle(&due, given_up).await;
            }
            Ok(None) => return Attempt::Over,
            Err(error) => {
                error!(id = due.id, %error, "cannot prepare a notification");
                return Attempt::Nothing;
            }
        };
        let Permitted { to, message } = permitted;
        let outcome = self.sender.send_now(turn, &to, &message).await;
        due.log(to.address.host(), &outcome);
        if outcome == Outcome::Gone {
            // The messages go with it. If the browser has just registered another address, they go there.
            return self
                .write(|| self.remove(due.subscription, &to.address))
                .await;
        }
        let next = next(&self.timing, &due, self.app.clock.now(), &outcome);
        if matches!(next, Next::Done { .. }) && outcome != Outcome::Accepted {
            due.warn("a notification is given up");
        }
        self.settle(&due, next).await
    }

    /// Asks whether the message may still be sent, and writes down that it is. If it may not, it is removed.
    ///
    /// The inner error is about the message itself.
    async fn permit(
        &self,
        due: &Due,
        now: Timestamp,
        ttl: Duration,
    ) -> sqlx::Result<Option<anyhow::Result<Permitted>>> {
        let _turn = self.database.lock().await;
        let row = sqlx::query!(
            r#"UPDATE push_messages message
               SET may_have_arrived = true, attempts = attempts + 1,
                   first_attempt_at = coalesce(first_attempt_at, $4), next_attempt_at = $5
               FROM usable_push_subscriptions($2, $3) browser, site_members member, sites site
               WHERE message.id = $1 AND next_attempt_at IS NOT NULL
                 AND browser.id = message.subscription_id AND browser.user_id = message.user_id
                 AND member.site_id = message.site_id AND member.user_id = message.user_id
                 AND wants_notification(member, message.kind)
                 AND site.id = message.site_id
               RETURNING message.event_at, message.fault_code, site.name, site.timezone,
                         browser.address AS "address!", browser.browser_key AS "browser_key!",
                         browser.browser_secret AS "browser_secret!", browser.origin AS "origin!""#,
            due.id,
            self.sender.public_key(),
            sessions_used_after(now).to_sqlx(),
            now.to_sqlx(),
            // Counts only after a crash.
            after(now, pause(&self.timing, due.attempts)).to_sqlx()
        )
        .fetch_optional(&self.app.pool)
        .await?;
        let Some(row) = row else {
            let removed = sqlx::query!("DELETE FROM push_messages WHERE id = $1", due.id)
                .execute(&self.app.pool)
                .await?;
            // Otherwise it has been replaced or removed in the meantime.
            if removed.rows_affected() == 1 {
                let (id, site, kind) = (due.id, due.site.0, due.kind.column());
                info!(
                    id,
                    site, kind, "a notification is not sent, because it is not wanted any more"
                );
            }
            return Ok(None);
        };
        let facts = Facts {
            kind: due.kind,
            is_end: due.is_end,
            event_at: row.event_at.into(),
            code: row.fault_code,
            decided_at: due.decided_at,
        };
        let zone = calendar::zone_of(due.site, &row.timezone);
        let text = Text::new(&facts, &row.name, &zone);
        let tag = due.kind.tag(due.site);
        let notification = Notification {
            title: &text.title,
            body: &text.body,
            navigate: &format!("{}/sites/{}/notices", row.origin, due.site.0),
            tag: &tag,
        };
        let make = || {
            let keys = BrowserKeys::restore(&row.browser_key, &row.browser_secret);
            Ok(Permitted {
                to: Subscription {
                    address: self.sender.address(&row.address)?,
                    keys: keys.ok_or_else(|| anyhow::anyhow!("the keys cannot be read"))?,
                },
                message: Message::new(notification.to_text(), tag.clone(), ttl)?,
            })
        };
        Ok(Some(make()))
    }

    async fn settle(&self, due: &Due, next: Next) -> Attempt {
        self.write(|| self.try_settle(due, next)).await
    }

    /// Does nothing if the end has taken the place of the start in the meantime.
    async fn try_settle(&self, due: &Due, next: Next) -> sqlx::Result<()> {
        let query = match next {
            Next::Done {
                may_have_arrived: true,
            } if !due.is_end => sqlx::query!(
                "UPDATE push_messages SET next_attempt_at = NULL, may_have_arrived = true WHERE id = $1",
                due.id
            ),
            Next::Done { .. } => sqlx::query!("DELETE FROM push_messages WHERE id = $1", due.id),
            Next::Again {
                at,
                may_have_arrived,
            } => sqlx::query!(
                "UPDATE push_messages SET next_attempt_at = $2, may_have_arrived = $3 WHERE id = $1",
                due.id,
                at.to_sqlx(),
                may_have_arrived
            ),
        };
        query.execute(&self.app.pool).await?;
        Ok(())
    }

    async fn remove(&self, subscription: i64, address: &Address) -> sqlx::Result<()> {
        subscriptions::remove_gone(&self.app.pool, subscription, address).await
    }

    /// Writes down what became of a message. If that fails, it is tried until the server stops, since the
    /// message would be sent again otherwise.
    async fn write<F: Future<Output = sqlx::Result<()>>>(&self, write: impl Fn() -> F) -> Attempt {
        let mut has_failed = false;
        loop {
            let result = {
                let _turn = self.database.lock().await;
                write().await
            };
            let Err(error) = result else {
                return Attempt::Over;
            };
            if !has_failed {
                error!(%error, "cannot write down what became of a notification");
            }
            has_failed = true;
            let pause = sleep(self.timing.interval);
            if self.app.shutdown.run_until_cancelled(pause).await.is_none() {
                return Attempt::Nothing;
            }
        }
    }
}

impl Due {
    fn warn(&self, text: &'static str) {
        let (id, site, kind) = (self.id, self.site.0, self.kind.column());
        warn!(id, site, kind, is_end = self.is_end, "{text}");
    }

    fn log(&self, host: &str, outcome: &Outcome) {
        let (id, site, kind) = (self.id, self.site.0, self.kind.column());
        let (subscription, is_end) = (self.subscription, self.is_end);
        match outcome {
            Outcome::Accepted => {
                info!(
                    id,
                    site, kind, is_end, subscription, host, "notification sent"
                );
            }
            Outcome::Gone => info!(
                id,
                site, kind, subscription, host, "the push service does not know a browser any more"
            ),
            Outcome::Later { status, reason, .. } | Outcome::Refused { status, reason } => {
                let reason = reason.as_ref().map(ToString::to_string);
                let reason = reason.unwrap_or_default();
                warn!(
                    id,
                    site,
                    kind,
                    subscription,
                    host,
                    status,
                    reason,
                    "a push service has not taken a notification"
                );
            }
            Outcome::Unreachable(cause) => warn!(
                id,
                site, kind, subscription, host, %cause, "a push service cannot be reached"
            ),
        }
    }
}

/// What to do after an attempt that has ended at `now`.
fn next(timing: &NotificationTiming, due: &Due, now: Timestamp, outcome: &Outcome) -> Next {
    // An answer with an error says that the message was not taken.
    let is_maybe_there = match outcome {
        Outcome::Accepted => true,
        Outcome::Unreachable(cause) => cause.may_have_arrived(),
        Outcome::Gone | Outcome::Later { .. } | Outcome::Refused { .. } => false,
    };
    let may_have_arrived = due.may_have_arrived || is_maybe_there;
    let asked = match outcome {
        Outcome::Later { after, .. } => after.unwrap_or_default(),
        Outcome::Unreachable(_) => Duration::ZERO,
        Outcome::Accepted | Outcome::Gone | Outcome::Refused { .. } => {
            return Next::Done { may_have_arrived };
        }
    };
    let at = after(now, asked.max(pause(timing, due.attempts)));
    let is_in_time = left(timing.patience, due.first_attempt_at.unwrap_or(now), at).is_some()
        && left(timing.validity, due.decided_at, at).is_some();
    match is_in_time {
        true => Next::Again {
            at,
            may_have_arrived,
        },
        false => Next::Done { may_have_arrived },
    }
}

/// The pause after an attempt, when there were so many before it.
fn pause(timing: &NotificationTiming, attempts: i32) -> Duration {
    let factor = 2_u32.saturating_pow(attempts.max(0).cast_unsigned());
    let pause = timing.first_pause.saturating_mul(factor);
    pause.min(timing.longest_pause)
}

/// What is left at `now` of a time that began at `since`. `None` if nothing is. If the clock was set back, all of
/// it is left.
fn left(time: Duration, since: Timestamp, now: Timestamp) -> Option<Duration> {
    let passed = Duration::try_from(now.duration_since(since)).unwrap_or_default();
    time.checked_sub(passed).filter(|left| !left.is_zero())
}

fn after(now: Timestamp, time: Duration) -> Timestamp {
    let time = SignedDuration::try_from(time).unwrap_or(SignedDuration::MAX);
    now.checked_add(time).unwrap_or(Timestamp::MAX)
}

fn before(now: Timestamp, time: Duration) -> Timestamp {
    let time = SignedDuration::try_from(time).unwrap_or(SignedDuration::MAX);
    now.checked_sub(time).unwrap_or(Timestamp::MIN)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        LoginLimits,
        push::{Cause, PushServices, VapidKey},
    };

    fn ts(second: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + second).unwrap()
    }

    fn due(attempts: i32, first: Option<i64>, may_have_arrived: bool) -> Due {
        Due {
            id: 1,
            subscription: 1,
            site: SiteId(1),
            kind: Kind::Fault,
            is_end: false,
            decided_at: ts(0),
            first_attempt_at: first.map(ts),
            attempts,
            may_have_arrived,
            address: String::new(),
        }
    }

    fn later(after: Option<u64>) -> Outcome {
        Outcome::Later {
            status: 503,
            after: after.map(Duration::from_secs),
            reason: None,
        }
    }

    /// After an attempt at this second, the second of the next one.
    fn again(due: &Due, now: i64, outcome: &Outcome) -> Option<i64> {
        match next(&NotificationTiming::default(), due, ts(now), outcome) {
            Next::Again { at, .. } => Some(at.as_second() - ts(0).as_second()),
            Next::Done { .. } => None,
        }
    }

    #[test]
    fn pauses_grow_and_are_as_long_as_the_push_service_asks() {
        for (attempts, now, after, expected) in [
            (0, 0, None, Some(15)),
            (1, 15, None, Some(45)),
            (2, 45, None, Some(105)),
            (0, 0, Some(5), Some(15)),
            (0, 0, Some(600), Some(600)),
            (5, 465, None, Some(945)),
            // From here on, they are all as long.
            (6, 945, None, Some(1545)),
            (7, 1545, None, Some(2145)),
            (9, 2745, None, Some(3345)),
            (10, 3345, None, None),
            (7, 1545, Some(900), Some(2445)),
            // An hour is over, or would be.
            (3, 3500, None, None),
            (0, 0, Some(3599), Some(3599)),
            (0, 0, Some(3600), None),
            (1000, 0, None, Some(600)),
        ] {
            let due = due(attempts, Some(0), false);
            assert_eq!(
                again(&due, now, &later(after)),
                expected,
                "{attempts} {after:?}"
            );
        }
        // The hour begins with the first attempt, and the day with the decision.
        assert_eq!(
            again(&due(0, None, false), 50_000, &later(None)),
            Some(50_015)
        );
        assert_eq!(again(&due(0, None, false), 86_390, &later(None)), None);
        let unreachable = Outcome::Unreachable(Cause::Name);
        assert_eq!(again(&due(0, None, false), 0, &unreachable), Some(15));
        let refused = Outcome::Refused {
            status: 403,
            reason: None,
        };
        assert_eq!(again(&due(0, None, false), 0, &refused), None);
    }

    #[test]
    fn it_is_remembered_whether_a_message_may_have_arrived() {
        for (outcome, expected) in [
            (Outcome::Accepted, true),
            (Outcome::Unreachable(Cause::Timeout), true),
            (Outcome::Unreachable(Cause::Answer), true),
            // Nothing of the message was sent.
            (Outcome::Unreachable(Cause::Name), false),
            (Outcome::Unreachable(Cause::NotPublic), false),
            (Outcome::Unreachable(Cause::Connection), false),
            (Outcome::Unreachable(Cause::ConnectionTimeout), false),
            (Outcome::Unreachable(Cause::Tls), false),
            (Outcome::Unreachable(Cause::Cryptography), false),
            (later(None), false),
        ] {
            for before in [false, true] {
                let due = due(0, None, before);
                let next = next(&NotificationTiming::default(), &due, ts(0), &outcome);
                let (Next::Again {
                    may_have_arrived, ..
                }
                | Next::Done { may_have_arrived }) = next;
                assert_eq!(may_have_arrived, expected || before, "{outcome:?}");
            }
        }
    }

    /// Whatever the reason is, even one that nobody has thought of.
    #[tokio::test(start_paused = true)]
    async fn a_browser_waits_after_an_attempt_that_has_written_nothing() {
        let app = AppState::without_database(LoginLimits::default());
        let key = VapidKey::parse(&VapidKey::generate().unwrap()).unwrap();
        let sender = Sender::new(Arc::new(key), PushServices::default(), app.clock);
        let timing = NotificationTiming::default();
        let courier = Arc::new(Courier::new(app, Arc::new(sender), timing, Duration::ZERO));
        let (mut running, mut busy) = (JoinSet::new(), HashMap::new());
        let over = running.spawn(async { Attempt::Over }).id();
        let nothing = running.spawn(async { Attempt::Nothing }).id();
        let broken = running.spawn(async { panic!("on purpose") }).id();
        busy.extend([(over, 1), (nothing, 2), (broken, 3)]);
        let start = tokio::time::Instant::now();
        for _ in 0..3 {
            let ended = running.join_next_with_id().await.unwrap();
            courier.free(&mut running, &mut busy, ended);
        }
        assert_eq!(
            busy.values().copied().collect::<HashSet<_>>(),
            [2, 3].into()
        );
        assert_eq!(start.elapsed(), Duration::ZERO);
        while let Some(ended) = running.join_next_with_id().await {
            courier.free(&mut running, &mut busy, ended);
        }
        assert!(busy.is_empty());
        assert!((timing.interval..timing.interval * 2).contains(&start.elapsed()));
    }

    #[test]
    fn a_message_is_of_use_for_a_day() {
        let day = Duration::from_secs(86_400);
        let left = |now| left(day, ts(0), ts(now)).map(|left| left.as_secs());
        assert_eq!(left(0), Some(86_400));
        assert_eq!(left(3600), Some(82_800));
        assert_eq!(left(86_400), None);
        assert_eq!(left(100_000), None);
        // The clock was set back.
        assert_eq!(left(-100), Some(86_400));
    }
}
