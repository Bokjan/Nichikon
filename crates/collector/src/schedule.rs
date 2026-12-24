//! When to read the device.

use std::time::Duration;

use jiff::Timestamp;
use nichikon_protocol::{MIN_INTERVAL, NORMAL_INTERVAL};
use tokio::time::Instant;

/// How late a reading for a full minute may start. A later one would not show the state of the
/// device at that minute, so the minute is skipped.
pub const MAX_DELAY: Duration = Duration::from_secs(10);

const MINUTE: i64 = NORMAL_INTERVAL.as_secs() as i64;

/// Live mode as asked for by the server, within the limits of the protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveMode {
    /// Time between readings.
    pub interval: Duration,
    /// End of live mode unless it is renewed.
    pub until: Instant,
}

/// What a reading is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// To be stored under this full minute.
    Minute(Timestamp),
    /// To be sent at once and not kept.
    Live,
}

/// Decides on the next reading. It only calculates; the caller waits and reads.
#[derive(Debug)]
pub struct Schedule {
    /// The last minute that was read or given up.
    minute: i64,
    /// Start and end of the last reading.
    last: Option<(Instant, Instant)>,
    /// Whether there has been a reading since live mode was started.
    live: bool,
}

impl Schedule {
    /// A schedule that starts with the next full minute.
    pub fn new(now: Timestamp) -> Self {
        Self {
            minute: full_minute(now),
            last: None,
            live: false,
        }
    }

    /// The next reading and the time until then. Ask again if anything changes in the meantime,
    /// including the wall clock.
    pub fn next(
        &mut self,
        now: Timestamp,
        instant: Instant,
        live: Option<LiveMode>,
    ) -> (Purpose, Duration) {
        let (minute, wait) = self.next_minute(now);
        let Some(live) = live.filter(|live| live.until > instant) else {
            self.live = false;
            return (Purpose::Minute(minute), wait);
        };
        let due = self.next_live(instant, live.interval).max(instant);
        // The reading for the full minute is shown live too, so one close to it is not needed.
        if due < live.until && due + MIN_INTERVAL <= instant + wait {
            (Purpose::Live, due.saturating_duration_since(instant))
        } else {
            (Purpose::Minute(minute), wait)
        }
    }

    /// Records a reading, or an attempt at one.
    pub fn done(&mut self, purpose: Purpose, started: Instant, ended: Instant) {
        self.last = Some((started, ended));
        self.live = true;
        if let Purpose::Minute(minute) = purpose {
            self.minute = full_minute(minute);
        }
    }

    fn next_minute(&mut self, now: Timestamp) -> (Timestamp, Duration) {
        let current = full_minute(now);
        if self.minute > current + MINUTE {
            // The clock was set back.
            self.minute = current;
        }
        let since = now.duration_since(timestamp(current)).unsigned_abs();
        let next = if current > self.minute && since <= MAX_DELAY {
            current
        } else {
            current.max(self.minute) + MINUTE
        };
        let next = timestamp(next);
        let wait = Duration::try_from(next.duration_since(now)).unwrap_or_default();
        (next, wait)
    }

    fn next_live(&self, instant: Instant, interval: Duration) -> Instant {
        let Some((started, ended)) = self.last else {
            return instant;
        };
        if !self.live {
            return instant.max(started + MIN_INTERVAL).max(ended);
        }
        // Skip what was missed, so that a slow device is not read without a pause.
        let interval = interval.max(MIN_INTERVAL);
        let mut due = started + interval;
        while due < ended {
            due += interval;
        }
        due
    }
}

fn full_minute(time: Timestamp) -> i64 {
    time.as_second().div_euclid(MINUTE) * MINUTE
}

fn timestamp(second: i64) -> Timestamp {
    Timestamp::from_second(second).unwrap_or(Timestamp::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::SignedDuration;

    /// Follows a schedule through time without waiting.
    struct Run {
        schedule: Schedule,
        origin: Instant,
        /// Milliseconds since the origin.
        elapsed: u64,
        /// Difference that a change of the wall clock has made.
        shift: i64,
        live: Option<LiveMode>,
    }

    const START: i64 = 1_800_000_000;

    impl Run {
        /// Starts this many milliseconds after a full minute.
        fn at(elapsed: u64) -> Self {
            Self {
                schedule: Schedule::new(timestamp(START) + Duration::from_millis(elapsed)),
                origin: Instant::now(),
                elapsed,
                shift: 0,
                live: None,
            }
        }

        fn instant(&self) -> Instant {
            self.origin + Duration::from_millis(self.elapsed)
        }

        fn start_live(&mut self, interval: u64, ttl: u64) {
            self.live = Some(LiveMode {
                interval: Duration::from_secs(interval),
                until: self.instant() + Duration::from_secs(ttl),
            });
        }

        /// The time of the next reading, which then takes `duration` milliseconds. Full minutes
        /// are returned as the seconds since the start.
        fn next(&mut self, duration: u64) -> (u64, Option<i64>) {
            let now = timestamp(START)
                + SignedDuration::from_millis(self.elapsed as i64)
                + SignedDuration::from_secs(self.shift);
            let instant = self.instant();
            let (purpose, wait) = self.schedule.next(now, instant, self.live);
            self.elapsed += wait.as_millis() as u64;
            let started = self.instant();
            let at = self.elapsed;
            self.elapsed += duration;
            self.schedule.done(purpose, started, self.instant());
            let minute = match purpose {
                Purpose::Minute(minute) => Some(minute.as_second() - START),
                Purpose::Live => None,
            };
            (at, minute)
        }
    }

    #[test]
    fn full_minutes() {
        let mut run = Run::at(5_300);
        assert_eq!(run.next(40), (60_000, Some(60)));
        assert_eq!(run.next(40), (120_000, Some(120)));
        assert_eq!(run.next(0), (180_000, Some(180)));
        // A slow reading still leaves time for the next minute, a slower one does not.
        assert_eq!(run.next(69_000), (240_000, Some(240)));
        assert_eq!(run.next(71_000), (309_000, Some(300)));
        assert_eq!(run.next(500_000), (420_000, Some(420)));
        assert_eq!(run.next(0), (960_000, Some(960)));
    }

    #[test]
    fn changes_of_the_clock() {
        let mut run = Run::at(0);
        assert_eq!(run.next(0), (60_000, Some(60)));
        run.shift = 86_415;
        assert_eq!(run.next(0), (105_000, Some(86_520)));
        run.shift = 0;
        assert_eq!(run.next(0), (120_000, Some(120)));
        // A small step back across the minute must not repeat it.
        run.shift = -1;
        assert_eq!(run.next(0), (181_000, Some(180)));
    }

    #[test]
    fn live_readings_are_regular_and_merge_with_the_minute() {
        let mut run = Run::at(1_000);
        run.start_live(5, 600);
        assert_eq!(run.next(10), (1_000, None));
        for at in (6_000..=56_000).step_by(5_000) {
            assert_eq!(run.next(10), (at, None));
        }
        assert_eq!(run.next(10), (60_000, Some(60)));
        for at in (65_000..=115_000).step_by(5_000) {
            assert_eq!(run.next(10), (at, None));
        }
        assert_eq!(run.next(10), (120_000, Some(120)));
        assert_eq!(run.next(10), (125_000, None));
    }

    #[test]
    fn live_starts_at_once_but_not_faster_than_allowed() {
        let mut run = Run::at(0);
        assert_eq!(run.next(10), (60_000, Some(60)));
        run.start_live(0, 60);
        for at in [61_000, 62_000, 63_000] {
            assert_eq!(run.next(10), (at, None));
        }
        run.live = None;
        assert_eq!(
            run.schedule
                .next(timestamp(START + 63), run.instant(), None)
                .1
                .as_secs(),
            57
        );
        run.start_live(30, 60);
        assert_eq!(run.next(10), (64_000, None));
        run.elapsed = 119_500;
        assert_eq!(run.next(10), (120_000, Some(120)));
    }

    #[test]
    fn live_expires_and_a_slow_device_gets_a_pause() {
        let mut run = Run::at(0);
        run.start_live(5, 12);
        assert_eq!(run.next(7_000), (0, None));
        assert_eq!(run.next(0), (10_000, None));
        assert_eq!(run.next(0), (60_000, Some(60)));
    }
}
