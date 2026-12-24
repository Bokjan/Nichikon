//! The settings of an installed collector.

use std::fs;
use std::io;
use std::net::{AddrParseError, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::str::FromStr;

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

    /// Only use the device at this address, without searching the network. `auto` searches again
    #[arg(long)]
    pub device_ip: Option<Address>,

    /// Own address in the home network, if the system chooses the wrong interface. `auto` leaves it
    /// to the system again
    #[arg(long)]
    pub interface_ip: Option<Address>,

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

/// An address that is fixed, or `auto` to find it out again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Address(Option<Ipv4Addr>);

impl FromStr for Address {
    type Err = AddrParseError;

    fn from_str(text: &str) -> Result<Self, AddrParseError> {
        if text == "auto" {
            return Ok(Self(None));
        }
        text.parse().map(Some).map(Self)
    }
}

/// What is stored of an installation. The credential and the address of the server are in one file, so
/// that not even a power cut can bring a credential together with the address of another server.
#[derive(Default, Clone, PartialEq, Eq)]
pub(super) struct Settings {
    pub(super) options: Options,
    pub(super) token: Option<String>,
}

/// The file as a command line.
#[derive(Parser)]
#[command(no_binary_name = true)]
struct Lines {
    #[command(flatten)]
    options: Options,
    #[arg(long)]
    token: Option<String>,
}

impl Settings {
    /// Reads the file of an installation. `None` if there is none.
    pub(super) fn load(path: &Path) -> io::Result<Option<Self>> {
        let text = match fs::read_to_string(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            text => text?,
        };
        let parse = |text: &str| {
            let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
            Lines::try_parse_from(lines)
        };
        if let Ok(Lines { options, token }) = parse(&text) {
            return Ok(Some(Self { options, token }));
        }
        // Only the number of the line, which could contain the credential.
        let wrong = text.lines().position(|line| parse(line).is_err());
        let place = wrong.map_or("a line that is there twice".into(), |index| {
            format!("line {}", index + 1)
        });
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("this version does not understand {place}; correct or delete it in that file"),
        ))
    }

    /// The content of the file.
    pub(super) fn to_text(&self) -> String {
        let Options {
            server_url,
            device_ip,
            interface_ip,
            log_level,
            allow_insecure_server,
            device_port,
            local_port,
        } = &self.options;
        let line = |name: &str, value: Option<String>| {
            value.map_or(String::new(), |value| format!("--{name}={value}\n"))
        };
        let address = |address: &Option<Address>| {
            let ip = address.and_then(|address| address.0);
            ip.map(|ip| ip.to_string())
        };
        [
            line("server-url", server_url.as_ref().map(ToString::to_string)),
            line("device-ip", address(device_ip)),
            line("interface-ip", address(interface_ip)),
            line("log-level", log_level.map(|level| level.to_string())),
            line("device-port", device_port.map(|port| port.to_string())),
            line("local-port", local_port.map(|port| port.to_string())),
            if *allow_insecure_server {
                "--allow-insecure-server\n".into()
            } else {
                String::new()
            },
            line("token", self.token.clone()),
        ]
        .concat()
    }

    /// The same as settings for collecting. `None` without a server or a credential.
    pub(super) fn into_args(self, data_dir: PathBuf) -> Option<Args> {
        let options = self.options;
        let ip = |address: Option<Address>| address.and_then(|address| address.0);
        Some(Args {
            token: self.token?,
            data_dir,
            device_ip: ip(options.device_ip),
            interface_ip: ip(options.interface_ip),
            log_level: options.log_level(),
            allow_insecure_server: options.allow_insecure_server,
            device_port: options.device_port.unwrap_or(PORT),
            local_port: options.local_port(),
            server_url: options.server_url?,
        })
    }
}

impl Options {
    /// These, and what they leave open as it was before.
    pub(super) fn over(self, former: Self) -> Self {
        // Whoever allowed it did so for that server only, and as long as it is necessary.
        let is_same_server = self.server_url.is_none() || self.server_url == former.server_url;
        let is_allowed =
            self.allow_insecure_server || (is_same_server && former.allow_insecure_server);
        let server_url = self.server_url.or(former.server_url);
        Self {
            allow_insecure_server: is_allowed
                && server_url.as_ref().is_some_and(ServerUrl::is_open),
            server_url,
            device_ip: self.device_ip.or(former.device_ip),
            interface_ip: self.interface_ip.or(former.interface_ip),
            log_level: self.log_level.or(former.log_level),
            device_port: self.device_port.or(former.device_port),
            local_port: self.local_port.or(former.local_port),
        }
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

    fn settings(arguments: &[&str]) -> Settings {
        Settings {
            options: options(arguments),
            token: Some("nkc_made-up".into()),
        }
    }

    #[test]
    fn the_file_gives_back_what_was_written() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings");
        assert!(Settings::load(&path).unwrap().is_none());
        for arguments in [&ALL[..], &ALL[..1], &[]] {
            let settings = settings(arguments);
            fs::write(&path, settings.to_text()).unwrap();
            assert!(Settings::load(&path).unwrap() == Some(settings));
        }
    }

    #[test]
    fn a_line_that_is_not_understood_is_named_without_what_it_says() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings");
        for (line, place) in [
            ("--server-url=nonsense", "line 2"),
            ("--from-the-future", "line 2"),
            // Somebody has edited it.
            ("--tokn=nkc_made-up", "line 2"),
            ("nkc_made-up", "line 2"),
            ("--local-port=1", "twice"),
        ] {
            fs::write(&path, format!("--local-port=0\n{line}\n")).unwrap();
            let Err(error) = Settings::load(&path) else {
                panic!("{line} was accepted");
            };
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            let error = error.to_string();
            assert!(error.contains(place), "{error}");
            assert!(!error.contains("made-up"), "{error}");
        }
    }

    #[test]
    fn what_is_not_given_stays() {
        let former = options(&ALL);
        assert_eq!(Options::default().over(former.clone()), former);
        let given = options(&["--device-ip=192.0.2.7"]);
        let merged = given.over(former.clone());
        assert_eq!(merged.device_ip, "192.0.2.7".parse().ok());
        assert_eq!(merged.server_url, former.server_url);
        // The permission for plain http was for the other server.
        assert!(merged.allow_insecure_server);
        let given = options(&["--server-url=http://192.0.2.11"]);
        assert!(!given.over(former).allow_insecure_server);
    }

    #[test]
    fn an_address_and_a_permission_can_be_taken_back() {
        let given = options(&["--device-ip=auto", "--interface-ip=auto"]);
        let merged = Settings {
            options: given.over(options(&ALL)),
            token: Some("nkc_made-up".into()),
        };
        let text = merged.to_text();
        assert!(!text.contains("-ip"), "{text}");
        let args = merged.into_args("data".into()).unwrap();
        assert_eq!((args.device_ip, args.interface_ip), (None, None));
        assert!(args.allow_insecure_server);

        let https = "--server-url=https://example.com";
        let merged = options(&[https]).over(options(&ALL));
        assert!(!merged.allow_insecure_server);
        // Also if somebody gives it without need. A later change to http has to ask for it again.
        let given = options(&[https, "--allow-insecure-server"]);
        assert!(!given.over(Options::default()).allow_insecure_server);
    }
}
