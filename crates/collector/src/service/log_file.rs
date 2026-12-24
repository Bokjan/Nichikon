//! A log for systems that do not keep what a service writes.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Size of one file. There are two at most: this one and the one before.
const LIMIT: u64 = 1024 * 1024;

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
        let is_full = |size: u64| size > 0 && size + text.len() as u64 > self.limit;
        if self.open.as_ref().is_some_and(|(_, size)| is_full(*size)) {
            // Closed first, for Windows.
            self.open = None;
            fs::rename(&self.path, former(&self.path))?;
        }
        if self.open.is_none() {
            let file = OpenOptions::new()
                .append(true)
                .create(true)
                .open(&self.path)?;
            let size = file.metadata()?.len();
            self.open = Some((file, size));
        }
        if let Some((file, size)) = &mut self.open {
            file.write_all(text)?;
            *size += text.len() as u64;
        }
        Ok(())
    }
}

/// Where the full file goes.
pub(super) fn former(path: &Path) -> PathBuf {
    path.with_extension("1.log")
}

/// The size of the file.
#[cfg(any(target_os = "macos", windows, test))]
pub(super) fn size(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |metadata| metadata.len())
}

/// What is after a position, or the last part. If the file has been moved aside since, all of it.
#[cfg(any(target_os = "macos", windows, test))]
pub(super) fn read(path: &Path, since: Option<u64>) -> io::Result<String> {
    /// Some hundred lines.
    const PART: u64 = 64 * 1024;
    use std::io::{Read, Seek, SeekFrom};
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let begin = match since {
        Some(since) if since <= size => since,
        Some(_) => 0,
        None => size.saturating_sub(PART),
    };
    file.seek(SeekFrom::Start(begin))?;
    let mut text = Vec::new();
    file.read_to_end(&mut text)?;
    Ok(String::from_utf8_lossy(&text).into_owned())
}

/// Never fails: a disk that is full must not end the program, and there is nobody to tell.
impl Write for LogFile {
    fn write(&mut self, text: &[u8]) -> io::Result<usize> {
        if self.append(text).is_err() {
            self.open = None;
        }
        Ok(text.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_never_gets_larger_than_two_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("collector.log");
        let open = || LogFile {
            limit: 30,
            ..LogFile::new(path.clone())
        };
        let mut log = open();
        for number in 10..20 {
            // Another run goes on with the same file.
            if number == 15 {
                log = open();
            }
            log.write_all(format!("message {number}\n").as_bytes())
                .unwrap();
        }
        let read = |path: &Path| fs::read_to_string(path).unwrap();
        assert_eq!(read(&former(&path)), "message 16\nmessage 17\n");
        assert_eq!(read(&path), "message 18\nmessage 19\n");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);

        assert_eq!(size(&path), 22);
        assert_eq!(super::read(&path, Some(11)).unwrap(), "message 19\n");
        assert_eq!(super::read(&path, None).unwrap().len(), 22);
        // Longer than it is: another one has taken its place.
        assert_eq!(super::read(&path, Some(23)).unwrap().len(), 22);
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
}
