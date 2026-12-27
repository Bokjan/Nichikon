//! The present state of a site.

use std::{sync::Arc, time::Duration};

use axum::{Json, extract::State};
use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx as _;
use nichikon_decoder::{
    GridConnection, Metrics, ModeSchedule, OperatingState, OperationMode, OutputRestraint,
    TimeOfDay,
};
use serde::Serialize;
use sqlx::PgPool;
use tokio::time::Instant;
use utoipa::ToSchema;

use super::{
    access::SiteAccess,
    error::{ApiError, ErrorBody},
    estimate::{self, Estimate, Situation, estimate},
    tier::TOLERANCE,
};
use crate::{
    CollectorId, SiteId,
    accounts::Site,
    db,
    hub::{Hub, Presence, TimedReading},
    server::AppState,
};

/// The present state of a site.
#[derive(Serialize, ToSchema)]
pub struct Current {
    site: Site,
    collector: Collector,
    /// `null` if there has never been one.
    #[schema(required)]
    reading: Option<Reading>,
    /// `null` if nothing sensible can be said.
    #[schema(required)]
    estimate: Option<Estimate>,
    #[serde(flatten)]
    condition: Condition,
}

/// What the device is asked for only once a minute, so that the readings of every second do not have it.
/// From the newest stored reading, and `null` once that is 3 minutes old.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct Condition {
    /// State of health of the battery in percent, as calculated by the device.
    #[schema(required, maximum = 100)]
    pub health_percent: Option<u8>,
    #[schema(required)]
    pub grid: Option<Grid>,
}

/// Whether the home is connected to the grid. `islanded`: it is supplied without the grid. The device does
/// not say why, so this need not be a power cut.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Grid {
    Connected,
    Islanded,
}

impl From<GridConnection> for Grid {
    fn from(connection: GridConnection) -> Self {
        match connection.is_islanded() {
            true => Self::Islanded,
            false => Self::Connected,
        }
    }
}

impl Condition {
    /// The condition that a stored reading of this age tells, and for how long it holds without another one.
    fn new(metrics: &Metrics, age: SignedDuration) -> (Self, Option<Duration>) {
        // Negative if the clock of the server has been set back. Then the age is not known.
        let left = (!age.is_negative()).then(|| TOLERANCE - age);
        let left = left.filter(SignedDuration::is_positive);
        let Some(left) = left.and_then(|left| Duration::try_from(left).ok()) else {
            return (Self::default(), None);
        };
        let condition = Self {
            health_percent: metrics.health_percent,
            grid: metrics.grid_connection.map(Into::into),
        };
        (condition, (condition != Self::default()).then_some(left))
    }
}

/// The connection to the home. If a site has several collectors, this is about one that is
/// connected, if any is.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Collector {
    pub connection: ConnectionState,
    /// When a collector last connected or had a reading stored. `null` if none ever has.
    #[schema(required, value_type = Option<String>, format = DateTime)]
    pub last_seen_at: Option<Timestamp>,
    pub device: DeviceState,
}

/// Whether a collector is connected. `connecting` means that none is, but that one is expected back
/// at any moment: it has lost its connection within the last 10 seconds, or the server has been
/// started within the last minute. That is no reason to worry. After that, it is `offline`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionState {
    Online,
    Connecting,
    /// Also if there has never been one.
    Offline,
}

impl From<Presence> for ConnectionState {
    fn from(presence: Presence) -> Self {
        match presence {
            Presence::Online => Self::Online,
            Presence::Connecting { .. } => Self::Connecting,
            Presence::Offline => Self::Offline,
        }
    }
}

/// What the collector has last said about the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeviceState {
    /// It answers.
    Found,
    /// It does not answer.
    NotFound,
    /// It does not answer or is not registered, but a different one answers.
    OtherDeviceFound,
    /// None is registered yet, and several answer.
    SeveralDevicesFound,
    /// Nothing that this server knows.
    Unknown,
}

impl DeviceState {
    pub fn from_column(state: Option<&str>) -> Self {
        match state {
            Some("found" | "ip_changed") => Self::Found,
            Some("not_found") => Self::NotFound,
            Some("other_device_found") => Self::OtherDeviceFound,
            Some("several_devices_found") => Self::SeveralDevicesFound,
            _ => Self::Unknown,
        }
    }
}

/// One reading. What the device did not say or this server cannot read is `null`.
#[derive(Debug, Serialize, ToSchema)]
pub struct Reading {
    /// When it was taken, by the clock of the collector, which can be wrong by a minute.
    #[schema(value_type = String, format = DateTime)]
    pub ts: Timestamp,
    /// Seconds since it was taken, when this was sent. Does not depend on the clock of the collector.
    /// To know the age later on, add the time that has passed since this arrived.
    pub age_s: u64,
    /// Generated by the solar panels.
    #[schema(required)]
    pub pv_power_w: Option<i32>,
    #[schema(required)]
    pub house_power_w: Option<i32>,
    /// Negative when buying, positive when selling.
    #[schema(required)]
    pub grid_power_w: Option<i32>,
    /// Positive when charging, negative when discharging.
    #[schema(required)]
    pub battery_power_w: Option<i32>,
    #[schema(required, maximum = 100)]
    pub soc_percent: Option<u8>,
    /// Whether any part of the device reports a fault.
    #[schema(required)]
    pub fault: Option<bool>,
    #[schema(required)]
    pub operating_state: Option<BatteryState>,
    #[schema(required)]
    pub operation_mode: Option<Mode>,
    /// The times of the present mode. `null` also if the device only has those of another mode, to
    /// which it will return.
    #[schema(required)]
    pub schedule: Option<Schedule>,
    /// Whether the output of the solar panels is restrained, for whatever reason.
    #[schema(required)]
    pub output_restrained: Option<bool>,
    #[schema(required)]
    pub chargeable_wh: Option<u32>,
    /// What the battery can still deliver, on the AC side.
    #[schema(required)]
    pub dischargeable_wh: Option<u32>,
    /// What it could deliver if it were full, as calculated by the device. Less than its rated capacity,
    /// which cannot be used completely.
    #[schema(required)]
    pub discharge_capacity_wh: Option<u32>,
}

/// What the battery is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum BatteryState {
    RapidCharging,
    Charging,
    Discharging,
    Standby,
    Test,
    Automatic,
    Restart,
    CapacityRecalculation,
    Other,
}

/// The mode that is selected for the battery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Green,
    Selling,
    ManualCharging,
    /// One that this server does not know.
    Other,
}

/// When the battery is charged and discharged, by the clock of the device. A time can be earlier
/// than the one before it, and is on the next day then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Schedule {
    #[schema(example = "01:00")]
    pub charge_start: String,
    #[schema(example = "01:01")]
    pub charge_stop: String,
    #[schema(example = "00:00")]
    pub discharge_start: String,
    #[schema(example = "23:59")]
    pub discharge_stop: String,
}

impl Reading {
    /// What is sent of a reading now.
    pub fn new(timed: &TimedReading, hub: &Hub) -> Self {
        let m = &timed.reading.metrics;
        // While the battery is charged manually, the device still gives the times of the mode
        // before.
        let schedule = m
            .mode_schedule
            .filter(|schedule| Some(schedule.mode) == m.operation_mode);
        Self {
            ts: timed.reading.ts,
            age_s: hub.age(timed).as_secs(),
            pv_power_w: m.pv_power_w,
            house_power_w: m.house_power_w,
            grid_power_w: m.grid_power_w,
            battery_power_w: m.battery_power_w,
            soc_percent: m.soc_percent,
            fault: m.fault,
            operating_state: m.operating_state.map(Into::into),
            operation_mode: m.operation_mode.map(Into::into),
            schedule: schedule.map(Into::into),
            output_restrained: m.output_restraint.map(OutputRestraint::is_restrained),
            chargeable_wh: m.chargeable_wh,
            dischargeable_wh: m.dischargeable_wh,
            discharge_capacity_wh: m.discharge_capacity_wh,
        }
    }
}

impl From<OperatingState> for BatteryState {
    fn from(state: OperatingState) -> Self {
        match state {
            OperatingState::RapidCharging => Self::RapidCharging,
            OperatingState::Charging => Self::Charging,
            OperatingState::Discharging => Self::Discharging,
            OperatingState::Standby => Self::Standby,
            OperatingState::Test => Self::Test,
            OperatingState::Automatic => Self::Automatic,
            OperatingState::Restart => Self::Restart,
            OperatingState::CapacityRecalculation => Self::CapacityRecalculation,
            OperatingState::Other(_) => Self::Other,
        }
    }
}

impl From<OperationMode> for Mode {
    fn from(mode: OperationMode) -> Self {
        match mode {
            OperationMode::Green => Self::Green,
            OperationMode::Selling => Self::Selling,
            OperationMode::ManualCharging => Self::ManualCharging,
            OperationMode::Other(_) => Self::Other,
        }
    }
}

impl From<ModeSchedule> for Schedule {
    fn from(schedule: ModeSchedule) -> Self {
        let text = |time: TimeOfDay| format!("{:02}:{:02}", time.hour(), time.minute());
        Self {
            charge_start: text(schedule.charge_start),
            charge_stop: text(schedule.charge_stop),
            discharge_start: text(schedule.discharge_start),
            discharge_stop: text(schedule.discharge_stop),
        }
    }
}

/// The present state
///
/// The newest reading and how the connection to the home is. To be kept up to date, use `/live`.
#[utoipa::path(
    get,
    path = "/sites/{id}/current",
    params(("id" = i64, Path, description = "Number of the site")),
    responses(
        (status = 200, description = "The state", body = Current),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if the user may not see the site", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn get_current(
    State(app): State<AppState>,
    access: SiteAccess,
) -> Result<Json<Current>, ApiError> {
    let site = access.details(&app).await?;
    let snapshot = snapshot(&app, access.site).await?;
    Ok(Json(Current {
        site,
        collector: snapshot.collector,
        reading: snapshot.newest.map(|timed| Reading::new(&timed, &app.hub)),
        estimate: snapshot.estimate,
        condition: snapshot.condition,
    }))
}

/// All that is known about the present.
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub collector: Collector,
    pub newest: Option<Arc<TimedReading>>,
    pub estimate: Option<Estimate>,
    pub condition: Condition,
    /// When this has to be looked for again although nothing happens: a collector that is
    /// connecting becomes one that is offline, and a condition gets too old.
    pub expires_at: Option<Instant>,
}

pub async fn snapshot(app: &AppState, site: SiteId) -> sqlx::Result<Snapshot> {
    let Combined {
        collector,
        expires_at: connecting_until,
        ..
    } = collector(app, site).await?;
    let (stored, stored_age) = stored(app, site).await?.unzip();
    let (condition, valid_for) = match (&stored, stored_age) {
        (Some(stored), Some(age)) => Condition::new(&stored.reading.metrics, age),
        _ => (Condition::default(), None),
    };
    let condition_until = valid_for.map(|left| Instant::now() + left);
    let newest = newer(stored, app.hub.newest(site));
    let mut now = None;
    if let Some(newest) = &newest {
        let age = app.hub.age(newest);
        let powers = recent_powers(&app.pool, site, newest, age).await?;
        now = estimate(Situation {
            online: collector.connection == ConnectionState::Online,
            device: collector.device,
            newest: &newest.reading.metrics,
            age,
            powers: &powers,
        });
    }
    Ok(Snapshot {
        collector,
        newest,
        estimate: now,
        condition,
        expires_at: connecting_until.into_iter().chain(condition_until).min(),
    })
}

/// The newest reading that has been stored, and its age.
async fn stored(
    app: &AppState,
    site: SiteId,
) -> sqlx::Result<Option<(Arc<TimedReading>, SignedDuration)>> {
    let latest = db::latest(&app.pool, site).await?;
    Ok(latest.map(|latest| {
        let age = app.clock.now().duration_since(latest.taken_at);
        (Arc::new(app.hub.timed(latest.reading, age)), age)
    }))
}

/// The newest reading, whether it has been stored or only shown.
pub async fn newest(app: &AppState, site: SiteId) -> sqlx::Result<Option<Arc<TimedReading>>> {
    let stored = stored(app, site).await?;
    Ok(newer(
        stored.map(|(stored, _)| stored),
        app.hub.newest(site),
    ))
}

/// The newer one of the reading in the database and that in the hub, which has to be asked for last: so it
/// is never older than what the database had.
///
/// The hub has the live ones, which are not stored. The database has the newest one from before the
/// server was started, and also one that was too old to be shown when it arrived, after the
/// connection had been lost for some time.
fn newer(
    stored: Option<Arc<TimedReading>>,
    shown: Option<Arc<TimedReading>>,
) -> Option<Arc<TimedReading>> {
    match (stored, shown) {
        (Some(stored), Some(shown)) if stored.is_newer_than(&shown) => Some(stored),
        (stored, shown) => shown.or(stored),
    }
}

/// Power of the battery in each of the last 15 minutes: its average, or if that is not known, the
/// one that was stored.
async fn recent_powers(
    pool: &PgPool,
    site: SiteId,
    newest: &TimedReading,
    age: Duration,
) -> sqlx::Result<Vec<i32>> {
    // The times in the database are by the clock of the collector. This is what it shows now.
    let past = |time: Duration| SignedDuration::try_from(time).unwrap_or(SignedDuration::MAX);
    let now = newest.reading.ts.saturating_add(past(age));
    let since = now.and_then(|now| now.checked_sub(past(estimate::PERIOD)));
    let Ok(since) = since else {
        return Ok(Vec::new());
    };
    sqlx::query_scalar!(
        r#"SELECT coalesce(battery_power_avg, battery_power_w) AS "power!" FROM samples_1m
           WHERE site_id = $1 AND ts > $2
             AND coalesce(battery_power_avg, battery_power_w) IS NOT NULL"#,
        site.0,
        since.to_sqlx()
    )
    .fetch_all(pool)
    .await
}

/// What the database knows about a collector.
#[derive(Debug, Clone, Default)]
pub struct Row {
    pub last_seen_at: Option<Timestamp>,
    pub device_state: Option<String>,
    pub device_state_at: Option<Timestamp>,
}

/// All collectors of a site as if they were one.
#[derive(Debug)]
pub struct Combined {
    pub collector: Collector,
    /// When the collector noticed what it says about the device, by its own clock. `None` if it has not said
    /// anything yet.
    pub device_state_at: Option<Timestamp>,
    /// Until when this holds if nothing happens.
    pub expires_at: Option<Instant>,
}

/// The collector as viewers see it.
pub async fn collector(app: &AppState, site: SiteId) -> sqlx::Result<Combined> {
    let rows = sqlx::query!(
        "SELECT id, last_seen_at, device_state, device_state_at FROM collectors
         WHERE site_id = $1 AND revoked_at IS NULL",
        site.0
    )
    .map(|row| {
        let id = CollectorId(row.id);
        let row = Row {
            last_seen_at: row.last_seen_at.map(Into::into),
            device_state: row.device_state,
            device_state_at: row.device_state_at.map(Into::into),
        };
        (id, row)
    })
    .fetch_all(&app.pool)
    .await?;
    Ok(describe(&app.hub, rows))
}

/// Describes the collectors of a site, given by what the database knows about those that are not revoked.
///
/// The hub is asked only now, after the database, so that a change in between is not missed.
pub fn describe(hub: &Hub, rows: Vec<(CollectorId, Row)>) -> Combined {
    let rows = rows.into_iter().map(|(id, row)| {
        let presence = hub.presence(id, row.last_seen_at.is_some());
        (presence, row)
    });
    combine(&rows.collect::<Vec<_>>())
}

/// Describes all collectors of a site as if they were one.
fn combine(rows: &[(Presence, Row)]) -> Combined {
    let presence = rows.iter().map(|(presence, _)| *presence).max();
    let presence = presence.unwrap_or(Presence::Offline);
    let expires_at = match presence {
        Presence::Connecting { until } => Some(until),
        Presence::Online | Presence::Offline => None,
    };
    // One that is connected knows better than one that is not, even if the other one had said
    // something later. `None` is less than any time.
    let telling = rows
        .iter()
        .max_by_key(|(presence, row)| (*presence == Presence::Online, row.device_state_at));
    let device_state = telling.and_then(|(_, row)| row.device_state.as_deref());
    let collector = Collector {
        connection: presence.into(),
        last_seen_at: rows.iter().filter_map(|(_, row)| row.last_seen_at).max(),
        device: DeviceState::from_column(device_state),
    };
    Combined {
        collector,
        device_state_at: telling.and_then(|(_, row)| row.device_state_at),
        expires_at,
    }
}

#[cfg(test)]
mod tests {
    use nichikon_decoder::Metrics;

    use super::*;
    use crate::LiveTiming;

    fn second(second: i64) -> Timestamp {
        Timestamp::from_second(second).unwrap()
    }

    #[test]
    fn a_collector_that_is_connected_tells_about_the_device() {
        let row = |seen: Option<i64>, state: Option<(&str, i64)>| Row {
            last_seen_at: seen.map(second),
            device_state: state.map(|(state, _)| state.to_owned()),
            device_state_at: state.map(|(_, at)| second(at)),
        };
        // The numbers are those of the ones that are connected.
        let device = |online: &[i64]| {
            let rows = [
                (1, row(None, None)),
                (2, row(Some(50), Some(("found", 10)))),
                (3, row(Some(40), Some(("not_found", 30)))),
                (4, row(Some(60), Some(("other_device_found", 20)))),
            ];
            let rows = rows.map(|(number, row)| match online.contains(&number) {
                true => (Presence::Online, row),
                false => (Presence::Offline, row),
            });
            let Combined {
                collector,
                device_state_at,
                ..
            } = combine(&rows);
            let expected = match online {
                [] => ConnectionState::Offline,
                _ => ConnectionState::Online,
            };
            assert_eq!(collector.connection, expected);
            assert_eq!(collector.last_seen_at, Some(second(60)));
            (collector.device, device_state_at.map(Timestamp::as_second))
        };
        let latest = (DeviceState::NotFound, Some(30));
        assert_eq!(device(&[]), latest, "the latest");
        assert_eq!(device(&[2]), (DeviceState::Found, Some(10)));
        assert_eq!(device(&[1, 2]), (DeviceState::Found, Some(10)));
        assert_eq!(device(&[2, 4]), (DeviceState::OtherDeviceFound, Some(20)));
        assert_eq!(device(&[1]), (DeviceState::Unknown, None));

        let nobody = combine(&[]).collector;
        assert_eq!(nobody.connection, ConnectionState::Offline);
        assert_eq!(nobody.last_seen_at, None);
        assert_eq!(nobody.device, DeviceState::Unknown);
    }

    #[tokio::test(start_paused = true)]
    async fn one_collector_that_is_expected_back_is_enough() {
        let connecting = |seconds| Presence::Connecting {
            until: Instant::now() + Duration::from_secs(seconds),
        };
        let combined = |presences: &[Presence]| {
            let row = Row::default;
            let rows: Vec<_> = presences.iter().map(|one| (*one, row())).collect();
            let Combined {
                collector,
                expires_at,
                ..
            } = combine(&rows);
            let left = expires_at.map(|at| (at - Instant::now()).as_secs());
            (collector.connection, left)
        };
        use {ConnectionState as State, Presence::*};
        assert_eq!(combined(&[Offline]), (State::Offline, None));
        assert_eq!(
            combined(&[connecting(5), Offline]),
            (State::Connecting, Some(5))
        );
        assert_eq!(
            combined(&[connecting(5), connecting(8), connecting(7)]),
            (State::Connecting, Some(8))
        );
        assert_eq!(
            combined(&[connecting(5), Online, Offline]),
            (State::Online, None)
        );
    }

    #[test]
    fn a_condition_holds_for_3_minutes() {
        let metrics = Metrics {
            health_percent: Some(99),
            grid_connection: Some(GridConnection::Independent),
            ..Metrics::default()
        };
        let told = Condition {
            health_percent: Some(99),
            grid: Some(Grid::Islanded),
        };
        let after = |seconds| Condition::new(&metrics, SignedDuration::from_secs(seconds));
        let left = |seconds| Some(Duration::from_secs(seconds));
        assert_eq!(after(0), (told, left(180)));
        assert_eq!(after(179), (told, left(1)));
        assert_eq!(after(180), (Condition::default(), None));
        assert_eq!(after(100_000), (Condition::default(), None));
        // The clock of the server has been set back.
        assert_eq!(after(-1), (Condition::default(), None));

        // One of the two is enough, and without both there is nothing to wait for.
        let partly = Metrics {
            grid_connection: Some(GridConnection::NoReverseFlow),
            ..Metrics::default()
        };
        let connected = Condition {
            health_percent: None,
            grid: Some(Grid::Connected),
        };
        assert_eq!(
            Condition::new(&partly, SignedDuration::ZERO),
            (connected, left(180))
        );
        let nothing = Condition::new(&Metrics::default(), SignedDuration::ZERO);
        assert_eq!(nothing, (Condition::default(), None));
    }

    #[test]
    fn device_states_are_read_from_the_database() {
        for (column, state) in [
            (Some("found"), DeviceState::Found),
            (Some("ip_changed"), DeviceState::Found),
            (Some("not_found"), DeviceState::NotFound),
            (Some("other_device_found"), DeviceState::OtherDeviceFound),
            (Some("a later version says this"), DeviceState::Unknown),
            (None, DeviceState::Unknown),
        ] {
            assert_eq!(DeviceState::from_column(column), state);
        }
    }

    #[test]
    fn a_schedule_is_shown_only_for_its_own_mode() {
        let hub = Hub::new(LiveTiming::default());
        let schedule = [2, 1, 0, 1, 1, 0, 0, 23, 59];
        let shown = |mode: Option<u8>, schedule: [u8; 9]| {
            let metrics = Metrics {
                operation_mode: mode.map(Into::into),
                mode_schedule: schedule.as_slice().try_into().ok(),
                ..Metrics::default()
            };
            let reading = crate::Reading {
                ts: second(0),
                metrics,
            };
            let timed = hub.timed(reading, SignedDuration::ZERO);
            Reading::new(&timed, &hub).schedule
        };
        let expected = Schedule {
            charge_start: "01:00".to_owned(),
            charge_stop: "01:01".to_owned(),
            discharge_start: "00:00".to_owned(),
            discharge_stop: "23:59".to_owned(),
        };
        assert_eq!(shown(Some(2), schedule), Some(expected.clone()));
        assert_eq!(shown(Some(3), schedule), None, "charging manually");
        assert_eq!(shown(None, schedule), None);
        // Two modes that are not known are not the same.
        let mut unknown = schedule;
        unknown[0] = 9;
        assert_eq!(shown(Some(9), unknown), Some(expected));
        assert_eq!(shown(Some(8), unknown), None);
    }
}
