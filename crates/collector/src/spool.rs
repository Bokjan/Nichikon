//! Samples on disk that could not be delivered yet.
//!
//! The spool is a directory of small files with one JSON object per line. A file holds at most
//! as many samples as fit into one report, and is deleted when all of them were delivered. This
//! way only one file at a time has to be in memory, and hardly anything is ever rewritten.
//!
//! Every write is flushed to the disk before it counts. A power cut can still leave half a line
//! at the end of a file. Such a line is skipped when reading, and the file is not written to
//! again, so that nothing is appended to the torn line.
//!
//! SD cards fail. A file that cannot be read does not affect the others, a write that fails is
//! undone, and if nothing works at all, the samples stay in memory with the caller.

use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use nichikon_protocol::{HexBytes, MAX_BACKFILL, MAX_SAMPLES_PER_REPORT, NORMAL_INTERVAL, Sample};
use serde::{Deserialize, Serialize};

use crate::clock::ClockStamp;
use crate::state::sync_dir;

/// Samples kept at most, give or take one file: seven days at one per minute. With everything that
/// the known device gives, these are about 20 MB, and with the largest samples that the protocol
/// allows 330 MB.
///
/// This counts samples instead of comparing times, because the clock may be wrong while the
/// server is out of reach, and a wrong clock must not delete good data.
pub const MAX_SAMPLES: usize = (MAX_BACKFILL.as_secs() / NORMAL_INTERVAL.as_secs()) as usize;

const EXTENSION: &str = "jsonl";

/// Enough to need a block of its own on any file system.
const PROBE_BYTES: usize = 4096;

/// A sample waiting for delivery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stored {
    /// The sample.
    pub sample: Sample,
    /// The setting of the clock that gave the sample its time, unless that is known to be right.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<ClockStamp>,
    /// Whether a later time had been confirmed before the sample was taken. Its own time is wrong
    /// then, unless the server confirms the setting of the clock after all.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub too_early: bool,
    /// The device that gave the sample, unless it is certain that it is the one to use. While that
    /// is in doubt, the sample must not be sent as coming from another one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<HexBytes>,
}

#[derive(Debug)]
struct Segment {
    number: u64,
    lines: usize,
    /// Whether samples may still be added.
    open: bool,
    /// Whether something went wrong with the file, which closes it for good.
    damaged: bool,
}

/// Where the spool of a collector with this data directory is. Never to be changed: installed collectors have
/// samples there.
pub fn directory(data_dir: &Path) -> PathBuf {
    data_dir.join("spool")
}

/// The spool directory. Files are handled oldest first.
///
/// The methods block. They write a few kilobytes once a minute, and only while there is no
/// connection that could suffer from it.
#[derive(Debug)]
pub struct Spool {
    dir: PathBuf,
    /// Whether the content of the directory is known.
    loaded: bool,
    /// Whether the last operation on the directory as a whole failed.
    failed: bool,
    segments: VecDeque<Segment>,
    /// Files that are done with but could not be deleted.
    garbage: Vec<Segment>,
    /// Number of the next file. None is used twice, so that a file that could not be deleted is
    /// never taken for a new one.
    next: u64,
    /// The latest time that is known to be right among the samples found on the disk.
    confirmed_time: Option<Timestamp>,
    /// Makes every write stop half-way.
    #[cfg(test)]
    broken: bool,
}

impl Spool {
    /// A spool in the given directory. Does not touch the disk.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            loaded: false,
            failed: false,
            segments: VecDeque::new(),
            garbage: Vec::new(),
            next: 1,
            confirmed_time: None,
            #[cfg(test)]
            broken: false,
        }
    }

    /// Finds out whether samples can be stored, and which are there. If this fails, it can be
    /// repeated later.
    pub fn check(&mut self) -> io::Result<()> {
        let result = self.load().and_then(|()| {
            let probe = self.dir.join("probe");
            // Not empty, because that works even if the disk is full.
            let written = File::create(&probe).and_then(|mut file| {
                file.write_all(&[0; PROBE_BYTES])?;
                file.sync_data()
            });
            written.and(fs::remove_file(&probe))
        });
        self.failed = result.is_err();
        result
    }

    /// Whether the disk could not be used the last time.
    pub fn has_failed(&self) -> bool {
        self.failed
    }

    /// Creates the directory if necessary and looks at what is there, unless that is known.
    fn load(&mut self) -> io::Result<()> {
        if self.loaded {
            return Ok(());
        }
        fs::create_dir_all(&self.dir)?;
        let mut segments = Vec::new();
        let mut confirmed_time = None;
        for entry in fs::read_dir(&self.dir)? {
            let path = match entry {
                Ok(entry) => entry.path(),
                Err(error) => {
                    tracing::error!(%error, "cannot list all files with undelivered samples");
                    continue;
                }
            };
            let Some(number) = segment_number(&path) else {
                continue;
            };
            segments.push(match fs::read(&path) {
                Ok(content) => {
                    let lines = content.iter().filter(|byte| **byte == b'\n').count();
                    let torn = content.last().is_some_and(|byte| *byte != b'\n');
                    confirmed_time = confirmed_time.max(latest_confirmed_time(&content));
                    Segment {
                        number,
                        lines: lines + usize::from(torn),
                        open: false,
                        damaged: torn,
                    }
                }
                Err(error) => {
                    tracing::error!(
                        %error,
                        file = %path.display(),
                        "cannot read a file with undelivered samples; going on without it"
                    );
                    // It stays where it is, since the next attempt may succeed, and counts as
                    // full, so that it is deleted some day.
                    Segment {
                        number,
                        lines: MAX_SAMPLES_PER_REPORT,
                        open: false,
                        damaged: true,
                    }
                }
            });
        }
        segments.sort_by_key(|segment| segment.number);
        self.next = segments.last().map_or(1, |last| last.number + 1);
        self.confirmed_time = confirmed_time;
        self.segments = segments.into();
        self.loaded = true;
        Ok(())
    }

    /// The latest time that was right for certain when an earlier run stored a sample. Given only
    /// once, as soon as the content of the directory can be read.
    pub(crate) fn take_confirmed_time(&mut self) -> Option<Timestamp> {
        // Whoever needs the disk reports errors.
        let _ = self.load();
        self.confirmed_time.take()
    }

    /// Number of samples waiting on disk, including any that turn out to be unreadable.
    pub fn len(&self) -> usize {
        self.segments.iter().map(|segment| segment.lines).sum()
    }

    /// Whether nothing is waiting.
    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    /// The files, oldest first, by number.
    pub fn segments(&self) -> Vec<u64> {
        self.segments.iter().map(|segment| segment.number).collect()
    }

    /// Moves samples to the disk. They have to be newer than everything in the spool.
    ///
    /// If this fails, those that are still in `samples` are not on the disk.
    pub fn append(&mut self, samples: &mut VecDeque<Stored>) -> io::Result<()> {
        let result = self.load().and_then(|()| {
            while !samples.is_empty() {
                self.append_some(samples)?;
            }
            Ok(())
        });
        self.failed = result.is_err();
        self.delete_garbage();
        self.drop_oldest();
        result
    }

    /// Moves as many samples as fit into one file.
    fn append_some(&mut self, samples: &mut VecDeque<Stored>) -> io::Result<()> {
        let has_room = |last: &&Segment| last.open && last.lines < MAX_SAMPLES_PER_REPORT;
        let last = self.segments.back().filter(has_room);
        let (number, lines) = last.map_or((None, 0), |last| (Some(last.number), last.lines));
        let count = samples.len().min(MAX_SAMPLES_PER_REPORT - lines);
        let mut text = Vec::new();
        for stored in samples.iter().take(count) {
            serde_json::to_writer(&mut text, stored)?;
            text.push(b'\n');
        }
        if let Some(number) = number {
            let result = self.extend_file(&segment_path(&self.dir, number), &text);
            if let Some(last) = self.segments.back_mut() {
                match &result {
                    Ok(()) => last.lines += count,
                    // Whatever is wrong with this file, it may not be with another one.
                    Err(failure) => {
                        last.open = false;
                        last.damaged = true;
                        last.lines += if failure.undone { 0 } else { count };
                    }
                }
            }
            result.map_err(|failure| failure.error)?;
        } else {
            let (number, file) = self.create_file()?;
            let segment = Segment {
                number,
                lines: count,
                open: true,
                damaged: false,
            };
            let written = self.write(file, &text).and_then(|()| sync_dir(&self.dir));
            if let Err(error) = written {
                self.garbage.push(segment);
                return Err(error);
            }
            self.segments.push_back(segment);
        }
        samples.drain(..count);
        Ok(())
    }

    /// Creates a file with a number that was never used.
    fn create_file(&mut self) -> io::Result<(u64, File)> {
        loop {
            let number = self.next;
            let path = segment_path(&self.dir, number);
            match OpenOptions::new().append(true).create_new(true).open(path) {
                Ok(file) => {
                    self.next += 1;
                    return Ok((number, file));
                }
                // The directory could not be listed completely.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => self.next += 1,
                Err(error) => return Err(error),
            }
        }
    }

    /// Adds to a file, or leaves it as it was.
    fn extend_file(&self, path: &Path, text: &[u8]) -> Result<(), Failure> {
        let untouched = |error| Failure {
            error,
            undone: true,
        };
        let open = || {
            let file = OpenOptions::new().append(true).open(path)?;
            let length = file.metadata()?.len();
            // Of its own, because Windows does not shorten a file that is open for appending.
            let spare = OpenOptions::new().write(true).open(path)?;
            Ok((spare, file, length))
        };
        let (spare, file, length) = open().map_err(untouched)?;
        self.write(file, text).map_err(|error| {
            let undone = spare.set_len(length).and_then(|()| spare.sync_data());
            Failure {
                error,
                undone: undone.is_ok(),
            }
        })
    }

    fn write(&self, mut file: File, text: &[u8]) -> io::Result<()> {
        #[cfg(test)]
        if self.broken {
            file.write_all(&text[..text.len() / 2])?;
            return Err(io::ErrorKind::StorageFull.into());
        }
        file.write_all(text)?;
        file.sync_data()
    }

    /// Reads one file. Lines that are damaged are skipped.
    pub fn read(&self, number: u64) -> io::Result<Vec<Stored>> {
        let content = match fs::read(segment_path(&self.dir, number)) {
            // Somebody else deleted it.
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            result => result?,
        };
        let mut damaged = 0;
        let samples = content
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
            .filter_map(|line| {
                let stored = serde_json::from_slice(line).ok();
                damaged += usize::from(stored.is_none());
                stored
            })
            .collect();
        if damaged > 0 {
            tracing::warn!(damaged, "skipped damaged lines in the spool");
        }
        Ok(samples)
    }

    /// Stops adding to a file, because its present content is on the way to the server.
    pub fn close(&mut self, number: u64) {
        if let Some(segment) = self.segments.iter_mut().find(|s| s.number == number) {
            segment.open = false;
        }
    }

    /// Allows adding to the newest file again, because the connection is gone and it will have to
    /// be sent again in any case.
    pub fn reopen(&mut self) {
        if let Some(newest) = self.segments.back_mut() {
            newest.open = !newest.damaged;
        }
    }

    /// Deletes a file whose samples were delivered or refused.
    pub fn remove(&mut self, number: u64) {
        let position = self.segments.iter().position(|s| s.number == number);
        if let Some(segment) = position.and_then(|index| self.segments.remove(index)) {
            // If the file comes back after a power cut, the server recognises the samples.
            if let Err(error) = delete(&self.dir, number) {
                tracing::error!(%error, "cannot delete a file from the spool");
                self.garbage.push(segment);
            }
        }
    }

    fn delete_garbage(&mut self) {
        let dir = &self.dir;
        self.garbage
            .retain(|segment| delete(dir, segment.number).is_err());
    }

    /// Keeps the number of samples on the disk within the limit, whether they are of use or not.
    /// The newest file always stays.
    fn drop_oldest(&mut self) {
        let garbage: usize = self.garbage.iter().map(|segment| segment.lines).sum();
        let mut total = garbage + self.len();
        let mut index = 0;
        while index + 1 < self.segments.len() {
            let lines = self.segments[index].lines;
            if total - lines < MAX_SAMPLES {
                break;
            }
            if let Err(error) = delete(&self.dir, self.segments[index].number) {
                tracing::error!(%error, "the spool is full, but a file cannot be deleted");
                index += 1;
                continue;
            }
            tracing::warn!(
                samples = lines,
                "the spool is full; dropped the oldest samples"
            );
            self.segments.remove(index);
            total -= lines;
        }
    }
}

/// A write that did not work.
struct Failure {
    error: io::Error,
    /// Whether the file has its former content.
    undone: bool,
}

fn segment_path(dir: &Path, number: u64) -> PathBuf {
    dir.join(format!("{number:010}.{EXTENSION}"))
}

/// Number of samples that wait in a spool directory. Unlike [`Spool`], this changes nothing there.
pub(crate) fn count_waiting(dir: &Path) -> io::Result<usize> {
    let entries = match fs::read_dir(dir) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
        entries => entries?,
    };
    let mut count = 0;
    for entry in entries {
        let path = entry?.path();
        if segment_number(&path).is_some() {
            let content = fs::read(path)?;
            count += content
                .split(|byte| *byte == b'\n')
                .filter(|line| !line.is_empty())
                .count();
        }
    }
    Ok(count)
}

fn segment_number(path: &Path) -> Option<u64> {
    if path.extension()? != EXTENSION {
        return None;
    }
    path.file_stem()?.to_str()?.parse().ok()
}

/// The time of the last sample in a file whose clock was not in doubt.
fn latest_confirmed_time(content: &[u8]) -> Option<Timestamp> {
    content
        .rsplit(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice::<Stored>(line).ok())
        .find(|stored| stored.clock.is_none())
        .map(|stored| stored.sample.ts)
}

fn delete(dir: &Path, number: u64) -> io::Result<()> {
    match fs::remove_file(segment_path(dir, number)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::SignedDuration;
    use nichikon_protocol::properties::{BATTERY, BATTERY_SOC};

    fn sample(minute: i64) -> Stored {
        let value = HexBytes::new([minute as u8]).unwrap();
        Stored {
            sample: Sample {
                ts: Timestamp::from_second(1_800_000_000 + minute * 60).unwrap(),
                raw: [(BATTERY.instance(1), [(BATTERY_SOC, value)].into())].into(),
            },
            clock: (minute % 2 == 0).then(|| ClockStamp {
                boot: "boot".into(),
                offset_ms: minute,
            }),
            too_early: minute % 3 == 0,
            device: (minute % 5 == 0).then(|| HexBytes::new([1, 2]).unwrap()),
        }
    }

    fn samples(minutes: std::ops::Range<i64>) -> Vec<Stored> {
        minutes.map(sample).collect()
    }

    fn open(dir: &Path) -> Spool {
        let mut spool = Spool::new(dir);
        spool.check().unwrap();
        spool
    }

    fn append(spool: &mut Spool, samples: Vec<Stored>) -> io::Result<()> {
        spool.append(&mut samples.into())
    }

    fn content(spool: &Spool) -> Vec<Stored> {
        let read = |number| spool.read(number).unwrap();
        spool.segments().into_iter().flat_map(read).collect()
    }

    /// The only place in the tests that knows the name. With another one, an update would leave the samples of
    /// installed collectors behind.
    #[test]
    fn the_directory_keeps_its_name() {
        assert_eq!(directory(Path::new("data")), Path::new("data/spool"));
    }

    #[test]
    fn samples_survive_a_restart_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let mut spool = open(dir.path());
        assert!(spool.is_empty());
        for minute in 0..5 {
            append(&mut spool, vec![sample(minute)]).unwrap();
        }
        let mut spool = open(dir.path());
        append(&mut spool, samples(5..300)).unwrap();
        assert_eq!(spool.segments(), [1, 2, 3, 4]);
        assert_eq!(content(&spool), samples(0..300));

        spool.remove(1);
        let spool = open(dir.path());
        assert_eq!(content(&spool), samples(5..300));
        assert_eq!(spool.len(), 295);
    }

    #[test]
    fn the_latest_time_without_doubt_is_found_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut spool = open(dir.path());
        assert_eq!(spool.take_confirmed_time(), None);
        // Of these, the ones with an odd number were timed by a clock that was known to be right.
        append(&mut spool, samples(0..200)).unwrap();
        let doubtful = (200..230).step_by(2).map(sample).collect();
        append(&mut spool, doubtful).unwrap();
        let newest = segment_path(dir.path(), 2);
        let torn = [&fs::read(&newest).unwrap(), &b"{\"sample\""[..]].concat();
        fs::write(&newest, torn).unwrap();
        let mut spool = open(dir.path());
        assert_eq!(spool.take_confirmed_time(), Some(sample(199).sample.ts));
        assert_eq!(spool.take_confirmed_time(), None);
    }

    #[test]
    fn files_of_earlier_versions_can_be_read() {
        let dir = tempfile::tempdir().unwrap();
        let start = r#"{"sample":{"ts":"2027-01-15T08:02:00Z","raw":{"027D01":{"E4":"02"}}}"#;
        let clock = r#","clock":{"boot":"boot","offset_ms":2}"#;
        fs::write(
            segment_path(dir.path(), 1),
            format!("{start}{clock}}}\n{start}}}\n"),
        )
        .unwrap();
        let stored = open(dir.path()).read(1).unwrap();
        assert_eq!(stored[0], sample(2));
        assert_eq!(stored[1].clock, None);
    }

    #[test]
    fn a_torn_line_loses_only_itself() {
        let dir = tempfile::tempdir().unwrap();
        let mut spool = open(dir.path());
        append(&mut spool, samples(0..10)).unwrap();
        let path = segment_path(dir.path(), 1);
        let whole = fs::read(&path).unwrap();
        for garbage in [&whole[..40], b"\0\0\0\0", b"\xFF\xFE{"] {
            fs::write(&path, [&whole, garbage].concat()).unwrap();
            let mut spool = open(dir.path());
            // An attempt to send must not open the torn file again.
            spool.close(1);
            spool.reopen();
            append(&mut spool, samples(11..13)).unwrap();
            let expected = [samples(0..10), samples(11..13)].concat();
            assert_eq!(content(&spool), expected);
            spool.remove(2);
        }
    }

    #[test]
    fn a_file_on_the_way_is_not_changed() {
        let dir = tempfile::tempdir().unwrap();
        let mut spool = open(dir.path());
        append(&mut spool, samples(0..2)).unwrap();
        spool.close(1);
        append(&mut spool, samples(2..3)).unwrap();
        assert_eq!(spool.segments(), [1, 2]);
        spool.remove(2);
        spool.reopen();
        append(&mut spool, samples(2..3)).unwrap();
        assert_eq!(spool.segments(), [1]);
        assert_eq!(content(&spool), samples(0..3));
    }

    #[test]
    fn seven_days_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let mut spool = open(dir.path());
        let days = |days: i64| SignedDuration::from_hours(24 * days);
        append(&mut spool, samples(0..12_000)).unwrap();
        let kept = content(&spool);
        let newest = kept.last().unwrap().sample.ts;
        assert_eq!(newest, sample(11_999).sample.ts);
        let covered = newest.duration_since(kept[0].sample.ts) + SignedDuration::from_mins(1);
        assert!(covered >= days(7), "{covered}");
        assert!(
            covered < days(7) + SignedDuration::from_hours(2),
            "{covered}"
        );
        assert_eq!(spool.len(), kept.len());
    }

    /// Names and sizes of the files.
    fn files(dir: &Path) -> Vec<(String, u64)> {
        let mut files: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                let name = entry.file_name().into_string().unwrap();
                (name, entry.metadata().unwrap().len())
            })
            .collect();
        files.sort();
        files
    }

    #[test]
    fn a_failed_write_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let mut spool = open(dir.path());
        append(&mut spool, samples(0..10)).unwrap();
        let before = files(dir.path());

        spool.broken = true;
        let mut held: VecDeque<_> = samples(10..200).into();
        for _ in 0..200 {
            assert!(spool.append(&mut held).is_err());
            assert!(spool.has_failed());
        }
        assert_eq!(held.len(), 190);
        assert_eq!(files(dir.path()), before);
        assert_eq!(spool.len(), 10);

        spool.broken = false;
        spool.append(&mut held).unwrap();
        assert!(held.is_empty() && !spool.has_failed());
        assert_eq!(content(&spool), samples(0..200));
        assert_eq!(content(&open(dir.path())), samples(0..200));
    }

    #[test]
    fn a_missing_directory_is_reported_and_created_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = directory(dir.path());
        // Something that is not a directory is in the way.
        fs::write(&path, "").unwrap();
        let mut spool = Spool::new(&path);
        assert!(spool.check().is_err());
        assert!(append(&mut spool, samples(0..1)).is_err());
        fs::remove_file(&path).unwrap();
        append(&mut spool, samples(0..1)).unwrap();
        assert_eq!(content(&spool), samples(0..1));
    }

    #[test]
    fn an_unreadable_file_does_not_affect_the_others() {
        let dir = tempfile::tempdir().unwrap();
        append(&mut open(dir.path()), samples(0..240)).unwrap();
        // Reading a directory fails, also for root.
        let unreadable = segment_path(dir.path(), 1);
        fs::remove_file(&unreadable).unwrap();
        fs::create_dir(&unreadable).unwrap();
        let mut spool = open(dir.path());
        append(&mut spool, samples(240..250)).unwrap();
        assert_eq!(spool.segments(), [1, 2, 3]);
        assert!(spool.read(1).is_err());
        assert_eq!(spool.read(2).unwrap(), samples(120..240));
        assert_eq!(spool.read(3).unwrap(), samples(240..250));
        // Nor does it keep the others from being deleted when there are too many.
        append(&mut spool, samples(250..12_000)).unwrap();
        assert!(spool.len() < MAX_SAMPLES + MAX_SAMPLES_PER_REPORT);
        assert_eq!(files(dir.path()).len(), spool.segments().len());
        assert!(spool.read(1).is_err());
    }

    #[test]
    fn a_number_is_not_used_twice() {
        let dir = tempfile::tempdir().unwrap();
        let mut spool = open(dir.path());
        append(&mut spool, samples(0..5)).unwrap();
        // The file cannot be deleted, because a directory with content has taken its place.
        let path = segment_path(dir.path(), 1);
        fs::remove_file(&path).unwrap();
        fs::create_dir_all(path.join("content")).unwrap();
        spool.remove(1);
        assert!(spool.is_empty());
        append(&mut spool, samples(5..10)).unwrap();
        assert_eq!(spool.segments(), [2]);
        spool.remove(2);
        append(&mut spool, samples(10..11)).unwrap();
        assert_eq!(spool.segments(), [3]);
        // A file that was not seen is not written to either.
        fs::write(segment_path(dir.path(), 4), "unseen\n").unwrap();
        spool.close(3);
        append(&mut spool, samples(11..12)).unwrap();
        assert_eq!(spool.segments(), [3, 5]);
        // What could not be deleted still counts.
        spool.garbage[0].lines = MAX_SAMPLES;
        append(&mut spool, samples(12..13)).unwrap();
        assert_eq!(spool.segments(), [5]);
    }
}
