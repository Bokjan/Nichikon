//! Guesses how cloudy it is from what the solar panels generate, for homes whose weather is not known otherwise.
//!
//! What they generate now is compared with what they generated at the same time of the day on the best of the last days.
//! Whenever something else than clouds can be the reason for little power, there is no guess: a wrong one is worse than
//! none. `docs/data.md` explains the rules. The numbers are first guesses themselves.

use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
    time::Duration,
};

use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx as _;
use nichikon_decoder::{GridConnection, OutputRestraint};
use sqlx::PgPool;
use tokio::time::Instant;

use super::Sky;
use crate::{SiteId, api::TOLERANCE, db::column};

/// Days that are looked back. The sun moves little in this time.
///
/// Two of them have to have been sunny at this time of the day, because the second-best one counts. Mostly that is so.
/// If not, as can happen in the rainy season or in winter at the Sea of Japan, a grey sky is compared with another grey
/// one and called clear. Nothing notices that.
const DAYS: i32 = 21;
/// Not one of the calendar, because the sun does not know of summer time.
const DAY: SignedDuration = SignedDuration::from_hours(24);
/// Those of them that must have enough readings.
const MIN_DAYS: usize = 5;

/// What counts as the present.
const PRESENT: SignedDuration = SignedDuration::from_mins(10);
const MIN_PRESENT: usize = 5;

/// On the days before, this much on either side of the middle of the present.
const AROUND: SignedDuration = SignedDuration::from_mins(10);
const MIN_AROUND: usize = 10;

/// If the sunny day has less than this part of the highest power of all these days, the sun is too low.
const LOW_SUN: f64 = 0.25;

/// If the power of the sunny days is below this part of itself this much earlier or later, it is too steep: in three
/// weeks, sunrise and sunset move by up to this much, so what was sunny then says little about now. Where that is
/// depends on the direction of the roof. With 0.6, a clear sky in October would still be called cloudy for up to 50
/// minutes a day. A test below calculates that there is nothing left of it.
const STEADY: f64 = 0.8;
const BESIDE: SignedDuration = SignedDuration::from_mins(30);

/// With less than this part of the sunny day, it is not only the clouds: even a thunderstorm leaves more.
const NOTHING: f64 = 0.02;

/// From this part of the sunny day on, the sky is clear, and from the second one on it is cloudy.
const CLEAR: f64 = 0.7;
const CLOUDY: f64 = 0.35;

/// By how much more a limit has to be crossed for a change, so that the sky does not go back and forth.
const MARGIN: f64 = 0.05;

/// The guess before counts for this long.
const MEMORY: Duration = Duration::from_secs(60 * 60);

/// Charge from which on the battery may take less than what is generated.
const FULL: i16 = 95;
/// Power in W from which on something is really sold.
const SELLING: i32 = 50;

/// What a reading says about the sun.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Minute {
    /// Age by the clock of the server.
    age: SignedDuration,
    /// What was generated in W. `None` if that is not known, or if something else than the sun may have limited it.
    power: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Clouds {
    Clear,
    Cloudy,
    Overcast,
}

impl Clouds {
    fn sky(self) -> Sky {
        let percent = match self {
            Self::Clear => 10,
            Self::Cloudy => 60,
            Self::Overcast => 95,
        };
        // Whether it rains cannot be seen from the power.
        Sky {
            cloud_cover: Some(percent),
            ..Sky::default()
        }
    }

    /// From the part of what the panels generate under a clear sky, and from the guess before.
    fn new(part: f64, before: Option<Self>) -> Option<Self> {
        // Up or down, away from where it has been.
        let limit = |limit: f64, was_above: fn(Self) -> bool| match before {
            Some(before) if was_above(before) => limit - MARGIN,
            Some(_) => limit + MARGIN,
            None => limit,
        };
        if part < NOTHING {
            None
        } else if part >= limit(CLEAR, |before| before == Self::Clear) {
            Some(Self::Clear)
        } else if part >= limit(CLOUDY, |before| before != Self::Overcast) {
            Some(Self::Cloudy)
        } else {
            Some(Self::Overcast)
        }
    }
}

/// The part of what the panels generate under a clear sky at this time of the day. `None` if that cannot be said.
///
/// `highest` is the highest average of a quarter of an hour in all these days.
fn part_of_clear_sky(minutes: &[Minute], highest: f64) -> Option<f64> {
    let present = || minutes.iter().filter(|minute| minute.age < PRESENT);
    let newest = present().map(|minute| minute.age).min()?;
    // All of them have to be usable. One that is not says that something else is going on.
    let powers: Vec<_> = present().map(|m| m.power).collect::<Option<_>>()?;
    if newest > TOLERANCE || powers.len() < MIN_PRESENT {
        return None;
    }

    let middle = PRESENT / 2;
    let clear = under_a_clear_sky(minutes, middle)?;
    let earlier = under_a_clear_sky(minutes, middle + BESIDE)?;
    let later = under_a_clear_sky(minutes, middle - BESIDE)?;
    let is_steady = earlier.min(later) >= clear * STEADY;
    (clear > 0.0 && clear >= highest * LOW_SUN && is_steady).then(|| average(&powers) / clear)
}

/// What the panels generated on a sunny one of the days before, around the time of the day that was this long ago.
fn under_a_clear_sky(minutes: &[Minute], ago: SignedDuration) -> Option<f64> {
    let days = (1..=DAYS).filter_map(|day| {
        let middle = DAY * day + ago;
        let around = minutes
            .iter()
            .filter(|m| (m.age - middle).abs() <= AROUND)
            .filter_map(|m| m.power);
        let around: Vec<_> = around.collect();
        (around.len() >= MIN_AROUND).then(|| average(&around))
    });
    let mut days: Vec<_> = days.collect();
    if days.len() < MIN_DAYS {
        return None;
    }
    days.sort_by(f64::total_cmp);
    // Not the best one: the sun between clouds can be stronger than under a clear sky.
    Some(days[days.len() - 2])
}

fn average(powers: &[i32]) -> f64 {
    powers.iter().copied().map(f64::from).sum::<f64>() / powers.len() as f64
}

/// What limits the power of the panels besides the sun, as far as a reading tells.
#[derive(Debug, Clone, Copy)]
struct Limits {
    soc_percent: Option<i16>,
    chargeable_wh: Option<i32>,
    grid_power: Option<i32>,
    is_restrained: bool,
    is_islanded: bool,
    has_fault: bool,
}

impl Limits {
    /// Whether the panels could give all that the sun allows.
    ///
    /// With a full battery and nothing sold, they give only what the house uses. If it is not known whether that is
    /// so, it may be. Restraint, a fault and the grid count only if the device says so, as everywhere else.
    fn are_none(self) -> bool {
        let is_full =
            self.chargeable_wh == Some(0) || self.soc_percent.is_none_or(|soc| soc >= FULL);
        let is_selling = self.grid_power.is_some_and(|power| power >= SELLING);
        !(self.is_restrained || self.is_islanded || self.has_fault || is_full && !is_selling)
    }
}

/// Guesses the weather of homes.
#[derive(Default)]
pub(crate) struct Guesses {
    /// The last guess for each home.
    last: Mutex<HashMap<SiteId, (Instant, Clouds)>>,
}

impl Guesses {
    /// The present weather at a home. `None` if there is nothing to go by.
    pub async fn at(
        &self,
        pool: &PgPool,
        site: SiteId,
        now: Timestamp,
    ) -> sqlx::Result<Option<Sky>> {
        let (minutes, highest) = read(pool, site, now).await?;
        let part = highest.and_then(|highest| part_of_clear_sky(&minutes, highest));
        Ok(part.and_then(|part| self.next(site, part)).map(Clouds::sky))
    }

    fn next(&self, site: SiteId, part: f64) -> Option<Clouds> {
        let now = Instant::now();
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        last.retain(|_, (at, _)| now < *at + MEMORY);
        let clouds = Clouds::new(part, last.get(&site).map(|(_, clouds)| *clouds))?;
        last.insert(site, (now, clouds));
        Some(clouds)
    }
}

/// The readings around this time of the day, of today and of the days before, and the highest average of a quarter of
/// an hour in this time.
///
/// The days are given as a list. With `generate_series` and their number, PostgreSQL would expect far more rows, and could
/// think that it is worth compiling the query.
async fn read(
    pool: &PgPool,
    site: SiteId,
    now: Timestamp,
) -> sqlx::Result<(Vec<Minute>, Option<f64>)> {
    let around = |day: i32| {
        let middle = now - DAY * day - PRESENT / 2;
        let from = (middle - BESIDE - AROUND).to_sqlx();
        (from, (middle + BESIDE + AROUND).to_sqlx())
    };
    let (from, until): (Vec<_>, Vec<_>) = (0..=DAYS).map(around).unzip();
    let rows = sqlx::query!(
        r#"SELECT m.ts, m.pv_power, m.grid_power, m.soc_percent, m.chargeable_wh, m.output_restraint,
                  m.grid_connection, m.fault,
                  (SELECT max(pv_power_avg) FROM rollup_15m
                   WHERE site_id = $1 AND bucket_start > $2) AS highest
           FROM unnest($3::timestamptz[], $4::timestamptz[]) AS span (first, last)
           CROSS JOIN LATERAL (
               SELECT ts, soc_percent, chargeable_wh, output_restraint, grid_connection, fault,
                      coalesce(pv_power_avg, pv_power_w) AS pv_power,
                      coalesce(grid_power_avg, grid_power_w) AS grid_power
               FROM samples_1m
               WHERE site_id = $1 AND ts >= span.first AND ts <= span.last
           ) AS m"#,
        site.0,
        (now - DAY * DAYS).to_sqlx(),
        &from as _,
        &until as _
    )
    .fetch_all(pool)
    .await?;
    let highest = rows.first().and_then(|row| row.highest);
    let minutes = rows.into_iter().map(|row| {
        let limits = Limits {
            soc_percent: row.soc_percent,
            chargeable_wh: row.chargeable_wh,
            grid_power: row.grid_power,
            is_restrained: row
                .output_restraint
                .and_then(column::to_restraint)
                .is_some_and(OutputRestraint::is_restrained),
            is_islanded: row
                .grid_connection
                .and_then(column::to_connection)
                .is_some_and(GridConnection::is_islanded),
            has_fault: row.fault == Some(true),
        };
        Minute {
            age: now.duration_since(row.ts.to_jiff()),
            power: row.pv_power.filter(|_| limits.are_none()),
        }
    });
    Ok((minutes.collect(), highest))
}

#[cfg(test)]
mod tests {
    use tokio::time::advance;

    use super::*;

    const HIGHEST: f64 = 4000.0;

    fn minute(day: i64, minute: i64, power: i32) -> Minute {
        Minute {
            age: SignedDuration::from_mins(day * 24 * 60 + minute),
            power: Some(power),
        }
    }

    /// Now this power, and on each day before one of these for the whole time, the last day first.
    fn readings(now: i32, days: &[i32]) -> Vec<Minute> {
        let present = (0..10).map(|age| minute(0, age, now));
        let before = days
            .iter()
            .zip(1..)
            .flat_map(|(power, day)| (-35..=45).map(move |age| minute(day, age, *power)));
        present.chain(before).collect()
    }

    const DAYS_BEFORE: [i32; 6] = [500, 2000, 1000, 3000, 100, 1500];

    #[test]
    fn the_present_is_compared_with_the_second_best_day() {
        let part = |now, days: &[i32]| part_of_clear_sky(&readings(now, days), HIGHEST);
        assert_eq!(part(1000, &DAYS_BEFORE), Some(0.5));
        assert_eq!(part(3000, &DAYS_BEFORE), Some(1.5));
        assert_eq!(part(0, &DAYS_BEFORE), Some(0.0));
        assert_eq!(part(1000, &[2000; 5]), Some(0.5));
        assert_eq!(part(1000, &[2000; 4]), None);
        assert_eq!(part(1000, &[]), None);
        // No further than 21 days back.
        let long_ago = [&[1000; 21][..], &[2000; 5]].concat();
        assert_eq!(part(1000, &long_ago), Some(1.0));
    }

    #[test]
    fn a_day_counts_only_with_readings_around_the_same_time() {
        let mut minutes = readings(1000, &DAYS_BEFORE);
        // The second best day has 10 readings left, and then 9.
        let is_second = |m: &Minute| m.power == Some(2000);
        // Those before it are of the time half an hour later.
        let first = minutes.iter().position(is_second).unwrap() + 30;
        minutes.drain(first..first + 11);
        assert_eq!(part_of_clear_sky(&minutes, HIGHEST), Some(0.5));
        minutes.remove(first);
        assert_eq!(part_of_clear_sky(&minutes, HIGHEST), Some(1000.0 / 1500.0));

        // What was limited does not count either.
        let mut minutes = readings(1000, &DAYS_BEFORE);
        for minute in minutes
            .iter_mut()
            .filter(|m| is_second(m))
            .skip(30)
            .take(12)
        {
            minute.power = None;
        }
        assert_eq!(part_of_clear_sky(&minutes, HIGHEST), Some(1000.0 / 1500.0));

        // An hour later on the days before.
        let mut minutes = readings(1000, &DAYS_BEFORE);
        for minute in minutes.iter_mut().skip(10) {
            minute.age -= SignedDuration::from_hours(1);
        }
        assert_eq!(part_of_clear_sky(&minutes, HIGHEST), None);
    }

    #[test]
    fn without_enough_of_the_present_there_is_no_guess() {
        let with = |change: &dyn Fn(&mut Vec<Minute>)| {
            let mut minutes = readings(1000, &DAYS_BEFORE);
            change(&mut minutes);
            part_of_clear_sky(&minutes, HIGHEST)
        };
        assert!(with(&|minutes| drop(minutes.drain(3..8))).is_some());
        assert_eq!(with(&|minutes| drop(minutes.drain(3..9))), None);
        assert_eq!(with(&|minutes| drop(minutes.drain(..10))), None);
        // The newest one is 3 minutes old, and 4.
        assert!(with(&|minutes| drop(minutes.drain(..3))).is_some());
        assert_eq!(with(&|minutes| drop(minutes.drain(..4))), None);
        // A single one that was limited.
        assert_eq!(with(&|minutes| minutes[9].power = None), None);
    }

    #[test]
    fn a_low_sun_says_nothing() {
        let part = |highest| part_of_clear_sky(&readings(600, &[600; 6]), highest);
        assert_eq!(part(2400.0), Some(1.0));
        assert_eq!(part(2401.0), None);
        // At night, and without panels.
        for highest in [4000.0, 0.0] {
            let night = readings(0, &[0; 6]);
            assert_eq!(part_of_clear_sky(&night, highest), None);
        }
    }

    #[test]
    fn a_limit_other_than_the_sun_is_noticed() {
        let free = Limits {
            soc_percent: Some(50),
            chargeable_wh: Some(3000),
            grid_power: Some(0),
            is_restrained: false,
            is_islanded: false,
            has_fault: false,
        };
        let full = Limits {
            soc_percent: Some(100),
            chargeable_wh: Some(0),
            ..free
        };
        let selling = Some(1000);
        for (limits, expected) in [
            (free, true),
            (full, false),
            (
                Limits {
                    grid_power: selling,
                    ..full
                },
                true,
            ),
            (
                Limits {
                    grid_power: Some(49),
                    ..full
                },
                false,
            ),
            (
                Limits {
                    grid_power: Some(-1000),
                    ..full
                },
                false,
            ),
            (
                Limits {
                    grid_power: None,
                    ..full
                },
                false,
            ),
            (
                Limits {
                    grid_power: None,
                    ..free
                },
                true,
            ),
            (
                Limits {
                    soc_percent: Some(95),
                    ..free
                },
                false,
            ),
            (
                Limits {
                    soc_percent: Some(94),
                    ..free
                },
                true,
            ),
            (
                Limits {
                    chargeable_wh: Some(0),
                    ..free
                },
                false,
            ),
            // It may be full.
            (
                Limits {
                    soc_percent: None,
                    ..free
                },
                false,
            ),
            (
                Limits {
                    soc_percent: None,
                    grid_power: selling,
                    ..free
                },
                true,
            ),
            (
                Limits {
                    chargeable_wh: None,
                    ..free
                },
                true,
            ),
            (
                Limits {
                    is_restrained: true,
                    grid_power: selling,
                    ..free
                },
                false,
            ),
            (
                Limits {
                    is_islanded: true,
                    ..free
                },
                false,
            ),
            (
                Limits {
                    has_fault: true,
                    ..free
                },
                false,
            ),
        ] {
            assert_eq!(limits.are_none(), expected, "{limits:?}");
        }
    }

    #[test]
    fn a_change_needs_more_than_the_limit() {
        use Clouds::*;
        for (before, part, expected) in [
            (None, 0.70, Some(Clear)),
            (None, 0.69, Some(Cloudy)),
            (None, 0.35, Some(Cloudy)),
            (None, 0.34, Some(Overcast)),
            (None, 0.02, Some(Overcast)),
            (None, 0.01, None),
            (Some(Clear), 0.01, None),
            (Some(Clear), 0.66, Some(Clear)),
            (Some(Clear), 0.64, Some(Cloudy)),
            (Some(Clear), 0.31, Some(Cloudy)),
            (Some(Clear), 0.29, Some(Overcast)),
            (Some(Cloudy), 0.74, Some(Cloudy)),
            (Some(Cloudy), 0.76, Some(Clear)),
            (Some(Cloudy), 0.31, Some(Cloudy)),
            (Some(Cloudy), 0.29, Some(Overcast)),
            (Some(Overcast), 0.39, Some(Overcast)),
            (Some(Overcast), 0.41, Some(Cloudy)),
            (Some(Overcast), 0.76, Some(Clear)),
        ] {
            assert_eq!(Clouds::new(part, before), expected, "{before:?}, {part}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_guess_before_is_forgotten_after_an_hour() {
        let guesses = Guesses::default();
        let (home, other) = (SiteId(1), SiteId(2));
        assert_eq!(guesses.next(home, 0.8), Some(Clouds::Clear));
        assert_eq!(guesses.next(home, 0.66), Some(Clouds::Clear));
        assert_eq!(guesses.next(other, 0.66), Some(Clouds::Cloudy));
        advance(MEMORY).await;
        assert_eq!(guesses.next(home, 0.66), Some(Clouds::Cloudy));
        assert_eq!(guesses.last.lock().unwrap().len(), 1);
    }

    #[test]
    fn where_the_sunny_days_are_steep_there_is_no_guess() {
        // On all days before, this at the time itself and half an hour earlier and later.
        let part = |earlier, now, later| {
            let mut minutes = readings(1000, &[now; 6]);
            for minute in minutes.iter_mut().skip(10) {
                let since = minute.age.as_mins() % (24 * 60);
                // Until 35 minutes later, which is before a full day has passed.
                let since = if since > 12 * 60 {
                    since - 24 * 60
                } else {
                    since
                };
                minute.power = Some(match since {
                    ..=-15 => later,
                    25.. => earlier,
                    _ => now,
                });
            }
            part_of_clear_sky(&minutes, 2000.0)
        };
        assert_eq!(part(1600, 2000, 1600), Some(0.5));
        assert_eq!(part(1590, 2000, 2000), None);
        assert_eq!(part(2000, 2000, 1590), None);
        // Without readings for that, it is not known.
        let mut minutes = readings(1000, &DAYS_BEFORE);
        assert!(part_of_clear_sky(&minutes, HIGHEST).is_some());
        minutes.retain(|m| m.age.as_mins() % (24 * 60) < 30 || m.age.as_mins() < 30);
        assert_eq!(part_of_clear_sky(&minutes, HIGHEST), None);
    }

    /// Where the panels are, and their slope and direction from the north by way of the east, all in degrees.
    #[derive(Debug, Clone, Copy)]
    struct Roof {
        latitude: f64,
        longitude: f64,
        slope: f64,
        direction: f64,
    }

    /// Part of the highest possible power without any clouds. `minute` is counted from the start of the year, in UTC.
    ///
    /// The place of the sun is that of Spencer's formulas, and what the air lets through that of Meinel, with a tenth of
    /// it from the whole sky.
    fn cloudless(roof: Roof, minute: i64) -> f64 {
        let minute = minute as f64;
        let year = (minute / (24.0 * 60.0) - 0.5) / 365.0 * std::f64::consts::TAU;
        let terms = |c: [f64; 5]| {
            let (sin, cos) = year.sin_cos();
            let (sin2, cos2) = (2.0 * year).sin_cos();
            c[0] + c[1] * cos + c[2] * sin + c[3] * cos2 + c[4] * sin2
        };
        let late = 229.18 * terms([0.000075, 0.001868, -0.032077, -0.014615, -0.040849]);
        let declination = terms([0.006918, -0.399912, 0.070257, -0.006758, 0.000907]);
        let solar = minute % (24.0 * 60.0) + late + 4.0 * roof.longitude;
        let hour = (solar / 4.0 - 180.0).to_radians();
        let latitude = roof.latitude.to_radians();
        let up =
            latitude.sin() * declination.sin() + latitude.cos() * declination.cos() * hour.cos();
        if up <= 0.0 {
            return 0.0;
        }
        let east = -declination.cos() * hour.sin();
        let north =
            latitude.cos() * declination.sin() - latitude.sin() * declination.cos() * hour.cos();
        let air = 1.0 / (up + 0.50572 * (up.asin().to_degrees() + 6.07995).powf(-1.6364));
        let light = 1.353 * 0.7_f64.powf(air.powf(0.678));
        let (slope, direction) = (roof.slope.to_radians(), roof.direction.to_radians());
        let facing =
            up * slope.cos() + slope.sin() * (east * direction.sin() + north * direction.cos());
        light * (facing.max(0.0) + 0.1 * (1.0 + slope.cos()) / 2.0)
    }

    /// Autumn is the worst time, because every day is shorter than those before.
    #[test]
    fn a_clear_sky_is_never_called_cloudy_whatever_the_roof() {
        const HOUR: i64 = 60;
        for (latitude, longitude) in [(35.7, 139.8), (43.1, 141.4)] {
            // To the south, west and east.
            for (slope, direction) in [(20.0, 180.0), (30.0, 270.0), (30.0, 90.0)] {
                let roof = Roof {
                    latitude,
                    longitude,
                    slope,
                    direction,
                };
                // 15 June, 12 October and 15 December.
                for day in [165, 284, 348] {
                    let mut guesses = 0;
                    // From 4 to 20 o'clock in Japan.
                    for now in (-5 * HOUR..11 * HOUR).step_by(10) {
                        let now = day * 24 * HOUR + now;
                        let reading = |age: i64| Minute {
                            age: SignedDuration::from_mins(age),
                            power: Some((cloudless(roof, now - age) * 5000.0) as i32),
                        };
                        let around = |day: i64| (-35..=45).map(move |age| day * 24 * HOUR + age);
                        let days = (1..=i64::from(DAYS)).flat_map(around);
                        let minutes: Vec<_> = (0..10).chain(days).map(reading).collect();
                        let noon = (-3 * HOUR..9 * HOUR).step_by(10);
                        let noon = noon.map(|m| cloudless(roof, (day - 21) * 24 * HOUR + m));
                        let highest = noon.fold(0.0, f64::max) * 5000.0;
                        let Some(part) = part_of_clear_sky(&minutes, highest) else {
                            continue;
                        };
                        let clouds = Clouds::new(part, None);
                        assert_eq!(
                            clouds,
                            Some(Clouds::Clear),
                            "{roof:?}, {day}, {now}: {part}"
                        );
                        // Nor would half as much be called clear.
                        assert!(part < 1.4, "{roof:?}, {day}, {now}: {part}");
                        guesses += 1;
                    }
                    assert!(guesses >= 18, "{roof:?}, {day}: 3 hours, not {guesses}");
                }
            }
        }
    }
}
