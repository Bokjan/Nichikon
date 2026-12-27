//! What is known of the collectors of a home: whether one is connected, and what it says about the device.
//!
//! Three rely on it and have to agree: what 「現在」 shows ([`api`](crate::api)), the events that are recorded
//! ([`events`](crate::events)), and what is told in notifications ([`notifier`](crate::notifier)).
//!
//! The database knows what collectors have said, and the [`hub`](crate::hub) which of them are connected.

use jiff::Timestamp;
use serde::Serialize;
use tokio::time::Instant;
use utoipa::ToSchema;

use crate::{
    CollectorId, SiteId,
    hub::{Hub, Presence},
    server::AppState,
};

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

/// What the database knows about a collector.
#[derive(Debug, Clone, Default)]
pub struct CollectorRow {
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
        let row = CollectorRow {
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
pub fn describe(hub: &Hub, rows: Vec<(CollectorId, CollectorRow)>) -> Combined {
    let rows = rows.into_iter().map(|(id, row)| {
        let presence = hub.presence(id, row.last_seen_at.is_some());
        (presence, row)
    });
    combine(&rows.collect::<Vec<_>>())
}

/// Describes all collectors of a site as if they were one.
fn combine(rows: &[(Presence, CollectorRow)]) -> Combined {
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
    use std::time::Duration;

    use super::*;

    fn second(second: i64) -> Timestamp {
        Timestamp::from_second(second).unwrap()
    }

    #[test]
    fn a_collector_that_is_connected_tells_about_the_device() {
        let row = |seen: Option<i64>, state: Option<(&str, i64)>| CollectorRow {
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
            let row = CollectorRow::default;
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
}
