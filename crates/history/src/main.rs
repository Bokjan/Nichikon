//! Command line of the made-up history.

use clap::Parser;
use jiff::Timestamp;
use nichikon_history::{Options, fill, open};
use nichikon_protocol::HexBytes;
use nichikon_server::{Retention, SiteId};

/// Fills a new site of a development database with some years of made-up history.
///
/// Only works with a database on this machine in which no site has a device or readings, because what is
/// too old is dropped for all sites.
#[derive(Parser)]
struct Cli {
    /// URL of the PostgreSQL database, with its host and its name. It is not taken from the
    /// environment, so that it is never the one of a server by accident.
    #[arg(long)]
    database_url: String,

    /// Number of the site. It needs a collector.
    #[arg(long)]
    site: i64,

    /// Days before today.
    #[arg(long, default_value_t = 5 * 365)]
    days: i32,

    /// Another number gives another history.
    #[arg(long, default_value_t = 1)]
    seed: u64,

    /// Identification number of the device that the site has in the end, in hexadecimal digits. Without it
    /// the site has none, and its owner has to register the next one that a collector finds.
    #[arg(long)]
    device: Option<HexBytes>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let pool = open(&cli.database_url).await?;
    let options = Options {
        seed: cli.seed,
        days: cli.days,
        now: Timestamp::now(),
        retention: Retention::default(),
        next_device: cli.device,
    };
    fill(&pool, SiteId(cli.site), &options).await?;
    pool.close().await;
    Ok(())
}
