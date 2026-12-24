//! The settings of an installed collector.

use std::fs;
use std::io;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

use clap::Parser;
use nichikon_echonet::PORT;
use tracing::Level;

use crate::config::{Args, ServerUrl};

/// Settings that can be given to `install`. They are kept as the lines of a file, written as on
/// the command line. Those that are not given keep the value of an earlier installation.
#[derive(Debug, Clone, Default, PartialEq, Eq, clap::Args)]
pub struct Options {
    /// Address of the server, for example https://example.com. Only the first installation needs it
    #[arg(long)]
    pub server_url: Option<ServerUrl>,

    /// Only use the device at this address, without searching the network
    #[arg(long)]
    pub device_ip: Option<Ipv4Addr>,

    /// Own address in the home network, if the system chooses the wrong interface
    #[arg(long)]
    pub interface_ip: Option<Ipv4Addr>,

    /// How much to log: error, warn, info, debug or trace
    #[arg(long)]
    pub log_level: Option<Level>,

    /// Allow http to a server that is not on this computer. The credential and all data can then
    /// be read on the way
    #[arg(long)]
    pub allow_insecure_server: bool,

    /// Port of the device; only a simulator uses another one
    #[arg(long, hide = true)]
    pub device_port: Option<u16>,

    /// Own UDP port; devices only answer to the default
    #[arg(long, hide = true)]
    pub local_port: Option<u16>,
}

/// The file as a command line.
#[derive(Parser)]
#[command(no_binary_name = true)]
struct Lines {
    #[command(flatten)]
    options: Options,
}

impl Options {
    /// Reads the file of an installation. `None` if there is none.
    pub(super) fn load(path: &Path) -> io::Result<Option<Self>> {
        let text = match fs::read_to_string(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            text => text?,
        };
        let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
        Lines::try_parse_from(lines)
            .map(|lines| Some(lines.options))
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))
    }

    /// The content of the file.
    pub(super) fn to_text(&self) -> String {
        let Self {
            server_url,
            device_ip,
            interface_ip,
            log_level,
            allow_insecure_server,
            device_port,
            local_port,
        } = self;
        let line = |name: &str, value: Option<String>| {
            value.map_or(String::new(), |value| format!("--{name}={value}\n"))
        };
        [
            line("server-url", server_url.as_ref().map(ToString::to_string)),
            line("device-ip", device_ip.map(|ip| ip.to_string())),
            line("interface-ip", interface_ip.map(|ip| ip.to_string())),
            line("log-level", log_level.map(|level| level.to_string())),
            line("device-port", device_port.map(|port| port.to_string())),
            line("local-port", local_port.map(|port| port.to_string())),
            if *allow_insecure_server {
                "--allow-insecure-server\n".into()
            } else {
                String::new()
            },
        ]
        .concat()
    }

    /// These, and what they leave open as it was before.
    pub(super) fn over(self, former: Self) -> Self {
        // Whoever allowed it did so for that server only.
        let is_same_server = self.server_url.is_none() || self.server_url == former.server_url;
        Self {
            allow_insecure_server: self.allow_insecure_server
                || (is_same_server && former.allow_insecure_server),
            server_url: self.server_url.or(former.server_url),
            device_ip: self.device_ip.or(former.device_ip),
            interface_ip: self.interface_ip.or(former.interface_ip),
            log_level: self.log_level.or(former.log_level),
            device_port: self.device_port.or(former.device_port),
            local_port: self.local_port.or(former.local_port),
        }
    }

    /// The same as settings for collecting. `None` without a server.
    pub(super) fn to_args(&self, token: String, data_dir: PathBuf) -> Option<Args> {
        Some(Args {
            server_url: self.server_url.clone()?,
            token,
            data_dir,
            device_ip: self.device_ip,
            interface_ip: self.interface_ip,
            log_level: self.log_level(),
            allow_insecure_server: self.allow_insecure_server,
            device_port: self.device_port.unwrap_or(PORT),
            local_port: self.local_port(),
        })
    }

    pub(super) fn log_level(&self) -> Level {
        self.log_level.unwrap_or(Level::INFO)
    }

    pub(super) fn local_port(&self) -> u16 {
        self.local_port.unwrap_or(PORT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(arguments: &[&str]) -> Options {
        Lines::try_parse_from(arguments).unwrap().options
    }

    const ALL: [&str; 7] = [
        "--server-url=http://192.0.2.10:8080",
        "--device-ip=192.0.2.5",
        "--interface-ip=192.0.2.6",
        "--log-level=DEBUG",
        "--device-port=13610",
        "--local-port=0",
        "--allow-insecure-server",
    ];

    #[test]
    fn the_file_gives_back_what_was_written() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("options");
        assert_eq!(Options::load(&path).unwrap(), None);
        for arguments in [&ALL[..], &ALL[..1], &[]] {
            let options = options(arguments);
            fs::write(&path, options.to_text()).unwrap();
            assert_eq!(Options::load(&path).unwrap(), Some(options));
        }
        fs::write(&path, "--server-url=nonsense\n").unwrap();
        assert_eq!(
            Options::load(&path).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn what_is_not_given_stays() {
        let former = options(&ALL);
        assert_eq!(Options::default().over(former.clone()), former);
        let given = options(&["--device-ip=192.0.2.7"]);
        let merged = given.over(former.clone());
        assert_eq!(merged.device_ip, Some(Ipv4Addr::new(192, 0, 2, 7)));
        assert_eq!(merged.server_url, former.server_url);
        // The permission for plain http was for the other server.
        assert!(merged.allow_insecure_server);
        let given = options(&["--server-url=http://192.0.2.11"]);
        assert!(!given.over(former).allow_insecure_server);
    }
}
