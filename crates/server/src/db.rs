//! The connection to the database, and the readings stored in it.

use std::time::Duration;

use anyhow::Context as _;
use jiff::Timestamp;
use jiff_sqlx::ToSqlx as _;
use nichikon_decoder::{GridConnection, Metrics, ModeSchedule, OperationMode, OutputRestraint};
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

/// How the types of the decoder are stored: as the codes and bytes that the device uses.
///
/// Only decoded values are ever written to these columns, so reading them back loses nothing.
pub(crate) mod column {
    use super::{GridConnection, ModeSchedule, OperationMode, OutputRestraint};

    pub(crate) fn from_mode(mode: OperationMode) -> i16 {
        mode.code().into()
    }

    pub(crate) fn to_mode(column: i16) -> OperationMode {
        (column as u8).into()
    }

    pub(super) fn from_schedule(schedule: ModeSchedule) -> Vec<u8> {
        schedule.to_bytes().into()
    }

    pub(super) fn to_schedule(column: Vec<u8>) -> Option<ModeSchedule> {
        column.as_slice().try_into().ok()
    }

    pub(super) fn from_restraint(restraint: OutputRestraint) -> i16 {
        restraint.code().into()
    }

    pub(crate) fn to_restraint(column: i16) -> Option<OutputRestraint> {
        (column as u8).try_into().ok()
    }

    pub(super) fn from_connection(connection: GridConnection) -> i16 {
        connection.code().into()
    }

    pub(crate) fn to_connection(column: i16) -> Option<GridConnection> {
        (column as u8).try_into().ok()
    }
}

/// The newest stored reading of a site.
#[derive(Debug, Clone)]
pub struct Latest {
    /// The reading.
    pub reading: Reading,
    /// When it was taken by the clock of the server.
    pub taken_at: Timestamp,
}

/// Finds the newest stored reading of a site.
///
/// Only one a minute is stored, so this can be up to a minute old. The hub has the newer ones.
pub async fn latest(pool: &PgPool, site: SiteId) -> sqlx::Result<Option<Latest>> {
    let row = sqlx::query!("SELECT * FROM site_latest WHERE site_id = $1", site.0)
        .fetch_optional(pool)
        .await?;
    // Only decoded values are ever written to these columns, so the conversions lose nothing.
    Ok(row.map(|row| Latest {
        taken_at: row.taken_at.to_jiff(),
        reading: Reading {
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
                fault_code: row.fault_code.map(|v| v as u16),
                health_percent: row.health_percent.map(|v| v as u8),
                grid_connection: row.grid_connection.and_then(column::to_connection),
                charged_dc_total_wh: row.charged_dc_total_wh.map(i32::cast_unsigned),
                discharged_dc_total_wh: row.discharged_dc_total_wh.map(i32::cast_unsigned),
                pcs_in_total_wh: row.pcs_in_total_wh.map(i32::cast_unsigned),
                pcs_out_total_wh: row.pcs_out_total_wh.map(i32::cast_unsigned),
                pcs_power_w: row.pcs_power_w,
                pv_sold_total_wh: row.pv_sold_total_wh.map(i32::cast_unsigned),
                discharge_capacity_wh: row.discharge_capacity_wh.map(i32::cast_unsigned),
                chargeable_wh: row.chargeable_wh.map(i32::cast_unsigned),
                dischargeable_wh: row.dischargeable_wh.map(i32::cast_unsigned),
                operation_mode: row.operation_mode.map(column::to_mode),
                mode_schedule: row.mode_schedule.and_then(column::to_schedule),
                output_restraint: row.output_restraint.and_then(column::to_restraint),
            },
        },
    }))
}

/// Stores a reading, unless the site already has one for this time. Returns whether it is new.
pub(crate) async fn insert_reading(
    connection: &mut sqlx::PgConnection,
    site: SiteId,
    reading: &Reading,
) -> sqlx::Result<bool> {
    // Every field by name, so that the compiler tells if a new one is not stored.
    let Metrics {
        soc_percent,
        battery_power_w,
        pv_power_w,
        grid_power_w,
        house_power_w,
        pv_total_wh,
        charged_total_wh,
        discharged_total_wh,
        bought_total_wh,
        sold_total_wh,
        operating_state,
        fault,
        fault_code,
        health_percent,
        grid_connection,
        pcs_in_total_wh,
        pcs_out_total_wh,
        discharge_capacity_wh,
        chargeable_wh,
        dischargeable_wh,
        operation_mode,
        mode_schedule,
        output_restraint,
        charged_dc_total_wh,
        discharged_dc_total_wh,
        pcs_power_w,
        pv_sold_total_wh,
    } = reading.metrics;
    // The decoder accepts energies up to 999,999,999 Wh only, so they fit.
    let energy = |value: Option<u32>| value.map(u32::cast_signed);
    let result = sqlx::query!(
        "INSERT INTO samples_1m (
             site_id, ts, soc_percent, battery_power_w, pv_power_w, grid_power_w, house_power_w,
             pv_total_wh, charged_total_wh, discharged_total_wh, bought_total_wh, sold_total_wh,
             operating_state, fault, fault_code, charged_dc_total_wh,
             discharged_dc_total_wh, pcs_in_total_wh, pcs_out_total_wh,
             pcs_power_w, pv_sold_total_wh, discharge_capacity_wh, chargeable_wh,
             dischargeable_wh, operation_mode, mode_schedule, output_restraint,
             health_percent, grid_connection
         )
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18,
                 $19, $20, $21, $22, $23, $24, $25, $26, $27, $28, $29)
         ON CONFLICT DO NOTHING",
        site.0,
        reading.ts.to_sqlx(),
        soc_percent.map(i16::from),
        battery_power_w,
        pv_power_w,
        grid_power_w,
        house_power_w,
        energy(pv_total_wh),
        energy(charged_total_wh),
        energy(discharged_total_wh),
        energy(bought_total_wh),
        energy(sold_total_wh),
        operating_state.map(|state| i16::from(state.code())),
        fault,
        fault_code.map(i32::from),
        energy(charged_dc_total_wh),
        energy(discharged_dc_total_wh),
        energy(pcs_in_total_wh),
        energy(pcs_out_total_wh),
        pcs_power_w,
        energy(pv_sold_total_wh),
        energy(discharge_capacity_wh),
        energy(chargeable_wh),
        energy(dischargeable_wh),
        operation_mode.map(column::from_mode),
        mode_schedule.map(column::from_schedule),
        output_restraint.map(column::from_restraint),
        health_percent.map(i16::from),
        grid_connection.map(column::from_connection),
    )
    .execute(connection)
    .await?;
    Ok(result.rows_affected() == 1)
}
