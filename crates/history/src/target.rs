//! Which databases may get a made-up history.
//!
//! What this tool does concerns the whole database: it applies the migrations and drops what is older
//! than the retention, of every site. So it only accepts a database on this machine in which there is
//! nothing to lose, and finds that out before it changes anything. There is no way around that.

use std::net::IpAddr;

use anyhow::{Context as _, ensure};
use nichikon_server::db;
use sqlx::{AssertSqlSafe, ConnectOptions as _, PgConnection, PgPool, postgres::PgConnectOptions};
use url::Url;

/// Tables with a row for whatever a device has told, for the device itself, or for what has happened.
const USED: [&str; 9] = [
    "devices",
    "site_latest",
    "samples_1m",
    "samples_raw",
    "energy_baselines",
    "rollup_15m",
    "rollup_1h",
    "rollup_1d",
    "site_events",
];

/// Connects to the database and brings its tables up to date, but only if it may get a history.
pub async fn open(url: &str) -> anyhow::Result<PgPool> {
    let options = options(url)?;
    let mut connection = options
        .connect()
        .await
        .context("cannot connect to the database")?;
    ensure_unused(&mut connection).await?;
    drop(connection);
    db::connect(url).await
}

/// Reads the URL and checks that it says itself which database is meant, and that this one is on this
/// machine. The errors do not repeat the URL, which can contain a password.
fn options(url: &str) -> anyhow::Result<PgConnectOptions> {
    let options: PgConnectOptions = url.parse().ok().context("invalid database URL")?;
    // The environment (`PGHOST`, `PGDATABASE`) would fill in what is missing.
    let url = Url::parse(url).ok().context("invalid database URL")?;
    let has = |names: &[&str]| {
        url.query_pairs()
            .any(|(name, value)| names.contains(&&*name) && !value.is_empty())
    };
    ensure!(
        url.host_str().is_some_and(|host| !host.is_empty()) || has(&["host", "hostaddr"]),
        "the database URL has to name the host"
    );
    ensure!(
        !url.path().trim_start_matches('/').is_empty() || has(&["dbname"]),
        "the database URL has to name the database"
    );
    ensure!(
        is_local(&options),
        "the database is not on this machine. A made-up history is for development only."
    );
    Ok(options)
}

/// Looks at where the connection really goes. An address counts instead of the name of the host then,
/// and can also come from the environment (`PGHOSTADDR`). There is no other way to ask for it.
fn is_local(options: &PgConnectOptions) -> bool {
    let host = options.get_host();
    if options.get_socket().is_some() || host.starts_with('/') {
        return true;
    }
    let effective = options.to_url_lossy();
    let mut addresses = effective
        .query_pairs()
        .filter(|(name, _)| name == "hostaddr");
    let is_loopback = |address: &str| {
        let address = address.trim_start_matches('[').trim_end_matches(']');
        address.parse().is_ok_and(|ip: IpAddr| ip.is_loopback())
    };
    addresses.all(|(_, address)| is_loopback(&address))
        && (host.eq_ignore_ascii_case("localhost") || is_loopback(host))
}

/// Fails if any site has readings, rollups, recorded events or a device, or has had one. A database without
/// the tables is fine. So is one with the tables of another version, as only the existence of rows matters.
pub(crate) async fn ensure_unused(connection: &mut PgConnection) -> anyhow::Result<()> {
    for table in USED {
        let exists: bool = sqlx::query_scalar("SELECT to_regclass($1) IS NOT NULL")
            .bind(table)
            .fetch_one(&mut *connection)
            .await?;
        if !exists {
            continue;
        }
        let query = format!("SELECT EXISTS (SELECT FROM {table})");
        let is_used: bool = sqlx::query_scalar(AssertSqlSafe(query))
            .fetch_one(&mut *connection)
            .await?;
        ensure!(
            !is_used,
            "the database is in use: there is something in {table}. A made-up history needs a database \
             in which no home has a device or readings, because old data of all homes is dropped. \
             Nothing has been changed."
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(url: &str) -> Option<String> {
        options(url).err().map(|error| format!("{error:#}"))
    }

    #[test]
    fn only_databases_on_this_machine_are_accepted() {
        for url in [
            "postgres://127.0.0.1/some",
            "postgres://someone:secret@127.0.0.1:5433/some",
            "postgresql://localhost/some",
            "postgres://LOCALHOST/some",
            "postgres://127.8.9.10/some",
            "postgres://[::1]:5433/some",
            "postgres://localhost/some?hostaddr=127.0.0.1",
            "postgres://%2Fvar%2Frun%2Fpostgresql/some",
            "postgres:///some?host=/tmp",
            "postgres:///?host=/tmp&dbname=some",
        ] {
            assert_eq!(error(url), None, "{url}");
        }
        for url in [
            "postgres://192.0.2.1/some",
            "postgres://0.0.0.0/some",
            "postgres://db.example.com/some",
            "postgres://localhost.example.com/some",
            "postgres://[2001:db8::1]/some",
            // The later one counts, or the more exact one.
            "postgres://127.0.0.1/some?host=192.0.2.1",
            "postgres://127.0.0.1/some?hostaddr=192.0.2.1",
            "postgres://192.0.2.1/some?hostaddr=127.0.0.1",
        ] {
            let error = error(url).unwrap_or_else(|| panic!("{url} is accepted"));
            assert!(error.contains("not on this machine"), "{url}: {error}");
        }
    }

    #[test]
    fn the_url_has_to_say_which_database_is_meant() {
        for (url, expected) in [
            ("postgres:///some", "name the host"),
            ("postgres:///some?host=", "name the host"),
            ("postgres://127.0.0.1", "name the database"),
            ("postgres://127.0.0.1/?dbname=", "name the database"),
            ("not a URL with a secret", "invalid database URL"),
            (
                "postgres://someone:secret@127.0.0.1:x/some",
                "invalid database URL",
            ),
        ] {
            let error = error(url).unwrap_or_else(|| panic!("{url} is accepted"));
            assert!(error.contains(expected), "{url}: {error}");
            assert!(!error.contains("secret"), "{error}");
        }
    }
}
