//! The wall clock, and how far it can be trusted.
//!
//! Many Raspberry Pis have no battery-backed clock. After a power cut they start with a time from
//! before it, and jump to the right one when NTP is reached, which may be long after the first
//! reading. A sample from before the jump carries a false time and must not be uploaded.
//!
//! Every sample therefore carries a [`ClockStamp`]: the difference between the wall clock and a
//! clock that never jumps. Two samples with the same stamp were timed by the same setting of the
//! wall clock. The server compares clocks at the start of every connection, so when it accepts a
//! connection, the stamp of that moment is known to be right, and with it all samples that have
//! the same one. Samples with a different stamp are then known to be wrong.

use std::fs;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::time::{Duration, Instant};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use tokio::time::sleep;

/// Differences below this are not counted as a change of the clock. NTP makes small corrections
/// all the time, and they do not put a sample in the wrong minute.
const TOLERANCE_MS: u64 = 5_000;

/// Identifies one setting of the wall clock.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockStamp {
    /// Names the period in which the steady clock ran without interruption.
    pub boot: String,
    /// Wall clock minus steady clock, in milliseconds.
    pub offset_ms: i64,
}

impl ClockStamp {
    /// Whether the wall clock was not changed between the two stamps.
    pub fn agrees_with(&self, other: &Self) -> bool {
        self.boot == other.boot && self.offset_ms.abs_diff(other.offset_ms) <= TOLERANCE_MS
    }
}

/// Source of the time of day. Intervals and timeouts use tokio's monotonic clock instead.
pub trait Clock {
    /// The time of day, right or wrong.
    fn now(&self) -> Timestamp;
    /// The present setting of the clock.
    fn stamp(&self) -> ClockStamp;
}

/// Whether a time can be true at all: this program did not exist before it was built.
pub fn is_plausible(time: Timestamp) -> bool {
    time >= build_time()
}

/// Waits until the clock can be right.
pub(crate) async fn wait_until_plausible(clock: &impl Clock) {
    let mut naps = 0_u32;
    while !is_plausible(clock.now()) {
        if naps.is_multiple_of(60) {
            tracing::warn!(time = %clock.now(), "the clock is wrong; waiting for its correction");
        }
        naps += 1;
        sleep(Duration::from_secs(10)).await;
    }
}

/// When this program was built.
pub fn build_time() -> Timestamp {
    env!("BUILD_UNIX_TIME")
        .parse()
        .ok()
        .and_then(|seconds| Timestamp::from_second(seconds).ok())
        .unwrap_or(Timestamp::UNIX_EPOCH)
}

/// The clock of the operating system.
#[derive(Debug)]
pub struct SystemClock {
    boot: String,
    /// Reference for systems that do not tell their uptime.
    started: Option<Instant>,
}

impl SystemClock {
    /// Finds out what the system offers as a steady clock.
    pub fn new() -> Self {
        // Linux names each boot and counts the time since, including sleep. This makes stamps
        // comparable between runs of the program.
        let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id");
        match (boot, uptime_ms()) {
            (Ok(boot), Some(_)) => Self {
                boot: boot.trim().to_owned(),
                started: None,
            },
            _ => Self {
                boot: format!("process-{:016x}", random()),
                started: Some(Instant::now()),
            },
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        Timestamp::now()
    }

    fn stamp(&self) -> ClockStamp {
        let steady = match self.started {
            Some(started) => i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX),
            None => uptime_ms().unwrap_or(0),
        };
        ClockStamp {
            boot: self.boot.clone(),
            offset_ms: self.now().as_millisecond().saturating_sub(steady),
        }
    }
}

fn uptime_ms() -> Option<i64> {
    let text = fs::read_to_string("/proc/uptime").ok()?;
    let seconds: f64 = text.split_whitespace().next()?.parse().ok()?;
    Some((seconds * 1000.0) as i64)
}

/// A random number that is good enough for jitter and names, without another dependency.
pub(crate) fn random() -> u64 {
    RandomState::new().build_hasher().finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_clock_is_steady_and_plausible() {
        let clock = SystemClock::new();
        assert!(is_plausible(clock.now()));
        assert!(!is_plausible(Timestamp::UNIX_EPOCH));
        assert!(build_time() > Timestamp::from_second(1_700_000_000).unwrap());
        let before = clock.stamp();
        assert!(before.agrees_with(&clock.stamp()));
    }

    #[test]
    fn stamps_differ_after_a_step_or_a_reboot() {
        let stamp = |boot: &str, offset_ms| ClockStamp {
            boot: boot.into(),
            offset_ms,
        };
        let first = stamp("a", 1_000_000);
        assert!(first.agrees_with(&stamp("a", 1_004_000)));
        assert!(!first.agrees_with(&stamp("a", 1_006_000)));
        assert!(!first.agrees_with(&stamp("a", 994_000)));
        assert!(!first.agrees_with(&stamp("b", 1_000_000)));
    }
}
