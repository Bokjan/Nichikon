//! The log of the service. The systems differ too much in what they keep, and the journal of systemd
//! has no limit for a single service.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Size of one file.
const LIMIT: u64 = 1_000_000;

/// How many files there are besides the one that is written: `collector.1.log`, the newest of them,
/// to `collector.3.log`.
const FORMER: usize = 3;

/// A file that is moved aside when it is full.
pub(super) struct LogFile {
    path: PathBuf,
    limit: u64,
    /// `None` until it can be opened.
    open: Option<(File, u64)>,
}

impl LogFile {
    pub(super) fn new(path: PathBuf) -> Self {
        Self {
            path,
            limit: LIMIT,
            open: None,
        }
    }

    fn append(&mut self, text: &[u8]) -> io::Result<()> {
        if self.open.is_none() {
            // Whoever starts the service may keep this, as systemd does. A disk that is full must not
            // end the program.
            self.open = Some(self.open().inspect_err(|_| {
                let _ = io::stderr().write_all(text);
            })?);
        }
        let length = text.len() as u64;
        if let Some((_, size)) = &self.open
            && *size > 0
            && *size + length > self.limit
        {
            // Closed first, for Windows.
            self.open = None;
            move_aside(&self.path)?;
            self.open = Some(self.open()?);
        }
        if let Some((file, size)) = &mut self.open {
            file.write_all(text)?;
            *size += length;
        }
        Ok(())
    }

    fn open(&self) -> io::Result<(File, u64)> {
        let file = OpenOptions::new()
            .append(true)
            .create(true)
            .open(&self.path)?;
        let size = file.metadata()?.len();
        Ok((file, size))
    }
}

/// Never fails: a disk that is full must not end the program, and there is nobody to tell.
impl Write for LogFile {
    fn write(&mut self, text: &[u8]) -> io::Result<usize> {
        // So that not even a single message can break the limit.
        let kept = &text[..text.len().min(self.limit as usize)];
        if self.append(kept).is_err() {
            self.open = None;
        }
        Ok(text.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The name of a full file. The higher the number, the older it is.
fn former(path: &Path, number: usize) -> PathBuf {
    path.with_extension(format!("{number}.log"))
}

/// Moves every file on by one, over the oldest. Afterwards, the first is gone or empty.
fn move_aside(path: &Path) -> io::Result<()> {
    // Those behind a gap can stay.
    let free = (1..FORMER).find(|number| !former(path, *number).exists());
    for number in (1..free.unwrap_or(FORMER)).rev() {
        // If it fails, for example because somebody reads the file on Windows, the next one takes its
        // place. That costs one old file, but neither the log nor its limit.
        let _ = fs::rename(former(path, number), former(path, number + 1));
    }
    if fs::rename(path, former(path, 1)).is_err() {
        // What comes now matters more than what was.
        OpenOptions::new().write(true).open(path)?.set_len(0)?;
    }
    Ok(())
}

/// The size of the file.
pub(super) fn size(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |metadata| metadata.len())
}

/// What is after a position, or the last part. The file may have been moved aside since.
pub(super) fn read(path: &Path, since: Option<u64>) -> io::Result<String> {
    /// Some hundred lines.
    const PART: u64 = 64 * 1024;
    let size = size(path);
    let mut text = Vec::new();
    match since {
        Some(since) if since <= size => read_from(path, since, &mut text)?,
        _ => {
            // Whether there is one or not, the present file decides about an error.
            let before = former(path, 1);
            let part = PART.saturating_sub(size);
            let begin = since.unwrap_or_else(|| self::size(&before).saturating_sub(part));
            let _ = read_from(&before, begin, &mut text);
            let begin = since.map_or(size.saturating_sub(PART), |_| 0);
            read_from(path, begin, &mut text)?;
        }
    }
    Ok(String::from_utf8_lossy(&text).into_owned())
}

fn read_from(path: &Path, begin: u64, text: &mut Vec<u8>) -> io::Result<()> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(begin))?;
    file.read_to_end(text).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A log with room for two messages in each file.
    struct Log {
        dir: tempfile::TempDir,
        path: PathBuf,
        file: LogFile,
    }

    impl Log {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("collector.log");
            let file = Self::open(&path);
            Self { dir, path, file }
        }

        fn open(path: &Path) -> LogFile {
            LogFile {
                limit: 30,
                ..LogFile::new(path.to_owned())
            }
        }

        fn write(&mut self, numbers: std::ops::Range<usize>) {
            for number in numbers {
                // In one piece, as the real log does.
                let text = format!("message {number}\n");
                self.file.write_all(text.as_bytes()).unwrap();
                let entries = fs::read_dir(self.dir.path()).unwrap();
                let files = entries
                    .map(|entry| entry.unwrap().metadata().unwrap())
                    .filter(fs::Metadata::is_file);
                assert!(files.map(|file| file.len()).sum::<u64>() <= 4 * 30);
            }
        }

        /// The numbers in every file, the newest file first. `-` is a file that is not there.
        fn numbers(&self) -> String {
            let mut paths = vec![self.path.clone()];
            paths.extend((1..=4).map(|number| self.path.with_extension(format!("{number}.log"))));
            let numbers = paths.iter().map(|path| {
                fs::read_to_string(path).map_or("-".into(), |text| {
                    let numbers = text.lines().map(|line| line.replace("message ", ""));
                    numbers.collect::<Vec<_>>().join(",")
                })
            });
            numbers.collect::<Vec<_>>().join(" ")
        }
    }

    #[test]
    fn four_files_are_kept_and_the_oldest_goes() {
        let mut log = Log::new();
        log.write(10..15);
        assert_eq!(log.numbers(), "14 12,13 10,11 - -");
        // Another run goes on with the same files.
        log.file = Log::open(&log.path);
        log.write(15..18);
        assert_eq!(log.numbers(), "16,17 14,15 12,13 10,11 -");
        log.write(18..21);
        assert_eq!(log.numbers(), "20 18,19 16,17 14,15 -");
    }

    #[test]
    fn four_files_have_four_megabytes_at_most() {
        assert_eq!(LIMIT * (FORMER as u64 + 1), 4_000_000);
        let mut log = Log::new();
        log.file.write_all(&[b'a'; 100]).unwrap();
        assert_eq!(size(&log.path), 30);
    }

    #[test]
    fn a_gap_is_filled_first() {
        let mut log = Log::new();
        log.write(10..18);
        fs::remove_file(former(&log.path, 2)).unwrap();
        log.write(18..19);
        assert_eq!(log.numbers(), "18 16,17 14,15 10,11 -");
        fs::remove_file(&log.path).unwrap();
        log.file = Log::open(&log.path);
        log.write(19..20);
        assert_eq!(log.numbers(), "19 16,17 14,15 10,11 -");
    }

    #[test]
    fn a_file_that_cannot_be_moved_costs_neither_the_log_nor_the_limit() {
        // A directory with something in it cannot be replaced by a file.
        let block = |log: &Log, number| {
            let path = former(&log.path, number);
            let _ = fs::remove_file(&path);
            fs::create_dir_all(path.join("something")).unwrap();
        };
        let mut log = Log::new();
        log.write(10..18);
        block(&log, 3);
        log.write(18..19);
        assert_eq!(log.numbers(), "18 16,17 14,15 - -");

        let mut log = Log::new();
        log.write(10..12);
        for number in 1..=3 {
            block(&log, number);
        }
        log.write(12..15);
        assert_eq!(log.numbers(), "14 - - - -");
    }

    #[test]
    fn a_missing_directory_is_no_reason_to_end() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = LogFile::new(dir.path().join("later/collector.log"));
        log.write_all(b"lost\n").unwrap();
        fs::create_dir(dir.path().join("later")).unwrap();
        log.write_all(b"kept\n").unwrap();
        let text = fs::read_to_string(dir.path().join("later/collector.log")).unwrap();
        assert_eq!(text, "kept\n");
    }

    #[test]
    fn it_is_read_from_a_position_also_if_the_file_was_moved_aside() {
        let mut log = Log::new();
        assert!(read(&log.path, None).is_err());
        log.write(10..12);
        assert_eq!(size(&log.path), 22);
        assert_eq!(read(&log.path, Some(11)).unwrap(), "message 11\n");
        assert_eq!(read(&log.path, None).unwrap().lines().count(), 2);
        log.write(12..13);
        assert_eq!(read(&log.path, Some(22)).unwrap(), "message 12\n");
        assert_eq!(
            read(&log.path, Some(15)).unwrap(),
            "age 11\nmessage 12\n",
            "from the middle of the former file"
        );
        assert_eq!(read(&log.path, None).unwrap().lines().count(), 3);
    }
}
