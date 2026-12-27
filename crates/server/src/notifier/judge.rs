//! Decides what is told about a home, from what is known at one moment and what was told before.
//!
//! Knows neither the database nor the clock. What has to be remembered from one look to the next is [`Seen`],
//! and forgetting it only delays an end.
//!
//! # What is present
//!
//! Only readings of the last 3 minutes count, by the clock of the server. Two of them are two in a row then: a
//! gap between them that is as short means nothing anywhere else either. Older ones have been sent later. While a
//! collector is just sending those, the newest one that is stored so far can be from any moment, so nothing is
//! decided right after it has come back.
//!
//! # What is not the fault of a home
//!
//! `checked_at` is up to when the server knows how the homes were ([`events`](crate::events)). It stays as it is
//! after a stop or a failure of the database until the collectors have had time to come back. So how long an
//! event has lasted is counted up to there, and while it is old, nothing is decided about what is recorded.

use jiff::{SignedDuration, Timestamp};

use super::Kind;
use crate::{
    TOLERANCE,
    presence::{ConnectionState, DeviceState},
};

/// The times after which something is told.
#[derive(Debug, Clone, Copy)]
pub(super) struct Rules {
    /// For how long a collector has to be offline or a device missing.
    pub offline_for: SignedDuration,
    /// For how long something has to be over.
    pub over_for: SignedDuration,
    /// How old `checked_at` can be.
    pub blind_after: SignedDuration,
}

/// What is known about a home.
#[derive(Debug, Clone)]
pub(super) struct Home {
    pub device: Option<Device>,
    pub connection: ConnectionState,
    /// What the collector has last said about the device.
    pub device_state: DeviceState,
    /// Whether any of its collectors has ever been connected. One that was revoked does not count.
    pub has_collector: bool,
    /// Whether a collector is connected and none was at the last look, or there was no last look. One that comes
    /// back beside another is not noticed. What it sends later is old, and does not count as present.
    pub has_just_come_back: bool,
    pub seen: Seen,
    /// Since when it is recorded as offline, and its device as missing.
    pub offline_since: Option<Timestamp>,
    pub missing_since: Option<Timestamp>,
    /// The newest one first. If they do not go back far enough, an end has a time that is too late.
    pub readings: Vec<Reading>,
    /// What was told, at most one of each kind.
    pub told: Vec<Told>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Device {
    pub id: i64,
    pub since: Timestamp,
}

/// What a stored reading says about the present.
#[derive(Debug, Clone, Copy)]
pub(super) struct Reading {
    /// By the clock of the collector, as everywhere on the pages.
    pub ts: Timestamp,
    /// By the clock of the server.
    pub taken_at: Timestamp,
    pub fault: Option<bool>,
    pub code: Option<i32>,
    pub islanded: Option<bool>,
}

/// What was told, and not that it is over.
#[derive(Debug, Clone, Copy)]
pub(super) struct Told {
    pub kind: Kind,
    pub device: Option<i64>,
}

/// Since when a home was well at every look, as far as that is not in the readings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Seen {
    /// When the last look was.
    at: Timestamp,
    was_online: bool,
    connected_since: Option<Timestamp>,
    /// Since when the collector is connected and says that the device answers.
    found_since: Option<Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Decision {
    pub kind: Kind,
    pub what: What,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum What {
    /// It is told that it has begun. `since` is the first moment of which that is known.
    Start {
        since: Timestamp,
        code: Option<i32>,
        device: Option<i64>,
    },
    /// It is told that it is over. `at` is when that was first seen.
    End { at: Timestamp },
    /// What was told does not matter any more, and nothing is said about that.
    Forget,
}

/// How one of the kinds is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Unknown,
    GoesOn {
        since: Timestamp,
        code: Option<i32>,
    },
    /// It has not been the case since then, for long enough.
    Over(Timestamp),
    /// Nobody will ever see the end.
    Gone,
}

pub(super) fn decide(
    rules: &Rules,
    now: Timestamp,
    checked_at: Timestamp,
    home: &Home,
) -> Vec<Decision> {
    if home.has_just_come_back {
        return Vec::new();
    }
    let readings: Vec<_> = home.known_readings(now).collect();
    let lasts = |since: Timestamp| {
        // Negative if the clock was set back, and then nothing is known.
        let age = now.duration_since(checked_at);
        let is_known = !age.is_negative() && age <= rules.blind_after;
        is_known && checked_at.duration_since(since) >= rules.offline_for
    };
    let is_over = |since: &Timestamp| now.duration_since(*since) >= rules.over_for;
    let decisions = Kind::ALL.into_iter().filter_map(|kind| {
        let told = home.told.iter().find(|told| told.kind == kind);
        let state = match kind {
            _ if told.is_some_and(|told| told.device != home.device_of(kind)) => State::Gone,
            Kind::Fault => fault(rules, now, &readings),
            Kind::Islanded => islanded(rules, now, &readings),
            Kind::CollectorOffline => home.offline(lasts, is_over),
            Kind::DeviceNotFound => home.missing(lasts, is_over),
        };
        let what = next(told.is_some(), state, home.device_of(kind))?;
        Some(Decision { kind, what })
    });
    decisions.collect()
}

/// What follows from how it is and whether the start was told.
///
/// A fault that changes its code is still the same one here. A reading says only that there is a fault and at most
/// one code, so nobody knows whether the first one is over, and the page of the home shows the present code.
fn next(is_told: bool, state: State, device: Option<i64>) -> Option<What> {
    match (is_told, state) {
        (false, State::GoesOn { since, code }) => Some(What::Start {
            since,
            code,
            device,
        }),
        (true, State::Over(at)) => Some(What::End { at }),
        (true, State::Gone) => Some(What::Forget),
        _ => None,
    }
}

impl Home {
    /// Compares the home with how it was at the last look. To be called once at each.
    ///
    /// A collector that is expected back changes nothing, so a connection that is lost for some seconds does not
    /// matter. One that is away for longer, or an event that is recorded, begins the time anew. So does a device that
    /// does not answer, even if that is too short to be recorded.
    pub fn see(&mut self, rules: &Rules, now: Timestamp, before: Seen) {
        // Nobody has looked for some time, because the database has failed.
        let before = match now.duration_since(before.at) > rules.blind_after {
            true => Seen::default(),
            false => before,
        };
        // Not in the future if the clock was set back.
        let or_now = |since: Option<Timestamp>| Some(since.unwrap_or(now).min(now));
        let is_online = self.connection == ConnectionState::Online;
        self.has_just_come_back = is_online && !before.was_online;
        self.seen = Seen {
            at: now,
            was_online: is_online,
            connected_since: match self.connection {
                _ if self.offline_since.is_some() => None,
                ConnectionState::Online => or_now(before.connected_since),
                ConnectionState::Connecting => before.connected_since,
                ConnectionState::Offline => None,
            },
            found_since: match (self.connection, self.device_state) {
                _ if self.missing_since.is_some() => None,
                (ConnectionState::Online, DeviceState::Found) => or_now(before.found_since),
                (ConnectionState::Connecting, _) => before.found_since,
                _ => None,
            },
        };
    }

    fn device_of(&self, kind: Kind) -> Option<i64> {
        let device = self.device.filter(|_| kind.is_of_device());
        device.map(|device| device.id)
    }

    /// The readings of the present device whose age is known.
    fn known_readings(&self, now: Timestamp) -> impl Iterator<Item = &Reading> {
        let since = self.device.map(|device| device.since);
        self.readings.iter().filter(move |reading| {
            // In the future if the clock of the server has been set back.
            reading.taken_at <= now && since.is_some_and(|since| since < reading.taken_at)
        })
    }

    fn offline(
        &self,
        lasts: impl Fn(Timestamp) -> bool,
        is_over: impl Fn(&Timestamp) -> bool,
    ) -> State {
        match (self.offline_since, self.connection) {
            (Some(since), ConnectionState::Offline) if lasts(since) => {
                State::GoesOn { since, code: None }
            }
            (None, ConnectionState::Online) => {
                let since = self.seen.connected_since.filter(is_over);
                since.map_or(State::Unknown, State::Over)
            }
            // It has ended because the last collector was revoked, and there are no readings.
            (None, ConnectionState::Offline) if !self.has_collector => State::Gone,
            // Also if a collector is expected back.
            _ => State::Unknown,
        }
    }

    fn missing(
        &self,
        lasts: impl Fn(Timestamp) -> bool,
        is_over: impl Fn(&Timestamp) -> bool,
    ) -> State {
        // Without a collector, nobody knows. And a home that has no device yet, or has given it up, misses none.
        if self.connection != ConnectionState::Online || self.device.is_none() {
            return State::Unknown;
        }
        match (self.missing_since, self.device_state) {
            (Some(since), DeviceState::NotFound) if lasts(since) => {
                State::GoesOn { since, code: None }
            }
            // It has also ended if another device was found, but that does not mean that this one answers.
            (None, DeviceState::Found) => {
                let since = self.seen.found_since.filter(is_over);
                since.map_or(State::Unknown, State::Over)
            }
            _ => State::Unknown,
        }
    }
}

fn is_present(reading: &Reading, now: Timestamp) -> bool {
    now.duration_since(reading.taken_at) < TOLERANCE
}

/// One reading that does not say anything is as good as none.
fn fault(rules: &Rules, now: Timestamp, readings: &[&Reading]) -> State {
    let present = readings.iter().filter(|one| is_present(one, now));
    let said = present.filter_map(|one| Some((one.ts, one.fault?, one.code)));
    let last_two: Vec<_> = said.take(2).collect();
    match last_two[..] {
        [(_, true, last_code), (since, true, code)] => State::GoesOn {
            since,
            code: last_code.or(code),
        },
        _ => over(rules, now, readings, |one| one.fault),
    }
}

fn islanded(rules: &Rules, now: Timestamp, readings: &[&Reading]) -> State {
    let mut present = readings.iter().filter(|one| is_present(one, now));
    match present.find_map(|one| Some((one.ts, one.islanded?))) {
        Some((since, true)) => State::GoesOn { since, code: None },
        _ => over(rules, now, readings, |one| one.islanded),
    }
}

/// Whether something has been over for long enough: the newest reading is of the present, and it and all before it say
/// so, for as long as is needed, with no longer time between two of them than anywhere else.
///
/// Those before it can have been sent later. They are true all the same.
fn over(
    rules: &Rules,
    now: Timestamp,
    readings: &[&Reading],
    is_the_case: impl Fn(&Reading) -> Option<bool>,
) -> State {
    let mut said = readings
        .iter()
        .filter_map(|one| Some((*one, is_the_case(one)?)));
    let Some((newest, false)) = said.next().filter(|(one, _)| is_present(one, now)) else {
        return State::Unknown;
    };
    let mut first = newest;
    for (one, is_the_case) in said {
        if is_the_case || first.taken_at.duration_since(one.taken_at) > TOLERANCE {
            break;
        }
        first = one;
    }
    match newest.taken_at.duration_since(first.taken_at) >= rules.over_for {
        true => State::Over(first.ts),
        false => State::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use ConnectionState::{Connecting, Offline, Online};
    use DeviceState::{Found, NotFound, OtherDeviceFound, SeveralDevicesFound};
    use Kind::{CollectorOffline, DeviceNotFound, Fault, Islanded};

    use super::*;

    const RULES: Rules = Rules {
        offline_for: SignedDuration::from_mins(10),
        over_for: SignedDuration::from_mins(10),
        blind_after: SignedDuration::from_mins(1),
    };
    const DEVICE: i64 = 7;

    /// All times in these tests are in seconds since some moment.
    fn ts(second: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + second).unwrap()
    }

    /// The present in all cases of the tables.
    const NOW: i64 = 100_000;

    /// A home in which all has been well for more than ten minutes, but which has no readings.
    fn home() -> Home {
        Home {
            device: Some(Device {
                id: DEVICE,
                since: ts(0),
            }),
            connection: Online,
            device_state: Found,
            has_collector: true,
            has_just_come_back: false,
            seen: Seen {
                at: ts(NOW - 5),
                was_online: true,
                connected_since: Some(ts(NOW - 700)),
                found_since: Some(ts(NOW - 600)),
            },
            offline_since: None,
            missing_since: None,
            readings: Vec::new(),
            told: Vec::new(),
        }
    }

    /// Taken so many seconds before the present.
    fn reading(ago: i64, fault: Option<bool>, islanded: Option<bool>) -> Reading {
        Reading {
            ts: ts(NOW - ago),
            taken_at: ts(NOW - ago),
            fault,
            code: None,
            islanded,
        }
    }

    fn told(kind: Kind) -> Told {
        Told {
            kind,
            device: kind.is_of_device().then_some(DEVICE),
        }
    }

    /// In seconds before the present.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Said {
        Nothing,
        Start(i64),
        End(i64),
        Forget,
    }
    use Said::*;

    /// What is decided of this kind. Nothing may be decided of any other one.
    fn said(kind: Kind, home: &Home, checked_ago: i64) -> Said {
        let decisions = decide(&RULES, ts(NOW), ts(NOW - checked_ago), home);
        let ago = |at: Timestamp| NOW - (at.as_second() - ts(0).as_second());
        match decisions[..] {
            [] => Nothing,
            [decision] => {
                assert_eq!(decision.kind, kind);
                match decision.what {
                    What::Start { since, device, .. } => {
                        assert_eq!(device, kind.is_of_device().then_some(DEVICE));
                        Start(ago(since))
                    }
                    What::End { at } => End(ago(at)),
                    What::Forget => Forget,
                }
            }
            _ => panic!("{decisions:?}"),
        }
    }

    #[test]
    fn a_fault_is_told_after_two_readings_in_a_row() {
        const F: Option<bool> = Some(true);
        const N: Option<bool> = Some(false);
        // The readings of the last minutes, the newest one first. What is said if nothing was told, and if the
        // start was told.
        type Case = (&'static [(i64, Option<bool>)], Said, Said);
        let cases: [Case; 13] = [
            (&[], Nothing, Nothing),
            (&[(10, F)], Nothing, Nothing),
            (&[(10, F), (70, F)], Start(70), Nothing),
            (&[(10, F), (70, F), (130, F)], Start(70), Nothing),
            (&[(10, F), (70, N)], Nothing, Nothing),
            (&[(10, F), (70, N), (130, F)], Nothing, Nothing),
            (&[(10, N)], Nothing, Nothing),
            (&[(10, N), (70, F)], Nothing, Nothing),
            (&[(10, N), (70, N)], Nothing, Nothing),
            // One that says nothing is as good as none.
            (&[(10, F), (70, None), (130, F)], Start(130), Nothing),
            // One is missing.
            (&[(10, F), (130, F)], Start(130), Nothing),
            // Too old, so there is only one, or none.
            (&[(10, F), (180, F)], Nothing, Nothing),
            (&[(180, N), (240, N)], Nothing, Nothing),
        ];
        for (readings, new, known) in cases {
            let mut home = home();
            let readings = readings.iter();
            home.readings = readings.map(|(ago, is)| reading(*ago, *is, None)).collect();
            // It does not matter whether the collector has been lost since then.
            for connection in [Online, Connecting, Offline] {
                home.connection = connection;
                home.told.clear();
                assert_eq!(said(Fault, &home, 0), new, "{:?}", home.readings);
                home.told.push(told(Fault));
                assert_eq!(said(Fault, &home, 0), known, "{:?}", home.readings);
            }
        }
    }

    #[test]
    fn a_time_without_the_grid_is_told_after_one_reading() {
        const I: Option<bool> = Some(true);
        const C: Option<bool> = Some(false);
        type Case = (&'static [(i64, Option<bool>)], Said, Said);
        let cases: [Case; 7] = [
            (&[], Nothing, Nothing),
            (&[(10, I)], Start(10), Nothing),
            (&[(10, I), (70, C)], Start(10), Nothing),
            (&[(10, C), (70, I)], Nothing, Nothing),
            (&[(10, None), (70, I), (130, C)], Start(70), Nothing),
            (&[(10, None), (70, None)], Nothing, Nothing),
            (&[(180, I)], Nothing, Nothing),
        ];
        for (readings, new, known) in cases {
            let mut home = home();
            let readings = readings.iter();
            home.readings = readings.map(|(ago, is)| reading(*ago, None, *is)).collect();
            assert_eq!(said(Islanded, &home, 0), new, "{:?}", home.readings);
            home.told.push(told(Islanded));
            assert_eq!(said(Islanded, &home, 0), known, "{:?}", home.readings);
        }
    }

    /// The end of both kinds is found in the same way.
    #[test]
    fn what_the_readings_say_is_over_only_after_ten_minutes_of_them() {
        /// One for each minute from the first up to the second one, with this value.
        fn minutes(from: i64, to: i64, is: Option<bool>) -> Vec<(i64, Option<bool>)> {
            (from..=to).map(|minute| (minute * 60 + 10, is)).collect()
        }
        let (on, well) = (Some(true), Some(false));
        for (readings, expected) in [
            (vec![minutes(0, 9, well), minutes(10, 12, on)], Nothing),
            (vec![minutes(0, 10, well)], End(610)),
            (vec![minutes(0, 10, well), minutes(11, 12, on)], End(610)),
            // As early as it is known.
            (vec![minutes(0, 90, well), minutes(91, 92, on)], End(5410)),
            // It was back in between, if only for one reading.
            (
                vec![minutes(0, 5, well), minutes(6, 6, on), minutes(7, 30, well)],
                Nothing,
            ),
            (vec![minutes(0, 0, on), minutes(1, 30, well)], Nothing),
            // Those that say nothing are as good as none. Up to 3 minutes are no gap.
            (
                vec![
                    minutes(0, 4, well),
                    minutes(5, 6, None),
                    minutes(7, 12, well),
                ],
                End(730),
            ),
            (
                vec![
                    minutes(0, 4, well),
                    minutes(5, 7, None),
                    minutes(8, 12, well),
                ],
                Nothing,
            ),
            (vec![minutes(0, 4, well), minutes(7, 12, well)], End(730)),
            (vec![minutes(0, 4, well), minutes(8, 12, well)], Nothing),
            // Nobody knows how it is now.
            (vec![minutes(2, 30, well)], End(1810)),
            (vec![minutes(3, 30, well)], Nothing),
            (vec![minutes(0, 2, None), minutes(3, 30, well)], Nothing),
        ] {
            for kind in [Fault, Islanded] {
                let mut home = home();
                home.readings = readings
                    .concat()
                    .into_iter()
                    .map(|(ago, is)| match kind {
                        Fault => reading(ago, is, None),
                        _ => reading(ago, None, is),
                    })
                    .collect();
                home.told.push(told(kind));
                assert_eq!(said(kind, &home, 0), expected, "{kind:?} {readings:?}");
            }
        }
    }

    #[test]
    fn a_fault_has_the_code_that_is_known() {
        for (last, before, expected) in [
            (Some(2), Some(1), Some(2)),
            (None, Some(1), Some(1)),
            (Some(2), None, Some(2)),
            (None, None, None),
        ] {
            let mut home = home();
            home.readings = [(10, last), (70, before)]
                .map(|(ago, code)| Reading {
                    code,
                    ..reading(ago, Some(true), None)
                })
                .to_vec();
            let decisions = decide(&RULES, ts(NOW), ts(NOW), &home);
            assert!(
                matches!(decisions[..], [Decision { what: What::Start { code, .. }, .. }] if code == expected),
                "{decisions:?}"
            );
        }
    }

    /// The clock of the collector is wrong, or that of the server has been set back.
    #[test]
    fn the_clock_of_the_server_says_what_is_present() {
        for (ts_ago, taken_ago, expected) in [
            (55, 10, Start(55)),
            (-50, 10, Start(-50)),
            (130, 190, Nothing),
            (10, -5, Nothing),
        ] {
            let mut home = home();
            home.readings.push(Reading {
                ts: ts(NOW - ts_ago),
                taken_at: ts(NOW - taken_ago),
                ..reading(0, None, Some(true))
            });
            assert_eq!(said(Islanded, &home, 0), expected, "{ts_ago} {taken_ago}");
        }
    }

    /// What it has said so far of the time before can be from any moment.
    #[test]
    fn nothing_is_decided_when_a_collector_has_just_come_back() {
        let mut home = home();
        home.has_just_come_back = true;
        home.readings = vec![
            reading(100, Some(true), Some(true)),
            reading(160, Some(true), Some(true)),
        ];
        home.told.push(told(CollectorOffline));
        assert_eq!(decide(&RULES, ts(NOW), ts(NOW), &home), []);
        home.has_just_come_back = false;
        assert_eq!(decide(&RULES, ts(NOW), ts(NOW), &home).len(), 3);
    }

    #[test]
    fn a_collector_is_told_to_be_offline_after_ten_minutes_that_are_known() {
        // Since when it is recorded as offline, how old the last look is, and how the collector is.
        for (since, checked, connection, new, known) in [
            (None, 0, Online, Nothing, End(700)),
            (None, 0, Connecting, Nothing, Nothing),
            // It was back for a moment.
            (None, 0, Offline, Nothing, Nothing),
            (Some(599), 0, Offline, Nothing, Nothing),
            (Some(600), 0, Offline, Start(600), Nothing),
            (Some(604), 5, Offline, Nothing, Nothing),
            (Some(660), 60, Offline, Start(660), Nothing),
            // The server knew nothing in the meantime, and collectors still have time to come back.
            (Some(9000), 61, Offline, Nothing, Nothing),
            (Some(9000), 5000, Offline, Nothing, Nothing),
            // It is expected back after the start of the server.
            (Some(9000), 30, Connecting, Nothing, Nothing),
            // It has just come back, and that is not recorded yet.
            (Some(9000), 0, Online, Nothing, Nothing),
            // The clock was set back.
            (Some(9000), -10, Offline, Nothing, Nothing),
        ] {
            let mut home = home();
            home.offline_since = since.map(|ago| ts(NOW - ago));
            home.connection = connection;
            let case = format!("{since:?} {checked} {connection:?}");
            assert_eq!(said(CollectorOffline, &home, checked), new, "{case}");
            home.told.push(told(CollectorOffline));
            assert_eq!(said(CollectorOffline, &home, checked), known, "{case}");
        }
        // The last one was revoked, and there have never been any readings.
        let mut home = home();
        (home.connection, home.has_collector) = (Offline, false);
        assert_eq!(said(CollectorOffline, &home, 0), Nothing);
        home.told.push(told(CollectorOffline));
        assert_eq!(said(CollectorOffline, &home, 0), Forget);
        // There are readings, so it is still recorded as offline.
        home.offline_since = Some(ts(NOW - 9000));
        assert_eq!(said(CollectorOffline, &home, 0), Nothing);
    }

    #[test]
    fn a_device_is_told_to_be_missing_only_by_a_collector_that_is_there() {
        for (since, connection, state, new, known) in [
            (None, Online, Found, Nothing, End(600)),
            // Another one is no sign of this one.
            (None, Online, OtherDeviceFound, Nothing, Nothing),
            (None, Online, SeveralDevicesFound, Nothing, Nothing),
            (None, Online, DeviceState::Unknown, Nothing, Nothing),
            // It is missing again, but not recorded yet.
            (None, Online, NotFound, Nothing, Nothing),
            (None, Offline, Found, Nothing, Nothing),
            (None, Connecting, Found, Nothing, Nothing),
            (Some(599), Online, NotFound, Nothing, Nothing),
            (Some(600), Online, NotFound, Start(600), Nothing),
            (Some(9000), Offline, NotFound, Nothing, Nothing),
            (Some(9000), Connecting, NotFound, Nothing, Nothing),
            // It has just been found, and that is not recorded yet.
            (Some(9000), Online, Found, Nothing, Nothing),
        ] {
            let mut home = home();
            home.missing_since = since.map(|ago| ts(NOW - ago));
            (home.connection, home.device_state) = (connection, state);
            let case = format!("{since:?} {connection:?} {state:?}");
            assert_eq!(said(DeviceNotFound, &home, 0), new, "{case}");
            home.told.push(told(DeviceNotFound));
            assert_eq!(said(DeviceNotFound, &home, 0), known, "{case}");
        }
        // The server knew nothing until a moment ago.
        let mut home = home();
        (home.missing_since, home.device_state) = (Some(ts(NOW - 9000)), NotFound);
        assert_eq!(said(DeviceNotFound, &home, 61), Nothing);
        assert_eq!(said(DeviceNotFound, &home, 60), Start(9000));
    }

    /// It is recorded as missing all the same.
    #[test]
    fn a_home_without_a_device_misses_none() {
        let mut home = home();
        home.device = None;
        (home.missing_since, home.device_state) = (Some(ts(NOW - 9000)), NotFound);
        assert_eq!(said(DeviceNotFound, &home, 0), Nothing);
        home.told.push(told(CollectorOffline));
        assert_eq!(said(CollectorOffline, &home, 0), End(700));
    }

    #[test]
    fn nothing_is_told_of_the_end_with_another_device_or_none() {
        let well = vec![
            reading(10, Some(false), Some(false)),
            reading(70, Some(false), Some(false)),
        ];
        let faulty = vec![
            reading(10, Some(true), Some(false)),
            reading(70, Some(true), Some(false)),
        ];
        for device in [
            None,
            Some(Device {
                id: DEVICE + 1,
                since: ts(NOW - 5),
            }),
        ] {
            for kind in [Fault, Islanded, DeviceNotFound] {
                let mut home = home();
                home.device = device;
                for readings in [&well, &faulty] {
                    home.readings.clone_from(readings);
                    home.told = vec![told(kind)];
                    assert_eq!(said(kind, &home, 0), Forget);
                }
                // What the last readings said was about the old one.
                home.told.clear();
                assert_eq!(said(kind, &home, 0), Nothing);
            }
            let mut home = home();
            home.device = device;
            home.told.push(told(CollectorOffline));
            assert_eq!(said(CollectorOffline, &home, 0), End(700));
        }
    }

    #[test]
    fn a_collector_and_a_device_have_to_be_back_for_ten_minutes() {
        for (since, expected) in [(None, Nothing), (Some(599), Nothing), (Some(600), End(600))] {
            let since = since.map(|ago| ts(NOW - ago));
            let mut home = home();
            home.told.push(told(CollectorOffline));
            home.seen.connected_since = since;
            assert_eq!(said(CollectorOffline, &home, 0), expected);
            home.told = vec![told(DeviceNotFound)];
            home.seen.found_since = since;
            assert_eq!(said(DeviceNotFound, &home, 0), expected);
        }
    }

    #[test]
    fn what_begins_the_time_anew_that_a_home_has_been_well() {
        let start = Some(ts(NOW - 300));
        let now = Some(ts(NOW));
        let before = Seen {
            at: ts(NOW - 5),
            was_online: true,
            connected_since: start,
            found_since: start,
        };
        // How it is now, whether it is recorded as offline or missing, and since when both are well.
        for (connection, state, is_offline, is_missing, connected, found) in [
            (Online, Found, false, false, start, start),
            // Lost for some seconds.
            (Connecting, Found, false, false, start, start),
            // For longer, although that is not recorded yet and perhaps never will be.
            (Offline, Found, false, false, None, None),
            (Offline, Found, true, false, None, None),
            (Online, Found, true, false, None, start),
            (Online, NotFound, false, false, start, None),
            (Online, NotFound, false, true, start, None),
            (Online, Found, false, true, start, None),
            (Online, OtherDeviceFound, false, false, start, None),
        ] {
            let mut home = home();
            (home.connection, home.device_state) = (connection, state);
            home.offline_since = is_offline.then_some(ts(NOW - 5));
            home.missing_since = is_missing.then_some(ts(NOW - 5));
            home.see(&RULES, ts(NOW), before);
            let seen = (home.seen.connected_since, home.seen.found_since);
            assert_eq!(seen, (connected, found), "{connection:?} {state:?}");
        }
        // At the first look, or once it is back.
        for (connection, expected) in [(Online, now), (Connecting, None), (Offline, None)] {
            let mut home = home();
            home.connection = connection;
            home.see(&RULES, ts(NOW), Seen::default());
            let seen = (home.seen.connected_since, home.seen.found_since);
            assert_eq!(seen, (expected, expected));
            assert_eq!(home.has_just_come_back, connection == Online);
        }
        // Nobody has looked for a minute, or for longer.
        for (ago, expected) in [(60, start), (61, now)] {
            let mut home = home();
            let at = ts(NOW - ago);
            home.see(&RULES, ts(NOW), Seen { at, ..before });
            let seen = (home.seen.connected_since, home.seen.found_since);
            assert_eq!(seen, (expected, expected));
        }
        // The clock was set back.
        let mut home = home();
        home.see(&RULES, ts(NOW - 1000), before);
        assert_eq!(home.seen.connected_since, Some(ts(NOW - 1000)));
        assert!(!home.has_just_come_back);
    }

    /// A home over some time, with a look every 5 seconds, and what somebody has on the phone who was there from
    /// the beginning.
    struct World {
        second: i64,
        home: Home,
        faulty: Option<bool>,
        islanded: Option<bool>,
        /// Of each kind only the last one, because it takes the place of the one before.
        phone: BTreeMap<&'static str, bool>,
        /// In order, with whether it is an end.
        said: Vec<(Kind, bool)>,
        /// Since when the last end that was told has been over.
        over_since: Option<i64>,
    }

    impl World {
        fn new() -> Self {
            let mut world = Self {
                second: 0,
                home: home(),
                faulty: Some(false),
                islanded: Some(false),
                phone: BTreeMap::new(),
                said: Vec::new(),
                over_since: None,
            };
            world.home.seen = Seen::default();
            world.home.device.as_mut().unwrap().since = ts(-1);
            world.pass(5);
            assert_eq!(world.said, []);
            world
        }

        fn pass(&mut self, minutes: i64) {
            self.pass_seconds(minutes * 60);
        }

        fn pass_seconds(&mut self, seconds: i64) {
            let end = self.second + seconds;
            while self.second < end {
                self.second += 5;
                let is_read = self.home.connection == Online && self.home.device_state == Found;
                if self.second % 60 == 10 && is_read {
                    let taken = ts(self.second - 10);
                    let new = Reading {
                        ts: taken,
                        taken_at: taken,
                        fault: self.faulty,
                        code: None,
                        islanded: self.islanded,
                    };
                    self.home.readings.insert(0, new);
                }
                self.look();
            }
        }

        fn look(&mut self) {
            let now = ts(self.second);
            self.home.see(&RULES, now, self.home.seen);
            for Decision { kind, what } in decide(&RULES, now, now, &self.home) {
                let old = self.home.told.iter().position(|told| told.kind == kind);
                let old = old.map(|index| self.home.told.remove(index));
                let is_end = match what {
                    What::Start { device, .. } => {
                        assert!(old.is_none());
                        self.home.told.push(Told { kind, device });
                        false
                    }
                    What::End { at } => {
                        assert!(old.is_some());
                        self.over_since = Some(at.as_second() - ts(0).as_second());
                        true
                    }
                    What::Forget => continue,
                };
                self.said.push((kind, is_end));
                self.phone.insert(kind.column(), is_end);
            }
        }

        fn lose_collector(&mut self) {
            self.home.connection = Offline;
            self.home.offline_since = Some(ts(self.second));
        }

        fn collector_returns(&mut self) {
            self.home.connection = Online;
            self.home.offline_since = None;
        }

        fn lose_device(&mut self) {
            self.home.device_state = NotFound;
            self.home.missing_since = Some(ts(self.second));
        }

        fn device_returns(&mut self) {
            self.home.device_state = Found;
            self.home.missing_since = None;
        }

        fn take(&mut self) -> Vec<(Kind, bool)> {
            std::mem::take(&mut self.said)
        }

        /// What is on the phone, and whether it says that it is over.
        fn phone(&self) -> Vec<(&'static str, bool)> {
            self.phone.iter().map(|(kind, end)| (*kind, *end)).collect()
        }
    }

    const BEGUN: bool = false;
    const OVER: bool = true;

    #[test]
    fn a_missing_device_is_not_over_because_the_collector_is_back() {
        for is_back in [false, true] {
            let mut world = World::new();
            world.lose_device();
            world.pass(20);
            assert_eq!(world.take(), [(DeviceNotFound, BEGUN)]);
            world.lose_collector();
            world.pass(20);
            assert_eq!(world.take(), [(CollectorOffline, BEGUN)]);
            // The collector says at once how the device is now.
            world.collector_returns();
            if is_back {
                world.device_returns();
            }
            world.pass(9);
            assert_eq!(world.take(), []);
            world.pass(2);
            let device = ("device_not_found", is_back);
            assert_eq!(world.phone(), [("collector_offline", OVER), device]);
            world.device_returns();
            world.pass(11);
            let device = ("device_not_found", OVER);
            assert_eq!(world.phone(), [("collector_offline", OVER), device]);
        }
    }

    /// That is a start, and does not wait for the end of the other one.
    #[test]
    fn a_device_that_got_lost_while_the_collector_was_away_is_told_when_that_is_back() {
        let mut world = World::new();
        world.lose_collector();
        world.pass(5);
        world.lose_device();
        world.pass(20);
        assert_eq!(world.take(), [(CollectorOffline, BEGUN)]);
        world.collector_returns();
        world.pass_seconds(10);
        assert_eq!(world.take(), [(DeviceNotFound, BEGUN)]);
        world.pass(11);
        assert_eq!(world.take(), [(CollectorOffline, OVER)]);
    }

    #[test]
    fn a_time_without_the_grid_is_not_over_because_the_collector_goes_or_comes() {
        for is_back in [false, true] {
            let mut world = World::new();
            world.islanded = Some(true);
            world.pass(5);
            assert_eq!(world.take(), [(Islanded, BEGUN)]);
            world.lose_collector();
            world.pass(60);
            assert_eq!(world.take(), [(CollectorOffline, BEGUN)]);
            let both = [("collector_offline", BEGUN), ("islanded", BEGUN)];
            assert_eq!(world.phone(), both);
            world.islanded = Some(!is_back);
            world.collector_returns();
            world.pass(9);
            assert_eq!(world.phone(), both);
            world.pass(3);
            let grid = ("islanded", is_back);
            assert_eq!(world.phone(), [("collector_offline", OVER), grid]);
        }
    }

    #[test]
    fn a_fault_and_a_missing_grid_are_not_over_while_the_device_is_missing() {
        let mut world = World::new();
        (world.faulty, world.islanded) = (Some(true), Some(true));
        world.pass(5);
        assert_eq!(world.take(), [(Islanded, BEGUN), (Fault, BEGUN)]);
        world.lose_device();
        world.pass(20);
        assert_eq!(world.take(), [(DeviceNotFound, BEGUN)]);
        // It is back, and says nothing about them at first.
        (world.faulty, world.islanded) = (None, None);
        world.device_returns();
        world.pass(12);
        assert_eq!(world.take(), [(DeviceNotFound, OVER)]);
        (world.faulty, world.islanded) = (Some(true), Some(false));
        world.pass(12);
        assert_eq!(world.take(), [(Islanded, OVER)]);
        assert_eq!(
            world.phone(),
            [
                ("device_not_found", OVER),
                ("fault", BEGUN),
                ("islanded", OVER)
            ]
        );
        world.faulty = Some(false);
        world.pass(12);
        assert_eq!(world.take(), [(Fault, OVER)]);
    }

    #[test]
    fn what_comes_back_within_ten_minutes_was_never_over() {
        let mut world = World::new();
        for _ in 0..10 {
            world.islanded = Some(true);
            world.pass(1);
            world.islanded = Some(false);
            world.pass(9);
        }
        assert_eq!(world.take(), [(Islanded, BEGUN)]);
        world.pass(15);
        assert_eq!(world.take(), [(Islanded, OVER)]);
        // What begins then is told at once.
        world.islanded = Some(true);
        world.pass(2);
        assert_eq!(world.take(), [(Islanded, BEGUN)]);
    }

    /// Only one that is so short that the collector is still expected back makes no difference.
    #[test]
    fn a_collector_that_is_lost_again_begins_anew_even_if_that_is_not_recorded() {
        for (connection, expected) in [(Connecting, 600), (Offline, 900)] {
            let mut world = World::new();
            world.lose_collector();
            world.pass(20);
            world.take();
            world.collector_returns();
            let back = world.second + 5;
            world.pass(5);
            world.home.connection = connection;
            world.pass_seconds(10);
            world.home.connection = Online;
            while world.said.is_empty() {
                world.pass_seconds(5);
            }
            assert_eq!(world.take(), [(CollectorOffline, OVER)]);
            // And in the second case, 10 seconds without it.
            let more = if connection == Offline { 10 } else { 0 };
            assert_eq!(world.second - back, expected + more);
            assert_eq!(world.over_since, Some(world.second - 600));
        }
    }

    /// At worst: it begins or ends just after a reading, and those arrive ten seconds late.
    #[test]
    fn how_long_it_takes_until_a_fault_and_its_end_are_told() {
        let mut world = World::new();
        world.pass_seconds(10);
        for (is_faulty, expected) in [(true, 129), (false, 669)] {
            let change = world.second - 9;
            world.faulty = Some(is_faulty);
            world.take();
            while world.said.is_empty() {
                world.pass_seconds(5);
            }
            assert_eq!(world.second - change, expected);
        }
        // The first reading without it.
        assert_eq!(world.over_since, Some(world.second - 610));
    }
}
