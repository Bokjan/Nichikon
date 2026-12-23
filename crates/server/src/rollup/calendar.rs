//! Where buckets start and end. Together, the buckets of a tier cover all time without overlaps,
//! and each bucket lies in exactly one bucket of the next tier.

use jiff::{SignedDuration, Timestamp, civil::Date, tz::TimeZone};
use tracing::error;

use crate::SiteId;

const QUARTER_SECONDS: i64 = 15 * 60;
const HOUR_SECONDS: i64 = 60 * 60;

/// From `start` up to, but not including, `end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: Timestamp,
    pub end: Timestamp,
}

/// The 15 minutes that start at `start`.
pub fn quarter(start: Timestamp) -> Span {
    Span {
        start,
        end: start + SignedDuration::from_secs(QUARTER_SECONDS),
    }
}

/// The hour of local time that contains `ts`.
///
/// Where the clocks change in the middle of an hour, as on Lord Howe Island by 30 minutes, the
/// bucket ends there and another one starts. So a day always consists of whole buckets.
pub fn hour(ts: Timestamp, zone: &TimeZone) -> Span {
    let offset = i64::from(zone.to_offset(ts).seconds());
    let into_hour = (ts.as_second() + offset).rem_euclid(HOUR_SECONDS);
    // Drops the fraction of a second as well. The range of Timestamp is far away.
    let start = Timestamp::from_second(ts.as_second() - into_hour).expect("within range");
    let end = start + SignedDuration::from_secs(HOUR_SECONDS);

    // `preceding` leaves out the moment itself, but a change at `ts` starts a bucket too.
    let after_ts = ts + SignedDuration::from_nanos(1);
    let last_change = zone.preceding(after_ts).next().map(|t| t.timestamp());
    let next_change = zone.following(ts).next().map(|t| t.timestamp());
    Span {
        start: last_change.map_or(start, |change| change.max(start)),
        end: next_change.map_or(end, |change| change.min(end)),
    }
}

/// The local day that contains `ts`. It can have 23 or 25 hours.
pub fn day(ts: Timestamp, zone: &TimeZone) -> (Date, Span) {
    let date = zone.to_datetime(ts).date();
    let start_of = |date: Date| start_of_day(date, zone).expect("within range");
    let span = Span {
        start: start_of(date),
        end: start_of(date.tomorrow().expect("within range")),
    };
    (date, span)
}

/// The first moment of a local day, which is not midnight if the clocks change then. `None` if it is
/// out of the range of [`Timestamp`].
pub fn start_of_day(date: Date, zone: &TimeZone) -> Option<Timestamp> {
    let midnight = date.to_zoned_datetime(zone.clone());
    let start = midnight.and_then(|midnight| midnight.start_of_day());
    start.ok().map(|start| start.timestamp())
}

/// The time zone of a site.
///
/// Names are checked when a site is created. If one is wrong all the same, UTC is used everywhere,
/// so that the site can still be seen and the rollups of the others go on.
pub fn zone_of(site: SiteId, name: &str) -> TimeZone {
    TimeZone::get(name).unwrap_or_else(|error| {
        error!(site = site.0, %error, "unusable time zone, using UTC");
        TimeZone::UTC
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone(name: &str) -> TimeZone {
        TimeZone::get(name).unwrap()
    }

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    fn span(start: &str, end: &str) -> Span {
        Span {
            start: at(start),
            end: at(end),
        }
    }

    #[test]
    fn hours_follow_the_offset_of_the_zone() {
        let ts = at("2026-12-23T10:40:00Z");
        assert_eq!(
            hour(ts, &zone("Asia/Tokyo")),
            span("2026-12-23T10:00:00Z", "2026-12-23T11:00:00Z")
        );
        assert_eq!(
            hour(ts, &zone("Asia/Kolkata")),
            span("2026-12-23T10:30:00Z", "2026-12-23T11:30:00Z")
        );
        assert_eq!(
            hour(ts, &zone("Asia/Kathmandu")),
            span("2026-12-23T10:15:00Z", "2026-12-23T11:15:00Z")
        );
    }

    #[test]
    fn days_follow_the_zone() {
        let (date, tokyo) = day(at("2026-12-22T15:00:00Z"), &zone("Asia/Tokyo"));
        assert_eq!(date.to_string(), "2026-12-23");
        assert_eq!(tokyo, span("2026-12-22T15:00:00Z", "2026-12-23T15:00:00Z"));

        let (date, kathmandu) = day(at("2026-12-22T18:15:00Z"), &zone("Asia/Kathmandu"));
        assert_eq!(date.to_string(), "2026-12-23");
        assert_eq!(kathmandu.start, at("2026-12-22T18:15:00Z"));

        let (_, spring) = day(at("2026-03-29T12:00:00Z"), &zone("Europe/Berlin"));
        assert_eq!(spring, span("2026-03-28T23:00:00Z", "2026-03-29T22:00:00Z"));
        let (_, autumn) = day(at("2026-10-25T12:00:00Z"), &zone("Europe/Berlin"));
        assert_eq!(autumn, span("2026-10-24T22:00:00Z", "2026-10-25T23:00:00Z"));
    }

    /// Walks through the days around changes of the clocks, some of them at midnight and one by
    /// half an hour.
    #[test]
    fn buckets_fit_into_each_other_without_gaps() {
        for (name, from) in [
            ("Asia/Tokyo", "2026-12-20T00:00:00Z"),
            ("Asia/Kathmandu", "2026-12-20T00:00:00Z"),
            ("Europe/Berlin", "2026-03-27T00:00:00Z"),
            ("Europe/Berlin", "2026-10-23T00:00:00Z"),
            ("Australia/Lord_Howe", "2026-04-03T00:00:00Z"),
            ("Australia/Lord_Howe", "2026-10-02T00:00:00Z"),
            ("America/Santiago", "2026-04-03T00:00:00Z"),
            ("America/Santiago", "2026-09-04T00:00:00Z"),
        ] {
            let zone = zone(name);
            let mut ts = at(from);
            let mut last: Option<(Span, Span)> = None;
            for _ in 0..4 * 24 * 4 {
                let hour = hour(ts, &zone);
                let (_, day) = day(ts, &zone);
                let quarter = quarter(ts);
                assert!(
                    hour.start <= quarter.start && quarter.end <= hour.end,
                    "{name} {ts}"
                );
                assert!(
                    day.start <= hour.start && hour.end <= day.end,
                    "{name} {ts}"
                );
                if let Some((last_hour, last_day)) = last {
                    assert!(
                        hour == last_hour || hour.start == last_hour.end,
                        "{name} {ts}"
                    );
                    assert!(day == last_day || day.start == last_day.end, "{name} {ts}");
                }
                last = Some((hour, day));
                ts = quarter.end;
            }
        }
    }
}
