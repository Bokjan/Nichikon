//! The connection to the database, and the readings stored in it.

use std::time::Duration;

use anyhow::Context as _;
use jiff_sqlx::ToSqlx as _;
use nichikon_decoder::Metrics;
use sqlx::{
    ConnectOptions as _, Connection as _, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};

use crate::{ConnectionLimits, Reading, SiteId};

/// Longest time for one statement of a job. Dropping a partition first reads a month of readings
/// of all sites. Waiting for a lock is limited as everywhere else.
const JOB_STATEMENT_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// Connects to the database and brings its tables up to date.
pub async fn connect(url: &str) -> anyhow::Result<PgPool> {
    connect_with(url, ConnectionLimits::default().step_timeout).await
}

/// Like [`connect`], for connections on which nobody waits longer than `step_timeout`.
///
/// Giving up on a statement does not end it: PostgreSQL goes on, and the connection cannot be used
/// until it is done. PostgreSQL therefore has limits of its own, which are a little shorter. A
/// lock that is never released then costs one failed attempt after the other, but not one
/// connection after the other until nobody gets any.
pub(crate) async fn connect_with(url: &str, step_timeout: Duration) -> anyhow::Result<PgPool> {
    let options: PgConnectOptions = url.parse().context("invalid database URL")?;
    let options = options.application_name("nichikon-server");
    // On a connection without these limits: a migration may take long, and a second server that is
    // started at the same time has to wait for the first one.
    let mut connection = options
        .connect()
        .await
        .context("cannot connect to the database")?;
    sqlx::migrate!("../../migrations")
        .run(&mut connection)
        .await
        .context("cannot apply the database migrations")?;
    connection.close().await?;

    PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(10))
        .connect_with(options.options([
            ("lock_timeout", milliseconds(step_timeout * 2 / 3)),
            ("statement_timeout", milliseconds(step_timeout * 9 / 10)),
        ]))
        .await
        .context("cannot connect to the database")
}

/// Connections to the same database for the periodic jobs, which may need more time.
pub(crate) fn for_jobs(pool: &PgPool) -> PgPool {
    let options = PgConnectOptions::clone(&pool.connect_options());
    // One for the rollups and one for the partitions. Of two values for a setting, the later one
    // counts.
    PgPoolOptions::new().max_connections(2).connect_lazy_with(
        options.options([("statement_timeout", milliseconds(JOB_STATEMENT_TIMEOUT))]),
    )
}

/// A duration as PostgreSQL reads it. Never 0, which would mean no limit.
fn milliseconds(duration: Duration) -> String {
    format!("{}ms", duration.as_millis().max(1))
}

/// The newest stored reading of a site.
///
/// Live readings are not stored, so while live mode is on this can be up to a minute old.
pub async fn latest(pool: &PgPool, site: SiteId) -> sqlx::Result<Option<Reading>> {
    let row = sqlx::query!("SELECT * FROM site_latest WHERE site_id = $1", site.0)
        .fetch_optional(pool)
        .await?;
    // Only decoded values are ever written to these columns, so the conversions lose nothing.
    Ok(row.map(|row| Reading {
        ts: row.ts.to_jiff(),
        metrics: Metrics {
            soc_percent: row.soc_percent.map(|v| v as u8),
            battery_power_w: row.battery_power_w,
            pv_power_w: row.pv_power_w,
            grid_power_w: row.grid_power_w,
            house_power_w: row.house_power_w,
            pv_total_wh: row.pv_total_wh.map(i32::cast_unsigned),
            charged_total_wh: row.charged_total_wh.map(i32::cast_unsigned),
            discharged_total_wh: row.discharged_total_wh.map(i32::cast_unsigned),
            bought_total_wh: row.bought_total_wh.map(i32::cast_unsigned),
            sold_total_wh: row.sold_total_wh.map(i32::cast_unsigned),
            operating_state: row.operating_state.map(|v| (v as u8).into()),
            fault: row.fault,
            charged_dc_total_wh: row.charged_dc_total_wh.map(i32::cast_unsigned),
            discharged_dc_total_wh: row.discharged_dc_total_wh.map(i32::cast_unsigned),
            pcs_in_total_wh: row.pcs_in_total_wh.map(i32::cast_unsigned),
            pcs_out_total_wh: row.pcs_out_total_wh.map(i32::cast_unsigned),
            pcs_power_w: row.pcs_power_w,
            pv_sold_total_wh: row.pv_sold_total_wh.map(i32::cast_unsigned),
        },
    }))
}

/// Stores a reading, unless the site already has one for this time. Returns whether it is new.
pub(crate) async fn insert_reading(
    connection: &mut sqlx::PgConnection,
    site: SiteId,
    reading: &Reading,
) -> sqlx::Result<bool> {
    let m = &reading.metrics;
    // The decoder accepts counters up to 999,999,999 only, so they fit.
    let counter = |value: Option<u32>| value.map(u32::cast_signed);
    let result = sqlx::query!(
        "INSERT INTO samples_1m (
             site_id, ts, soc_percent, battery_power_w, pv_power_w, grid_power_w, house_power_w,
             pv_total_wh, charged_total_wh, discharged_total_wh, bought_total_wh, sold_total_wh,
             operating_state, fault, charged_dc_total_wh,
             discharged_dc_total_wh, pcs_in_total_wh, pcs_out_total_wh,
             pcs_power_w, pv_sold_total_wh
         )
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18,
                 $19, $20)
         ON CONFLICT DO NOTHING",
        site.0,
        reading.ts.to_sqlx(),
        m.soc_percent.map(i16::from),
        m.battery_power_w,
        m.pv_power_w,
        m.grid_power_w,
        m.house_power_w,
        counter(m.pv_total_wh),
        counter(m.charged_total_wh),
        counter(m.discharged_total_wh),
        counter(m.bought_total_wh),
        counter(m.sold_total_wh),
        m.operating_state.map(|state| i16::from(state.code())),
        m.fault,
        counter(m.charged_dc_total_wh),
        counter(m.discharged_dc_total_wh),
        counter(m.pcs_in_total_wh),
        counter(m.pcs_out_total_wh),
        m.pcs_power_w,
        counter(m.pv_sold_total_wh),
    )
    .execute(connection)
    .await?;
    Ok(result.rows_affected() == 1)
}
