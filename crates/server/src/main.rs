//! Command line of the server.

use std::{
    ffi::OsString,
    io::{BufRead as _, IsTerminal as _},
    net::SocketAddr,
    sync::Arc,
    time::Duration,
};

use anyhow::{Context as _, ensure};
use clap::{Args, Parser, Subcommand};
use jiff::Timestamp;
use nichikon_protocol::LIVE_INTERVAL;
use nichikon_server::{
    CollectorId, Network, Retention, Server, ServerConfig, SiteId, WeatherService, accounts,
    accounts::{list_collectors, list_sites, list_users},
    db, health, openapi,
    push::{PushServices, VapidKey},
    resets,
};
use tokio::signal::unix::{SignalKind, signal};
use tracing_subscriber::EnvFilter;

/// The key for notifications. It has no option, because everybody on the computer can see those of a running
/// program, and a wrong one would be shown in the error.
const PUSH_KEY: &str = "VAPID_PRIVATE_KEY";

/// Receives, stores and shows the data of home battery systems.
///
/// Without a command, the server is started. RUST_LOG sets what is logged, for example
/// "nichikon_server=debug". VAPID_PRIVATE_KEY is the key for notifications, made by "vapid-key"; without it,
/// there are none.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// URL of the PostgreSQL database.
    // The value is hidden because it can contain a password.
    #[arg(long, env = "DATABASE_URL", hide_env_values = true, global = true)]
    database_url: Option<String>,

    #[command(flatten)]
    serve: ServeArgs,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Args)]
struct ServeArgs {
    /// Address and port to listen on.
    #[arg(long, env = "LISTEN_ADDR", default_value = "127.0.0.1:8080")]
    listen: SocketAddr,

    /// Reverse proxy in front of the server, as a network such as 192.0.2.0/24 or an address. May be given
    /// several times or separated by commas.
    ///
    /// Only the "X-Forwarded-For" of these is believed. It tells the address of a client, for the limit of
    /// failed logins for each address.
    #[arg(
        long = "trusted-proxy",
        env = "TRUSTED_PROXY",
        value_name = "NETWORK",
        value_parser = parse_networks,
    )]
    trusted_proxies: Vec<Networks>,

    /// Seconds between two readings of a device, for all homes: from 1 to 30, or 60. With 60, there is
    /// only the reading of each full minute, and no average, minimum and maximum within the minute.
    #[arg(
        long,
        env = "READING_INTERVAL_SECS",
        default_value_t = LIVE_INTERVAL.as_secs(),
        value_parser = parse_reading_interval,
    )]
    reading_interval_secs: u64,

    /// Days to keep one-minute readings.
    #[arg(long, env = "RETENTION_1M_DAYS", default_value_t = Retention::default().samples_1m_days)]
    retention_1m_days: u32,

    /// Days to keep raw values.
    #[arg(long, env = "RETENTION_RAW_DAYS", default_value_t = Retention::default().samples_raw_days)]
    retention_raw_days: u32,

    /// Days to keep 15-minute rollups.
    #[arg(long, env = "RETENTION_15M_DAYS", default_value_t = Retention::default().rollup_15m_days)]
    retention_15m_days: u32,

    /// Let browsers send the session cookie over plain HTTP. For development only.
    #[arg(long, env = "INSECURE_COOKIES", value_parser = parse_switch)]
    insecure_cookies: bool,

    /// Have browsers remove the service worker, which lets the pages start without a connection. For the
    /// case that something is wrong with it: users do not have to do anything.
    #[arg(long, env = "NO_SERVICE_WORKER", value_parser = parse_switch)]
    no_service_worker: bool,

    /// Ask Open-Meteo (https://open-meteo.com/) for the weather at homes whose owner has entered the postal code.
    /// It gets their place with an accuracy of about 5 km, and nothing else. Free only without commercial use.
    ///
    /// Without this, the weather of every home is guessed from what its solar panels generate.
    #[arg(long, env = "WEATHER", value_parser = parse_switch)]
    weather: bool,
}

#[derive(Subcommand)]
enum Command {
    /// Manage users, sites and collectors.
    #[command(subcommand)]
    Admin(AdminCommand),
    /// Print the description of the API for browsers. Needs no database.
    Openapi,
    /// Find out whether the server that runs with the same settings works, and its database too. Fails if
    /// not. For the health check of a container.
    Healthcheck,
    /// Make a key for notifications and print it, for VAPID_PRIVATE_KEY. Needs no database.
    ///
    /// Keep it: with another one, nobody gets notifications until they have opened the pages again.
    VapidKey,
}

#[derive(Subcommand)]
enum AdminCommand {
    /// Create a user. Asks for the password, or reads it from standard input if that is no terminal.
    ///
    /// A password needs at least 8 characters, and at least 3 of these: upper case letters, lower case
    /// letters, digits, symbols.
    CreateUser {
        /// Kept as it is typed. Upper and lower case are different.
        username: String,
        /// Let the user invite others to this server, and issue links for a new password to all users.
        #[arg(long)]
        admin: bool,
    },
    /// Print a link with which a user can set a new password. It works once and for 24 hours, and
    /// replaces the former one.
    ///
    /// Only the path is printed, because the server does not know its public address. Put that in front,
    /// without a slash at its end: https://battery.example/password-reset#...
    ResetPassword { username: String },
    /// Create a site.
    CreateSite {
        name: String,
        /// User name of the owner.
        #[arg(long)]
        owner: String,
        /// Time zone that decides where a day starts.
        #[arg(long, default_value = "Asia/Tokyo")]
        timezone: String,
    },
    /// Create a collector for a site and print its token, which cannot be shown again.
    CreateCollector {
        /// Number of the site.
        #[arg(long)]
        site: i64,
        #[arg(long, default_value = "collector")]
        name: String,
    },
    /// Make the token of a collector useless and close its connection.
    RevokeCollector {
        /// Number of the collector.
        collector: i64,
    },
    /// Take the device away from a site after it has been replaced or has moved.
    ///
    /// Another site can then have it, and the owner of this one is asked which device to register instead.
    /// If a device was refused because it belongs to another site, "list" shows which site that is.
    ReleaseDevice {
        /// Number of the site.
        #[arg(long)]
        site: i64,
    },
    /// Show all users, sites and collectors.
    List,
}

/// Those of one option or variable.
#[derive(Debug, Clone)]
struct Networks(Vec<Network>);

/// Empty ones are skipped, see [`parse_switch`].
fn parse_networks(value: &str) -> Result<Networks, &'static str> {
    let networks = value.split(',').map(str::trim);
    let networks = networks.filter(|text| !text.is_empty()).map(str::parse);
    networks.collect::<Result<_, _>>().map(Networks)
}

/// In between, the only other reading of a minute would come late in it, or not at all.
fn parse_reading_interval(value: &str) -> Result<u64, &'static str> {
    match value.parse() {
        Ok(seconds @ (1..=30 | 60)) => Ok(seconds),
        _ => Err("expected whole seconds from 1 to 30, or 60"),
    }
}

/// Reads a variable that switches something on. An empty one counts as not set, because compose
/// files pass those that are missing in this way.
fn parse_switch(value: &str) -> Result<bool, &'static str> {
    match value.to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "" | "0" | "false" | "no" | "off" => Ok(false),
        _ => Err("expected true or false"),
    }
}

/// An empty one counts as not set, see [`parse_switch`].
fn parse_push_key(value: Option<OsString>) -> anyhow::Result<Option<Arc<VapidKey>>> {
    let value = value.unwrap_or_default();
    // Something that is no text is wrong too, and cannot be read as a key.
    let value = value.to_string_lossy();
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let key = VapidKey::parse(value).with_context(|| {
        format!(
            "{PUSH_KEY} is wrong. Make one with \"nichikon-server vapid-key\", or leave it empty to have no \
             notifications"
        )
    });
    key.map(|key| Some(Arc::new(key)))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // PostgreSQL sends a notice whenever the migrations find that their table exists.
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,sqlx::postgres::notice=warn"))
        // At the trace level it logs whole messages, with what identifies the device.
        .add_directive("tungstenite=info".parse()?);
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(std::io::stderr().is_terminal())
        .with_writer(std::io::stderr)
        .init();

    let cli = Cli::parse();
    let database_url = cli
        .database_url
        .context("set DATABASE_URL or --database-url");
    match cli.command {
        None => {
            let mut config = config(database_url?, cli.serve);
            config.push_key = parse_push_key(std::env::var_os(PUSH_KEY))?;
            config.push_services = PushServices::public();
            serve(config).await
        }
        Some(Command::Admin(command)) => admin(&database_url?, command).await,
        Some(Command::Healthcheck) => {
            health::check(cli.serve.listen, cli.serve.insecure_cookies).await
        }
        Some(Command::Openapi) => {
            print!("{}", openapi()?);
            Ok(())
        }
        Some(Command::VapidKey) => {
            println!("{}", VapidKey::generate()?);
            Ok(())
        }
    }
}

fn config(database_url: String, args: ServeArgs) -> ServerConfig {
    let mut config = ServerConfig::new(args.listen, database_url);
    config.retention = Retention {
        samples_1m_days: args.retention_1m_days,
        samples_raw_days: args.retention_raw_days,
        rollup_15m_days: args.retention_15m_days,
    };
    config.trusted_proxies = args.trusted_proxies.into_iter().flat_map(|n| n.0).collect();
    config.live.interval = Duration::from_secs(args.reading_interval_secs);
    config.insecure_cookies = args.insecure_cookies;
    config.no_service_worker = args.no_service_worker;
    if args.weather {
        config.weather_service = WeatherService::open_meteo();
    }
    config
}

async fn serve(config: ServerConfig) -> anyhow::Result<()> {
    // Installed first, so that a signal during a long migration is not lost.
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    let server = Server::bind(config).await?;
    server
        .run(async move {
            tokio::select! {
                _ = interrupt.recv() => {}
                _ = terminate.recv() => {}
            }
        })
        .await
}

async fn admin(database_url: &str, command: AdminCommand) -> anyhow::Result<()> {
    let pool = db::connect(database_url).await?;
    match command {
        AdminCommand::CreateUser { username, admin } => {
            let password = read_password()?;
            let user = accounts::create_user(&pool, &username, &password, admin).await?;
            println!("user {}", user.0);
        }
        AdminCommand::ResetPassword { username } => {
            let user = accounts::find_user(&pool, &username).await?;
            let (token, expires_at) =
                resets::issue(&mut *pool.acquire().await?, user, None, Timestamp::now()).await?;
            // Only the link goes to standard output, so that it can be piped to another program.
            eprintln!(
                "Pass this link on, with the address of the server directly in front, such as \
                 https://battery.example (no slash at its end). It works once, until {expires_at:.0}:"
            );
            println!("{}#{}", resets::PAGE, token.expose());
        }
        AdminCommand::CreateSite {
            name,
            owner,
            timezone,
        } => {
            let site = accounts::create_site(&pool, &owner, &name, &timezone).await?;
            println!("site {}", site.0);
        }
        AdminCommand::CreateCollector { site, name } => {
            let (collector, token) = accounts::create_collector(&pool, SiteId(site), &name).await?;
            // Only the token goes to standard output, so that it can be piped into a file.
            eprintln!("collector {}, with this token:", collector.0);
            println!("{}", token.expose());
        }
        AdminCommand::RevokeCollector { collector } => {
            accounts::revoke_collector(&pool, CollectorId(collector)).await?;
            println!("collector {collector} revoked");
        }
        AdminCommand::ReleaseDevice { site } => {
            accounts::release_device(&pool, Timestamp::now(), SiteId(site)).await?;
            println!("site {site} has no device any more");
        }
        AdminCommand::List => {
            for user in list_users(&pool).await? {
                let admin = if user.is_admin { ", admin" } else { "" };
                let inviter = user.invited_by.map(|name| format!(", invited by {name}"));
                let inviter = inviter.unwrap_or_default();
                println!("user {}: {}{admin}{inviter}", user.id, user.username);
            }
            for site in list_sites(&pool).await? {
                let refused = match (site.refused_device_site, site.has_device) {
                    (Some(owner), _) => format!(", refused a device that belongs to site {owner}"),
                    (None, true) if site.device_refused => {
                        ", refused a different device".to_owned()
                    }
                    _ => String::new(),
                };
                println!(
                    "site {}: {:?}, {}, owners {:?}, viewers {:?}, {}{refused}",
                    site.id,
                    site.name,
                    site.timezone,
                    site.owners,
                    site.viewers,
                    if site.has_device {
                        "device known"
                    } else {
                        "no device yet"
                    }
                );
            }
            for collector in list_collectors(&pool).await? {
                let time = |ts: Option<Timestamp>| {
                    ts.map_or_else(|| "never".to_owned(), |ts| format!("{ts:.0}"))
                };
                println!(
                    "collector {}: {:?}, site {}, version {}, device {}, last seen {}, revoked {}",
                    collector.id,
                    collector.name,
                    collector.site_id,
                    collector.version.as_deref().unwrap_or("unknown"),
                    collector.device_state.as_deref().unwrap_or("unknown"),
                    time(collector.last_seen_at),
                    time(collector.revoked_at),
                );
            }
        }
    }
    pool.close().await;
    Ok(())
}

fn read_password() -> anyhow::Result<String> {
    if std::io::stdin().is_terminal() {
        let password = rpassword::prompt_password("Password: ")?;
        let repeated = rpassword::prompt_password("Again: ")?;
        ensure!(password == repeated, "the passwords differ");
        return Ok(password);
    }
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(line.trim_end_matches(['\r', '\n']).to_owned())
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory as _;

    use super::*;

    #[test]
    fn a_switch_is_off_if_it_is_empty() {
        for on in ["1", "true", "TRUE", "yes", "on"] {
            assert_eq!(parse_switch(on), Ok(true), "{on}");
        }
        for off in ["", "0", "false", "no", "off"] {
            assert_eq!(parse_switch(off), Ok(false), "{off}");
        }
        assert!(parse_switch("maybe").is_err());
    }

    #[test]
    fn the_device_is_read_every_second_unless_told_otherwise() {
        let interval = |arguments: &[&str]| {
            let program = ["nichikon-server"].iter().chain(arguments);
            let cli = Cli::try_parse_from(program).ok()?;
            Some(config(String::new(), cli.serve).live.interval.as_secs())
        };
        assert_eq!(interval(&[]), Some(1));
        for (text, expected) in [
            ("1", Some(1)),
            ("5", Some(5)),
            ("30", Some(30)),
            ("60", Some(60)),
            ("0", None),
            ("31", None),
            ("59", None),
            ("61", None),
            ("0.5", None),
        ] {
            assert_eq!(
                interval(&["--reading-interval-secs", text]),
                expected,
                "{text}"
            );
        }
    }

    /// A line in .env would have no effect otherwise, and without one, another default would count.
    #[test]
    fn every_setting_gets_into_the_container_with_its_default() {
        // The address is in the image, and the other one is not for production.
        const NOT_PASSED_ON: [&str; 2] = ["LISTEN_ADDR", "INSECURE_COOKIES"];
        let compose = include_str!("../../../deploy/compose.yaml");
        let command = Cli::command();
        let mut compared = 0;
        for setting in command.get_arguments() {
            let Some(name) = setting.get_env().and_then(|name| name.to_str()) else {
                continue;
            };
            if NOT_PASSED_ON.contains(&name) {
                continue;
            }
            let start = format!("      {name}: ");
            let value = compose.lines().find_map(|line| line.strip_prefix(&start));
            let value = value.unwrap_or_else(|| panic!("{name} is not in compose.yaml"));
            if let [default] = setting.get_default_values() {
                let default = default.to_str().unwrap();
                assert_eq!(value, format!("${{{name}:-{default}}}"));
                compared += 1;
            }
        }
        assert_eq!(compared, 4);
    }

    #[test]
    fn trusted_proxies_are_named_one_by_one_or_together() {
        let proxies = |arguments: &[&str]| {
            let program = ["nichikon-server"].iter().chain(arguments);
            let cli = Cli::try_parse_from(program).ok()?;
            Some(config(String::new(), cli.serve).trusted_proxies)
        };
        let expected = ["192.0.2.0/24", "2001:db8::7"].map(|text| text.parse().unwrap());
        let expected = Some(expected.to_vec());
        let one_by_one = [
            "--trusted-proxy=192.0.2.0/24",
            "--trusted-proxy=2001:db8::7",
        ];
        assert_eq!(proxies(&one_by_one), expected);
        assert_eq!(
            proxies(&["--trusted-proxy", "192.0.2.0/24, 2001:db8::7"]),
            expected
        );
        for none in [&[][..], &["--trusted-proxy="]] {
            assert_eq!(proxies(none), Some(Vec::new()), "{none:?}");
        }
        assert_eq!(proxies(&["--trusted-proxy=192.0.2.0/24,proxy"]), None);
    }

    #[test]
    fn a_key_for_notifications_is_optional_but_not_wrong() {
        for none in [None, Some(""), Some(" \n")] {
            assert!(parse_push_key(none.map(OsString::from)).unwrap().is_none());
        }
        let text = VapidKey::generate().unwrap();
        let expected = VapidKey::parse(&text).unwrap().public();
        for text in [text.clone(), format!("{text}\n")] {
            let key = parse_push_key(Some(text.into())).unwrap().unwrap();
            assert_eq!(key.public(), expected);
        }
        for wrong in ["secret", &text[1..], &format!("\"{text}\"")] {
            let error = parse_push_key(Some(wrong.into())).unwrap_err();
            let error = format!("{error:#} {error:?}");
            assert!(error.contains("VAPID_PRIVATE_KEY is wrong"), "{error}");
            assert!(!error.contains(wrong), "{error}");
        }
    }

    #[test]
    fn what_is_out_of_the_ordinary_needs_its_flag() {
        let flags = |arguments: &[&str]| {
            let program = ["nichikon-server"].iter().chain(arguments);
            let cli = Cli::try_parse_from(program).unwrap();
            let config = config(String::new(), cli.serve);
            let weather = config.weather_service.is_on();
            (config.insecure_cookies, config.no_service_worker, weather)
        };
        assert_eq!(flags(&[]), (false, false, false));
        assert_eq!(flags(&["--insecure-cookies"]), (true, false, false));
        assert_eq!(flags(&["--no-service-worker"]), (false, true, false));
        assert_eq!(flags(&["--weather"]), (false, false, true));
    }
}
