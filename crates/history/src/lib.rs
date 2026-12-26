//! Makes up some years of a home and puts them into a database, to develop the screens with. Never part
//! of the server.
//!
//! There are seasons and weather, a house that is used by hour and weekday, a battery that follows its
//! mode, restraint, faults, a time without the grid, times without readings, a reset of the counters and a replaced device. The
//! same seed and the same end give the same history.
//!
//! When no collector was connected or the device did not answer is only recorded in the last months, as in a
//! home that is older than this feature. The members of the home have last looked at it a week ago.
//!
//! What the database has afterwards is what the server would have left there: the rollups are
//! calculated by its own code, and what is too old is dropped by it. The last two days go all the way
//! through the server like real readings. For the rest, see [`backfill`](nichikon_server::backfill).

mod day;
mod home;
mod random;
mod raw;
mod recorded;
mod target;

pub use target::open;

use std::ops::Range;

use anyhow::{Context as _, ensure};
use jiff::{SignedDuration, Span, Timestamp, civil::Date, tz::TimeZone};
use nichikon_protocol::{HexBytes, Sample};
use nichikon_server::{
    CollectorId, Reading, Retention, SiteId,
    accounts::{list_collectors, list_sites, release_device},
    backfill,
    collector::device,
    ingest,
    minutes::{self, MinutePower},
    partitions, rollup,
};
use sqlx::PgPool;
use tokio::task::JoinSet;

use home::{Event, Home};
use recorded::Silences;

/// Shortest history. Everything that is meant to be in the last month has to fit.
pub const MIN_DAYS: i32 = 40;
/// Longest history.
pub const MAX_DAYS: i32 = 20 * 366;

/// Longest time before the end in which events are recorded.
const RECORDED_DAYS: i32 = 180;

/// When the members have last looked at what has happened, before the end. In between, there is a fault, a
/// disconnection and a device that did not answer.
const SEEN: SignedDuration = SignedDuration::from_hours(7 * 24);

/// Months that are stored at the same time.
const PARALLEL: usize = 8;

/// Readings of one report. A collector sends as many after a long time without a connection.
const REPORT: usize = 60;

/// So many readings before and after a month are needed to calculate its energy: those of half an
/// hour before, and those of a quarter of an hour after it.
const CONTEXT: usize = 40;

/// A reading, and the powers within its minute.
type Minute = (Reading, MinutePower);

/// What to make up.
#[derive(Debug, Clone)]
pub struct Options {
    /// Another number gives another history.
    pub seed: u64,
    /// Number of days before today.
    pub days: i32,
    /// Where the history ends.
    pub now: Timestamp,
    /// What is older than this is dropped, as the server would do it.
    pub retention: Retention,
    /// The device that the site has in the end. Without one it has none, and its owner has to register the
    /// next one that a collector finds.
    pub next_device: Option<HexBytes>,
}

/// Fills a site that has a collector. No site of the database may have a device or readings yet, since
/// what is too old is dropped for all of them.
pub async fn fill(pool: &PgPool, site: SiteId, options: &Options) -> anyhow::Result<()> {
    let Options { days, now, .. } = *options;
    ensure!(
        (MIN_DAYS..=MAX_DAYS).contains(&days),
        "a history has {MIN_DAYS} to {MAX_DAYS} days"
    );
    target::ensure_unused(&mut *pool.acquire().await?).await?;
    let sites = list_sites(pool).await?;
    let details = sites.iter().find(|details| details.id == site.0);
    let details = details.with_context(|| format!("there is no site {}", site.0))?;
    let zone = TimeZone::get(&details.timezone)?;
    let collectors = list_collectors(pool).await?;
    let mut collectors = collectors.iter().filter(|c| c.site_id == site.0);
    let collector = collectors.find(|c| c.revoked_at.is_none());
    let collector = CollectorId(collector.context("the site has no collector")?.id);

    let today = zone.to_datetime(now).date();
    let ago = |days: i32| today.saturating_sub(Span::new().days(days));
    let first = ago(days);
    // Partitions are months in UTC, in which the first day can begin a month earlier.
    let first_month = TimeZone::UTC.to_datetime(start_of(first, &zone)).date();
    for month in first_month.first_of_month().series(Span::new().months(1)) {
        if month > today {
            break;
        }
        partitions::create_upcoming(pool, start_of(month, &TimeZone::UTC)).await?;
    }

    // Everything from yesterday on is stored like any reading.
    let recent = ago(1);
    // One month more than what stays, so that dropping it leaves what the next months begin with.
    let kept_from = ago(options.retention.samples_1m_days as i32).first_of_month();
    let kept_from = kept_from.saturating_sub(Span::new().months(1));

    let mut numbers = 1..;
    let mut next_device = || device_id(options.seed, numbers.next().unwrap_or_default());
    bind(pool, start_of(first, &zone), site, &next_device()).await?;

    // Without the time in which there was no device. It is over a day after it has begun.
    let recorded_since = start_of(ago((replaced_ago(days) - 2).min(RECORDED_DAYS)), &zone);
    let mut silences = Silences::new(recorded_since);

    let mut home = Home::new(options.seed, zone.clone(), events(days, today, &zone));
    let mut chunks = Chunks::default();
    let mut tasks = JoinSet::new();
    let mut new = Vec::new();
    for date in first
        .series(Span::new().days(1))
        .take_while(|date| *date <= today)
    {
        if date == recent || (date.day() == 1 && date < recent) {
            chunks.begin(date);
        } else if date == first {
            chunks.begin(first);
        }
        let mut day = home.day(date, now);
        if let Some(replaced_at) = day.replaced_at {
            // The server has to know the last reading of the old device before the new one comes.
            let last = day.readings[..replaced_at].last().or(chunks.last());
            let last = last
                .context("a device cannot be replaced before it was there")?
                .clone();
            let at = day.readings[replaced_at].0.ts;
            store(pool, last.0.ts, site, collector, &[last]).await?;
            rollup::run_pending(pool).await?;
            replace(pool, at, site, &next_device()).await?;
        }
        for (reading, _) in &day.readings {
            silences.add(reading.ts);
        }
        if date >= recent {
            new.extend_from_slice(&day.readings);
        }
        chunks.add(&mut day.readings);
        while let Some(chunk) = chunks.take_complete() {
            if tasks.len() == PARALLEL {
                finish_one(&mut tasks).await?;
            }
            let pool = pool.clone();
            let keep = chunk.next > kept_from;
            tasks.spawn(async move {
                let Chunk {
                    first,
                    next,
                    readings,
                } = chunk;
                backfill::store_days(&pool, site, &readings, first, next, keep).await
            });
        }
    }
    while !tasks.is_empty() {
        finish_one(&mut tasks).await?;
    }

    store(pool, now, site, collector, &new).await?;
    rollup::run_pending(pool).await?;
    partitions::drop_expired(pool, now, options.retention).await?;
    let silences = silences.finish(now);
    let events = recorded::events(options.seed, recorded_since, now, &silences);
    let created_at = start_of(first, &zone);
    recorded::store(
        pool,
        site,
        created_at,
        recorded_since,
        now - SEEN,
        now,
        &events,
    )
    .await?;
    match &options.next_device {
        Some(device) => replace(pool, now, site, device).await?,
        None => release_device(pool, now, site).await?,
    }
    Ok(())
}

async fn finish_one(tasks: &mut JoinSet<sqlx::Result<()>>) -> anyhow::Result<()> {
    if let Some(result) = tasks.join_next().await {
        result?.context("cannot store a month")?;
    }
    Ok(())
}

fn start_of(date: Date, zone: &TimeZone) -> Timestamp {
    let midnight = date.to_zoned_datetime(zone.clone()).expect("within range");
    midnight.start_of_day().expect("within range").timestamp()
}

/// Some days whose readings are stored together.
struct Chunk {
    first: Date,
    next: Date,
    /// Also some from before and after these days.
    readings: Vec<Minute>,
}

/// Divides the readings into chunks, each of which overlaps with the ones beside it.
#[derive(Default)]
struct Chunks {
    /// When the present one begins, and its readings.
    first: Option<Date>,
    readings: Vec<Minute>,
    /// The one before, which waits for the first readings after it.
    waiting: Option<Chunk>,
}

impl Chunks {
    /// Ends the present chunk and begins another one.
    fn begin(&mut self, date: Date) {
        let context = self.readings.len().saturating_sub(CONTEXT);
        let context = self.readings[context..].to_vec();
        let readings = std::mem::replace(&mut self.readings, context);
        if let Some(first) = self.first.replace(date) {
            self.waiting = Some(Chunk {
                first,
                next: date,
                readings,
            });
        }
    }

    fn add(&mut self, readings: &mut Vec<Minute>) {
        if let Some(waiting) = &mut self.waiting {
            let after = readings.iter().take(CONTEXT);
            waiting.readings.extend(after.cloned());
        }
        self.readings.append(readings);
    }

    fn last(&self) -> Option<&Minute> {
        self.readings.last()
    }

    /// The chunk before the present one. A quarter of an hour after it is over, nothing more can be
    /// needed for it, whether or not there are readings.
    fn take_complete(&mut self) -> Option<Chunk> {
        self.waiting.take()
    }
}

/// Stores readings as if a collector sent them, and the powers of those minutes that are over.
async fn store(
    pool: &PgPool,
    now: Timestamp,
    site: SiteId,
    collector: CollectorId,
    readings: &[Minute],
) -> anyhow::Result<()> {
    for report in readings.chunks(REPORT) {
        let samples: Vec<Sample> = report
            .iter()
            .map(|(reading, _)| Sample {
                ts: reading.ts,
                raw: raw::encode(&reading.metrics),
            })
            .collect();
        let ahead = SignedDuration::ZERO;
        let stored = ingest::store(pool, now, site, collector, ahead, &samples).await;
        let stored = match stored {
            Ok(stored) => stored,
            Err(ingest::StoreError::Database(error)) => return Err(error.into()),
            Err(ingest::StoreError::Revoked) => anyhow::bail!("the collector has been revoked"),
        };
        ensure!(
            stored.refused.is_none(),
            "the server refuses a reading: {:?}",
            stored.refused
        );
        let is_over = |ts: Timestamp| ts + SignedDuration::from_mins(1) <= now;
        let finished = report.iter().filter(|(reading, _)| is_over(reading.ts));
        let finished = finished.map(|(reading, power)| (site, reading.ts, *power));
        minutes::store(pool, &finished.collect::<Vec<_>>()).await?;
    }
    Ok(())
}

async fn bind(pool: &PgPool, now: Timestamp, site: SiteId, id: &HexBytes) -> anyhow::Result<()> {
    let is_bound = device::bind(pool, now, site, id, Some("SAMPLE"), None).await?;
    ensure!(is_bound, "the site does not accept the device");
    Ok(())
}

async fn replace(pool: &PgPool, now: Timestamp, site: SiteId, id: &HexBytes) -> anyhow::Result<()> {
    let is_replaced = device::replace(pool, now, site, id).await?;
    ensure!(is_replaced, "the device belongs to another site");
    Ok(())
}

/// A made-up identification number. Its manufacturer code is the one for experiments.
fn device_id(seed: u64, number: u8) -> HexBytes {
    let mut id = vec![0xFE, 0xFF, 0xFF, 0xFF];
    id.extend(seed.to_be_bytes());
    id.extend([0, 0, 0, 0, number]);
    HexBytes::new(id).expect("17 bytes")
}

/// How many days before the end the device is replaced.
fn replaced_ago(days: i32) -> i32 {
    days * 3 / 5
}

/// What happens at a certain distance from the end, so that it can always be found: the device is
/// replaced and later the counters are reset, and in the last weeks there is one of everything.
fn events(days: i32, today: Date, zone: &TimeZone) -> Vec<(Range<i64>, Event)> {
    let at = |days_ago: i32, hour: i64, minute: i64, length: i64, event| {
        let date = today.saturating_sub(Span::new().days(days_ago));
        let start = start_of(date, zone).as_second() / 60 + hour * 60 + minute;
        (start..start + length, event)
    };
    vec![
        at(replaced_ago(days), 11, 20, 27 * 60, Event::Replacement),
        at(days * 3 / 10, 10, 17, 1, Event::Reset),
        at(21, 13, 5, 26 * 60, Event::Gap),
        at(16, 1, 30, 150, Event::ManualCharging),
        at(12, 18, 20, 95, Event::Islanded),
        at(9, 8, 40, 190, Event::Gap),
        at(5, 15, 12, 47, Event::Fault(101)),
        at(3, 11, 0, 95, Event::Restraint),
        at(1, 14, 3, 12, Event::Gap),
    ]
}
