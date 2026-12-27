//! What users should know of that has happened in a home, and what of it is new to them.
//!
//! Disconnections and a device that did not answer have been [recorded](crate::events). Faults and times
//! without the grid are found in the readings, in the same way as by [`periods`]. So those that are sent
//! later change what is said about them.
//!
//! # Two lists
//!
//! The first one has everything that was still the case within the last days, to the minute. The other one
//! has what ended before, and is as coarse as [`periods`] is for so long a time. Whatever crosses the
//! boundary is only in the first one, with its real start.
//!
//! # New to a user
//!
//! For each member of a home there are two marks. A recorded event is new if it was written after the first
//! one. One from the readings is new if it started after the second one, which is the time of a reading and
//! not of the clock: a time without the grid is often sent only hours later. So nothing is new again
//! when it ends.

use axum::{
    Json,
    extract::{FromRequestParts, State},
    http::{StatusCode, request::Parts},
};
use jiff::{SignedDuration, Timestamp, ToSpan as _, civil::Date, tz::TimeZone};
use jiff_sqlx::ToSqlx as _;
use nichikon_decoder::GridConnection;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use tracing::error;
use utoipa::ToSchema;

use super::{
    access::{self, SiteAccess},
    error::{ApiError, ErrorBody, ErrorCode},
    extent,
    period::{Dates, last_full_minute, parameter, parse_date},
    periods::{self, MAX_DAYS_BY_MINUTE, MAX_PER_KIND, Run, Section, keep_newest},
    sites::NOBODY,
    tier::{self, Tier},
};
use crate::{SiteId, TOLERANCE, UserId, db, events, rollup::calendar, server::AppState};

const MINUTE: SignedDuration = SignedDuration::from_mins(1);

/// What has happened in a home.
#[derive(Debug, Serialize, ToSchema)]
pub struct Events {
    /// The newest start first.
    events: Vec<Event>,
    /// Kinds that have more events than fit into an answer. Only the newest 500 of each are listed.
    truncated: Vec<EventKind>,
    /// To be given as `before`, to get what ended before this day. `null` if there is nothing before it, and in
    /// the answer about that.
    #[schema(required, value_type = Option<String>, format = Date)]
    older_before: Option<Date>,
    /// Since when `collector_offline` and `device_not_found` are recorded. Nothing is known about them
    /// before.
    #[schema(value_type = String, format = DateTime)]
    recorded_since: Timestamp,
    /// To be sent back once the user has seen the list. `null` in an answer about what is older.
    #[schema(required)]
    seen: Option<Seen>,
}

/// Something that has happened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Event {
    kind: EventKind,
    #[schema(value_type = String, format = DateTime)]
    start: Timestamp,
    /// `null` as long as it goes on. If it is not known how it went on, the last moment at which it was
    /// still the case, or the end of the last step if `step_s` is more than 60.
    #[schema(required, value_type = Option<String>, format = DateTime)]
    end: Option<Timestamp>,
    ending: Ending,
    /// Only for the kind `fault`: the code that the device gives. What the codes mean is not public.
    /// `null` also if the device gave none.
    #[schema(required)]
    code: Option<i32>,
    /// How exact start and end are, in seconds: 60, or 900 or 3600 for what is older. Then they are the bounds
    /// of the steps in which it was the case at any time.
    step_s: i64,
    /// Whether it was not known yet when the user last looked.
    is_new: bool,
}

/// `fault`: the device reported a fault. `islanded`: the home was supplied without the grid; the device does
/// not say why. `collector_offline`: no collector was connected. `device_not_found`: the device did not
/// answer the collector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Fault,
    Islanded,
    CollectorOffline,
    DeviceNotFound,
}

impl From<events::Kind> for EventKind {
    fn from(kind: events::Kind) -> Self {
        match kind {
            events::Kind::CollectorOffline => Self::CollectorOffline,
            events::Kind::DeviceNotFound => Self::DeviceNotFound,
        }
    }
}

/// `ongoing`: it is still the case. `ended`: it was seen that it was over. `unknown`: neither. The readings
/// stop while it was the case, the fault has another code, which can hide the one before, no collector is
/// there to say whether the device answers, or only steps of 15 minutes or an hour are left of the end,
/// which cannot tell. So most of what is older is `unknown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Ending {
    Ongoing,
    Ended,
    Unknown,
}

/// Up to where a user has seen what has happened in a home. Only for sending it back as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Seen {
    /// Of what is recorded.
    #[schema(value_type = String, format = DateTime)]
    events_at: Timestamp,
    /// Of what is found in the readings.
    #[schema(value_type = String, format = DateTime)]
    readings_at: Timestamp,
}

/// Whether there is something new.
#[derive(Debug, Serialize, ToSchema)]
pub struct Unread {
    /// Whether any event `is_new`, also among the older ones.
    has_new: bool,
}

/// The day before which everything is to have ended.
pub struct Before(Option<Date>);

impl<S: Sync> FromRequestParts<S> for Before {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, ApiError> {
        let mut pairs = parts.uri.query().unwrap_or_default().split('&');
        if !pairs.any(|pair| pair.starts_with("before=")) {
            return Ok(Self(None));
        }
        let date = parameter(parts, "before").and_then(parse_date);
        Ok(Self(Some(date.ok_or(ErrorCode::InvalidRequest)?)))
    }
}

/// What has happened in a home
///
/// Faults, times without the grid, times without a collector, and times in which the device did not answer.
/// Without `before`, those that were still the case within the last 31 days. With it, all that ended before
/// this day; the first answer says which day to give. So nothing is in both.
///
/// Up to 3 minutes without readings do not end an event.
#[utoipa::path(
    get,
    path = "/sites/{id}/events",
    params(
        ("id" = i64, Path, description = "Number of the site"),
        ("before" = Option<String>, Query, format = Date, description = "`older_before` of the first answer"),
    ),
    responses(
        (status = 200, description = "The events", body = Events),
        (status = 400, description = "`invalid_request`", body = ErrorBody),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if the user may not see the site", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn get_events(
    State(app): State<AppState>,
    access: SiteAccess,
    Before(before): Before,
) -> Result<Json<Events>, ApiError> {
    let home = Home::new(&app, &access, before).await?;
    let marks = marks(&app.pool, access.site, access.user.id).await?;
    let recorded_since = recorded_since(&app.pool, access.site).await?;
    // Asked for first: what is recorded in between is in the list, but stays new.
    let last_recorded = last_recorded(&app.pool, access.site).await?;
    let recorded = home.recorded(marks, before.is_some()).await?;
    let measured = match before {
        None => home.recent(marks, None).await?,
        Some(_) => home.older(marks).await?,
    };
    let is_first = before.is_none();
    let has_older = is_first && home.has_older().await?;
    let seen = Seen {
        events_at: marks.events_at.max(last_recorded.unwrap_or(Timestamp::MIN)),
        readings_at: marks
            .readings_at
            .max(measured.newest.unwrap_or(Timestamp::MIN)),
    };
    let mut events = measured.events;
    events.extend(recorded);
    events.sort_by_key(|event| (event.start, event.kind));
    let (mut events, truncated) = keep_newest(events, MAX_PER_KIND, |event| event.kind);
    events.reverse();
    Ok(Json(Events {
        events,
        truncated,
        older_before: has_older.then_some(home.day),
        recorded_since,
        seen: is_first.then_some(seen),
    }))
}

/// Whether something has happened that the user has not seen
///
/// The same as whether any event of both answers of `/events` `is_new`. Quick enough to be asked for every
/// minute: usually a few milliseconds, and as long as the first list while a fault has gone on for more than
/// 31 days.
#[utoipa::path(
    get,
    path = "/sites/{id}/events/unread",
    params(("id" = i64, Path, description = "Number of the site")),
    responses(
        (status = 200, description = "Whether there is something new", body = Unread),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if the user may not see the site", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn get_unread(
    State(app): State<AppState>,
    access: SiteAccess,
) -> Result<Json<Unread>, ApiError> {
    let marks = marks(&app.pool, access.site, access.user.id).await?;
    let last_recorded = last_recorded(&app.pool, access.site).await?;
    let has_new = last_recorded.is_some_and(|last| last > marks.events_at)
        || Home::new(&app, &access, None)
            .await?
            .has_new_in_readings(marks)
            .await?;
    Ok(Json(Unread { has_new }))
}

/// Say that the user has seen what has happened
///
/// With `seen` of the list that was shown, so that what has arrived since stays new. Never makes anything new
/// again, and later times than those of what there is count as these.
#[utoipa::path(
    put,
    path = "/sites/{id}/events/seen",
    params(("id" = i64, Path, description = "Number of the site")),
    request_body = Seen,
    responses(
        (status = 204, description = "Noted"),
        (status = 400, description = "`invalid_request`", body = ErrorBody),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`forbidden_origin`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if the user may not see the site", body = ErrorBody),
        (status = 413, description = "`request_too_large`", body = ErrorBody),
        (status = 415, description = "`unsupported_media_type`", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn put_seen(
    State(app): State<AppState>,
    access: SiteAccess,
    Json(seen): Json<Seen>,
) -> Result<StatusCode, ApiError> {
    let (pool, now) = (app.pool.clone(), app.clock.now());
    access::change(&app, async move {
        // Compared with what is in the row when it is locked, so the later one of two requests cannot go back.
        // Times that PostgreSQL does not have are cut off before they get there.
        let earliest = Timestamp::UNIX_EPOCH;
        let updated = sqlx::query!(
            "UPDATE site_members
             SET events_seen_at = greatest(events_seen_at, $3),
                 readings_seen_at = greatest(readings_seen_at, least($4, coalesce(
                     (SELECT ts FROM site_latest WHERE site_id = $1), readings_seen_at)))
             WHERE site_id = $1 AND user_id = $2",
            access.site.0,
            access.user.id.0,
            seen.events_at.clamp(earliest, now.max(earliest)).to_sqlx(),
            seen.readings_at.max(earliest).to_sqlx()
        )
        .execute(&pool)
        .await?;
        match updated.rows_affected() {
            // The role has ended in the meantime.
            0 => Err(ErrorCode::NotFound.into()),
            _ => Ok(((), NOBODY)),
        }
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// What the user has seen of the home.
async fn marks(pool: &PgPool, site: SiteId, user: UserId) -> Result<Seen, ApiError> {
    let row = sqlx::query!(
        "SELECT events_seen_at, readings_seen_at FROM site_members
         WHERE site_id = $1 AND user_id = $2",
        site.0,
        user.0
    )
    .fetch_optional(pool)
    .await?;
    let row = row.ok_or(ErrorCode::NotFound)?;
    Ok(Seen {
        events_at: row.events_seen_at.into(),
        readings_at: row.readings_seen_at.into(),
    })
}

async fn recorded_since(pool: &PgPool, site: SiteId) -> sqlx::Result<Timestamp> {
    let since = sqlx::query_scalar!(
        r#"SELECT greatest(recording.since, s.created_at) AS "since!"
           FROM event_recording recording, sites s WHERE s.id = $1"#,
        site.0
    );
    Ok(since.fetch_one(pool).await?.into())
}

/// When something was last recorded for the home.
async fn last_recorded(pool: &PgPool, site: SiteId) -> sqlx::Result<Option<Timestamp>> {
    let last = sqlx::query_scalar!(
        "SELECT max(recorded_at) FROM site_events WHERE site_id = $1",
        site.0
    );
    Ok(last.fetch_one(pool).await?.map(Into::into))
}

/// A home, and the day at which the two lists meet.
struct Home<'a> {
    pool: &'a PgPool,
    site: SiteId,
    zone: TimeZone,
    now: Timestamp,
    /// Up to here, readings are looked at.
    until: Timestamp,
    day: Date,
    /// Start of the day.
    boundary: Timestamp,
}

/// What was found in the readings.
struct Measured {
    events: Vec<Event>,
    /// The newest reading that was looked at.
    newest: Option<Timestamp>,
}

impl<'a> Home<'a> {
    /// `before` is the day at which the first list began when it was made. It can only be earlier than now.
    async fn new(
        app: &'a AppState,
        access: &SiteAccess,
        before: Option<Date>,
    ) -> Result<Self, ApiError> {
        let zone = calendar::zone_of(access.site, &access.details(app).await?.timezone);
        let now = app.clock.now();
        let today = zone.to_datetime(now).date();
        let first = today.saturating_sub((MAX_DAYS_BY_MINUTE - 1).days());
        let day = before.map_or(first, |before| before.min(first));
        Ok(Self {
            pool: &app.pool,
            site: access.site,
            now,
            until: last_full_minute(now),
            day,
            boundary: calendar::start_of_day(day, &zone).ok_or(ErrorCode::InvalidRequest)?,
            zone,
        })
    }

    /// Whether the older list can have anything.
    async fn has_older(&self) -> sqlx::Result<bool> {
        let first = extent::read(self.pool, self.site).await?.first_day;
        if first.is_some_and(|first| first < self.day) {
            return Ok(true);
        }
        sqlx::query_scalar!(
            r#"SELECT EXISTS (
                   SELECT FROM site_events WHERE site_id = $1 AND ended_at <= $2
               ) AS "exists!""#,
            self.site.0,
            self.boundary.to_sqlx()
        )
        .fetch_one(self.pool)
        .await
    }

    /// The recorded events of one of the lists. At most one more of each kind than fit into it.
    async fn recorded(&self, marks: Seen, is_older: bool) -> sqlx::Result<Vec<Event>> {
        let rows = sqlx::query!(
            r#"SELECT kind AS "kind!", started_at AS "started_at!", ended_at,
                      recorded_at AS "recorded_at!"
               FROM (
                   SELECT *, row_number() OVER (PARTITION BY kind ORDER BY started_at DESC) AS number
                   FROM site_events
                   WHERE site_id = $1 AND (coalesce(ended_at, 'infinity') <= $2) = $3
               ) AS numbered
               WHERE number <= $4"#,
            self.site.0,
            self.boundary.to_sqlx(),
            is_older,
            MAX_PER_KIND as i64 + 1
        )
        .fetch_all(self.pool)
        .await?;
        let events = rows.into_iter().filter_map(|row| {
            let Some(kind) = events::Kind::from_column(&row.kind) else {
                error!(
                    site = self.site.0,
                    kind = row.kind,
                    "an event of an unknown kind is left out"
                );
                return None;
            };
            let end = row.ended_at.map(|end| end.to_jiff());
            Some(Event {
                kind: kind.into(),
                start: row.started_at.to_jiff(),
                end,
                ending: match end {
                    Some(_) => Ending::Ended,
                    None => Ending::Ongoing,
                },
                code: None,
                step_s: MINUTE.as_secs(),
                is_new: row.recorded_at.to_jiff() > marks.events_at,
            })
        });
        let mut events: Vec<_> = events.collect();
        doubt_missing_device(&mut events);
        Ok(events)
    }

    /// What was the case after the boundary.
    ///
    /// With `clean`, only what started after that: a reading after the boundary without any of it. What
    /// comes before makes no difference then.
    async fn recent(&self, marks: Seen, clean: Option<Timestamp>) -> Result<Measured, ApiError> {
        let (pool, site, boundary) = (self.pool, self.site, self.boundary);
        let tier = tier::choose(pool, site, Tier::Minute, boundary, self.until).await?;
        let clean = clean.filter(|_| tier == Tier::Minute);
        let from = clean.unwrap_or(boundary);
        let mut sections = periods::read(pool, site, tier, from, self.until).await?;
        if tier != Tier::Minute {
            self.add_latest(&mut sections).await?;
        }
        // The last row is always a section of its own.
        let newest = sections.last().map(|last| last.start);
        let mut found = found(&sections);
        // It may have gone on since before. That is rare, so only then is it looked for.
        let at_boundary = |one: &Found| one.start.duration_since(boundary) <= TOLERANCE;
        let mut older_step = tier.step();
        if clean.is_none() && found.iter().any(at_boundary) {
            let (older, older_tier) = self.before_boundary().await?;
            older_step = older_tier.step().max(older_step);
            sections.splice(0..0, older);
            found = self::found(&sections);
        }
        let recent = found.into_iter().filter(|one| one.end > boundary);
        let events = recent.map(|one| {
            let is_older = one.start < boundary;
            one.into_event(
                marks,
                self.now,
                if is_older { older_step } else { tier.step() },
            )
        });
        Ok(Measured {
            events: events.collect(),
            newest,
        })
    }

    /// What ended before the boundary.
    async fn older(&self, marks: Seen) -> Result<Measured, ApiError> {
        let (pool, site, boundary) = (self.pool, self.site, self.boundary);
        let (mut sections, tier) = self.before_boundary().await?;
        // As much as it takes to see what goes on, and is in the other list. It has to be the same tier as
        // there.
        let next = tier::choose(pool, site, Tier::Minute, boundary, self.until).await?;
        let until = (boundary + next.step().max(TOLERANCE * 2)).min(self.until);
        sections.extend(periods::read(pool, site, next, boundary, until).await?);
        let found = found(&sections).into_iter();
        let events = found
            .filter(|one| one.end <= boundary)
            .map(|one| one.into_event(marks, self.now, tier.step()));
        Ok(Measured {
            events: events.collect(),
            newest: None,
        })
    }

    /// Everything that the readings say about the time before the boundary, and how exactly.
    async fn before_boundary(&self) -> Result<(Vec<Section>, Tier), ApiError> {
        let first = extent::read(self.pool, self.site).await?.first_day;
        let Some(from) = first.filter(|first| *first < self.day) else {
            return Ok((Vec::new(), Tier::Minute));
        };
        let dates = Dates { from, to: self.day };
        let (start, end) = dates.bounds(&self.zone)?;
        let finest = periods::finest(&dates);
        let tier = tier::choose(self.pool, self.site, finest, start, end).await?;
        let sections = periods::read(self.pool, self.site, tier, start, end).await?;
        Ok((sections, tier))
    }

    /// Adds the newest reading to coarser data. That only says that something was the case within the last
    /// step, and not whether it still is.
    async fn add_latest(&self, sections: &mut Vec<Section>) -> sqlx::Result<()> {
        let Some(latest) = db::latest(self.pool, self.site).await? else {
            return Ok(());
        };
        let (start, metrics) = (latest.reading.ts, latest.reading.metrics);
        sections.retain(|section| section.start < start);
        if let Some(last) = sections.last_mut() {
            last.end = last.end.min(start);
        }
        sections.push(Section {
            start,
            end: start + MINUTE,
            fault: metrics.fault,
            code: metrics.fault_code.map(i32::from),
            islanded: metrics.grid_connection.map(GridConnection::is_islanded),
            is_exact: true,
            ..Section::default()
        });
        Ok(())
    }

    /// Whether any event from the readings is new, without making the lists if possible.
    async fn has_new_in_readings(&self, marks: Seen) -> Result<bool, ApiError> {
        let mark = marks.readings_at;
        let rows = sqlx::query!(
            r#"WITH hours AS (
                   SELECT bucket_start FROM rollup_1h
                   WHERE site_id = $1 AND bucket_start > $2::timestamptz - interval '1 hour'
                     AND (faulty > 0 OR islanded > 0)
               )
               SELECT EXISTS (
                   SELECT FROM hours WHERE bucket_start > $2
                     AND bucket_start <= $4::timestamptz - interval '1 hour'
                     AND NOT EXISTS (
                         SELECT FROM rollup_1h AS before
                         WHERE before.site_id = $1 AND before.bucket_start < hours.bucket_start
                           AND before.bucket_start >= hours.bucket_start - interval '1 hour'
                           AND (before.faulty > 0 OR before.islanded > 0)
                     )
               ) AS "has_started!",
               EXISTS (SELECT FROM hours) OR EXISTS (
                   SELECT FROM samples_1m
                   WHERE site_id = $1 AND ts > greatest($2, $3) AND ts < $4
                     AND (fault OR grid_connection = $5)
               ) AS "is_possible!""#,
            self.site.0,
            mark.to_sqlx(),
            self.boundary.to_sqlx(),
            self.until.to_sqlx(),
            i16::from(GridConnection::Independent.code())
        )
        .fetch_one(self.pool)
        .await?;
        // An hour with any of it after one without: something has started there, whatever the lists make of
        // it. Without either, nothing has. What is left is rare: an event that may have been seen before.
        if rows.has_started || !rows.is_possible {
            return Ok(rows.has_started);
        }
        let is_new = |measured: Measured| measured.events.iter().any(|event| event.is_new);
        let clean = self.last_clean(mark).await?;
        if is_new(self.recent(marks, clean).await?) {
            return Ok(true);
        }
        Ok(mark < self.boundary && is_new(self.older(marks).await?))
    }

    /// The last reading after the boundary and up to this time that says that there was neither a fault nor a
    /// time without the grid.
    async fn last_clean(&self, until: Timestamp) -> sqlx::Result<Option<Timestamp>> {
        let clean = sqlx::query_scalar!(
            "SELECT ts FROM samples_1m
             WHERE site_id = $1 AND ts >= $2 AND ts <= $3 AND NOT fault AND grid_connection <> $4
             ORDER BY ts DESC LIMIT 1",
            self.site.0,
            self.boundary.to_sqlx(),
            until.to_sqlx(),
            i16::from(GridConnection::Independent.code())
        );
        Ok(clean.fetch_optional(self.pool).await?.map(Into::into))
    }
}

/// While no collector is connected, nobody knows whether the device answers again.
fn doubt_missing_device(events: &mut [Event]) {
    let is_open = |event: &Event, kind| event.kind == kind && event.end.is_none();
    let offline = events
        .iter()
        .find(|event| is_open(event, EventKind::CollectorOffline));
    let Some(offline_since) = offline.map(|event| event.start) else {
        return;
    };
    for event in events {
        if is_open(event, EventKind::DeviceNotFound) {
            event.ending = Ending::Unknown;
            event.end = Some(offline_since.max(event.start));
        }
    }
}

/// A time with a fault or without the grid.
struct Found {
    kind: EventKind,
    code: Option<i32>,
    start: Timestamp,
    end: Timestamp,
    has_ended: bool,
    /// Whether it is the last one of its kind.
    is_last: bool,
}

fn found(sections: &[Section]) -> Vec<Found> {
    let mut all = of_kind(periods::faults(sections), EventKind::Fault, |code| code);
    all.extend(of_kind(
        periods::islanded(sections),
        EventKind::Islanded,
        |()| None,
    ));
    all
}

fn of_kind<V>(
    runs: Vec<Run<V>>,
    kind: EventKind,
    code_of: impl Fn(V) -> Option<i32>,
) -> Vec<Found> {
    let count = runs.len();
    let found = runs.into_iter().enumerate().map(|(index, run)| Found {
        kind,
        code: code_of(run.value),
        start: run.start,
        end: run.end,
        has_ended: run.has_ended,
        is_last: index + 1 == count,
    });
    found.collect()
}

impl Found {
    fn into_event(self, marks: Seen, now: Timestamp, step: SignedDuration) -> Event {
        // As for the present state: a reading that is older says nothing about now.
        let last_reading = self.end - MINUTE;
        let is_present = self.is_last && now.duration_since(last_reading) < TOLERANCE;
        let ending = match (self.has_ended, is_present) {
            (true, _) => Ending::Ended,
            (false, true) => Ending::Ongoing,
            (false, false) => Ending::Unknown,
        };
        Event {
            kind: self.kind,
            start: self.start,
            end: (ending != Ending::Ongoing).then_some(self.end),
            ending,
            code: self.code,
            step_s: step.as_secs(),
            is_new: self.start > marks.readings_at,
        }
    }
}
