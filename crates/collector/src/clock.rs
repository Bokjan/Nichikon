//! The wall clock, and how far it can be trusted.
//!
//! Many Raspberry Pis have no battery-backed clock. After a power cut they start with a time from
//! before it, and jump to the right one when NTP is reached, which may be long after the first
//! reading. A sample from before the jump carries a false time and should not be uploaded. On the
//! other hand, a week of samples with the right time must not be lost only because there is no
//! proof that it is right.
//!
//! Every sample therefore carries a [`ClockStamp`]: the difference between the wall clock and a
//! clock that never jumps. Two samples with the same stamp were timed by the same setting of the
//! wall clock. A setting is known to be right
//!
//! * if the kernel says that the clock is synchronised, or
//! * if the server, which compares clocks at the start of every connection, accepted it.
//!
//! What is known is kept on disk as [`Evidence`], so that it outlasts a restart. It leads to a
//! [`Verdict`] about each sample. Only a stamp that disagrees with a right one **of the same boot**
//! is certain to be wrong. Stamps of different boots cannot be compared at all, so if nothing is
//! known about a boot, its samples get the benefit of the doubt.

use std::fs;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use tokio::time::sleep;

use crate::state::replace_file;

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
    /// Whether the kernel considers the clock synchronised, if it tells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synchronized: Option<bool>,
}

impl ClockStamp {
    /// Whether the wall clock was not changed between the two stamps.
    pub fn agrees_with(&self, other: &Self) -> bool {
        self.boot == other.boot && self.offset_ms.abs_diff(other.offset_ms) <= TOLERANCE_MS
    }
}

/// What is known about the time of a sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    Right,
    Wrong,
    Unknown,
}

/// Settings of the clock that are known to be right.
#[derive(Debug)]
pub(crate) struct Evidence {
    path: PathBuf,
    right: Vec<ClockStamp>,
    is_saved: bool,
}

/// Right settings that are remembered. One for each boot is usual.
const MAX_EVIDENCE: usize = 64;

impl Evidence {
    /// Reads what was found out before. Without it, nothing worse happens than that samples are
    /// sent which could be known to be wrong.
    pub(crate) fn load(data_dir: &Path) -> Self {
        let path = data_dir.join("clock.json");
        let right = match fs::read(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            result => result.and_then(|text| Ok(serde_json::from_slice(&text)?)),
        };
        let right = right.unwrap_or_else(|error| {
            tracing::warn!(%error, file = %path.display(), "cannot read what is known of the clock");
            Vec::new()
        });
        Self {
            path,
            right,
            is_saved: true,
        }
    }

    /// Notes that a setting is right.
    pub(crate) fn add(&mut self, stamp: &ClockStamp) {
        if self.right.iter().any(|right| right.agrees_with(stamp)) {
            return;
        }
        if self.right.len() >= MAX_EVIDENCE {
            // All about one boot or nothing: a part of it could make a right stamp look wrong.
            let oldest = self.right[0].boot.clone();
            self.right.retain(|right| right.boot != oldest);
        }
        self.right.push(stamp.clone());
        self.is_saved = false;
    }

    /// Judges a stamp. `assumed` counts as right in addition to what is known.
    pub(crate) fn judge(&self, stamp: &ClockStamp, assumed: Option<&ClockStamp>) -> Verdict {
        let mut same_boot = self
            .right
            .iter()
            .chain(assumed)
            .filter(|right| right.boot == stamp.boot)
            .peekable();
        if stamp.synchronized == Some(true) {
            Verdict::Right
        } else if same_boot.peek().is_none() {
            Verdict::Unknown
        } else if same_boot.any(|right| right.agrees_with(stamp)) {
            Verdict::Right
        } else {
            Verdict::Wrong
        }
    }

    /// Writes anything new to the disk. This is only worth it while samples are waiting there.
    pub(crate) fn save(&mut self) {
        if self.is_saved {
            return;
        }
        let result = serde_json::to_vec(&self.right)
            .map_err(io::Error::from)
            .and_then(|text| replace_file(&self.path, &text));
        match result {
            Ok(()) => self.is_saved = true,
            Err(error) => tracing::warn!(%error, "cannot save what is known of the clock"),
        }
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
    /// The file that tells the uptime, if there is one.
    uptime: Option<PathBuf>,
    started: Instant,
    /// Uptime at `started`, in milliseconds.
    started_ms: i64,
}

impl SystemClock {
    /// Finds out what the system offers as a steady clock.
    pub fn new() -> Self {
        Self::with_proc(Path::new("/proc"))
    }

    fn with_proc(proc: &Path) -> Self {
        // Linux names each boot and counts the time since, including sleep. This makes stamps
        // comparable between runs of the program.
        let boot = fs::read_to_string(proc.join("sys/kernel/random/boot_id"));
        let uptime = proc.join("uptime");
        let started = Instant::now();
        match (boot, read_uptime(&uptime)) {
            (Ok(boot), Some(started_ms)) => Self {
                boot: boot.trim().to_owned(),
                uptime: Some(uptime),
                started,
                started_ms,
            },
            _ => Self {
                boot: format!("process-{:016x}", random()),
                uptime: None,
                started,
                started_ms: 0,
            },
        }
    }

    fn steady_ms(&self) -> i64 {
        // If reading fails for once, this is off by the time that the host slept, whereas a wrong
        // uptime would look like a change of the clock.
        self.uptime
            .as_deref()
            .and_then(read_uptime)
            .unwrap_or_else(|| {
                let elapsed = i64::try_from(self.started.elapsed().as_millis());
                self.started_ms.saturating_add(elapsed.unwrap_or(i64::MAX))
            })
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
        ClockStamp {
            boot: self.boot.clone(),
            offset_ms: self.now().as_millisecond().saturating_sub(self.steady_ms()),
            synchronized: kernel_is_synchronized(),
        }
    }
}

fn read_uptime(path: &Path) -> Option<i64> {
    let text = fs::read_to_string(path).ok()?;
    let seconds: f64 = text.split_whitespace().next()?.parse().ok()?;
    Some((seconds * 1000.0) as i64)
}

/// Asks the kernel, which every process may do, also in a container. `None` if it does not tell.
#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
fn kernel_is_synchronized() -> Option<bool> {
    // As long as `modes` is 0, this call changes nothing.
    let mut state = rtime_clock::adjtime::Timex::new();
    rtime_clock::adjtime::adjtimex(&mut state).ok()?;
    Some(is_synchronized(state.0.maxerror))
}

/// There is no safe way to ask on 32-bit Linux yet. Only what the server confirms counts there.
/// Other systems are only used for development.
#[cfg(not(all(target_os = "linux", target_pointer_width = "64")))]
fn kernel_is_synchronized() -> Option<bool> {
    None
}

/// Judges by the largest possible error in microseconds, as `timedatectl` does. The kernel sets it
/// to 16 seconds when it starts and when the clock is set by hand, and lets it grow up to that when
/// no time server is reached any more. The flag for "not synchronised" says less, because chrony
/// sets it all the time unless it is told to maintain the hardware clock.
#[cfg(any(all(target_os = "linux", target_pointer_width = "64"), test))]
fn is_synchronized(max_error_us: impl Into<i64>) -> bool {
    max_error_us.into() < 16_000_000
}

/// A random number that is good enough for jitter and names, without another dependency.
pub(crate) fn random() -> u64 {
    RandomState::new().build_hasher().finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamp(boot: &str, offset_ms: i64) -> ClockStamp {
        ClockStamp {
            boot: boot.into(),
            offset_ms,
            synchronized: None,
        }
    }

    #[test]
    fn the_system_clock_is_steady_and_plausible() {
        let clock = SystemClock::new();
        assert!(is_plausible(clock.now()));
        assert!(!is_plausible(Timestamp::UNIX_EPOCH));
        assert!(build_time() > Timestamp::from_second(1_700_000_000).unwrap());
        let before = clock.stamp();
        assert!(before.agrees_with(&clock.stamp()));
        let tells = cfg!(all(target_os = "linux", target_pointer_width = "64"));
        assert_eq!(before.synchronized.is_some(), tells);
    }

    #[test]
    fn stamps_on_linux_outlast_the_program() {
        let dir = tempfile::tempdir().unwrap();
        let boot_id = dir.path().join("sys/kernel/random/boot_id");
        fs::create_dir_all(boot_id.parent().unwrap()).unwrap();
        fs::write(&boot_id, "11111111-2222-3333-4444-555555555555\n").unwrap();
        let uptime = dir.path().join("uptime");
        fs::write(&uptime, "1000.25 3000.00\n").unwrap();

        let clock = SystemClock::with_proc(dir.path());
        let first = clock.stamp();
        assert_eq!(first.boot, "11111111-2222-3333-4444-555555555555");
        let expected = clock.now().as_millisecond() - 1_000_250;
        assert!(first.offset_ms.abs_diff(expected) < 1_000);
        // Another run of the program in the same boot, and a file that is unreadable for once.
        assert!(first.agrees_with(&SystemClock::with_proc(dir.path()).stamp()));
        fs::remove_file(&uptime).unwrap();
        assert!(first.agrees_with(&clock.stamp()));
        // Without the files, each run is on its own.
        let other = SystemClock::with_proc(dir.path());
        assert!(other.stamp().agrees_with(&other.stamp()));
        assert!(
            !other
                .stamp()
                .agrees_with(&SystemClock::with_proc(dir.path()).stamp())
        );
    }

    #[test]
    fn the_largest_error_tells_whether_the_clock_is_synchronised() {
        assert!(is_synchronized(35_000));
        assert!(is_synchronized(15_999_999));
        assert!(!is_synchronized(16_000_000));
    }

    #[test]
    fn stamps_differ_after_a_step_or_a_reboot() {
        let first = stamp("a", 1_000_000);
        assert!(first.agrees_with(&stamp("a", 1_004_000)));
        assert!(!first.agrees_with(&stamp("a", 1_006_000)));
        assert!(!first.agrees_with(&stamp("a", 994_000)));
        assert!(!first.agrees_with(&stamp("b", 1_000_000)));
    }

    #[test]
    fn only_the_same_boot_proves_a_stamp_wrong() {
        let dir = tempfile::tempdir().unwrap();
        let mut evidence = Evidence::load(dir.path());
        assert_eq!(evidence.judge(&stamp("a", 0), None), Verdict::Unknown);
        evidence.add(&stamp("a", 0));
        evidence.add(&stamp("a", 60_000));
        evidence.save();
        let evidence = Evidence::load(dir.path());
        let judge = |stamp: &ClockStamp| evidence.judge(stamp, None);
        assert_eq!(judge(&stamp("a", 1_000)), Verdict::Right);
        assert_eq!(judge(&stamp("a", 61_000)), Verdict::Right);
        assert_eq!(judge(&stamp("a", 30_000)), Verdict::Wrong);
        assert_eq!(judge(&stamp("b", 30_000)), Verdict::Unknown);

        let assumed = stamp("b", 0);
        let assuming = |stamp: &ClockStamp| evidence.judge(stamp, Some(&assumed));
        assert_eq!(assuming(&stamp("b", 30_000)), Verdict::Wrong);
        assert_eq!(assuming(&stamp("b", 1_000)), Verdict::Right);

        // The word of the kernel at that moment is the best evidence, the opposite is none.
        let synchronized = |value| ClockStamp {
            synchronized: Some(value),
            ..stamp("a", 30_000)
        };
        assert_eq!(judge(&synchronized(true)), Verdict::Right);
        assert_eq!(judge(&synchronized(false)), Verdict::Wrong);
    }

    #[test]
    fn evidence_is_limited_and_may_be_lost() {
        let dir = tempfile::tempdir().unwrap();
        let mut evidence = Evidence::load(dir.path());
        evidence.add(&stamp("first", 0));
        evidence.add(&stamp("first", 60_000));
        for number in 0..MAX_EVIDENCE {
            evidence.add(&stamp(&number.to_string(), 0));
        }
        assert!(evidence.right.len() <= MAX_EVIDENCE);
        assert_eq!(evidence.judge(&stamp("first", 0), None), Verdict::Unknown);
        assert_eq!(
            evidence.judge(&stamp("first", 60_000), None),
            Verdict::Unknown
        );
        fs::write(dir.path().join("clock.json"), "{").unwrap();
        assert!(Evidence::load(dir.path()).right.is_empty());
    }
}
