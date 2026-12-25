//! The device in the home, minute by minute: where the power goes, what the counters show, and what a
//! collector would have read.

use std::ops::Range;

use jiff::{SignedDuration, Timestamp, civil::Date, tz::TimeZone};
use nichikon_decoder::{
    GridConnection, Metrics, ModeSchedule, OperatingState, OperationMode, OutputRestraint,
    TimeOfDay,
};
use nichikon_server::{
    Reading,
    minutes::{MinutePower, PowerRange},
};

use crate::{
    day::{Day, Minutes},
    random::Random,
    start_of,
};

/// What a full battery can discharge when it is new.
const CAPACITY_WH: f64 = 10_000.0;
/// Share of the capacity that is lost in a day.
const AGING_PER_DAY: f64 = 0.018 / 365.0;
const MAX_CHARGING_W: i32 = 3_000;
const MAX_DISCHARGING_W: i32 = 3_000;
/// Always bought while the battery is discharging, so that nothing of it is sold by mistake.
const MARGIN_W: i32 = 30;
/// Energy that is left after a conversion between AC and DC.
const CONVERSION: f64 = 0.95;
/// What is left of the power of the solar panels when it is restrained.
const RESTRAINED_W: i32 = 1_800;

/// Minutes in which the mode is changed, after midnight.
const MODE_CHANGE: i64 = 9 * 60;

/// Something that happens at a certain time besides what each [`Day`] brings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Fault(u16),
    ManualCharging,
    Gap,
    Restraint,
    /// The home is supplied without the grid, as in a power cut.
    Islanded,
    /// All counters start again from 0, at the start of the time.
    Reset,
    /// There is a new device at the end of the time. Until then there is none.
    Replacement,
}

/// Energy since the counters began, in watt-seconds. Whole numbers of this size are exact.
#[derive(Debug, Clone, Copy, Default)]
struct Counters {
    generated: f64,
    bought: f64,
    sold: f64,
    charged_dc: f64,
    discharged_ac: f64,
    pcs_in: f64,
    pcs_out: f64,
}

pub struct Home {
    seed: u64,
    zone: TimeZone,
    /// Events that are not over, in minutes since the epoch.
    events: Vec<(Range<i64>, Event)>,
    counters: Counters,
    capacity_wh: f64,
    /// What can be discharged, in watt-seconds.
    stored: f64,
}

/// Watt-seconds in a watt-hour.
const HOUR: f64 = 3600.0;

/// How far the power of the house goes up and down within a minute in which nothing is switched.
const RIPPLE_W: i32 = 25;

/// Power in W that stays the same for some time.
#[derive(Clone, Copy)]
struct Flow {
    solar: i32,
    house: i32,
    /// Positive when charging.
    battery: i32,
}

impl Flow {
    /// Positive when selling.
    fn grid(&self) -> i32 {
        self.solar - self.battery - self.house
    }

    /// Positive from AC to DC.
    fn pcs(&self) -> i32 {
        self.battery - self.solar
    }
}

/// What there would be of a minute if the device had been read every second: with `flow`, and with the
/// other one for some seconds in between.
fn minute_power(flow: &Flow, short: Option<(Flow, i32)>) -> MinutePower {
    let range = |power: fn(&Flow) -> i32, ripple: i32| {
        let usual = power(flow);
        let (other, seconds) = short.map_or((usual, 0), |(flow, seconds)| (power(&flow), seconds));
        let sum = usual * (60 - seconds) + other * seconds;
        Some(PowerRange {
            avg: (f64::from(sum) / 60.0).round() as i32,
            min: usual.min(other) - ripple,
            max: usual.max(other) + ripple,
        })
    };
    // What is switched off does not go up and down.
    let while_on = |watts: i32| {
        if watts == 0 {
            0
        } else {
            RIPPLE_W.min(watts.abs())
        }
    };
    MinutePower {
        readings: 60,
        battery: range(|flow| flow.battery, while_on(flow.battery)),
        pv: range(|flow| flow.solar, while_on(flow.solar)),
        grid: range(Flow::grid, RIPPLE_W),
        house: range(|flow| flow.house, RIPPLE_W.min(flow.house)),
    }
}

/// The readings of one day.
pub struct DayReadings {
    pub readings: Vec<(Reading, MinutePower)>,
    /// Position of the first reading of a new device.
    pub replaced_at: Option<usize>,
}

impl Home {
    pub fn new(seed: u64, zone: TimeZone, events: Vec<(Range<i64>, Event)>) -> Self {
        let mut random = Random::new(seed, u64::MAX);
        // Not new when the history begins.
        let mut counter = || random.between(1.0, 5.0) * 1_000_000.0 * HOUR;
        let counters = Counters {
            generated: counter().floor(),
            bought: counter().floor(),
            sold: counter().floor(),
            charged_dc: counter().floor(),
            discharged_ac: counter().floor(),
            pcs_in: counter().floor(),
            pcs_out: counter().floor(),
        };
        Self {
            seed,
            zone,
            events,
            counters,
            capacity_wh: CAPACITY_WH,
            stored: 0.4 * CAPACITY_WH * HOUR,
        }
    }

    /// Lets a day pass, up to `now` if that is earlier. To be called for each day in turn.
    pub fn day(&mut self, date: Date, now: Timestamp) -> DayReadings {
        let (start, next) = (
            start_of(date, &self.zone),
            start_of(date.tomorrow().expect("within range"), &self.zone),
        );
        let mut day = Day::new(self.seed, date);
        let mut uses = Random::new(self.seed, start.as_second() as u64);
        let modes = [date.yesterday().expect("within range"), date]
            .map(|date| automatic_mode(self.seed, date));

        let offset = start.as_second() / 60;
        self.add_events(&mut day, offset);
        let mut readings = Vec::with_capacity(1_500);
        let mut replaced_at = None;
        for minute in 0..next.duration_since(start).as_secs() / 60 {
            let ts = start + SignedDuration::from_mins(minute);
            if ts > now {
                break;
            }
            let at = offset + minute;
            let mut fault = None;
            let mut is_restrained = false;
            let mut is_islanded = false;
            let mut is_charged_manually = false;
            let mut is_silent = day.loses_reading();
            let mut has_device = true;
            for (time, event) in &self.events {
                if *event == Event::Reset && time.start == at {
                    self.counters = Counters::default();
                } else if *event == Event::Replacement && time.end == at {
                    self.counters = Counters::default();
                    self.capacity_wh = CAPACITY_WH;
                    self.stored = 0.3 * CAPACITY_WH * HOUR;
                    replaced_at = Some(readings.len());
                    is_silent = false;
                }
                if time.contains(&at) {
                    match event {
                        Event::Fault(code) => fault = Some(*code),
                        Event::ManualCharging => is_charged_manually = true,
                        Event::Gap => is_silent = true,
                        Event::Restraint => is_restrained = true,
                        Event::Islanded => is_islanded = true,
                        Event::Reset => {}
                        Event::Replacement => has_device = false,
                    }
                }
            }

            let sun = day.solar_w(minute);
            let house = day.house_w(minute, &mut uses);
            if !has_device {
                continue;
            }
            let automatic = modes[usize::from(minute >= MODE_CHANGE)];
            let mode = if is_charged_manually {
                OperationMode::ManualCharging
            } else {
                automatic
            };
            let solar = if is_restrained {
                sun.min(RESTRAINED_W)
            } else {
                sun
            };
            let with_house = |house| {
                if is_islanded {
                    return self.without_grid(solar, house);
                }
                let battery = match fault {
                    Some(_) => 0,
                    None => self.battery_w(mode, minute, solar, house),
                };
                Flow {
                    solar,
                    house,
                    battery,
                }
            };
            let flow = with_house(house);
            let short = day
                .short_load(minute)
                .map(|load| (with_house(house + load.watts), load.seconds));
            if !is_silent {
                let mut metrics = self.metrics(&flow, mode, automatic);
                metrics.fault = Some(fault.is_some());
                metrics.fault_code = fault;
                metrics.output_restraint = Some(match is_restrained {
                    true => OutputRestraint::OutputControl,
                    false => OutputRestraint::NotRestrained,
                });
                metrics.grid_connection = Some(match is_islanded {
                    true => GridConnection::Independent,
                    false => GridConnection::ReverseFlow,
                });
                readings.push((Reading { ts, metrics }, minute_power(&flow, short)));
            }
            let (other, seconds) = short.unwrap_or((flow, 0));
            self.pass(&flow, 60 - seconds);
            self.pass(&other, seconds);
        }
        self.events.retain(|(time, _)| time.end > offset + 24 * 60);
        self.capacity_wh -= CAPACITY_WH * AGING_PER_DAY;
        DayReadings {
            readings,
            replaced_at,
        }
    }

    fn add_events(&mut self, day: &mut Day, offset: i64) {
        let shifted = |time: Minutes| time.start + offset..time.end + offset;
        let mut add = |time: Option<Minutes>, event| {
            self.events.extend(time.map(|time| (shifted(time), event)));
        };
        add(day.restraint.take(), Event::Restraint);
        add(day.manual_charging.take(), Event::ManualCharging);
        if let Some((time, code)) = day.fault.take() {
            add(Some(time), Event::Fault(code));
        }
        for gap in day.gaps.drain(..) {
            add(Some(gap), Event::Gap);
        }
    }

    /// As much of a power as the battery can be charged with for a minute.
    fn charging_w(&self, watts: i32) -> i32 {
        let room = (self.capacity_wh * HOUR - self.stored) / 60.0 / CONVERSION;
        watts.clamp(0, MAX_CHARGING_W).min(room.max(0.0) as i32)
    }

    /// As much of a power as the battery can deliver for a minute.
    fn discharging_w(&self, watts: i32) -> i32 {
        let left = (self.stored / 60.0) as i32;
        watts.clamp(0, MAX_DISCHARGING_W).min(left)
    }

    /// Nothing can be bought or sold. What nobody takes is not generated, and what is missing is not used.
    fn without_grid(&self, solar: i32, house: i32) -> Flow {
        if solar > house {
            let battery = self.charging_w(solar - house);
            Flow {
                solar: house + battery,
                house,
                battery,
            }
        } else {
            let battery = -self.discharging_w(house - solar);
            Flow {
                solar,
                house: solar - battery,
                battery,
            }
        }
    }

    /// What the battery does by itself.
    fn battery_w(&self, mode: OperationMode, minute: i64, solar: i32, house: i32) -> i32 {
        let charging = |watts| self.charging_w(watts);
        let discharging = |watts| -self.discharging_w(watts - MARGIN_W);
        match mode {
            OperationMode::ManualCharging => charging(MAX_CHARGING_W),
            OperationMode::Selling if (60..6 * 60).contains(&minute) => charging(MAX_CHARGING_W),
            OperationMode::Selling => discharging(house),
            OperationMode::Green | OperationMode::Other(_) if solar > house => {
                charging(solar - house)
            }
            OperationMode::Green | OperationMode::Other(_) => discharging(house - solar),
        }
    }

    fn pass(&mut self, flow: &Flow, seconds: i32) {
        let up = |watts: i32| f64::from(watts.max(0) * seconds);
        let c = &mut self.counters;
        c.generated += up(flow.solar);
        c.sold += up(flow.grid());
        c.bought += up(-flow.grid());
        c.charged_dc += up(flow.battery);
        c.discharged_ac += up(-flow.battery);
        c.pcs_in += up(flow.pcs());
        c.pcs_out += up(-flow.pcs());
        self.stored += up(flow.battery) * CONVERSION - up(-flow.battery);
        // Less than a watt for a minute cannot be discharged any more.
        if self.stored < 60.0 {
            self.stored = 0.0;
        }
    }

    fn metrics(&self, flow: &Flow, mode: OperationMode, automatic: OperationMode) -> Metrics {
        let wh = |energy: f64| Some((energy / HOUR).floor() as u32);
        let c = &self.counters;
        let full = self.capacity_wh * HOUR;
        let share = (self.stored / full).clamp(0.0, 1.0);
        Metrics {
            soc_percent: Some((share * 100.0).round() as u8),
            battery_power_w: Some(flow.battery),
            pv_power_w: Some(flow.solar),
            grid_power_w: Some(flow.grid()),
            house_power_w: Some(flow.house),
            pv_total_wh: wh(c.generated),
            charged_total_wh: wh(c.charged_dc / CONVERSION),
            discharged_total_wh: wh(c.discharged_ac),
            bought_total_wh: wh(c.bought),
            sold_total_wh: wh(c.sold),
            operating_state: Some(match flow.battery {
                1.. => OperatingState::Charging,
                0 => OperatingState::Standby,
                _ => OperatingState::Discharging,
            }),
            pcs_in_total_wh: wh(c.pcs_in),
            pcs_out_total_wh: wh(c.pcs_out),
            discharge_capacity_wh: wh(full),
            health_percent: Some((self.capacity_wh / CAPACITY_WH * 100.0).round() as u8),
            chargeable_wh: wh((full - self.stored).max(0.0) / CONVERSION / CONVERSION),
            dischargeable_wh: wh(self.stored),
            operation_mode: Some(mode),
            mode_schedule: Some(schedule(automatic)),
            charged_dc_total_wh: wh(c.charged_dc),
            discharged_dc_total_wh: wh(c.discharged_ac / CONVERSION),
            pcs_power_w: Some(flow.pcs()),
            pv_sold_total_wh: wh(c.sold),
            ..Metrics::default()
        }
    }
}

/// Mostly green, but selling for some weeks of each autumn. In some years, there are a few days of a
/// mode that nobody knows.
fn automatic_mode(seed: u64, date: Date) -> OperationMode {
    let mut random = Random::new(!seed, date.year() as u64);
    let day = i64::from(date.day_of_year());
    let selling = random.whole(245, 310);
    let selling = selling..selling + random.whole(10, 25);
    let unknown = random.whole(100, 150);
    let is_tried = random.chance(0.5);
    if selling.contains(&day) {
        OperationMode::Selling
    } else if is_tried && (unknown..unknown + 3).contains(&day) {
        OperationMode::Other(4)
    } else {
        OperationMode::Green
    }
}

fn schedule(mode: OperationMode) -> ModeSchedule {
    let time = |hour, minute| TimeOfDay::new(hour, minute).expect("a time");
    let (charge_stop, discharge_start) = match mode {
        OperationMode::Selling => (time(5, 59), time(6, 0)),
        _ => (time(1, 1), time(1, 2)),
    };
    ModeSchedule {
        mode,
        charge_start: time(1, 0),
        charge_stop,
        discharge_start,
        discharge_stop: time(0, 50),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone() -> TimeZone {
        TimeZone::get("Asia/Tokyo").unwrap()
    }

    const FIRST: Date = Date::constant(2026, 3, 1);

    /// All readings of some days.
    fn readings(
        seed: u64,
        days: usize,
        events: Vec<(Range<i64>, Event)>,
    ) -> Vec<(Reading, MinutePower)> {
        let mut home = Home::new(seed, zone(), events);
        FIRST
            .series(jiff::Span::new().days(1))
            .take(days)
            .flat_map(|date| home.day(date, Timestamp::MAX).readings)
            .collect()
    }

    #[test]
    fn the_same_seed_gives_the_same_readings() {
        let some = readings(1, 20, vec![]);
        assert_eq!(some, readings(1, 20, vec![]));
        assert_ne!(some, readings(2, 20, vec![]));
    }

    /// The average power of the minutes adds up to what the counters show, and the counters to what the
    /// house used.
    #[test]
    fn the_counters_follow_the_power() {
        let readings = readings(1, 20, vec![]);
        assert!(readings.len() > 15 * 1440);
        for hour in readings.as_chunks::<61>().0.iter().filter(|hour| {
            // Without a gap.
            hour[60].0.ts.duration_since(hour[0].0.ts) == SignedDuration::from_mins(60)
        }) {
            let (first, last) = (&hour[0].0.metrics, &hour[60].0.metrics);
            let sum = |power: fn(&MinutePower) -> Option<PowerRange>| {
                let watts = hour[..60]
                    .iter()
                    .map(|(_, minute)| power(minute).unwrap().avg);
                f64::from(watts.sum::<i32>()) / 60.0
            };
            let counted = |counter: fn(&Metrics) -> Option<u32>| {
                f64::from(counter(last).unwrap() - counter(first).unwrap())
            };
            let bought = counted(|m| m.bought_total_wh);
            let sold = counted(|m| m.sold_total_wh);
            let charged = counted(|m| m.charged_dc_total_wh);
            let discharged = counted(|m| m.discharged_total_wh);
            for (counted, summed) in [
                (counted(|m| m.pv_total_wh), sum(|m| m.pv)),
                (sold - bought, sum(|m| m.grid)),
                (charged - discharged, sum(|m| m.battery)),
            ] {
                // Two counters are rounded down, and so many averages rounded.
                assert!((counted - summed).abs() <= 1.5, "{counted} {summed}");
            }
            let pcs = counted(|m| m.pcs_out_total_wh) - counted(|m| m.pcs_in_total_wh);
            let house = sum(|m| m.house);
            assert!((bought - sold + pcs - house).abs() <= 4.0, "{house}");
        }
    }

    #[test]
    fn short_loads_are_in_the_average_and_the_maximum_but_not_in_the_reading() {
        let mut short = 0;
        for (reading, power) in readings(1, 30, vec![]) {
            let m = reading.metrics;
            for (moment, range) in [
                (m.pv_power_w, power.pv),
                (m.house_power_w, power.house),
                (m.grid_power_w, power.grid),
                (m.battery_power_w, power.battery),
            ] {
                let (moment, range) = (moment.unwrap(), range.unwrap());
                assert!(range.min <= moment && moment <= range.max);
                assert!(range.min <= range.avg && range.avg <= range.max);
            }
            let (pv, house) = (power.pv.unwrap(), power.house.unwrap());
            assert!(pv.min >= 0 && house.min >= 0);
            if house.max > m.house_power_w.unwrap() + 800 {
                assert!(house.avg > m.house_power_w.unwrap() + 250);
                short += 1;
            }
        }
        assert!((60..150).contains(&short), "{short}");
    }

    #[test]
    fn the_battery_does_what_its_mode_says() {
        for (reading, _) in readings(1, 60, vec![]) {
            let m = reading.metrics;
            let (battery, solar) = (m.battery_power_w.unwrap(), m.pv_power_w.unwrap());
            let (house, grid) = (m.house_power_w.unwrap(), m.grid_power_w.unwrap());
            assert_eq!(solar - battery - house, grid);
            if m.dischargeable_wh == Some(0) {
                assert!(battery >= -60 && m.soc_percent == Some(0), "{}", reading.ts);
            }
            if m.operation_mode == Some(OperationMode::Green) {
                assert!(battery <= (solar - house).max(0), "never from the grid");
                assert!(battery >= 0 || grid < 0, "never into the grid");
            }
            let at = reading.ts;
            assert!(m.soc_percent.unwrap() <= 100, "{at}");
        }
    }

    #[test]
    fn events_happen_when_they_are_meant_to() {
        let start = start_of(FIRST, &zone()).as_second() / 60;
        let at = |minute: i64| start + minute;
        let events = vec![
            (at(100)..at(110), Event::Fault(9)),
            (at(200)..at(230), Event::Gap),
            (at(300)..at(301), Event::Reset),
            (at(400)..at(460), Event::Replacement),
            (at(700)..at(720), Event::Restraint),
            (at(800)..at(900), Event::Islanded),
        ];
        let mut home = Home::new(1, zone(), events);
        let day = home.day(FIRST, Timestamp::MAX);
        let find = |minute: i64| {
            let mut readings = day.readings.iter().map(|(reading, _)| reading);
            let is_wanted = |reading: &&Reading| reading.ts.as_second() / 60 == at(minute);
            readings.find(is_wanted).map(|reading| &reading.metrics)
        };
        let faulty = |m: &Metrics| (m.fault, m.fault_code, m.battery_power_w == Some(0));
        assert_eq!(faulty(find(100).unwrap()), (Some(true), Some(9), true));
        assert_eq!(faulty(find(109).unwrap()), (Some(true), Some(9), true));
        assert_eq!(find(110).unwrap().fault, Some(false));
        assert!((200..230).all(|minute| find(minute).is_none()));
        assert!(find(299).unwrap().bought_total_wh > Some(1_000_000));
        assert_eq!(find(300).unwrap().bought_total_wh, Some(0));
        assert!((400..460).all(|minute| find(minute).is_none()));
        assert_eq!(find(460).unwrap().bought_total_wh, Some(0));
        let (new, _) = &day.readings[day.replaced_at.unwrap()];
        assert_eq!(new.ts.as_second() / 60, at(460));
        let restrained = |minute| find(minute).unwrap().output_restraint;
        assert_eq!(restrained(699), Some(OutputRestraint::NotRestrained));
        assert_eq!(restrained(700), Some(OutputRestraint::OutputControl));
        assert!(find(710).unwrap().pv_power_w <= Some(RESTRAINED_W));
        let connection = |minute| find(minute).unwrap().grid_connection;
        assert_eq!(connection(799), Some(GridConnection::ReverseFlow));
        assert_eq!(connection(900), Some(GridConnection::ReverseFlow));
        for m in (800..900).filter_map(find) {
            assert_eq!(m.grid_connection, Some(GridConnection::Independent));
            assert_eq!(m.grid_power_w, Some(0));
        }
        let grid = |minute| {
            (
                find(minute).unwrap().bought_total_wh,
                find(minute).unwrap().sold_total_wh,
            )
        };
        assert_eq!(grid(800), grid(900));
    }

    #[test]
    fn the_health_follows_the_capacity() {
        let health = |days| {
            let readings = readings(1, days, vec![]);
            readings.last().unwrap().0.metrics.health_percent
        };
        assert_eq!(health(1), Some(100));
        assert_eq!(health(200), Some(99));
    }
}
