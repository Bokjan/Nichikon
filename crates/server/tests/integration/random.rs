//! Compares the rollups with a simple calculation from all readings that were ever stored.
//!
//! Several sites in different time zones get random readings, with counters that are missing, wrong
//! or reset, and with devices that are replaced. The readings arrive late, repeatedly and in any
//! order, and the powers within their minutes later, twice or never, while rollups are calculated and
//! months are dropped. In the end, every bucket of every tier has to be what [`expected`] says. That
//! function shares no code with the server and follows the description of the tables in the
//! migrations: it has all readings at once, so it needs no marks, no batches and no baselines.

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashMap},
    ops::RangeInclusive,
    sync::{Arc, Mutex},
    time::Duration,
};

use futures_util::future::join_all;
use jiff::{SignedDuration, Timestamp, tz::TimeZone};
use nichikon_protocol::{
    HexBytes, RawValues, Sample,
    properties::{
        BATTERY, BATTERY_CHARGED_AC, BATTERY_DISCHARGE_CAPACITY, BATTERY_DISCHARGEABLE,
        BATTERY_DISCHARGED_AC, BATTERY_HEALTH, BATTERY_MODE, BATTERY_POWER, BATTERY_SOC,
        FAULT_CODE, FAULT_STATUS, PCS, PCS_ENERGY_IN, PCS_ENERGY_OUT, PCS_GRID_CONNECTION,
        PCS_GRID_ENERGY, PCS_POWER_FLOW, SOLAR, SOLAR_GENERATED, SOLAR_POWER, SOLAR_RESTRAINT,
    },
};
use nichikon_server::{
    Retention, ingest,
    minutes::{self as powers_of_minutes, MinutePower, PowerRange},
    partitions, rollup,
};
use sqlx::{AssertSqlSafe, Column as _, Decode, PgPool, Postgres, Row as _, Type, postgres::PgRow};
use tokio_util::sync::CancellationToken;

use crate::common::{Storage, at, minutes, with_database};

/// As short as allowed, so that months are dropped soon after the last late reading.
const RETENTION: Retention = Retention {
    samples_1m_days: 8,
    samples_raw_days: 8,
    rollup_15m_days: 10_000,
};
const MAX_LATE_DAYS: u64 = 6;

#[tokio::test]
async fn rollups_agree_with_a_simple_calculation() {
    run(1..=2, 250, false).await;
}

/// Months are dropped and rollups calculated at the same time as readings are stored.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rollups_agree_with_a_simple_calculation_when_everything_runs_at_once() {
    run(3..=4, 250, true).await;
}

/// Longer histories, in which more months are dropped. Takes less than a minute. To run it, with
/// NICHIKON_TEST_DATABASE_URL set as for all these tests:
///
/// `cargo test --release -p nichikon-server --test integration random -- --ignored`
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "takes most of a minute"]
async fn rollups_agree_with_a_simple_calculation_for_longer() {
    tokio::join!(run(5..=8, 1_000, false), run(9..=12, 1_000, true));
}

async fn run(seeds: RangeInclusive<u64>, rounds: usize, at_once: bool) {
    for seed in seeds {
        with_database(async |pool| Simulation::new(pool, seed).await.run(rounds, at_once).await)
            .await;
    }
}

/// SplitMix64. The same seed gives the same history on every machine and in every version.
pub struct Random(pub u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }

    /// The state of a counter. Low ones are the ones for which wrong values are plausible.
    fn counter(&mut self) -> u32 {
        let limit = [10, 5_000, 20_000, 900_000][self.below(4) as usize];
        self.below(limit) as u32
    }

    fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            items.swap(i, self.below(i as u64 + 1) as usize);
        }
    }
}

/// Order of the counters everywhere in this file.
const COUNTERS: [&str; 7] = [
    "pv",
    "bought",
    "sold",
    "charged",
    "discharged",
    "pcs_in",
    "pcs_out",
];
const POWERS: [&str; 4] = ["battery", "pv", "grid", "house"];

#[derive(Debug, Clone)]
struct Reading {
    soc: Option<i16>,
    powers: [Option<i32>; 4],
    counters: [Option<u32>; 7],
    /// Any code of the standard, including the one for "unknown".
    restraint: Option<u8>,
    capacity: Option<i32>,
    /// What the battery, the solar panels and the PCS say about faults.
    faults: [Option<bool>; 3],
    fault_codes: [Option<u16>; 3],
    dischargeable: Option<u32>,
    mode: Option<u8>,
    /// Also impossible ones.
    health: Option<u8>,
    /// Any code of the standard, including the one for "unknown".
    grid_connection: Option<u8>,
    within: Within,
}

/// The powers within the minute of a reading, if they have been stored.
#[derive(Debug, Clone, Default)]
struct Within {
    readings: i32,
    /// Average, minimum and maximum.
    powers: [Option<[i32; 3]>; 4],
}

impl Within {
    fn random(random: &mut Random) -> Self {
        Self {
            readings: 30 + random.below(3) as i32 * 10,
            powers: [(); 4].map(|()| {
                (!random.chance(15)).then(|| {
                    let min = random.below(6_000) as i32 - 3_000;
                    let avg = min + random.below(2_000) as i32;
                    [avg, min, avg + random.below(4_000) as i32]
                })
            }),
        }
    }

    fn power(&self) -> MinutePower {
        let range =
            |power: Option<[i32; 3]>| power.map(|[avg, min, max]| PowerRange { avg, min, max });
        let [battery, pv, grid, house] = self.powers.map(range);
        MinutePower {
            readings: self.readings,
            battery,
            pv,
            grid,
            house,
        }
    }
}

impl Reading {
    fn random(random: &mut Random, totals: [u32; 7]) -> Self {
        Self {
            soc: (!random.chance(5)).then(|| random.below(101) as i16),
            powers: [(); 4].map(|()| (!random.chance(8)).then(|| random.below(6_000) as i32)),
            counters: totals.map(|total| match random.below(100) {
                0..10 => None,
                10..12 => Some(random.counter()),
                _ => Some(total),
            }),
            restraint: (!random.chance(20)).then(|| 0x41 + random.below(5) as u8),
            capacity: (!random.chance(20)).then(|| 12_000 + random.below(1_000) as i32),
            faults: [(); 3].map(|()| (!random.chance(5)).then(|| random.chance(15))),
            fault_codes: [(); 3].map(|()| {
                (!random.chance(20))
                    .then(|| [0, 0, 0, random.below(0x1_0000)][random.below(4) as usize] as u16)
            }),
            dischargeable: (!random.chance(10)).then(|| random.below(3) as u32 * 500),
            mode: (!random.chance(30)).then(|| random.below(5) as u8),
            health: (!random.chance(30)).then(|| 90 + random.below(13) as u8),
            grid_connection: (!random.chance(20)).then(|| random.below(4) as u8),
            within: Within::default(),
        }
    }

    fn raw(&self) -> RawValues {
        let bytes = |value: &[u8]| HexBytes::new(value).unwrap();
        let [battery, pv, grid, house] = self.powers;
        let [
            generated,
            bought,
            sold,
            charged,
            discharged,
            pcs_in,
            pcs_out,
        ] = self.counters;
        let flow = [
            grid.unwrap_or(i32::MAX),
            house.unwrap_or(i32::MIN),
            0,
            i32::MAX,
        ];
        let mut energy = [u32::MAX; 8];
        energy[0] = bought.unwrap_or(u32::MAX);
        energy[1] = sold.unwrap_or(u32::MAX);
        let counter = |value: Option<u32>| value.map(|wh| bytes(&wh.to_be_bytes()));
        let values = [
            (BATTERY, BATTERY_SOC, self.soc.map(|v| bytes(&[v as u8]))),
            (
                BATTERY,
                BATTERY_POWER,
                battery.map(|w| bytes(&w.to_be_bytes())),
            ),
            (BATTERY, BATTERY_CHARGED_AC, counter(charged)),
            (BATTERY, BATTERY_DISCHARGED_AC, counter(discharged)),
            (
                SOLAR,
                SOLAR_POWER,
                pv.map(|w| bytes(&(w as u16).to_be_bytes())),
            ),
            (SOLAR, SOLAR_GENERATED, counter(generated)),
            (SOLAR, SOLAR_RESTRAINT, self.restraint.map(|v| bytes(&[v]))),
            (
                BATTERY,
                BATTERY_DISCHARGE_CAPACITY,
                self.capacity.map(|wh| bytes(&wh.to_be_bytes())),
            ),
            (
                BATTERY,
                BATTERY_DISCHARGEABLE,
                self.dischargeable.map(|wh| bytes(&wh.to_be_bytes())),
            ),
            (BATTERY, BATTERY_MODE, self.mode.map(|code| bytes(&[code]))),
            (BATTERY, BATTERY_HEALTH, self.health.map(|v| bytes(&[v]))),
            (
                PCS,
                PCS_GRID_CONNECTION,
                self.grid_connection.map(|code| bytes(&[code])),
            ),
            (PCS, PCS_ENERGY_IN, counter(pcs_in)),
            (PCS, PCS_ENERGY_OUT, counter(pcs_out)),
            (
                PCS,
                PCS_POWER_FLOW,
                Some(bytes(flow.map(i32::to_be_bytes).as_flattened())),
            ),
            (
                PCS,
                PCS_GRID_ENERGY,
                Some(bytes(energy.map(u32::to_be_bytes).as_flattened())),
            ),
        ];
        let faults = [BATTERY, SOLAR, PCS].into_iter().enumerate();
        let faults = faults.flat_map(|(part, class)| {
            let status = self.faults[part].map(|fault| bytes(&[if fault { 0x41 } else { 0x42 }]));
            let code = self.fault_codes[part].map(|code| bytes(&code.to_be_bytes()));
            [(class, FAULT_STATUS, status), (class, FAULT_CODE, code)]
        });
        let mut raw = RawValues::new();
        for (class, epc, value) in values.into_iter().chain(faults) {
            if let Some(value) = value {
                raw.entry(class.instance(1)).or_default().insert(epc, value);
            }
        }
        raw
    }
}

/// The site got another device. See `DeviceChange` in the server.
struct Change {
    last_reading: Timestamp,
    bound: Timestamp,
}

struct Site {
    storage: Storage,
    zone: TimeZone,
    /// What the server has been given and must have stored.
    stored: BTreeMap<Timestamp, Reading>,
    /// What the collector has not delivered yet, and when it will.
    waiting: Vec<(Timestamp, Timestamp, Reading)>,
    /// Powers within minutes that the server has not stored yet, and when it will.
    within: Vec<(Timestamp, Timestamp, Within)>,
    /// The true state of the counters.
    totals: [u32; 7],
    /// A counter that the device does not give for some time.
    silent: Option<usize>,
    /// Number of the device that is there. As long as the server has not been told to accept it,
    /// nothing is delivered.
    device: u8,
    accepted_from: Option<Timestamp>,
    /// Number of the device that gave the newest reading.
    last_read: Option<u8>,
    changes: Vec<Change>,
}

struct Simulation {
    pool: PgPool,
    seed: u64,
    random: Random,
    sites: Vec<Site>,
    now: Timestamp,
}

impl Simulation {
    async fn new(pool: PgPool, seed: u64) -> Self {
        let mut random = Random(seed);
        // Some days before the clocks change in three of the zones.
        let now = at("2026-03-24T00:00:00Z");
        let mut sites = Vec::new();
        for zone in [
            "Asia/Tokyo",
            "Europe/Berlin",
            "Asia/Kathmandu",
            "Australia/Lord_Howe",
        ] {
            let storage = Storage::new(pool.clone(), zone).await;
            // No device may belong to two sites.
            let device = sites.len() as u8 * 60;
            assert!(storage.bind(now, device).await);
            sites.push(Site {
                storage,
                zone: TimeZone::get(zone).unwrap(),
                stored: BTreeMap::new(),
                waiting: Vec::new(),
                within: Vec::new(),
                totals: [(); 7].map(|()| random.counter()),
                silent: None,
                device,
                accepted_from: None,
                last_read: None,
                changes: Vec::new(),
            });
        }
        Self {
            pool,
            seed,
            random,
            sites,
            now,
        }
    }

    async fn run(mut self, rounds: usize, at_once: bool) {
        let clock = Arc::new(Mutex::new(self.now));
        let stop = CancellationToken::new();
        let jobs =
            at_once.then(|| tokio::spawn(run_jobs(self.pool.clone(), clock.clone(), stop.clone())));
        for _ in 0..rounds {
            self.read_devices();
            *clock.lock().unwrap() = self.now;
            self.accept_devices().await;
            self.deliver().await;
            if !at_once {
                if self.random.chance(30) {
                    rollup::run_pending(&self.pool).await.unwrap();
                }
                if self.random.chance(20) {
                    maintain(&self.pool, self.now).await;
                }
            }
        }
        stop.cancel();
        if let Some(jobs) = jobs {
            jobs.await.unwrap();
        }
        rollup::run_pending(&self.pool).await.unwrap();
        let left = rollup::run_pending(&self.pool).await.unwrap();
        assert_eq!(left, 0, "seed {}", self.seed);
        for site in &self.sites {
            site.check(self.seed).await;
        }
    }

    /// Lets some time pass, in which each device is read a few times.
    fn read_devices(&mut self) {
        let random = &mut self.random;
        let pause = match random.below(200) {
            0..160 => 1,
            160..184 => 1 + random.below(30),
            184..197 => 1 + random.below(15 * 60),
            197..199 => random.below(6 * 24 * 60),
            _ => random.below(50 * 24 * 60),
        };
        self.now += minutes(pause as i64);
        for site in &mut self.sites {
            if site.accepted_from.is_none() && random.chance(2) {
                // One in three is only bound again.
                if !random.chance(33) {
                    let first = site.device / 60 * 60;
                    site.device = first + (site.device - first + 1) % 60;
                    site.totals = [(); 7].map(|()| random.counter());
                }
                let delay = random.below(3) * random.below(300);
                site.accepted_from = Some(self.now + minutes(delay as i64));
            }
            if random.chance(10) {
                site.silent = (site.silent.is_none()).then(|| random.below(7) as usize);
            }
            for minute in 0..=random.below(8) as i64 {
                for total in &mut site.totals {
                    *total += random.below(60) as u32;
                }
                if random.chance(1) {
                    site.totals[random.below(7) as usize] = random.below(300) as u32;
                }
                if random.chance(5) {
                    continue; // The device did not answer.
                }
                let ts = self.now + minutes(minute);
                let late = if random.chance(30) {
                    random.below(MAX_LATE_DAYS * 24 * 60)
                } else {
                    0
                };
                let mut reading = Reading::random(random, site.totals);
                if let Some(counter) = site.silent {
                    reading.counters[counter] = None;
                }
                site.waiting.push((ts + minutes(late as i64), ts, reading));
            }
        }
        self.now += minutes(8);
    }

    async fn accept_devices(&mut self) {
        for site in &mut self.sites {
            if site.accepted_from.is_none_or(|from| from > self.now) {
                continue;
            }
            site.accepted_from = None;
            site.storage.rebind(self.now, site.device).await;
            let Some((newest, _)) = site.stored.last_key_value() else {
                continue;
            };
            // A device that never gave a reading leaves no trace.
            site.changes.retain(|change| change.last_reading < *newest);
            if site.last_read != Some(site.device) {
                site.changes.push(Change {
                    last_reading: *newest,
                    bound: self.now,
                });
            }
        }
    }

    /// Stores what is due, for all sites at the same time, in small reports without any order.
    async fn deliver(&mut self) {
        let (now, random) = (self.now, &mut self.random);
        let mut deliveries = Vec::new();
        for site in &mut self.sites {
            if site.accepted_from.is_some() {
                continue;
            }
            let (due, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut site.waiting)
                .into_iter()
                .partition(|(due, ..)| *due <= now);
            site.waiting = waiting;
            // Not for readings that are too old, which may have been dropped.
            let is_recent = |ts: Timestamp| now.duration_since(ts) <= minutes(7 * 24 * 60);
            let mut within = Vec::new();
            for (due, ts, powers) in std::mem::take(&mut site.within) {
                if due > now {
                    site.within.push((due, ts, powers));
                } else if is_recent(ts) {
                    // The more complete ones stay.
                    let known = &mut site.stored.get_mut(&ts).unwrap().within;
                    if powers.readings > known.readings {
                        known.clone_from(&powers);
                    }
                    within.push((site.storage.site, ts, powers.power()));
                }
            }
            // These find no reading to which they belong, now or later.
            let early = site.waiting.iter().take(2);
            within.extend(
                early.map(|(_, ts, _)| (site.storage.site, *ts, Within::random(random).power())),
            );
            let mut late = Vec::new();
            // The server refuses what is older than 7 days.
            let mut due: Vec<_> = due
                .into_iter()
                .filter(|(_, ts, _)| now.duration_since(*ts) <= minutes(7 * 24 * 60))
                .map(|(_, ts, reading)| {
                    let raw = reading.raw();
                    // Some have none, and some have them twice.
                    while random.chance(40) {
                        late.push((ts, Within::random(random)));
                    }
                    site.stored.insert(ts, reading);
                    Sample { ts, raw }
                })
                .collect();
            let newest = site.stored.last_key_value().map(|(ts, _)| *ts);
            if due.iter().any(|sample| Some(sample.ts) == newest) {
                site.last_read = Some(site.device);
            }
            let repeated: Vec<_> = due.iter().filter(|_| random.chance(10)).cloned().collect();
            due.extend(repeated);
            random.shuffle(&mut due);
            let mut reports = Vec::new();
            while !due.is_empty() {
                let rest = due.len().saturating_sub(1 + random.below(6) as usize);
                reports.push(due.split_off(rest));
            }
            let (pool, storage) = (&self.pool, &site.storage);
            for (ts, powers) in late {
                let due = now + minutes(random.below(3) as i64 * random.below(200) as i64);
                site.within.push((due, ts, powers));
            }
            deliveries.push(async move {
                // One statement cannot change the same row twice.
                for within in within {
                    powers_of_minutes::store(pool, &[within]).await.unwrap();
                }
                for report in reports {
                    let (site, collector) = (storage.site, storage.collector);
                    let ahead = SignedDuration::ZERO;
                    let stored = ingest::store(pool, now, site, collector, ahead, &report).await;
                    assert_eq!(stored.unwrap().refused, None);
                }
            });
        }
        join_all(deliveries).await;
    }
}

/// What the server does in the background.
async fn run_jobs(pool: PgPool, clock: Arc<Mutex<Timestamp>>, stop: CancellationToken) {
    let rollups = async {
        while !stop.is_cancelled() {
            rollup::run_pending(&pool).await.unwrap();
            tokio::task::yield_now().await;
        }
    };
    let maintenance = async {
        while !stop.is_cancelled() {
            let now = *clock.lock().unwrap();
            maintain(&pool, now).await;
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
    };
    tokio::join!(rollups, maintenance);
}

async fn maintain(pool: &PgPool, now: Timestamp) {
    partitions::create_upcoming(pool, now).await.unwrap();
    partitions::drop_expired(pool, now, RETENTION)
        .await
        .unwrap();
}

/// One row of a rollup table. The last fields exist only for some of them.
#[derive(Debug, Clone, Default, PartialEq)]
struct Bucket {
    samples: i32,
    restrained: i32,
    faulty: i32,
    islanded: i32,
    health_last: Option<i16>,
    empty: i32,
    fault_code_last: Option<i32>,
    soc: Option<(i16, i16)>,
    capacity: Option<i32>,
    energy: [Option<i64>; 7],
    house: Option<i64>,
    resets: i32,
    implausible: i32,
    gap_from: Option<Timestamp>,
    energy_until: Option<Timestamp>,
    device_replaced: bool,
    /// Does not exist for days.
    soc_last: Option<i16>,
    dischargeable_last: Option<i32>,
    mode_last: Option<i16>,
    /// Generated and used. Exist only for hours; for quarters, they are among the powers.
    peaks: [Option<i32>; 2],
    /// Average in thousandths, minimum and maximum.
    powers: [Option<(i64, i32, i32)>; 4],
    counters: [Option<i32>; 7],
}

/// Columns of the rollup tables that say which bucket it is. The start is looked at as `key`.
const NOT_COMPARED: [&str; 5] = ["site_id", "bucket_start", "day", "day_start", "day_end"];

/// A row of a rollup table that knows which of its columns nobody has asked for.
struct Columns<'r> {
    row: &'r PgRow,
    unread: RefCell<BTreeSet<&'r str>>,
}

impl<'r> Columns<'r> {
    fn new(row: &'r PgRow) -> Self {
        let names = row.columns().iter().map(|column| column.name());
        let unread = names.filter(|name| !NOT_COMPARED.contains(name)).collect();
        Self {
            row,
            unread: RefCell::new(unread),
        }
    }

    fn get<T: Decode<'r, Postgres> + Type<Postgres>>(&self, column: &str) -> T {
        self.unread.borrow_mut().remove(column);
        self.row.get(column)
    }
}

fn is_quarter(table: &str) -> bool {
    table == "rollup_15m"
}

fn is_hour(table: &str) -> bool {
    table == "rollup_1h"
}

/// Whether it has the last charge, in percent and as energy, and the last mode.
fn has_last(table: &str) -> bool {
    table != "rollup_1d"
}

/// The start of the bucket that contains a moment.
type StartOf<'a> = &'a dyn Fn(Timestamp) -> Timestamp;

impl Site {
    async fn check(&self, seed: u64) {
        let quarter = |ts: Timestamp| {
            let seconds = ts.as_second();
            Timestamp::from_second(seconds - seconds.rem_euclid(900)).unwrap()
        };
        // Goes back as long as it is the same hour or day on the clock at the wall.
        let start_of = |ts: Timestamp, is_same: &dyn Fn(Timestamp) -> bool| {
            let mut start = quarter(ts);
            while is_same(start - minutes(15)) {
                start -= minutes(15);
            }
            start
        };
        let hours = Mutex::new(HashMap::new());
        let hour = |ts: Timestamp| {
            // Two hours with the same name have different offsets.
            let name = |ts| {
                let local = self.zone.to_datetime(ts);
                (local.date(), local.hour(), self.zone.to_offset(ts))
            };
            let mut hours = hours.lock().unwrap();
            let same = |other| name(other) == name(ts);
            *hours
                .entry(quarter(ts))
                .or_insert_with(|| start_of(ts, &same))
        };
        let days = Mutex::new(HashMap::new());
        let day = |ts: Timestamp| {
            let date = |ts| self.zone.to_datetime(ts).date();
            let mut days = days.lock().unwrap();
            let same = |other| date(other) == date(ts);
            *days
                .entry(quarter(ts))
                .or_insert_with(|| start_of(ts, &same))
        };
        let tiers: [(&str, &str, StartOf); 3] = [
            ("rollup_15m", "bucket_start", &quarter),
            ("rollup_1h", "bucket_start", &hour),
            ("rollup_1d", "day_start", &day),
        ];
        for (table, key, start_of) in tiers {
            let expected = expected(&self.stored, &self.changes, start_of, table);
            let actual = self.actual(table, key).await;
            let starts: BTreeSet<_> = expected.keys().chain(actual.keys()).collect();
            let wrong: Vec<_> = starts
                .into_iter()
                .filter(|start| expected.get(start) != actual.get(start))
                .collect();
            if let Some(first) = wrong.first() {
                panic!(
                    "seed {seed}, {:?}, {table}: {} wrong buckets, the first at {first}\n\
                     expected {:?}\n  actual {:?}",
                    self.zone.iana_name(),
                    wrong.len(),
                    expected.get(first),
                    actual.get(first)
                );
            }
        }
    }

    /// Fails if the table has a column that is neither compared nor in [`NOT_COMPARED`]: it would have to be
    /// added to [`Bucket`].
    async fn actual(&self, table: &str, key: &str) -> BTreeMap<Timestamp, Bucket> {
        let query = format!("SELECT *, {key} AS key FROM {table} WHERE site_id = $1");
        let rows = sqlx::query(AssertSqlSafe(query))
            .bind(self.storage.site.0)
            .fetch_all(&self.pool())
            .await
            .unwrap();
        let time = |row: &Columns, column: &str| {
            let ts: Option<jiff_sqlx::Timestamp> = row.get(column);
            ts.map(jiff_sqlx::Timestamp::to_jiff)
        };
        rows.iter()
            .map(|row| {
                let row = &Columns::new(row);
                let (min, max): (Option<i16>, _) = (row.get("soc_min"), row.get("soc_max"));
                let mut bucket = Bucket {
                    samples: row.get("samples"),
                    restrained: row.get("restrained"),
                    faulty: row.get("faulty"),
                    islanded: row.get("islanded"),
                    health_last: row.get("health_last"),
                    empty: row.get("empty"),
                    fault_code_last: row.get("fault_code_last"),
                    soc: min.zip(max),
                    capacity: row.get("discharge_capacity_wh"),
                    energy: COUNTERS.map(|name| row.get(format!("{name}_wh").as_str())),
                    house: row.get("house_wh"),
                    resets: row.get("resets"),
                    implausible: row.get("implausible"),
                    gap_from: time(row, "gap_from"),
                    energy_until: time(row, "energy_until"),
                    device_replaced: row.get("device_replaced"),
                    ..Bucket::default()
                };
                if has_last(table) {
                    bucket.soc_last = row.get("soc_last");
                    bucket.dischargeable_last = row.get("dischargeable_last");
                    bucket.mode_last = row.get("mode_last");
                }
                if is_hour(table) {
                    bucket.peaks = [row.get("pv_power_max"), row.get("house_power_max")];
                }
                if is_quarter(table) {
                    bucket.powers = POWERS.map(|name| {
                        let average: Option<f64> = row.get(format!("{name}_power_avg").as_str());
                        let min: Option<i32> = row.get(format!("{name}_power_min").as_str());
                        let max: Option<i32> = row.get(format!("{name}_power_max").as_str());
                        Some((thousandths(average?), min?, max?))
                    });
                    bucket.counters =
                        COUNTERS.map(|name| row.get(format!("{name}_total_wh").as_str()));
                }
                let start = time(row, "key").unwrap();
                let unread = row.unread.borrow();
                assert!(unread.is_empty(), "{table} also has {unread:?}");
                (start, bucket)
            })
            .collect()
    }

    fn pool(&self) -> PgPool {
        self.storage.pool.clone()
    }
}

fn thousandths(value: f64) -> i64 {
    (value * 1000.0).round() as i64
}

/// Calculates all buckets of a table from all readings.
fn expected(
    readings: &BTreeMap<Timestamp, Reading>,
    changes: &[Change],
    start_of: StartOf,
    table: &str,
) -> BTreeMap<Timestamp, Bucket> {
    let mut buckets: BTreeMap<Timestamp, Bucket> = BTreeMap::new();
    let mut powers: BTreeMap<(Timestamp, usize), Vec<[i32; 3]>> = BTreeMap::new();
    for (ts, reading) in readings {
        let start = start_of(*ts);
        let bucket = buckets.entry(start).or_default();
        bucket.samples += 1;
        bucket.restrained += i32::from(matches!(reading.restraint, Some(0x41..=0x43)));
        bucket.capacity = bucket.capacity.max(reading.capacity);
        if let Some(soc) = reading.soc {
            let (min, max) = bucket.soc.unwrap_or((soc, soc));
            bucket.soc = Some((min.min(soc), max.max(soc)));
            bucket.soc_last = has_last(table).then_some(soc);
        }
        bucket.faulty += i32::from(reading.faults.contains(&Some(true)));
        bucket.islanded += i32::from(reading.grid_connection == Some(1));
        if let Some(health @ 0..=100) = reading.health {
            bucket.health_last = Some(health.into());
        }
        bucket.empty += i32::from(reading.dischargeable == Some(0));
        for code in reading.fault_codes.iter().rev().flatten() {
            // The battery comes last here, so its code is the one that stays.
            if *code != 0 {
                bucket.fault_code_last = Some(i32::from(*code));
            }
        }
        if has_last(table) {
            let wh = reading.dischargeable.map(u32::cast_signed);
            bucket.dischargeable_last = wh.or(bucket.dischargeable_last);
        }
        if let Some(mode) = reading.mode
            && has_last(table)
        {
            bucket.mode_last = Some(i16::from(mode));
        }
        for (index, moment) in reading.powers.iter().enumerate() {
            let within = reading.within.powers[index];
            let Some(power) = within.or(moment.map(|watts| [watts; 3])) else {
                continue;
            };
            powers.entry((start, index)).or_default().push(power);
            // Of the solar panels and the house.
            if is_hour(table) && index % 2 == 1 {
                let peak = &mut bucket.peaks[index / 2];
                *peak = (*peak).max(Some(power[2]));
            }
        }
    }
    if is_quarter(table) {
        for ((start, index), values) in powers {
            let sum: i32 = values.iter().map(|[avg, ..]| avg).sum();
            let average = f64::from(sum) / values.len() as f64;
            let min = values.iter().map(|[_, min, _]| *min).min();
            let max = values.iter().map(|[.., max]| *max).max();
            buckets.get_mut(&start).unwrap().powers[index] = min
                .zip(max)
                .map(|(min, max)| (thousandths(average), min, max));
        }
    }

    // A step belongs to the bucket that contains the minute before its end.
    let bucket_of = |end: Timestamp| start_of(end - minutes(1));
    let mut last_values: BTreeMap<(Timestamp, usize), u32> = BTreeMap::new();
    for counter in 0..7 {
        let having: Vec<_> = readings
            .iter()
            .filter_map(|(ts, reading)| Some((*ts, vec![reading.counters[counter]?])))
            .collect();
        for (index, (ts, wh)) in having.iter().enumerate() {
            let start = bucket_of(*ts);
            if is_wrong(&having, index, changes) {
                buckets.entry(start).or_default().implausible += 1;
                continue;
            }
            if let Some((from, before)) = last_right(&having, index, changes) {
                let bucket = buckets.entry(start).or_default();
                last_values.insert((start, counter), wh[0]);
                if may_be_replaced(*from, *ts, changes) {
                    bucket.device_replaced = true;
                    continue;
                }
                let (before, wh) = (i64::from(before[0]), i64::from(wh[0]));
                let is_reset = wh < before;
                let energy = if is_reset { wh } else { wh - before };
                bucket.resets += i32::from(is_reset);
                if energy > most_possible(*from, *ts) {
                    bucket.implausible += 1;
                } else {
                    *bucket.energy[counter].get_or_insert(0) += energy;
                    bucket.energy_until = bucket.energy_until.max(Some(*ts));
                }
                note_gap(bucket, start, *from);
            }
            last_values.insert((start, counter), wh[0]);
        }
    }

    let complete: Vec<_> = readings
        .iter()
        .filter_map(|(ts, reading)| {
            let [_, bought, sold, _, _, pcs_in, pcs_out] = reading.counters;
            Some((*ts, vec![bought?, sold?, pcs_in?, pcs_out?]))
        })
        .collect();
    for (index, (ts, wh)) in complete.iter().enumerate() {
        if is_wrong(&complete, index, changes) {
            continue;
        }
        let Some((from, before)) = last_right(&complete, index, changes) else {
            continue;
        };
        let start = bucket_of(*ts);
        let bucket = buckets.entry(start).or_default();
        if may_be_replaced(*from, *ts, changes) {
            bucket.device_replaced = true;
            continue;
        }
        note_gap(bucket, start, *from);
        let possible = 0..=most_possible(*from, *ts);
        let change = |i: usize| i64::from(wh[i]) - i64::from(before[i]);
        if (0..4).all(|i| possible.contains(&change(i))) {
            *bucket.house.get_or_insert(0) += change(0) - change(1) - change(2) + change(3);
        }
    }

    // Alone, the first reading of a counter does not make a bucket.
    for ((start, counter), wh) in last_values {
        if is_quarter(table)
            && let Some(bucket) = buckets.get_mut(&start)
        {
            bucket.counters[counter] = Some(wh as i32);
        }
    }
    buckets
}

type Values = (Timestamp, Vec<u32>);

fn minutes_between(from: Timestamp, to: Timestamp) -> i64 {
    (to.as_second() - from.as_second()) / 60
}

/// 30 kW, and 5 kWh on top.
fn most_possible(from: Timestamp, to: Timestamp) -> i64 {
    500 * minutes_between(from, to) + 5_000
}

/// Whether the neighbours of a reading, at most a quarter of an hour apart, agree with each other
/// but not with it.
fn is_wrong(readings: &[Values], index: usize, changes: &[Change]) -> bool {
    if index == 0 || index + 1 == readings.len() {
        return false;
    }
    let [(from, before), (_, wh), (to, after)] = &readings[index - 1..=index + 1] else {
        unreachable!()
    };
    let contradicts = |i: usize| {
        let agree =
            before[i] <= after[i] && i64::from(after[i] - before[i]) <= most_possible(*from, *to);
        agree && (wh[i] < before[i] || wh[i] > after[i])
    };
    minutes_between(*from, *to) <= 15
        && !may_be_replaced(*from, *to, changes)
        && (0..wh.len()).any(contradicts)
}

/// The reading from which energy is counted: the one before, or the one before that if that one is
/// wrong. There is none if both are.
fn last_right<'a>(readings: &'a [Values], index: usize, changes: &[Change]) -> Option<&'a Values> {
    let before = index.checked_sub(1)?;
    let from = if is_wrong(readings, before, changes) {
        let before = before.checked_sub(1)?;
        (!is_wrong(readings, before, changes)).then_some(before)?
    } else {
        before
    };
    Some(&readings[from])
}

fn may_be_replaced(from: Timestamp, to: Timestamp, changes: &[Change]) -> bool {
    changes.iter().any(|change| {
        let is_known_to_be_old = from <= change.last_reading;
        let is_known_to_be_new = from >= change.bound;
        if to <= change.last_reading {
            false
        } else if is_known_to_be_old {
            true
        } else {
            !is_known_to_be_new && minutes_between(from, to) >= 10
        }
    })
}

fn note_gap(bucket: &mut Bucket, start: Timestamp, from: Timestamp) {
    if from < start {
        bucket.gap_from = Some(bucket.gap_from.map_or(from, |gap| gap.min(from)));
    }
}
