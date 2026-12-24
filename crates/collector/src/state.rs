//! What the collector remembers about its device between runs.

use std::error::Error;
use std::fs::{self, File};
use std::io::{self, Write};
use std::net::SocketAddrV4;
use std::path::{Path, PathBuf};

use nichikon_echonet::UniqueId;
use serde::{Deserialize, Serialize};

/// The device that this collector reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remembered {
    /// Identity, chosen at the first discovery and never changed by the program.
    pub id: UniqueId,
    /// Where the device last answered.
    pub addr: SocketAddrV4,
}

#[derive(Serialize, Deserialize)]
struct Content {
    device_id: String,
    address: SocketAddrV4,
}

/// The file that holds a [`Remembered`] device.
#[derive(Debug, Clone)]
pub struct StateFile {
    path: PathBuf,
}

impl StateFile {
    /// The state file in the given data directory. Does not touch the disk.
    pub fn new(data_dir: &Path) -> Self {
        Self {
            path: data_dir.join("device.json"),
        }
    }

    /// Location of the file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Reads the file. `Ok(None)` means that no device has been chosen yet. An error of the kind
    /// `InvalidData` means that the choice is lost, any other that it may still be there.
    pub fn load(&self) -> io::Result<Option<Remembered>> {
        let text = match fs::read(&self.path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let content: Content = serde_json::from_slice(&text).map_err(invalid)?;
        let id = content.device_id.parse().map_err(invalid)?;
        Ok(Some(Remembered {
            id,
            addr: content.address,
        }))
    }

    /// Replaces the file. After a power cut either the old or the new content is there.
    pub fn save(&self, device: &Remembered) -> io::Result<()> {
        let content = Content {
            device_id: device.id.to_string(),
            address: device.addr,
        };
        replace_file(&self.path, &serde_json::to_vec(&content)?)
    }
}

fn invalid(error: impl Into<Box<dyn Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

/// Writes a whole file. After a power cut either the old or the new content is there.
pub(crate) fn replace_file(path: &Path, content: &[u8]) -> io::Result<()> {
    let temporary = path.with_extension("tmp");
    let mut file = File::create(&temporary)?;
    file.write_all(content)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary, path)?;
    path.parent().map_or(Ok(()), sync_dir)
}

/// Makes created, renamed and deleted entries of a directory survive a power cut.
#[cfg(unix)]
pub(crate) fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

/// Windows cannot do this for a directory. Its file system keeps a journal of these changes.
#[cfg(windows)]
pub(crate) fn sync_dir(_: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_damage() {
        let dir = tempfile::tempdir().unwrap();
        let state = StateFile::new(dir.path());
        assert_eq!(state.load().unwrap(), None);
        for port in [1, 2] {
            let device = Remembered {
                id: UniqueId::new([0xFE, 0, 0, 0x6C, 1]),
                addr: format!("192.0.2.1:{port}").parse().unwrap(),
            };
            state.save(&device).unwrap();
            assert_eq!(state.load().unwrap(), Some(device));
        }
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        for damaged in ["", "{", r#"{"device_id":"","address":"192.0.2.1:1"}"#] {
            fs::write(state.path(), damaged).unwrap();
            let error = state.load().unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{damaged}");
        }
    }
}
