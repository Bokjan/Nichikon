//! Looks at all homes, and writes down what is told together with the messages for those who are told.

use std::{collections::HashMap, time::Duration};

use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx as _;
use nichikon_decoder::GridConnection;
use nichikon_protocol::MAX_BACKFILL;
use sqlx::{PgConnection, PgPool};
use tracing::{debug, error, info};

use super::{
    Kind,
    judge::{Decision, Device, Home, Reading, Rules, Seen, Told, What, decide},
};
use crate::{
    CollectorId, NotificationTiming, SiteId, TOLERANCE,
    db::column,
    hub::Hub,
    presence::{CollectorRow, describe},
    push::Sender,
    server::AppState,
    token::sessions_used_after,
};

/// Clocks of collectors can differ by a minute from that of the server. The other one is for delays.
const CLOCKS: SignedDuration = SignedDuration::from_mins(1 + 1);

/// Decides what is told.
pub(crate) struct Teller {
    rules: Rules,
    /// Of the last look. Lost at a restart, and an end is told later then.
    seen: HashMap<SiteId, Seen>,
}

impl Teller {
    pub fn new(timing: &NotificationTiming, hub: &Hub) -> Self {
        Self {
            rules: Rules {
                offline_for: signed(timing.offline_for),
                over_for: signed(timing.over_for),
                // The events have their own look at how long the server knew nothing, by the same limit.
                blind_after: signed(hub.timing().start_grace),
            },
            seen: HashMap::new(),
        }
    }

    /// Looks at all homes once. Returns whether there is something to be sent.
    ///
    /// What cannot be written is decided anew at the next look.
    pub async fn run(&mut self, app: &AppState, sender: &Sender) -> sqlx::Result<bool> {
        let since = |now: Timestamp| {
            // Enough to see whether something has been over for long enough.
            let time = self.rules.over_for.saturating_add(TOLERANCE + CLOCKS);
            now.checked_sub(time).unwrap_or(Timestamp::MIN)
        };
        let (checked_at, rows) = load(&app.pool, since(app.clock.now())).await?;
        let now = app.clock.now();
        let mut before = std::mem::take(&mut self.seen);
        let mut has_messages = false;
        for row in rows {
            let site = row.site;
            // The hub is asked only now, after the database, so that a change in between is not missed.
            let mut home = row.look(&app.hub);
            home.see(&self.rules, now, before.remove(&site).unwrap_or_default());
            self.seen.insert(site, home.seen);
            // Each home for itself, so that a failure with one does not keep the others from being told.
            match self.tell(app, sender, now, checked_at, site, home).await {
                Ok(told) => {
                    for (decision, messages) in told {
                        log(site, &decision, messages);
                        has_messages |= messages.is_some_and(|messages| messages > 0);
                    }
                }
                Err(error) if is_passing(&error) => {
                    debug!(site = site.0, %error, "deciding again what is told");
                }
                Err(error) => error!(site = site.0, %error, "cannot store what is told"),
            }
        }
        Ok(has_messages)
    }

    /// Decides about one home, and writes that down. Returns what was decided and how many messages there are, or
    /// `None` if it was decided before.
    async fn tell(
        &self,
        app: &AppState,
        sender: &Sender,
        now: Timestamp,
        checked_at: Timestamp,
        site: SiteId,
        mut home: Home,
    ) -> sqlx::Result<Vec<(Decision, Option<u64>)>> {
        let mut decisions = decide(&self.rules, now, checked_at, &home);
        let is_over_by_readings = |decision: &Decision| {
            matches!(decision.kind, Kind::Fault | Kind::Islanded)
                && matches!(decision.what, What::End { .. })
        };
        if decisions.iter().any(is_over_by_readings) {
            // It can have been over for much longer, if the readings about that were sent later. That is rare
            // enough to look at all that a collector can send.
            let since = signed(MAX_BACKFILL).saturating_add(CLOCKS);
            let since = now.checked_sub(since).unwrap_or(Timestamp::MIN);
            let readings = readings(&app.pool, since, Some(site)).await?;
            home.readings = readings.into_iter().map(|(_, reading)| reading).collect();
            decisions = decide(&self.rules, now, checked_at, &home);
        }
        if decisions.is_empty() {
            return Ok(Vec::new());
        }
        let messages = store(&app.pool, sender, now, site, &decisions).await?;
        Ok(decisions.into_iter().zip(messages).collect())
    }
}

fn signed(time: Duration) -> SignedDuration {
    SignedDuration::try_from(time).unwrap_or(SignedDuration::MAX)
}

/// `messages` is `None` if another server has decided the same before.
fn log(site: SiteId, decision: &Decision, messages: Option<u64>) {
    let (site, kind) = (site.0, decision.kind.column());
    let Some(messages) = messages else {
        return;
    };
    match decision.what {
        What::Start { since, .. } => {
            info!(site, kind, %since, messages, "telling that something has begun");
        }
        What::End { at } => info!(site, kind, %at, messages, "telling that something is over"),
        What::Forget => debug!(site, kind, "forgetting what was told"),
    }
}

/// Whether somebody else was just changing a login, a membership or a browser that this is about.
fn is_passing(error: &sqlx::Error) -> bool {
    let code = error.as_database_error().and_then(|error| error.code());
    // No lock in time, a deadlock, and a row that has been deleted in between.
    matches!(code.as_deref(), Some("55P03" | "40P01" | "23503"))
}

/// What the database knows about a home.
struct Row {
    site: SiteId,
    device: Option<Device>,
    offline_since: Option<Timestamp>,
    missing_since: Option<Timestamp>,
    collectors: Vec<(CollectorId, CollectorRow)>,
    readings: Vec<Reading>,
    told: Vec<Told>,
}

impl Row {
    /// Adds what the hub knows.
    fn look(self, hub: &Hub) -> Home {
        let collector = describe(hub, self.collectors).collector;
        Home {
            device: self.device,
            connection: collector.connection,
            device_state: collector.device,
            has_collector: collector.last_seen_at.is_some(),
            has_just_come_back: false,
            seen: Seen::default(),
            offline_since: self.offline_since,
            missing_since: self.missing_since,
            readings: self.readings,
            told: self.told,
        }
    }
}

/// Up to when it is known how the homes were, and all homes with their readings since a moment.
async fn load(pool: &PgPool, since: Timestamp) -> sqlx::Result<(Timestamp, Vec<Row>)> {
    let checked_at = sqlx::query_scalar!("SELECT checked_at FROM event_recording")
        .fetch_one(pool)
        .await?;
    let homes = sqlx::query!(
        r#"SELECT s.id, device.id AS "device?", device.bound_at AS "bound_at?",
                  offline.started_at AS "offline_since?", missing.started_at AS "missing_since?"
           FROM sites s
           LEFT JOIN devices device ON device.site_id = s.id AND device.released_at IS NULL
           LEFT JOIN site_events offline ON offline.site_id = s.id AND offline.ended_at IS NULL
               AND offline.kind = 'collector_offline'
           LEFT JOIN site_events missing ON missing.site_id = s.id AND missing.ended_at IS NULL
               AND missing.kind = 'device_not_found'
           ORDER BY s.id"#
    )
    .fetch_all(pool)
    .await?;
    let mut homes: Vec<_> = homes
        .into_iter()
        .map(|row| Row {
            site: SiteId(row.id),
            device: row.device.zip(row.bound_at).map(|(id, since)| Device {
                id,
                since: since.into(),
            }),
            offline_since: row.offline_since.map(Into::into),
            missing_since: row.missing_since.map(Into::into),
            collectors: Vec::new(),
            readings: Vec::new(),
            told: Vec::new(),
        })
        .collect();
    let numbers = homes
        .iter()
        .enumerate()
        .map(|(index, home)| (home.site.0, index));
    let numbers: HashMap<i64, usize> = numbers.collect();

    let collectors = sqlx::query!(
        "SELECT site_id, id, last_seen_at, device_state, device_state_at FROM collectors
         WHERE revoked_at IS NULL"
    )
    .fetch_all(pool)
    .await?;
    for row in collectors {
        if let Some(index) = numbers.get(&row.site_id) {
            let known = CollectorRow {
                last_seen_at: row.last_seen_at.map(Into::into),
                device_state: row.device_state,
                device_state_at: row.device_state_at.map(Into::into),
            };
            homes[*index].collectors.push((CollectorId(row.id), known));
        }
    }

    for (site, reading) in readings(pool, since, None).await? {
        if let Some(index) = numbers.get(&site) {
            homes[*index].readings.push(reading);
        }
    }

    let told = sqlx::query!("SELECT site_id, kind, device_id FROM told_events")
        .fetch_all(pool)
        .await?;
    for row in told {
        let kind = Kind::from_column(&row.kind);
        if let (Some(index), Some(kind)) = (numbers.get(&row.site_id), kind) {
            homes[*index].told.push(Told {
                kind,
                device: row.device_id,
            });
        }
    }
    Ok((checked_at.into(), homes))
}

/// The readings of all homes or one since a moment, with the home, the newest one first.
///
/// How far the clock of the collector is ahead is known only of the newest one, and is taken to be the same before.
async fn readings(
    pool: &PgPool,
    since: Timestamp,
    site: Option<SiteId>,
) -> sqlx::Result<Vec<(i64, Reading)>> {
    let rows = sqlx::query!(
        r#"SELECT reading.site_id, reading.ts,
                  latest.taken_at - (latest.ts - reading.ts) AS "taken_at!",
                  reading.fault, reading.fault_code, reading.grid_connection
           FROM site_latest latest
           JOIN samples_1m reading ON reading.site_id = latest.site_id AND reading.ts <= latest.ts
           WHERE reading.ts > $1 AND ($2::bigint IS NULL OR latest.site_id = $2)
           ORDER BY reading.site_id, reading.ts DESC"#,
        since.to_sqlx(),
        site.map(|site| site.0)
    )
    .fetch_all(pool)
    .await?;
    let readings = rows.into_iter().map(|row| {
        let connection = row.grid_connection.and_then(column::to_connection);
        let reading = Reading {
            ts: row.ts.into(),
            taken_at: row.taken_at.into(),
            fault: row.fault,
            code: row.fault_code,
            islanded: connection.map(GridConnection::is_islanded),
        };
        (row.site_id, reading)
    });
    Ok(readings.collect())
}

/// Writes everything that was decided about a home, or nothing. Returns for each how many messages there are
/// to be sent, or `None` if it was decided before.
async fn store(
    pool: &PgPool,
    sender: &Sender,
    now: Timestamp,
    site: SiteId,
    decisions: &[Decision],
) -> sqlx::Result<Vec<Option<u64>>> {
    let mut tx = pool.begin().await?;
    // A logout deletes the browser and then its messages, and this goes the other way. Whoever waits for the
    // other one here gives up long before PostgreSQL would make one of them fail, which could be the logout.
    sqlx::query!("SET LOCAL lock_timeout = '100ms'")
        .execute(&mut *tx)
        .await?;
    let mut counts = Vec::new();
    for Decision { kind, what } in decisions {
        counts.push(match *what {
            What::Start {
                since,
                code,
                device,
            } => {
                let is_new = begin(&mut tx, now, site, *kind, device).await?;
                match is_new {
                    true => Some(tell_start(&mut tx, sender, now, site, *kind, since, code).await?),
                    false => None,
                }
            }
            What::End { at } => tell_end(&mut tx, now, site, *kind, at).await?,
            What::Forget => {
                finish(&mut tx, site, *kind).await?;
                sqlx::query!(
                    "DELETE FROM push_messages WHERE site_id = $1 AND kind = $2",
                    site.0,
                    kind.column()
                )
                .execute(&mut *tx)
                .await?;
                Some(0)
            }
        });
    }
    tx.commit().await?;
    Ok(counts)
}

/// Returns `false` if it goes on already.
async fn begin(
    connection: &mut PgConnection,
    now: Timestamp,
    site: SiteId,
    kind: Kind,
    device: Option<i64>,
) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "INSERT INTO told_events (site_id, kind, device_id, told_at) VALUES ($1, $2, $3, $4)
         ON CONFLICT DO NOTHING",
        site.0,
        kind.column(),
        device,
        now.to_sqlx()
    )
    .execute(connection)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Returns `false` if it does not go on any more.
async fn finish(connection: &mut PgConnection, site: SiteId, kind: Kind) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "DELETE FROM told_events WHERE site_id = $1 AND kind = $2",
        site.0,
        kind.column()
    )
    .execute(connection)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Makes a message for everybody who is to be told now.
async fn tell_start(
    connection: &mut PgConnection,
    sender: &Sender,
    now: Timestamp,
    site: SiteId,
    kind: Kind,
    since: Timestamp,
    code: Option<i32>,
) -> sqlx::Result<u64> {
    // If it has not been sent yet that the last time was over, that is no news any more.
    sqlx::query!(
        "DELETE FROM push_messages WHERE site_id = $1 AND kind = $2",
        site.0,
        kind.column()
    )
    .execute(&mut *connection)
    .await?;
    let result = sqlx::query!(
        "INSERT INTO push_messages (site_id, kind, subscription_id, user_id, event_at, fault_code,
                                    decided_at, next_attempt_at)
         SELECT member.site_id, $2, browser.id, member.user_id, $3, $4, $5, $5
         FROM usable_push_subscriptions($6, $7) browser
         JOIN site_members member ON member.user_id = browser.user_id
         WHERE member.site_id = $1 AND wants_notification(member, $2)",
        site.0,
        kind.column(),
        since.to_sqlx(),
        code,
        now.to_sqlx(),
        sender.public_key(),
        sessions_used_after(now).to_sqlx()
    )
    .execute(connection)
    .await?;
    Ok(result.rows_affected())
}

/// Puts the end in the place of the start for everybody who was told of that. `None` if it is over already.
async fn tell_end(
    connection: &mut PgConnection,
    now: Timestamp,
    site: SiteId,
    kind: Kind,
    at: Timestamp,
) -> sqlx::Result<Option<u64>> {
    if !finish(&mut *connection, site, kind).await? {
        return Ok(None);
    }
    // A start that nobody can have got yet is not sent any more.
    sqlx::query!(
        "DELETE FROM push_messages WHERE site_id = $1 AND kind = $2 AND NOT may_have_arrived",
        site.0,
        kind.column()
    )
    .execute(&mut *connection)
    .await?;
    let result = sqlx::query!(
        "UPDATE push_messages
         SET id = DEFAULT, is_end = true, event_at = $3, fault_code = NULL, decided_at = $4,
             next_attempt_at = $4, first_attempt_at = NULL, attempts = 0, may_have_arrived = false
         WHERE site_id = $1 AND kind = $2",
        site.0,
        kind.column(),
        at.to_sqlx(),
        now.to_sqlx()
    )
    .execute(connection)
    .await?;
    Ok(Some(result.rows_affected()))
}
