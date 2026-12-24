//! What happens on one day: the weather, what the house uses, and what is out of the ordinary.
//!
//! All of it follows from the seed and the date alone, so a day is the same whenever the history is
//! made. The numbers are made up. They follow no real home.

use std::{f64::consts::TAU, ops::Range};

use jiff::civil::{Date, Weekday};

use crate::random::Random;

/// Minutes of a day, counted from its start.
pub type Minutes = Range<i64>;

const LATITUDE_DEGREES: f64 = 36.0;
/// Power of the solar panels with the sun straight above.
const PANELS_W: f64 = 4_400.0;

/// Something that is switched on for less than a minute, such as a kettle. It begins and ends within
/// the same minute, and never at its start, so the reading of the full minute does not show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShortLoad {
    pub watts: i32,
    pub seconds: i32,
}

/// Codes of faults. They mean nothing.
const FAULT_CODES: [u16; 3] = [101, 205, 4_097];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sky {
    Clear,
    Mixed,
    Cloudy,
    Rain,
}

#[derive(Debug, Clone)]
pub struct Day {
    pub sky: Sky,
    /// Share of the light that comes through on average.
    clearness: f64,
    /// Average temperature in degrees.
    temperature: f64,
    declination: f64,
    is_free: bool,
    /// Times at which something uses so many watts.
    appliances: Vec<(Minutes, f64)>,
    /// With the minutes in which they are used.
    short_loads: Vec<(i64, ShortLoad)>,
    pub restraint: Option<Minutes>,
    pub fault: Option<(Minutes, u16)>,
    /// When the battery is charged because somebody asked for it.
    pub manual_charging: Option<Minutes>,
    /// Times without readings. They can go on after the end of the day.
    pub gaps: Vec<Minutes>,
    clouds: Random,
    drift: f64,
    lost: Random,
}

impl Day {
    pub fn new(seed: u64, date: Date) -> Self {
        let number = i64::from((date - Date::constant(2000, 1, 1)).get_days());
        let stream = |kind: u64| Random::new(seed, number as u64 * 8 + kind);
        let mut weather = stream(0);
        let season = TAU * f64::from(date.day_of_year()) / 365.25;

        // The rainy season in June and early July, and dry winters.
        let rain = match date.month() {
            6 => 0.35,
            7 | 9 => 0.2,
            12 | 1 | 2 => 0.06,
            _ => 0.14,
        };
        let sky = match weather.share() {
            x if x < rain => Sky::Rain,
            x if x < rain + 0.18 => Sky::Cloudy,
            x if x < rain + 0.45 => Sky::Mixed,
            _ => Sky::Clear,
        };
        let clearness = match sky {
            Sky::Clear => weather.between(0.88, 1.0),
            Sky::Mixed => weather.between(0.5, 0.75),
            Sky::Cloudy => weather.between(0.2, 0.4),
            Sky::Rain => weather.between(0.05, 0.18),
        };
        // Coldest at the end of January.
        let temperature = 15.5 - 11.0 * (season - 0.45).cos() + weather.between(-3.0, 3.0);

        let is_free = matches!(date.weekday(), Weekday::Saturday | Weekday::Sunday);
        let mut day = Self {
            sky,
            clearness,
            temperature,
            declination: (-23.44_f64).to_radians() * (season + 0.17).cos(),
            is_free,
            appliances: appliances(&mut stream(1), is_free, temperature),
            short_loads: short_loads(&mut stream(5), is_free),
            restraint: None,
            fault: None,
            manual_charging: None,
            gaps: Vec::new(),
            clouds: stream(2),
            drift: 0.0,
            lost: stream(3),
        };
        day.add_events(&mut stream(4), date);
        day
    }

    fn add_events(&mut self, random: &mut Random, date: Date) {
        // In spring, much is generated and little is used, most of all on free days.
        let is_spring = (3..=5).contains(&date.month());
        if self.sky == Sky::Clear
            && is_spring
            && random.chance(if self.is_free { 0.5 } else { 0.1 })
        {
            let start = random.whole(10 * 60, 12 * 60);
            self.restraint = Some(start..start + random.whole(20, 180));
        }
        if random.chance(1.0 / 120.0) {
            let start = random.whole(0, 24 * 60);
            let code = FAULT_CODES[random.whole(0, FAULT_CODES.len() as i64) as usize];
            self.fault = Some((start..start + random.whole(3, 360), code));
        }
        if random.chance(1.0 / 60.0) {
            let start = random.whole(0, 5 * 60);
            self.manual_charging = Some(start..start + random.whole(60, 240));
        }
        // Mostly the network, sometimes the power, and once in a while nobody notices for days.
        for (probability, shortest, longest) in [
            (1.0 / 12.0, 5, 90),
            (1.0 / 90.0, 3 * 60, 20 * 60),
            (1.0 / 300.0, 24 * 60, 5 * 24 * 60),
        ] {
            if random.chance(probability) {
                let start = random.whole(0, 24 * 60);
                self.gaps
                    .push(start..start + random.whole(shortest, longest));
            }
        }
    }

    /// Generated power in W. To be called for each minute in turn.
    pub fn solar_w(&mut self, minute: i64) -> i32 {
        let hour_angle = TAU * (minute as f64 / 1440.0 - 0.5);
        let latitude = LATITUDE_DEGREES.to_radians();
        let height = latitude.sin() * self.declination.sin()
            + latitude.cos() * self.declination.cos() * hour_angle.cos();
        // Clouds move on slowly.
        self.drift = 0.93 * self.drift + self.clouds.between(-0.12, 0.12);
        let restless = match self.sky {
            Sky::Clear => 0.1,
            Sky::Mixed => 1.0,
            Sky::Cloudy => 0.4,
            Sky::Rain => 0.15,
        };
        if height <= 0.0 {
            return 0;
        }
        let light = (self.clearness + restless * self.drift).clamp(0.03, 1.0);
        // Warm panels give less.
        let warmth = 1.0 - 0.004 * (self.temperature - 10.0).max(0.0);
        (PANELS_W * height.powf(1.15) * light * warmth) as i32
    }

    /// Power that the house uses in W.
    pub fn house_w(&self, minute: i64, random: &mut Random) -> i32 {
        let hour = minute as f64 / 60.0;
        // Up in the morning and home in the evening, and in between only on free days.
        let bump = |middle: f64, width: f64| (-((hour - middle) / width).powi(2)).exp();
        let daytime = if self.is_free { 0.6 } else { 0.1 };
        let presence = bump(7.2, 1.3) + 1.2 * bump(20.0, 2.6) + daytime * bump(13.0, 4.0);
        let outside = self.temperature - 4.0 * (TAU * (hour - 3.0) / 24.0).cos();
        let heating = 45.0 * (17.0 - outside).max(0.0);
        let cooling = 90.0 * (outside - 25.0).max(0.0);
        let climate = (heating + cooling) * (0.15 + presence).min(1.0);
        let appliances = self
            .appliances
            .iter()
            .filter(|(time, _)| time.contains(&minute));
        let appliances: f64 = appliances.map(|(_, watts)| watts).sum();
        let base = 170.0 + 230.0 * presence + climate;
        (base * random.between(0.9, 1.1) + appliances) as i32
    }

    pub fn short_load(&self, minute: i64) -> Option<ShortLoad> {
        let mut loads = self.short_loads.iter();
        loads.find(|(at, _)| *at == minute).map(|(_, load)| *load)
    }

    /// Whether the reading of this minute gets lost, for no special reason.
    pub fn loses_reading(&mut self) -> bool {
        self.lost.chance(1.0 / 3_000.0)
    }
}

fn appliances(random: &mut Random, is_free: bool, temperature: f64) -> Vec<(Minutes, f64)> {
    let mut appliances = Vec::new();
    let mut add = |probability: f64, start: Minutes, length: Minutes, watts: Range<f64>| {
        // Always the same count of numbers, so that one more does not change all others.
        let is_used = random.chance(probability);
        let start = random.whole(start.start, start.end);
        let length = random.whole(length.start, length.end);
        let watts = random.between(watts.start, watts.end);
        if is_used {
            appliances.push((start..start + length, watts));
        }
    };
    let at = |hour: f64| (hour * 60.0) as i64;
    // Hot water at night, more of it when it is cold.
    let water = at(1.0) + ((20.0 - temperature).max(0.0) * 5.0) as i64;
    add(0.97, at(1.5)..at(3.0), water..water + 40, 900.0..1_100.0);
    // Breakfast, the washing, lunch, dinner, and a bath.
    add(0.9, at(6.3)..at(7.5), 3..7, 1_000.0..1_300.0);
    add(0.8, at(6.5)..at(8.0), 4..12, 800.0..1_400.0);
    add(0.6, at(7.0)..at(9.5), 35..60, 250.0..500.0);
    add(
        if is_free { 0.8 } else { 0.2 },
        at(11.5)..at(12.8),
        10..30,
        900.0..1_800.0,
    );
    add(0.9, at(17.8)..at(19.3), 15..40, 1_000.0..2_200.0);
    add(0.7, at(18.2)..at(19.8), 5..20, 800.0..1_300.0);
    add(0.5, at(20.0)..at(22.5), 8..20, 900.0..1_200.0);
    if is_free {
        add(0.3, at(9.5)..at(16.0), 20..60, 700.0..1_100.0);
    }
    appliances
}

/// Mostly in the morning and in the evening.
fn short_loads(random: &mut Random, is_free: bool) -> Vec<(i64, ShortLoad)> {
    let mut loads = Vec::new();
    for (probability, from, to) in [
        (0.9, 6, 9),
        (0.5, 6, 9),
        (if is_free { 0.8 } else { 0.2 }, 10, 17),
        (0.9, 17, 23),
        (0.6, 17, 23),
    ] {
        let minute = random.whole(from * 60, to * 60);
        let load = ShortLoad {
            watts: random.whole(900, 1_400) as i32,
            seconds: random.whole(20, 56) as i32,
        };
        if random.chance(probability) {
            loads.push((minute, load));
        }
    }
    loads
}

#[cfg(test)]
mod tests {
    use super::*;

    fn days(from: Date, count: i64) -> impl Iterator<Item = (Date, Day)> {
        from.series(jiff::Span::new().days(1))
            .take(count as usize)
            .map(|date| (date, Day::new(1, date)))
    }

    fn solar_wh(mut day: Day) -> i64 {
        (0..1440)
            .map(|minute| i64::from(day.solar_w(minute)))
            .sum::<i64>()
            / 60
    }

    fn house_wh(day: &Day) -> i64 {
        let mut random = Random::new(1, 0);
        let watts = (0..1440).map(|minute| i64::from(day.house_w(minute, &mut random)));
        watts.sum::<i64>() / 60
    }

    #[test]
    fn a_day_depends_on_the_seed_and_the_date_alone() {
        let date = Date::constant(2026, 5, 3);
        let text = |seed, date| format!("{:?}", Day::new(seed, date));
        assert_eq!(text(1, date), text(1, date));
        assert_ne!(text(1, date), text(2, date));
        assert_ne!(text(1, date), text(1, date.tomorrow().unwrap()));
    }

    #[test]
    fn summer_and_winter_differ_and_the_nights_are_dark() {
        let average =
            |from, of: fn(Day) -> i64| days(from, 60).map(|(_, day)| of(day)).sum::<i64>() / 60;
        let (july, january) = (Date::constant(2026, 7, 1), Date::constant(2026, 1, 1));
        let april = Date::constant(2026, 4, 1);
        let (summer, winter) = (average(july, solar_wh), average(january, solar_wh));
        assert!(summer > winter && winter > 5_000, "{summer} {winter}");
        assert!(summer < 35_000, "{summer}");
        let used = |from| average(from, |day| house_wh(&day));
        let (spring, summer, winter) = (used(april), used(july), used(january));
        assert!(
            spring < summer && spring < winter,
            "{spring} {summer} {winter}"
        );
        assert!(spring > 6_000 && winter < 30_000, "{spring} {winter}");
        for (date, mut day) in days(january, 60) {
            assert!((0..6 * 60).all(|minute| day.solar_w(minute) == 0), "{date}");
        }
    }

    #[test]
    fn a_few_years_have_everything_that_can_happen() {
        let all: Vec<_> = days(Date::constant(2022, 1, 1), 4 * 365).collect();
        let count = |has: fn(&Day) -> bool| all.iter().filter(|(_, day)| has(day)).count();
        for (what, count, expected) in [
            ("rain", count(|day| day.sky == Sky::Rain), 100..400),
            ("restraint", count(|day| day.restraint.is_some()), 20..150),
            ("fault", count(|day| day.fault.is_some()), 4..30),
            (
                "charging",
                count(|day| day.manual_charging.is_some()),
                8..50,
            ),
            ("gaps", count(|day| !day.gaps.is_empty()), 60..250),
        ] {
            assert!(expected.contains(&count), "{what}: {count}");
        }
        let longest = |day: &Day| day.gaps.iter().map(|gap| gap.end - gap.start).max();
        assert!(all.iter().filter_map(|(_, day)| longest(day)).max() > Some(24 * 60));
    }
}
