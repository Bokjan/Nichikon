//! Asks Open-Meteo for the present weather: <https://open-meteo.com/en/docs/jma-api>.
//!
//! The values are those of the model MSM of the Japan Meteorological Agency, which has a grid of about 5 km and
//! is calculated anew every 3 hours. They are free for use that is not commercial, up to 10,000 requests a day,
//! under CC BY 4.0: wherever they are shown, there has to be a link to <https://open-meteo.com/>.

use std::{fmt, net::SocketAddr, time::Duration};

use axum::{
    body::Body,
    http::{Request, StatusCode, header::HOST},
};
use jiff::{SignedDuration, Timestamp};
use serde::Deserialize;

use super::{Cell, Intensity, Precipitation, Sky};
use crate::outgoing::{Cause, Client, Outside, Place, exchange};

const NAME: &str = "api.open-meteo.com";

/// An answer has about 400 bytes.
const MAX_BODY_BYTES: usize = 16 * 1024;

/// Values of another time than this around the present say nothing about it.
const MAX_AGE: SignedDuration = SignedDuration::from_hours(1);

/// Less than this in an hour, in mm of water, is not noticed by anybody.
const LEAST: f64 = 0.1;

/// Snow of 7 cm is counted as 10 mm of water.
const SNOW_CM_PER_MM: f64 = 0.7;

/// Where the weather comes from. By default from nowhere, so that no test asks a real service by accident.
#[derive(Clone, Default)]
pub struct WeatherService {
    outside: Outside,
}

impl WeatherService {
    /// The real one. Only for the program itself, never for a test.
    pub fn open_meteo() -> Self {
        Self {
            outside: Outside::internet(),
        }
    }

    /// A made-up one for tests, with the authority that has signed its certificate (DER). It has to have the
    /// name of the real one.
    ///
    /// # Panics
    ///
    /// If it is not on this computer.
    pub fn made_up(address: SocketAddr, authority: &[u8]) -> Self {
        Self {
            outside: Outside::this_computer([(NAME, address)], authority),
        }
    }

    /// Changes the time that one request may take, which is 10 seconds.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.outside.timeout = timeout;
        self
    }

    /// Whether there is any.
    pub fn is_on(&self) -> bool {
        !matches!(self.outside.place, Place::Nowhere)
    }

    pub(super) fn client(&self) -> Option<Client> {
        self.is_on().then(|| Client::new(self.outside.clone()))
    }
}

/// Why there is no weather. Can be logged, because it says nothing about the place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Failure {
    Unreachable(Cause),
    Refused(StatusCode),
    /// It is no answer with the present weather.
    Unreadable,
}

impl Failure {
    /// Whether it would be the same for every place: the service is not there, does not want to be asked so often or
    /// at all, or is broken. Only a request that it finds wrong and an answer without weather can depend on the place.
    pub fn is_of_service(self) -> bool {
        match self {
            Self::Unreachable(_) => true,
            Self::Refused(status) => status != StatusCode::BAD_REQUEST,
            Self::Unreadable => false,
        }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable(cause) => cause.fmt(f),
            Self::Refused(status) => write!(f, "status {}", status.as_u16()),
            Self::Unreadable => f.write_str("an answer without the present weather"),
        }
    }
}

pub(super) async fn fetch(client: &Client, cell: Cell, now: Timestamp) -> Result<Sky, Failure> {
    let deadline = client.deadline();
    let stream = client.connect(NAME, deadline).await;
    let stream = stream.map_err(Failure::Unreachable)?;
    let read = async |answer: crate::outgoing::Answer| match answer.head.status {
        StatusCode::OK => {
            let body = answer.body.read(MAX_BODY_BYTES).await;
            body.and_then(|body| parse(&body, now))
                .ok_or(Failure::Unreadable)
        }
        other => Err(Failure::Refused(other)),
    };
    let answer = exchange(stream, request(cell), deadline, read).await;
    answer.map_err(Failure::Unreachable)?
}

/// Nothing but the place. Not even who asks: there is no `User-Agent`.
fn request(cell: Cell) -> Request<Body> {
    let (latitude, longitude) = cell.middle();
    let target = format!(
        "/v1/forecast?latitude={latitude:.3}&longitude={longitude:.3}&models=jma_msm\
         &current=cloud_cover,precipitation,snowfall&timeformat=unixtime"
    );
    let request = Request::get(target).header(HOST, NAME).body(Body::empty());
    request.expect("numbers fit into an address")
}

#[derive(Deserialize)]
struct Forecast {
    current: Current,
}

#[derive(Deserialize)]
struct Current {
    /// The end of the time that the amounts are for.
    time: i64,
    /// Its length in seconds.
    interval: u32,
    /// In percent.
    cloud_cover: Option<f64>,
    /// Rain and snow together, in mm of water.
    precipitation: Option<f64>,
    /// In cm of snow.
    snowfall: Option<f64>,
}

/// `None` if it is something else, of another time, or has none of the values.
fn parse(body: &[u8], now: Timestamp) -> Option<Sky> {
    let Forecast { current } = serde_json::from_slice(body).ok()?;
    let time = Timestamp::from_second(current.time).ok()?;
    if time.duration_since(now).abs() > MAX_AGE || current.interval == 0 {
        return None;
    }
    let per_hour = 3600.0 / f64::from(current.interval);
    let amount = |value: Option<f64>| Some(value.filter(|value| *value >= 0.0)? * per_hour);
    let falling = falling(amount(current.precipitation), amount(current.snowfall));
    let cloud_cover = current.cloud_cover;
    let sky = Sky {
        cloud_cover: cloud_cover
            .filter(|percent| (0.0..=100.0).contains(percent))
            .map(|percent| percent.round() as u8),
        precipitation: falling.map(|(precipitation, _)| precipitation),
        intensity: falling.and_then(|(_, intensity)| intensity),
    };
    (sky != Sky::default()).then_some(sky)
}

/// What falls, from the water in mm and the snow in cm of an hour.
fn falling(water: Option<f64>, snow: Option<f64>) -> Option<(Precipitation, Option<Intensity>)> {
    let water = water?;
    if water < LEAST {
        return Some((Precipitation::None, None));
    }
    let snow = snow?;
    // Sleet is what there is more of.
    let (kind, amount, [moderate, heavy]) = if snow / SNOW_CM_PER_MM >= water / 2.0 {
        (Precipitation::Snow, snow, [1.0, 3.0])
    } else {
        (Precipitation::Rain, water, [3.0, 20.0])
    };
    let intensity = if amount >= heavy {
        Intensity::Heavy
    } else if amount >= moderate {
        Intensity::Moderate
    } else {
        Intensity::Light
    };
    Some((kind, Some(intensity)))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::weather::PostalCode;

    const NOW: i64 = 1_798_354_000;

    /// As it was received on 2026-12-27, with other values.
    fn answer(change: impl FnOnce(&mut Value)) -> Option<Sky> {
        let mut answer = json!({
            "latitude": 35.7, "longitude": 139.75, "generationtime_ms": 0.089, "utc_offset_seconds": 0,
            "timezone": "GMT", "timezone_abbreviation": "GMT", "elevation": 13.0,
            "current_units": {"time": "unixtime", "interval": "seconds", "cloud_cover": "%",
                              "precipitation": "mm", "snowfall": "cm"},
            "current": {"time": 1_798_353_900, "interval": 900, "cloud_cover": 93, "precipitation": 0.40,
                        "snowfall": 0.00},
        });
        change(&mut answer);
        parse(
            answer.to_string().as_bytes(),
            Timestamp::from_second(NOW).unwrap(),
        )
    }

    fn sky(cloud_cover: u8, precipitation: Precipitation, intensity: Option<Intensity>) -> Sky {
        Sky {
            cloud_cover: Some(cloud_cover),
            precipitation: Some(precipitation),
            intensity,
        }
    }

    #[test]
    fn only_the_middle_of_a_cell_is_sent() {
        let cell = PostalCode::parse("1000001").unwrap().cell().unwrap();
        let request = request(cell);
        assert_eq!(
            request.uri(),
            "/v1/forecast?latitude=35.675&longitude=139.775&models=jma_msm\
             &current=cloud_cover,precipitation,snowfall&timeformat=unixtime"
        );
        assert_eq!(request.headers().len(), 1);
        assert_eq!(request.headers()["host"], "api.open-meteo.com");
    }

    #[test]
    fn the_present_weather_is_read() {
        let rain = sky(93, Precipitation::Rain, Some(Intensity::Light));
        assert_eq!(answer(|_| {}), Some(rain));
    }

    /// Within a quarter of an hour, by the words for an hour.
    #[test]
    fn amounts_are_those_of_an_hour() {
        use {Intensity::*, Precipitation::*};
        for (water, snow, interval, precipitation, intensity) in [
            (0.0, 0.0, 900, None, Option::None),
            (0.02, 0.0, 900, None, Option::None),
            (0.03, 0.0, 900, Rain, Some(Light)),
            (0.74, 0.0, 900, Rain, Some(Light)),
            (0.75, 0.0, 900, Rain, Some(Moderate)),
            (4.99, 0.0, 900, Rain, Some(Moderate)),
            (5.0, 0.0, 900, Rain, Some(Heavy)),
            (2.5, 0.0, 3600, Rain, Some(Light)),
            (0.1, 0.07, 900, Snow, Some(Light)),
            (0.4, 0.25, 900, Snow, Some(Moderate)),
            (1.1, 0.75, 900, Snow, Some(Heavy)),
            // Half of it is snow, and less than half.
            (1.0, 0.35, 900, Snow, Some(Moderate)),
            (1.0, 0.34, 900, Rain, Some(Moderate)),
        ] {
            let read = answer(|answer| {
                answer["current"]["precipitation"] = json!(water);
                answer["current"]["snowfall"] = json!(snow);
                answer["current"]["interval"] = json!(interval);
            });
            let expected = sky(93, precipitation, intensity);
            assert_eq!(read, Some(expected), "{water} mm, {snow} cm");
        }
    }

    #[test]
    fn what_is_missing_is_not_known() {
        let without = |names: &[&str]| {
            answer(|answer| {
                for name in names {
                    answer["current"][name] = Value::Null;
                }
            })
        };
        let clouds = Sky {
            cloud_cover: Some(93),
            ..Sky::default()
        };
        assert_eq!(without(&["precipitation"]), Some(clouds));
        assert_eq!(without(&["snowfall"]), Some(clouds));
        let rain = Sky {
            cloud_cover: None,
            ..sky(0, Precipitation::Rain, Some(Intensity::Light))
        };
        assert_eq!(without(&["cloud_cover"]), Some(rain));
        assert_eq!(without(&["cloud_cover", "precipitation"]), None);
        for wrong in [json!(-1), json!(101)] {
            let read = answer(|answer| answer["current"]["cloud_cover"] = wrong);
            assert_eq!(read, Some(rain));
        }
        let read = answer(|answer| answer["current"]["precipitation"] = json!(-0.1));
        assert_eq!(read, Some(clouds));
    }

    #[test]
    fn weather_of_another_time_and_nonsense_do_not_count() {
        for (time, counts) in [
            (NOW - 3600, true),
            (NOW + 3600, true),
            (NOW - 3601, false),
            (NOW + 3601, false),
            (i64::MAX, false),
        ] {
            let read = answer(|answer| answer["current"]["time"] = json!(time));
            assert_eq!(read.is_some(), counts, "{time}");
        }
        assert_eq!(answer(|a| a["current"]["interval"] = json!(0)), None);
        assert_eq!(answer(|a| a["current"] = Value::Null), None);
        assert_eq!(answer(|a| *a = json!({"error": true, "reason": "x"})), None);
        let now = Timestamp::from_second(NOW).unwrap();
        for text in ["", "null", "<html>"] {
            assert_eq!(parse(text.as_bytes(), now), None);
        }
    }

    #[test]
    fn most_failures_are_those_of_the_service() {
        for (status, expected) in [
            (302, true),
            (400, false),
            (403, true),
            (429, true),
            (500, true),
            (503, true),
        ] {
            let failure = Failure::Refused(StatusCode::from_u16(status).unwrap());
            assert_eq!(failure.is_of_service(), expected, "{status}");
        }
        assert!(Failure::Unreachable(Cause::Timeout).is_of_service());
        assert!(!Failure::Unreadable.is_of_service());
    }

    #[test]
    fn without_a_choice_there_is_no_weather_service() {
        assert!(!WeatherService::default().is_on());
        assert!(WeatherService::default().client().is_none());
        assert!(WeatherService::open_meteo().is_on());
    }

    #[tokio::test]
    #[should_panic(expected = "a test must not reach")]
    async fn a_test_cannot_reach_the_real_service() {
        let cell = PostalCode::parse("1000001").unwrap().cell().unwrap();
        let client = WeatherService::open_meteo().client().unwrap();
        let _ = fetch(&client, cell, Timestamp::now()).await;
    }
}
