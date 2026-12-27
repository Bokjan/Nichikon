//! The time that a request asks for: whole days of a site.

use axum::{extract::FromRequestParts, http::request::Parts};
use jiff::{Span, Timestamp, civil::Date, tz::TimeZone};
use utoipa::IntoParams;

use super::error::ApiError;
use crate::{api::error::ErrorCode, energy::Days, rollup::calendar};

/// First and last day for which data can be asked. No device has any from before, and what comes
/// later is out of the range of the types that calculate with it.
const YEARS: std::ops::RangeInclusive<i16> = 1970..=9998;

/// Longest period for which a single answer is given about all of it. Longer than anybody has data, but
/// a request has to have some limit.
pub const MAX_YEARS: i32 = 100;

/// The dates in the query.
#[derive(Debug, Clone, Copy, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct Dates {
    /// First day, in the time zone of the site
    #[param(value_type = String, format = Date, example = "2026-12-24")]
    pub from: Date,
    /// Day after the last one
    #[param(value_type = String, format = Date, example = "2026-12-25")]
    pub to: Date,
}

impl<S: Sync> FromRequestParts<S> for Dates {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, ApiError> {
        let date = |name| parse_date(parameter(parts, name)?);
        let (from, to) = (date("from"), date("to"));
        match (from, to) {
            (Some(from), Some(to)) if from < to => Ok(Self { from, to }),
            _ => Err(ErrorCode::InvalidRequest.into()),
        }
    }
}

impl Dates {
    pub fn days(&self) -> i32 {
        (self.to - self.from).get_days()
    }

    pub fn is_longer_than(&self, longest: Span) -> bool {
        self.to > self.from.saturating_add(longest)
    }

    /// The moments at which the period starts and ends.
    pub fn bounds(&self, zone: &TimeZone) -> Result<(Timestamp, Timestamp), ErrorCode> {
        let start = |date| calendar::start_of_day(date, zone).ok_or(ErrorCode::InvalidRequest);
        Ok((start(self.from)?, start(self.to)?))
    }

    /// The days together with their bounds.
    pub fn period(&self, zone: &TimeZone) -> Result<Days, ErrorCode> {
        // Fails for years that have no place in a timestamp.
        let (start, end) = self.bounds(zone)?;
        Ok(Days {
            first: self.from,
            next: self.to,
            span: calendar::Span { start, end },
        })
    }
}

/// The start of the present minute. What is said about the time up to now ends here, as the reading of
/// this minute may still be on its way.
pub fn last_full_minute(now: Timestamp) -> Timestamp {
    let seconds = now.as_second();
    Timestamp::from_second(seconds - seconds.rem_euclid(60)).expect("within range")
}

/// The value of a parameter in the query. `None` if it is missing or there are several.
///
/// Nothing is decoded: dates and words consist of characters that nobody has to encode.
pub fn parameter<'a>(parts: &'a Parts, name: &str) -> Option<&'a str> {
    let pairs = parts.uri.query()?.split('&');
    let mut values = pairs.filter_map(|pair| pair.strip_prefix(name)?.strip_prefix('='));
    let value = values.next()?;
    values.next().is_none().then_some(value)
}

/// Reads a date like `2026-12-24`. The library would also accept other forms, and times.
pub fn parse_date(text: &str) -> Option<Date> {
    let date: Date = text.parse().ok()?;
    (YEARS.contains(&date.year()) && date.to_string() == text).then_some(date)
}

#[cfg(test)]
mod tests {
    use axum::http::Request;

    use super::*;

    async fn dates(query: &str) -> Option<(String, String)> {
        let request = Request::get(format!("/{query}")).body(()).unwrap();
        let (mut parts, ()) = request.into_parts();
        let dates = Dates::from_request_parts(&mut parts, &()).await.ok()?;
        Some((dates.from.to_string(), dates.to.to_string()))
    }

    #[tokio::test]
    async fn dates_are_read_from_the_query() {
        let expected = Some(("2026-12-24".to_owned(), "2027-01-01".to_owned()));
        for query in [
            "?from=2026-12-24&to=2027-01-01",
            "?to=2027-01-01&unit=day&from=2026-12-24&fromage=1&&x",
        ] {
            assert_eq!(dates(query).await, expected, "{query}");
        }
        for wrong in [
            "",
            "?",
            "?from=2026-12-24",
            "?to=2026-12-24",
            "?from=2026-12-24&to=2026-12-24",
            "?from=2026-12-25&to=2026-12-24",
            "?from=2026-12-24&to=2026-12-25&to=2026-12-26",
            "?from=20261224&to=2026-12-25",
            "?from=2026-12-24T00:00&to=2026-12-25",
            "?from=2026-02-29&to=2026-12-25",
            "?from=2026-1-1&to=2026-12-25",
            "?from=&to=2026-12-25",
            "?from=1969-12-31&to=2026-12-25",
            "?from=2026-12-24&to=9999-12-31",
            "?from=-002026-12-24&to=2026-12-25",
        ] {
            assert_eq!(dates(wrong).await, None, "{wrong}");
        }
    }

    #[test]
    fn days_and_bounds_follow_the_calendar() {
        let dates = |from: &str, to: &str| Dates {
            from: from.parse().unwrap(),
            to: to.parse().unwrap(),
        };
        assert_eq!(dates("2024-01-01", "2025-01-01").days(), 366);
        let berlin = TimeZone::get("Europe/Berlin").unwrap();
        let (start, end) = dates("2026-03-29", "2026-03-30").bounds(&berlin).unwrap();
        assert_eq!(start.to_string(), "2026-03-28T23:00:00Z");
        assert_eq!(end.to_string(), "2026-03-29T22:00:00Z");
    }
}
