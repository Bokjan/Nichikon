//! Samples on disk that could not be delivered yet.
//!
//! The spool is a directory of small files with one JSON object per line. A file holds at most
//! as many samples as fit into one report, so a report is made from one file, and the file is
//! deleted when the report is acked. This way nothing is ever rewritten, and only one file at a
//! time has to be in memory.
//!
//! Every write is flushed to the disk before it counts. A power cut can still leave half a line
//! at the end of a file. Such a line is skipped when reading, and the file is not written to
//! again, so that nothing is appended to the torn line.

use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use nichikon_protocol::{MAX_BACKFILL, MAX_SAMPLES_PER_REPORT, NORMAL_INTERVAL, Sample};
use serde::{Deserialize, Serialize};

use crate::clock::ClockStamp;
use crate::state::sync_dir;

/// Samples kept at most, give or take one file: seven days at one per minute.
///
/// This counts samples instead of comparing times, because the clock may be wrong while the
/// server is out of reach, and a wrong clock must not delete good data.
pub const MAX_SAMPLES: usize = (MAX_BACKFILL.as_secs() / NORMAL_INTERVAL.as_secs()) as usize;

const EXTENSION: &str = "jsonl";

/// A sample waiting for delivery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stored {
    /// The sample.
    pub sample: Sample,
    /// The setting of the clock that gave the sample its time, unless that is known to be right.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<ClockStamp>,
}

#[derive(Debug)]
struct Segment {
    number: u64,
    lines: usize,
    /// Whether samples may still be added.
    open: bool,
    /// Whether the last line is incomplete, which closes the file for good.
    torn: bool,
}

/// The spool directory. Files are handled oldest first.
///
/// The methods block. They write a few kilobytes once a minute, and only while there is no
/// connection that could suffer from it.
#[derive(Debug)]
pub struct Spool {
    dir: PathBuf,
    segments: VecDeque<Segment>,
}

impl Spool {
    /// Opens the directory, creating it if necessary, and looks at what is there.
    pub fn open(dir: impl Into<PathBuf>) -> io::Result<Self> {
        let dir = dir.into();
        fs::create_dir_all(&dir)?;
        // Better to find out now than when the first sample has to be saved.
        let probe = dir.join("probe");
        fs::write(&probe, "")?;
        fs::remove_file(&probe)?;
        let mut segments = Vec::new();
        for entry in fs::read_dir(&dir)? {
            let path = entry?.path();
            let Some(number) = segment_number(&path) else {
                continue;
            };
            let content = fs::read(&path)?;
            let lines = content.iter().filter(|byte| **byte == b'\n').count();
            let torn = content.last().is_some_and(|byte| *byte != b'\n');
            segments.push(Segment {
                number,
                lines: lines + usize::from(torn),
                open: !torn,
                torn,
            });
        }
        segments.sort_by_key(|segment| segment.number);
        Ok(Self {
            dir,
            segments: segments.into(),
        })
    }

    /// Number of samples on disk, including any that turn out to be unreadable.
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

    /// Adds samples that are newer than everything in the spool.
    ///
    /// If this fails, none or only some of them are safe, and all have to be added again. The
    /// server recognises any that are then sent twice.
    pub fn append(&mut self, mut samples: &[Stored]) -> io::Result<()> {
        while !samples.is_empty() {
            self.ensure_room();
            let Some(segment) = self.segments.back_mut() else {
                break;
            };
            let room = MAX_SAMPLES_PER_REPORT - segment.lines;
            let (batch, rest) = samples.split_at(room.min(samples.len()));
            let mut text = Vec::new();
            for stored in batch {
                serde_json::to_writer(&mut text, stored)?;
                text.push(b'\n');
            }
            let new = segment.lines == 0;
            let path = segment_path(&self.dir, segment.number);
            if let Err(error) = append_file(&path, &text) {
                // The file may now end in the middle of a line.
                segment.open = false;
                segment.torn = true;
                return Err(error);
            }
            segment.lines += batch.len();
            if new {
                sync_dir(&self.dir)?;
            }
            samples = rest;
        }
        self.drop_oldest();
        Ok(())
    }

    /// Reads one file. Lines that are damaged are skipped.
    pub fn read(&self, number: u64) -> io::Result<Vec<Stored>> {
        let content = match fs::read(segment_path(&self.dir, number)) {
            // The very first write to it failed.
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
            newest.open = !newest.torn;
        }
    }

    /// Deletes a file whose samples were delivered or refused.
    pub fn remove(&mut self, number: u64) {
        self.segments.retain(|segment| segment.number != number);
        // If the file comes back after a power cut, the server recognises the samples.
        match fs::remove_file(segment_path(&self.dir, number)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                tracing::error!(%error, "cannot delete a file from the spool");
            }
            _ => {}
        }
    }

    /// Starts a new file if the newest one cannot take another sample.
    fn ensure_room(&mut self) {
        let last = self.segments.back();
        if last.is_none_or(|last| !last.open || last.lines >= MAX_SAMPLES_PER_REPORT) {
            let number = last.map_or(1, |last| last.number + 1);
            self.segments.push_back(Segment {
                number,
                lines: 0,
                open: true,
                torn: false,
            });
        }
    }

    fn drop_oldest(&mut self) {
        while let Some(oldest) = self.segments.front()
            && self.len() - oldest.lines >= MAX_SAMPLES
        {
            tracing::warn!(
                samples = oldest.lines,
                "the spool is full; dropping the oldest samples"
            );
            self.remove(oldest.number);
        }
    }
}

fn segment_path(dir: &Path, number: u64) -> PathBuf {
    dir.join(format!("{number:010}.{EXTENSION}"))
}

fn segment_number(path: &Path) -> Option<u64> {
    if path.extension()? != EXTENSION {
        return None;
    }
    path.file_stem()?.to_str()?.parse().ok()
}

fn append_file(path: &Path, text: &[u8]) -> io::Result<()> {
    let mut file: File = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(text)?;
    file.sync_data()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::{SignedDuration, Timestamp};
    use nichikon_protocol::HexBytes;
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
        }
    }

    fn samples(minutes: std::ops::Range<i64>) -> Vec<Stored> {
        minutes.map(sample).collect()
    }

    fn content(spool: &Spool) -> Vec<Stored> {
        let read = |number| spool.read(number).unwrap();
        spool.segments().into_iter().flat_map(read).collect()
    }

    #[test]
    fn samples_survive_a_restart_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let mut spool = Spool::open(dir.path()).unwrap();
        assert!(spool.is_empty());
        for minute in 0..5 {
            spool.append(&[sample(minute)]).unwrap();
        }
        let mut spool = Spool::open(dir.path()).unwrap();
        spool.append(&samples(5..300)).unwrap();
        assert_eq!(spool.segments(), [1, 2, 3]);
        assert_eq!(content(&spool), samples(0..300));

        spool.remove(1);
        let spool = Spool::open(dir.path()).unwrap();
        assert_eq!(content(&spool), samples(120..300));
        assert_eq!(spool.len(), 180);
    }

    #[test]
    fn a_torn_line_loses_only_itself() {
        let dir = tempfile::tempdir().unwrap();
        let mut spool = Spool::open(dir.path()).unwrap();
        spool.append(&samples(0..10)).unwrap();
        let path = segment_path(dir.path(), 1);
        let whole = fs::read(&path).unwrap();
        for garbage in [&whole[..40], b"\0\0\0\0", b"\xFF\xFE{"] {
            fs::write(&path, [&whole, garbage].concat()).unwrap();
            let mut spool = Spool::open(dir.path()).unwrap();
            // An attempt to send must not open the torn file again.
            spool.close(1);
            spool.reopen();
            spool.append(&samples(11..13)).unwrap();
            let expected = [samples(0..10), samples(11..13)].concat();
            assert_eq!(content(&spool), expected);
            spool.remove(2);
        }
    }

    #[test]
    fn a_file_on_the_way_is_not_changed() {
        let dir = tempfile::tempdir().unwrap();
        let mut spool = Spool::open(dir.path()).unwrap();
        spool.append(&samples(0..2)).unwrap();
        spool.close(1);
        spool.append(&samples(2..3)).unwrap();
        assert_eq!(spool.segments(), [1, 2]);
        spool.remove(2);
        spool.reopen();
        spool.append(&samples(2..3)).unwrap();
        assert_eq!(spool.segments(), [1]);
        assert_eq!(content(&spool), samples(0..3));
    }

    #[test]
    fn seven_days_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let mut spool = Spool::open(dir.path()).unwrap();
        let days = |days: i64| SignedDuration::from_hours(24 * days);
        spool.append(&samples(0..12_000)).unwrap();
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

    #[test]
    fn a_failed_write_is_reported_and_can_be_repeated() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("spool");
        let mut spool = Spool::open(&path).unwrap();
        fs::remove_dir(&path).unwrap();
        assert!(spool.append(&samples(0..1)).is_err());
        fs::create_dir(&path).unwrap();
        spool.append(&samples(0..1)).unwrap();
        assert_eq!(content(&spool), samples(0..1));
    }
}
