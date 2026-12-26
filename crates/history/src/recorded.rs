//! What the server would have written down while it happened: when no collector was connected, and when
//! the device did not answer.
//!
//! Each longer time without readings has one of the two as its reason. A lost connection alone leaves
//! none, since the collector sends the readings later, so there are also some disconnections with all
//! readings.

use std::ops::Range;

use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx as _;
use nichikon_server::SiteId;
use sqlx::PgPool;

use crate::random::Random;

/// The server writes down what has lasted this long.
const TOLERANCE: SignedDuration = SignedDuration::from_mins(3);
/// Between a disconnection with all readings and anything else.
const MARGIN: SignedDuration = SignedDuration::from_mins(30);
/// Attempts to find a time at which nothing else happens. The longest times without readings are days.
const ATTEMPTS: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    CollectorOffline,
    DeviceNotFound,
}

impl Kind {
    fn column(self) -> &'static str {
        match self {
            Self::CollectorOffline => "collector_offline",
            Self::DeviceNotFound => "device_not_found",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    pub kind: Kind,
    pub time: Range<Timestamp>,
}

/// Finds the times without readings, each from the last reading before it to the first one after it.
pub struct Silences {
    since: Timestamp,
    last: Option<Timestamp>,
    found: Vec<Range<Timestamp>>,
}

impl Silences {
    /// What is before `since` does not count.
    pub fn new(since: Timestamp) -> Self {
        Self {
            since,
            last: None,
            found: Vec::new(),
        }
    }

    /// To be called for each reading in turn.
    pub fn add(&mut self, reading: Timestamp) {
        if let Some(last) = self.last.replace(reading) {
            let start = last.max(self.since);
            if reading.duration_since(start) > TOLERANCE {
                self.found.push(start..reading);
            }
        }
    }

    /// The readings are at an end, and it is `now`.
    pub fn finish(mut self, now: Timestamp) -> Vec<Range<Timestamp>> {
        self.add(now);
        self.found
    }
}

/// Makes up what was written down from `since` to `now`, with the oldest first. All of it is over.
pub fn events(
    seed: u64,
    since: Timestamp,
    now: Timestamp,
    silences: &[Range<Timestamp>],
) -> Vec<Recorded> {
    // The last number belongs to the home.
    let mut random = Random::new(seed, u64::MAX - 1);
    let mut events = Vec::new();
    // The newest first, so that both kinds are among the last ones.
    for silence in silences.iter().rev() {
        // It is noticed a little later, and is over before the first reading comes.
        let start = silence.start + seconds(&mut random, 60..120);
        let end = silence.end - seconds(&mut random, 1..50);
        let is_device = random.chance(0.6);
        if end.duration_since(start) < TOLERANCE {
            continue;
        }
        let kind = match events.len() {
            0 => Kind::DeviceNotFound,
            1 => Kind::CollectorOffline,
            _ if is_device => Kind::DeviceNotFound,
            _ => Kind::CollectorOffline,
        };
        events.push(Recorded {
            kind,
            time: start..end,
        });
    }

    let days = |days: i64| SignedDuration::from_hours(24 * days);
    let mut busy = silences.to_vec();
    // One in the last days, and then about one a month.
    let months = (0..).map(|month| 21 + 30 * month..51 + 30 * month);
    for ago in std::iter::once(3..7).chain(months) {
        let earliest = now - days(ago.end);
        if earliest < since {
            break;
        }
        let room = days(ago.end - ago.start).as_secs();
        for _ in 0..ATTEMPTS {
            let start = earliest + seconds(&mut random, 0..room);
            let time = start..start + seconds(&mut random, 4 * 60..4 * 3600);
            let is_near = |other: &Range<Timestamp>| {
                time.start < other.end + MARGIN && other.start < time.end + MARGIN
            };
            if !busy.iter().any(is_near) {
                busy.push(time.clone());
                events.push(Recorded {
                    kind: Kind::CollectorOffline,
                    time,
                });
                break;
            }
        }
    }
    events.sort_by_key(|event| event.time.start);
    events
}

fn seconds(random: &mut Random, range: Range<i64>) -> SignedDuration {
    SignedDuration::from_secs(random.whole(range.start, range.end))
}

/// Writes it down for a home that has been there since `created_at`. Its members have last looked at
/// `seen_at`.
pub async fn store(
    pool: &PgPool,
    site: SiteId,
    created_at: Timestamp,
    since: Timestamp,
    seen_at: Timestamp,
    now: Timestamp,
    events: &[Recorded],
) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    for Recorded { kind, time } in events {
        sqlx::query(
            "INSERT INTO site_events (site_id, kind, started_at, ended_at, recorded_at)
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(site.0)
        .bind(kind.column())
        .bind(time.start.to_sqlx())
        .bind(time.end.to_sqlx())
        .bind((time.start + TOLERANCE).to_sqlx())
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("UPDATE event_recording SET since = $1, checked_at = $2")
        .bind(since.to_sqlx())
        .bind(now.to_sqlx())
        .execute(&mut *tx)
        .await?;
    // Nothing counts as recorded before there was the home.
    sqlx::query("UPDATE sites SET created_at = $2 WHERE id = $1")
        .bind(site.0)
        .bind(created_at.to_sqlx())
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE site_members
         SET events_seen_at = $2, readings_seen_at = $2 WHERE site_id = $1",
    )
    .bind(site.0)
    .bind(seen_at.to_sqlx())
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Timestamp = Timestamp::constant(1_796_871_630, 0);

    fn ago(days: i64, minutes: i64) -> Timestamp {
        NOW - SignedDuration::from_mins(days * 24 * 60 - minutes)
    }

    #[test]
    fn a_silence_is_what_lasts_longer_than_a_lost_reading() {
        let since = ago(10, 0);
        let mut silences = Silences::new(since);
        for reading in [
            // Over before anything was recorded, and going on when that began.
            ago(12, 0),
            ago(11, 0),
            ago(10, 5),
            ago(10, 8),
            ago(10, 12),
            ago(10, 13),
        ] {
            silences.add(reading);
        }
        let expected = [since..ago(10, 5), ago(10, 8)..ago(10, 12), ago(10, 13)..NOW];
        assert_eq!(silences.finish(NOW), expected);
        assert_eq!(Silences::new(since).finish(NOW), []);
    }

    #[test]
    fn events_fit_the_silences_and_are_over() {
        let since = ago(180, 0);
        let silences = [
            ago(100, 0)..ago(95, 0),
            ago(40, 0)..ago(40, 5),
            ago(21, 0)..ago(20, 60),
            ago(9, 0)..ago(9, 190),
            // Too short to be written down, after the time until it is noticed.
            ago(8, 0)..ago(8, 4),
            ago(1, 0)..ago(1, 12),
        ];
        for seed in 0..200 {
            let events = events(seed, since, NOW, &silences);
            assert_eq!(events, super::events(seed, since, NOW, &silences));
            assert!(events.is_sorted_by_key(|event| event.time.start));
            for (index, Recorded { time, .. }) in events.iter().enumerate() {
                assert!(since <= time.start && time.end <= NOW, "{seed}: {time:?}");
                assert!(time.end.duration_since(time.start) >= TOLERANCE, "{seed}");
                let next = events.get(index + 1);
                assert!(next.is_none_or(|next| time.end < next.time.start), "{seed}");
            }

            let within = |silence: &Range<Timestamp>| {
                let mut events = events.iter();
                events
                    .find(|event| silence.start < event.time.start && event.time.end < silence.end)
            };
            let kinds = silences.each_ref().map(|one| within(one).map(|e| e.kind));
            assert!(kinds[0].is_some() && kinds[2].is_some(), "{seed}");
            assert_eq!(kinds[3], Some(Kind::CollectorOffline), "{seed}");
            assert_eq!(kinds[4], None, "{seed}");
            assert_eq!(kinds[5], Some(Kind::DeviceNotFound), "{seed}");

            // With all readings, and one of them in the last days.
            let touches = |event: &&Recorded| {
                let is_near = |silence: &Range<Timestamp>| {
                    event.time.start < silence.end && silence.start < event.time.end
                };
                silences.iter().any(is_near)
            };
            let alone: Vec<_> = events.iter().filter(|event| !touches(event)).collect();
            assert_eq!(alone.len(), 6, "{seed}");
            assert!(alone.iter().all(|e| e.kind == Kind::CollectorOffline));
            assert!(alone[5].time.start > ago(7, 0), "{seed}");
        }
        assert_ne!(
            events(1, since, NOW, &silences),
            events(2, since, NOW, &silences)
        );
    }
}
