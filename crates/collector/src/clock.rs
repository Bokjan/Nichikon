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
//! wall clock. A setting is known to be right if the server, which compares clocks at the start of
//! every connection, has accepted it. The kernel could tell as well whether the clock is
//! synchronised, but no widely used crate gives safe access to that.
//!
//! What is known is kept on disk as [`Evidence`], so that it outlasts a restart. It leads to a
//! [`Verdict`] about each sample. Only a stamp that is far from every right one **of the same boot**
//! is certain to be wrong. Stamps of different boots cannot be compared at all, so if nothing is
//! known about a boot, its samples get the benefit of the doubt. The exception is a sample that
//! claims to be older than a time which had been confirmed before it was taken; see
//! [`Evidence::contradicts`].

use std::fs;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;
#[cfg(not(target_os = "macos"))]
use std::time::Instant as SteadyTime;

use jiff::{SignedDuration, Timestamp};
use nichikon_protocol::MAX_CLOCK_SKEW;
#[cfg(target_os = "macos")]
use nix::time::ClockId;
use serde::{Deserialize, Serialize};
use tokio::time::sleep;

use crate::state::replace_file;

/// Differences below this are not counted as a change of the clock. NTP makes small corrections
/// all the time, and they do not put a sample in the wrong minute.
const TOLERANCE_MS: u64 = 5_000;

/// How far a clock may be from a right one before its samples are given up. The server accepts
/// clocks that are off by this much, so a smaller difference is no reason to delete anything.
const HARMLESS_MS: u64 = MAX_CLOCK_SKEW.as_millis() as u64;

/// How often the confirmed time is written to the disk. Rarely, to spare SD cards.
const SAVE_INTERVAL: SignedDuration = SignedDuration::from_hours(1);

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
        self.differs_at_most(other, TOLERANCE_MS)
    }

    fn differs_at_most(&self, other: &Self, limit_ms: u64) -> bool {
        self.boot == other.boot && self.offset_ms.abs_diff(other.offset_ms) <= limit_ms
    }
}

/// What is known about the time of a sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    Right,
    Wrong,
    Unknown,
}

/// What is known about the clock.
#[derive(Debug)]
pub(crate) struct Evidence {
    path: PathBuf,
    known: Known,
    is_saved: bool,
    /// The confirmed time when it was last written, or could not be.
    saved_time: Option<Timestamp>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Known {
    /// Settings that are known to be right.
    right: Vec<ClockStamp>,
    /// The latest time that is known to have been right.
    time: Option<Timestamp>,
}

/// Right settings that are remembered. One for each boot is usual.
const MAX_EVIDENCE: usize = 64;

impl Evidence {
    /// Reads what was found out before. Without it, nothing worse happens than that samples are
    /// sent which could be known to be wrong.
    pub(crate) fn load(data_dir: &Path) -> Self {
        let path = data_dir.join("clock.json");
        let known = match fs::read(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Known::default()),
            result => result.and_then(|text| Ok(serde_json::from_slice(&text)?)),
        };
        let known = known.unwrap_or_else(|error| {
            tracing::warn!(%error, file = %path.display(), "cannot read what is known of the clock");
            Known::default()
        });
        Self {
            path,
            known,
            is_saved: true,
            // Written again soon, so that the time before this start is covered.
            saved_time: None,
        }
    }

    /// Notes that a setting is right.
    pub(crate) fn add(&mut self, stamp: &ClockStamp) {
        let right = &mut self.known.right;
        if right.iter().any(|right| right.agrees_with(stamp)) {
            return;
        }
        if right.len() >= MAX_EVIDENCE {
            // All about one boot or nothing: a part of it could make a right stamp look wrong.
            let oldest = right[0].boot.clone();
            right.retain(|right| right.boot != oldest);
        }
        right.push(stamp.clone());
        self.is_saved = false;
    }

    /// Notes that the clock is right now, and writes that to the disk once in a while.
    pub(crate) fn confirm_time(&mut self, now: Timestamp) {
        // The last word counts, even if it is an earlier time: the one before was wrong then.
        self.known.time = Some(now);
        let is_recent = |saved: Timestamp| now.duration_since(saved).abs() < SAVE_INTERVAL;
        if !self.saved_time.is_some_and(is_recent) {
            self.is_saved = false;
            self.save();
            self.saved_time = Some(now);
        }
    }

    /// Notes that a time was right which was found with a stored sample. While the server is out of
    /// reach these samples are the only trace of it, since then nothing else is written.
    pub(crate) fn learn_of(&mut self, time: Timestamp) {
        self.known.time = self.known.time.max(Some(time));
    }

    /// Whether the time of a sample that has just been taken is certainly too early, because a
    /// later time had already been confirmed.
    ///
    /// A clock without a battery resumes at a time before the power cut. If its samples fell into
    /// a gap between older ones, the counters would seem to jump up and down again, and energy
    /// would be counted that never flowed.
    pub(crate) fn contradicts(&self, time: Timestamp) -> bool {
        let skew = SignedDuration::from_millis(HARMLESS_MS as i64);
        let confirmed = self.known.time;
        confirmed.is_some_and(|confirmed| confirmed.duration_since(time) > skew)
    }

    /// Judges a stamp. `assumed` counts as right in addition to what is known.
    pub(crate) fn judge(&self, stamp: &ClockStamp, assumed: Option<&ClockStamp>) -> Verdict {
        let mut same_boot = self
            .known
            .right
            .iter()
            .chain(assumed)
            .filter(|right| right.boot == stamp.boot)
            .peekable();
        if same_boot.peek().is_none() {
            Verdict::Unknown
        } else if same_boot.any(|right| right.differs_at_most(stamp, HARMLESS_MS)) {
            Verdict::Right
        } else {
            Verdict::Wrong
        }
    }

    /// Writes anything new to the disk.
    pub(crate) fn save(&mut self) {
        if self.is_saved {
            return;
        }
        let result = serde_json::to_vec(&self.known)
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

/// A moment by a clock that never jumps and goes on while the computer sleeps. If it stood still
/// then, the wall clock would seem to have been changed, and good samples to be wrong.
///
/// [`Instant`](std::time::Instant) is such a clock on Windows. On macOS it stands still, and so it
/// does on Linux, where it is only used if the uptime cannot be read.
#[cfg(target_os = "macos")]
#[derive(Debug)]
struct SteadyTime(Duration);

#[cfg(target_os = "macos")]
impl SteadyTime {
    fn now() -> Self {
        // Not CLOCK_MONOTONIC, which follows the corrections of the wall clock.
        let clock = ClockId::from_raw(nix::libc::CLOCK_MONOTONIC_RAW);
        Self(clock.now().expect("macOS has this clock").into())
    }

    fn elapsed(&self) -> Duration {
        Self::now().0.saturating_sub(self.0)
    }
}

/// The clock of the operating system.
#[derive(Debug)]
pub struct SystemClock {
    boot: String,
    /// The file that tells the uptime, if there is one.
    uptime: Option<PathBuf>,
    started: SteadyTime,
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
        let started = SteadyTime::now();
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
        // If reading fails for once on Linux, this is off by the time that the host slept, whereas a
        // wrong uptime would look like a change of the clock.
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
        }
    }
}

fn read_uptime(path: &Path) -> Option<i64> {
    let text = fs::read_to_string(path).ok()?;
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

    fn stamp(boot: &str, offset_ms: i64) -> ClockStamp {
        ClockStamp {
            boot: boot.into(),
            offset_ms,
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
    }

    /// On a Mac that has slept since it was started, this fails with a clock that stands still then.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_steady_clock_of_macos_counts_sleep() {
        // { sec = 1795834543, usec = 529600 } Sat Nov 28 11:55:43 2026
        let output = std::process::Command::new("/usr/sbin/sysctl")
            .args(["-n", "kern.boottime"])
            .output()
            .unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        let second = text.split([' ', ',']).find_map(|word| word.parse().ok());
        let boot = Timestamp::from_second(second.unwrap()).unwrap();
        let expected = Timestamp::now().duration_since(boot).unsigned_abs();
        // The wall clock is corrected all the time, and this one never.
        let tolerance = Duration::from_secs(60) + expected / 10_000;
        let difference = SteadyTime::now().0.abs_diff(expected);
        assert!(difference < tolerance, "{difference:?} of {expected:?}");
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
        // The server accepts a clock that is a minute off, so its samples are kept too.
        assert_eq!(judge(&stamp("a", -59_000)), Verdict::Right);
        assert_eq!(judge(&stamp("a", -61_000)), Verdict::Wrong);
        assert_eq!(judge(&stamp("a", 121_000)), Verdict::Wrong);
        assert_eq!(judge(&stamp("b", 30_000)), Verdict::Unknown);

        let assumed = stamp("b", 0);
        let assuming = |stamp: &ClockStamp| evidence.judge(stamp, Some(&assumed));
        assert_eq!(assuming(&stamp("b", 61_000)), Verdict::Wrong);
        assert_eq!(assuming(&stamp("b", 1_000)), Verdict::Right);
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
        assert!(evidence.known.right.len() <= MAX_EVIDENCE);
        assert_eq!(evidence.judge(&stamp("first", 0), None), Verdict::Unknown);
        assert_eq!(
            evidence.judge(&stamp("first", 60_000), None),
            Verdict::Unknown
        );
        fs::write(dir.path().join("clock.json"), "{").unwrap();
        assert!(Evidence::load(dir.path()).known.right.is_empty());
    }

    #[test]
    fn a_confirmed_time_outlasts_the_program_and_is_rarely_written() {
        let dir = tempfile::tempdir().unwrap();
        let time = |minute: i64| Timestamp::from_second(1_800_000_000 + minute * 60).unwrap();
        let mut evidence = Evidence::load(dir.path());
        assert!(!evidence.contradicts(time(0)));
        evidence.confirm_time(time(100));
        evidence.confirm_time(time(159));
        assert!(evidence.contradicts(time(150)));
        let on_disk = || Evidence::load(dir.path());
        assert!(on_disk().contradicts(time(98)));
        assert!(!on_disk().contradicts(time(99)));
        evidence.confirm_time(time(160));
        assert!(on_disk().contradicts(time(158)));
        // The time before turned out to be wrong.
        evidence.confirm_time(time(20));
        assert!(!on_disk().contradicts(time(19)));
        // Stored samples can only show that it is later.
        evidence.learn_of(time(10));
        assert!(evidence.contradicts(time(18)));
        evidence.learn_of(time(30));
        assert!(evidence.contradicts(time(28)));
    }
}
