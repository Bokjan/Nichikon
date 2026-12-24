//! Settings from the command line and the environment.

use std::env;
use std::ffi::OsString;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddrV4};
use std::path::PathBuf;
use std::str::FromStr;

use clap::builder::BoolishValueParser;
use clap::{Arg, ArgAction, CommandFactory, FromArgMatches, Parser, Subcommand};
use nichikon_echonet::{ClientConfig, PORT};
use tokio_tungstenite::tungstenite::http::{HeaderValue, Uri};
use tracing::Level;

use crate::device::Reach;
use crate::service::Action;

/// Reads a Nichicon energy storage system in the home network and sends the values to a server.
///
/// It never changes anything on the device. Without a command it runs until it is stopped; `install`
/// makes a service of it that starts with the computer.
#[derive(Parser)]
#[command(version)]
pub struct Args {
    /// Address of the server, for example https://example.com
    #[arg(long, env)]
    pub server_url: ServerUrl,

    /// Credential issued by the server. Prefer the environment variable: other users of this
    /// computer can see the command line
    // Checked later, because clap would print a value that it refuses.
    #[arg(long = "token", env = "COLLECTOR_TOKEN", hide_env_values = true)]
    pub token: String,

    /// Directory for the identity of the device and for undelivered data
    #[arg(long, env, default_value = "/data")]
    pub data_dir: PathBuf,

    /// Only use the device at this address, without searching the network
    #[arg(long, env)]
    pub device_ip: Option<Ipv4Addr>,

    /// Own address in the home network, if the system chooses the wrong interface
    #[arg(long, env)]
    pub interface_ip: Option<Ipv4Addr>,

    /// How much to log: error, warn, info, debug or trace
    #[arg(long, env, default_value_t = Level::INFO)]
    pub log_level: Level,

    /// Allow http to a server that is not on this computer. The credential and all data can then
    /// be read on the way
    #[arg(long, env, action = ArgAction::SetTrue, value_parser = BoolishValueParser::new())]
    pub allow_insecure_server: bool,

    /// Port of the device; only a simulator uses another one
    #[arg(long, env, default_value_t = PORT, hide = true)]
    pub device_port: u16,

    /// Own UDP port; devices only answer to the default
    #[arg(long, env, default_value_t = PORT, hide = true)]
    pub local_port: u16,
}

/// Settings that cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    /// The token would travel in clear.
    #[error(
        "the address of the server uses http, which would send the credential unprotected; use \
         https, or --allow-insecure-server (ALLOW_INSECURE_SERVER=true) if the network is trusted"
    )]
    Insecure,
    /// The token is empty or cannot be put into a header.
    #[error("the credential (COLLECTOR_TOKEN) is empty or has characters that none can have")]
    Token,
}

/// What the command line asks for.
pub enum Command {
    /// Collect until told to stop.
    Collect(Box<Args>),
    /// Something about the installed service.
    Service(Action),
}

impl Command {
    /// Reads the command line and the environment. Ends the program if there is a mistake.
    pub fn read() -> Self {
        Self::parse(env::args_os()).unwrap_or_else(|error| error.exit())
    }

    fn parse(line: impl IntoIterator<Item = OsString>) -> Result<Self, clap::Error> {
        let command = Args::command().mut_args(ignore_empty_variable);
        // The settings for collecting mean nothing to the commands, which have their own.
        let matches = Action::augment_subcommands(command)
            .subcommand_required(false)
            .arg_required_else_help(false)
            .subcommand_negates_reqs(true)
            .args_conflicts_with_subcommands(true)
            .try_get_matches_from(line)?;
        if matches.subcommand().is_some() {
            Action::from_arg_matches(&matches).map(Self::Service)
        } else {
            Args::from_arg_matches(&matches).map(|args| Self::Collect(Box::new(args)))
        }
    }
}

impl Args {
    /// Checks what concerns more than one setting, and returns the token.
    pub fn check(&self) -> Result<Token, ConfigError> {
        self.server_url
            .check_protection(self.allow_insecure_server)?;
        Token::new(&self.token)
    }

    /// Settings of the ECHONET Lite client.
    pub fn client(&self) -> ClientConfig {
        // Without a way to the network, a simulator on this computer cannot be mixed up with a
        // real device.
        let local = match self.device_ip {
            Some(ip) if ip.is_loopback() => Ipv4Addr::LOCALHOST,
            _ => Ipv4Addr::UNSPECIFIED,
        };
        ClientConfig {
            local: SocketAddrV4::new(local, self.local_port),
            device_port: self.device_port,
            interface: self.interface_ip,
            ..ClientConfig::default()
        }
    }

    /// Where to look for the device.
    pub fn reach(&self) -> Reach {
        self.device_ip.map_or(Reach::Network, |ip| {
            Reach::Only(vec![SocketAddrV4::new(ip, self.device_port)])
        })
    }
}

/// Makes an optional variable that is set to nothing count as not set. This is what Docker Compose
/// makes of `${DEVICE_IP:-}`.
fn ignore_empty_variable(arg: Arg) -> Arg {
    let value = arg.get_env().and_then(env::var_os);
    let is_empty = value.is_some_and(|value| value.to_string_lossy().trim().is_empty());
    if is_empty && !arg.is_required_set() {
        arg.env(None::<&str>)
    } else {
        arg
    }
}

/// The credential of this collector. It is never printed.
#[derive(Clone)]
pub struct Token(HeaderValue);

impl Token {
    /// Checks a token.
    pub fn new(text: &str) -> Result<Self, ConfigError> {
        let text = text.trim();
        if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(ConfigError::Token);
        }
        let mut header =
            HeaderValue::try_from(format!("Bearer {text}")).map_err(|_| ConfigError::Token)?;
        header.set_sensitive(true);
        Ok(Self(header))
    }

    pub(crate) fn header(&self) -> HeaderValue {
        self.0.clone()
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(..)")
    }
}

/// The origin of the server: scheme, host and port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerUrl {
    secure: bool,
    /// As in the URL, so an IPv6 address has brackets.
    authority: String,
    host: String,
    port: u16,
}

/// A text that is not the origin of a server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("expected something like https://example.com, without a path, user name or query")]
pub struct UrlError;

impl FromStr for ServerUrl {
    type Err = UrlError;

    fn from_str(text: &str) -> Result<Self, UrlError> {
        let uri: Uri = text.trim().parse().map_err(|_| UrlError)?;
        let secure = match uri.scheme_str() {
            Some("https") => true,
            Some("http") => false,
            _ => return Err(UrlError),
        };
        let authority = uri.authority().ok_or(UrlError)?;
        let host = authority.host();
        let is_origin = matches!(uri.path(), "" | "/") && uri.query().is_none();
        // A port that is present but not a number would otherwise be ignored.
        let is_plain = authority.as_str().len()
            == host.len() + authority.port().map_or(0, |port| port.as_str().len() + 1);
        if !is_origin || !is_plain || host.is_empty() {
            return Err(UrlError);
        }
        Ok(Self {
            secure,
            authority: authority.to_string(),
            host: host.trim_matches(['[', ']']).to_owned(),
            port: authority
                .port_u16()
                .unwrap_or(if secure { 443 } else { 80 }),
        })
    }
}

impl ServerUrl {
    /// Host name or address, without brackets.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// Port, also if the URL leaves it out.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Refuses to send the token in clear over a network, unless that is allowed.
    pub(crate) fn check_protection(&self, allow_insecure: bool) -> Result<(), ConfigError> {
        if self.secure || self.is_loopback() || allow_insecure {
            Ok(())
        } else {
            Err(ConfigError::Insecure)
        }
    }

    /// Whether the token would travel in clear over a network.
    pub(crate) fn is_open(&self) -> bool {
        self.check_protection(false).is_err()
    }

    fn is_loopback(&self) -> bool {
        self.host.eq_ignore_ascii_case("localhost")
            || self.host.parse().is_ok_and(|ip: IpAddr| ip.is_loopback())
    }

    pub(crate) fn websocket(&self, path: &str) -> Uri {
        let scheme = if self.secure { "wss" } else { "ws" };
        Uri::builder()
            .scheme(scheme)
            .authority(self.authority.as_str())
            .path_and_query(path)
            .build()
            .expect("the authority comes from a valid URL")
    }
}

impl fmt::Display for ServerUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let scheme = if self.secure { "https" } else { "http" };
        write!(f, "{scheme}://{}", self.authority)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(more: &[&str]) -> Args {
        let base = ["collector", "--token", "secret"];
        Args::try_parse_from(base.iter().chain(more)).unwrap_or_else(|error| panic!("{error}"))
    }

    #[test]
    fn arguments_are_consistent() {
        use clap::CommandFactory;
        Args::command().debug_assert();
        let args = args(&["--server-url", "https://example.com"]);
        assert_eq!(args.data_dir, PathBuf::from("/data"));
        assert_eq!(args.reach(), Reach::Network);
        assert_eq!(args.client().local.to_string(), "0.0.0.0:3610");
        assert_eq!(format!("{:?}", args.check()), "Ok(Token(..))");
    }

    #[test]
    fn commands_do_not_need_the_settings_for_collecting() {
        let parse = |line: &str| Command::parse(line.split(' ').map(OsString::from));
        let Ok(Command::Service(Action::Install {
            options,
            token_stdin,
        })) = parse("collector install --server-url https://example.com --device-ip 192.0.2.5")
        else {
            panic!("expected an installation");
        };
        assert_eq!(options.device_ip, "192.0.2.5".parse().ok());
        assert!(!token_stdin);
        for (line, delete) in [("uninstall", false), ("uninstall --delete-data", true)] {
            let action = parse(&format!("collector {line}"));
            assert!(matches!(
                action,
                Ok(Command::Service(Action::Uninstall { delete_data })) if delete_data == delete
            ));
        }
        assert!(matches!(
            parse("collector --server-url https://example.com --token secret"),
            Ok(Command::Collect(_))
        ));
        // A credential on the command line would get into the history of the shell.
        assert!(parse("collector install --token secret").is_err());
        assert!(parse("collector").is_err());
    }

    #[test]
    fn a_simulator_is_reached_through_loopback_only() {
        let args = args(&[
            "--server-url=http://localhost",
            "--device-ip=127.0.0.1",
            "--device-port=13610",
            "--local-port=0",
        ]);
        assert!(args.client().local.ip().is_loopback());
        let addr = "127.0.0.1:13610".parse().unwrap();
        assert_eq!(args.reach(), Reach::Only(vec![addr]));
    }

    #[test]
    fn urls() {
        for (text, websocket, port) in [
            ("https://example.com", "wss://example.com/c", 443),
            (
                "https://example.com:8443/",
                "wss://example.com:8443/c",
                8443,
            ),
            ("http://[::1]:80", "ws://[::1]:80/c", 80),
            ("http://localhost", "ws://localhost/c", 80),
        ] {
            let url: ServerUrl = text.parse().unwrap();
            assert_eq!(url.websocket("/c").to_string(), websocket);
            assert_eq!(url.port(), port);
        }
        for text in [
            "",
            "example.com",
            "wss://example.com",
            "https://user:password@example.com",
            "https://example.com/path",
            "https://example.com/?a=b",
            "https://",
        ] {
            assert_eq!(text.parse::<ServerUrl>(), Err(UrlError), "{text}");
        }
    }

    #[test]
    fn plain_http_needs_loopback_or_permission() {
        let check = |url: &str, more: &[&str]| {
            let url = format!("--server-url={url}");
            args(&[&[url.as_str()], more].concat()).check().map(drop)
        };
        for url in [
            "http://localhost:3000",
            "http://127.0.0.2",
            "http://[::1]:3000",
            "https://example.com",
        ] {
            assert_eq!(check(url, &[]), Ok(()), "{url}");
        }
        for url in [
            "http://example.com",
            "http://192.0.2.1",
            "http://localhost.example.com",
        ] {
            assert_eq!(check(url, &[]), Err(ConfigError::Insecure), "{url}");
            assert_eq!(check(url, &["--allow-insecure-server"]), Ok(()), "{url}");
        }
    }

    #[test]
    fn bad_tokens_are_refused_without_printing_them() {
        for token in ["", " ", "with space", "line\nbreak", "\u{e9}"] {
            assert_eq!(Token::new(token).map(drop), Err(ConfigError::Token));
        }
        let token = Token::new(" secret\n").unwrap();
        assert_eq!(token.header(), "Bearer secret");
        assert!(!format!("{:?} {:?}", token, token.header()).contains("secret"));
    }
}
