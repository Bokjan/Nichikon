//! The connection to the database, and the readings stored in it.

use std::time::Duration;

use anyhow::Context as _;
use jiff_sqlx::ToSqlx as _;
use nichikon_decoder::Metrics;
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};

use crate::{Reading, SiteId};

/// Connects to the database and brings its tables up to date.
pub async fn connect(url: &str) -> anyhow::Result<PgPool> {
    let options: PgConnectOptions = url.parse().context("invalid database URL")?;
    let pool = PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(10))
        .connect_with(options.application_name("nichikon-server"))
        .await
        .context("cannot connect to the database")?;
    sqlx::migrate!("../../migrations")
        .run(&pool)
        .await
        .context("cannot apply the database migrations")?;
    Ok(pool)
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
            charged_dc_unverified_total_wh: row
                .charged_dc_unverified_total_wh
                .map(i32::cast_unsigned),
            discharged_dc_unverified_total_wh: row
                .discharged_dc_unverified_total_wh
                .map(i32::cast_unsigned),
            pcs_in_unverified_total_wh: row.pcs_in_unverified_total_wh.map(i32::cast_unsigned),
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
             operating_state, fault, charged_dc_unverified_total_wh,
             discharged_dc_unverified_total_wh, pcs_in_unverified_total_wh, pcs_out_total_wh,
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
        counter(m.charged_dc_unverified_total_wh),
        counter(m.discharged_dc_unverified_total_wh),
        counter(m.pcs_in_unverified_total_wh),
        counter(m.pcs_out_total_wh),
        m.pcs_power_w,
        counter(m.pv_sold_total_wh),
    )
    .execute(connection)
    .await?;
    Ok(result.rows_affected() == 1)
}
