//! What only the owner of a home sees and changes: the credentials of its collectors, and its device.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use tracing::info;
use utoipa::ToSchema;

use super::{
    access::{self, OwnerAccess, parse_number},
    current::{self, ConnectionState, DeviceState},
    error::{ApiError, ErrorBody, ErrorCode},
    sites::NOBODY,
};
use crate::{
    CollectorId, SiteId,
    accounts::{self, Site},
    collector::device::{self, Switched},
    hub::{self, Refusal, SeenDevice, TimedReading},
    server::AppState,
};

/// What the owner of a home can see besides its readings.
#[derive(Serialize, ToSchema)]
pub struct SiteSettings {
    site: Site,
    /// Those that have not been revoked, the oldest first.
    credentials: Vec<Credential>,
    /// `null` until a collector has found one, and after it has been released.
    #[schema(required)]
    device: Option<Device>,
    /// Whether the home has ever had one. If not, the first one that a collector finds is registered without
    /// a question.
    had_device: bool,
    /// Set if the last device that a collector found does not become that of the home.
    #[schema(required)]
    refused_device: Option<RefusedDevice>,
    /// A device that a collector has found instead of that of the home. Not kept when the server is
    /// restarted, but collectors report it again.
    #[schema(required)]
    other_device: Option<OtherDevice>,
    /// The last connection that was refused, unless a collector has connected since. Not kept when the
    /// server is restarted, but collectors try again.
    #[schema(required)]
    refused_connection: Option<RefusedConnection>,
    /// Whether there is any reading of the home.
    has_reading: bool,
}

/// The credential of a collector, without its secret.
#[derive(Serialize, ToSchema)]
pub struct Credential {
    id: i64,
    name: String,
    #[schema(value_type = String, format = DateTime)]
    created_at: Timestamp,
    /// When a collector last connected with it or had a reading stored. `null` if none ever has.
    #[schema(required, value_type = Option<String>, format = DateTime)]
    last_seen_at: Option<Timestamp>,
    connection: ConnectionState,
    /// Version of the collector.
    #[schema(required)]
    version: Option<String>,
    /// What the collector has last said about the device.
    device: DeviceState,
}

/// The device of a home.
// Without `Debug`, because of the serial number.
#[derive(Serialize, ToSchema)]
pub struct Device {
    id: i64,
    #[schema(required)]
    product_code: Option<String>,
    #[schema(required)]
    serial_number: Option<String>,
    /// Since when it belongs to the home.
    #[schema(value_type = String, format = DateTime)]
    bound_at: Timestamp,
    /// Whether there is a reading from after that. Older ones may be of another device.
    has_reading: bool,
}

/// Why a device does not become that of the home.
#[derive(Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RefusedDevice {
    /// The home has a different one.
    OtherDevice,
    /// It belongs to another home. It is not said to which one.
    OtherSite,
}

/// A device that a collector has found, but that is not that of the home.
// Without `Debug`, because of the serial number.
#[derive(Serialize, ToSchema)]
pub struct OtherDevice {
    /// Names it in a request to register it.
    key: String,
    #[schema(required)]
    product_code: Option<String>,
    #[schema(required)]
    serial_number: Option<String>,
    /// Whether the home has had it before.
    was_registered: bool,
    registration: Registration,
}

/// Whether the owner can have such a device registered in place of the present one.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Registration {
    Possible,
    /// The collector is too old to be told, so what it remembers has to be deleted by hand.
    ByHand,
    /// Another collector still reads the present device.
    DeviceInUse,
    /// It belongs to another home. It is not said to which one.
    OtherSite,
}

/// The device to register.
#[derive(Deserialize, ToSchema)]
pub struct NewDevice {
    /// From `other_device` of the settings.
    key: String,
    /// Number of the device that it replaces, `null` if the home has none. If this is not true any
    /// more, nothing happens.
    // With this, leaving it out is an error and not the same as `null`.
    #[serde(deserialize_with = "Option::deserialize")]
    #[schema(required)]
    replaces: Option<i64>,
}

#[derive(Serialize, ToSchema)]
pub struct RefusedConnection {
    reason: RefusalReason,
    #[schema(value_type = String, format = DateTime)]
    at: Timestamp,
}

/// Why a collector could not connect.
#[derive(Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RefusalReason {
    TokenRevoked,
    /// It is too old for this server.
    CollectorTooOld,
    /// This server is too old for it.
    CollectorTooNew,
    /// Its clock and that of the server differ by more than a minute.
    ClockSkew,
}

impl From<Refusal> for RefusalReason {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::TokenRevoked => Self::TokenRevoked,
            Refusal::CollectorTooOld => Self::CollectorTooOld,
            Refusal::CollectorTooNew => Self::CollectorTooNew,
            Refusal::ClockSkew => Self::ClockSkew,
        }
    }
}

/// A credential to issue.
#[derive(Deserialize, ToSchema)]
pub struct NewCredential {
    /// To tell it from others. Without the space around it. One line, with something to see.
    #[schema(min_length = 1, max_length = 50)]
    name: String,
}

/// A new credential with its secret, which cannot be read again.
// Without `Debug`, because of the token.
#[derive(Serialize, ToSchema)]
pub struct IssuedCredential {
    id: i64,
    #[schema(format = Password)]
    token: String,
}

/// The settings of a home
///
/// Only for its owner.
#[utoipa::path(
    get,
    path = "/sites/{id}/settings",
    params(("id" = i64, Path, description = "Number of the site")),
    responses(
        (status = 200, description = "The settings", body = SiteSettings),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`not_owner`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if the user may not see the site", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn get_settings(
    State(app): State<AppState>,
    OwnerAccess(access): OwnerAccess,
) -> Result<Json<SiteSettings>, ApiError> {
    let site = access.site;
    let refusal = app.hub.last_refusal(site, app.clock.now());
    let credentials = credentials(&app, site).await?;
    let newest = current::newest(&app, site).await?;
    Ok(Json(SiteSettings {
        other_device: other_device(&app, site, &credentials).await?,
        credentials,
        had_device: device::had_any(&app.pool, site).await?,
        device: registered_device(&app, site, newest.as_deref()).await?,
        refused_device: refused_device(&app, site).await?,
        refused_connection: refusal.map(|(refusal, at)| RefusedConnection {
            reason: refusal.into(),
            at,
        }),
        has_reading: newest.is_some(),
        site: access.details(&app).await?,
    }))
}

async fn credentials(app: &AppState, site: SiteId) -> sqlx::Result<Vec<Credential>> {
    let rows = sqlx::query!(
        "SELECT id, name, created_at, last_seen_at, version, device_state FROM collectors
         WHERE site_id = $1 AND revoked_at IS NULL ORDER BY id",
        site.0
    )
    .fetch_all(&app.pool)
    .await?;
    // The presence is asked for last, so that a change in between is not missed.
    let credentials = rows.into_iter().map(|row| {
        let presence = app
            .hub
            .presence(CollectorId(row.id), row.last_seen_at.is_some());
        Credential {
            id: row.id,
            name: row.name,
            created_at: row.created_at.into(),
            last_seen_at: row.last_seen_at.map(Into::into),
            connection: presence.into(),
            version: row.version,
            device: DeviceState::from_column(row.device_state.as_deref()),
        }
    });
    Ok(credentials.collect())
}

async fn registered_device(
    app: &AppState,
    site: SiteId,
    newest: Option<&TimedReading>,
) -> sqlx::Result<Option<Device>> {
    let row = sqlx::query!(
        "SELECT id, product_code, serial_number, bound_at FROM devices
         WHERE site_id = $1 AND released_at IS NULL",
        site.0
    )
    .fetch_optional(&app.pool)
    .await?;
    Ok(row.map(|row| {
        let bound_at = row.bound_at.into();
        let time = app.clock.now().duration_since(bound_at);
        let is_after =
            |reading| SignedDuration::try_from(app.hub.age(reading)).is_ok_and(|age| age < time);
        Device {
            id: row.id,
            product_code: row.product_code,
            serial_number: row.serial_number,
            bound_at,
            has_reading: newest.is_some_and(is_after),
        }
    }))
}

/// `None` also if nothing speaks against the device any more. The collector then only has to report it
/// again.
async fn refused_device(app: &AppState, site: SiteId) -> sqlx::Result<Option<RefusedDevice>> {
    let row = sqlx::query!(
        r#"SELECT EXISTS (SELECT FROM devices d WHERE d.unique_id = s.refused_device
                          AND d.released_at IS NULL AND d.site_id <> s.id) AS "has_other_site!",
                  EXISTS (SELECT FROM devices d WHERE d.site_id = s.id
                          AND d.released_at IS NULL) AS "has_device!"
           FROM sites s WHERE s.id = $1 AND s.refused_device IS NOT NULL"#,
        site.0
    )
    .fetch_optional(&app.pool)
    .await?;
    Ok(row.and_then(|row| match row {
        row if row.has_other_site => Some(RefusedDevice::OtherSite),
        row if row.has_device => Some(RefusedDevice::OtherDevice),
        _ => None,
    }))
}

/// What the collectors of a site have reported.
struct Seen {
    /// One that is connected reads the device of the site.
    is_registered_in_use: bool,
    /// What the others have found instead, also shortly after they have lost the connection.
    others: Vec<hub::OtherDevice>,
}

fn seen(app: &AppState, collectors: impl IntoIterator<Item = i64>) -> Seen {
    let mut seen = Seen {
        is_registered_in_use: false,
        others: Vec::new(),
    };
    for id in collectors {
        match app.hub.seen_device(CollectorId(id)) {
            Some((SeenDevice::Registered, is_online)) => seen.is_registered_in_use |= is_online,
            // It is told what to do when it is back.
            Some((SeenDevice::Other(other), _)) => seen.others.push(other),
            None => {}
        }
    }
    seen
}

async fn other_device(
    app: &AppState,
    site: SiteId,
    credentials: &[Credential],
) -> sqlx::Result<Option<OtherDevice>> {
    let seen = seen(app, credentials.iter().map(|credential| credential.id));
    let mut found: Option<OtherDevice> = None;
    for other in seen.others {
        let owner = device::owner(&app.pool, &other.id).await?;
        let registration = match owner {
            // The collector only has to change to it.
            Some(owner) if owner == site => continue,
            Some(_) => Registration::OtherSite,
            None if seen.is_registered_in_use => Registration::DeviceInUse,
            None if other.is_read || other.can_switch => Registration::Possible,
            None => Registration::ByHand,
        };
        if found.is_none() || registration == Registration::Possible {
            let released = device::released_at(&app.pool, site, &other.id).await?;
            found = Some(OtherDevice {
                key: key_of(site, other.id.as_bytes()),
                was_registered: released.is_some(),
                product_code: other.product_code,
                serial_number: other.serial_number.map(|n| n.expose().to_owned()),
                registration,
            });
        }
        if registration == Registration::Possible {
            break;
        }
    }
    Ok(found)
}

/// Stands for the identification number of a device, which nobody needs to see.
fn key_of(site: SiteId, unique_id: &[u8]) -> String {
    let mut hash = Sha256::new();
    hash.update(site.0.to_be_bytes());
    hash.update(unique_id);
    hex::encode(&hash.finalize()[..16])
}

/// Issue a credential for a collector
///
/// The answer is the only place where its token can be read. A home can have ten credentials.
#[utoipa::path(
    post,
    path = "/sites/{id}/collectors",
    params(("id" = i64, Path, description = "Number of the site")),
    request_body = NewCredential,
    responses(
        (status = 201, description = "Issued", body = IssuedCredential),
        (status = 400, description = "`invalid_name` or `invalid_request`", body = ErrorBody),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`not_owner` or `forbidden_origin`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if the user may not see the site", body = ErrorBody),
        (status = 409, description = "`too_many_collectors`", body = ErrorBody),
        (status = 413, description = "`request_too_large`", body = ErrorBody),
        (status = 415, description = "`unsupported_media_type`", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn issue_credential(
    State(app): State<AppState>,
    OwnerAccess(access): OwnerAccess,
    Json(new): Json<NewCredential>,
) -> Result<(StatusCode, Json<IssuedCredential>), ApiError> {
    let (pool, site) = (app.pool.clone(), access.site);
    let issued = access::change(&app, async move {
        let (id, token) = accounts::create_collector(&pool, site, &new.name).await?;
        info!(site = site.0, collector = id.0, "token issued");
        let token = token.expose().to_owned();
        Ok((IssuedCredential { id: id.0, token }, NOBODY))
    });
    Ok((StatusCode::CREATED, Json(issued.await?)))
}

/// Revoke the credential of a collector
///
/// Its connection ends at once. Doing it twice is no error.
#[utoipa::path(
    delete,
    path = "/sites/{id}/collectors/{collector_id}",
    params(
        ("id" = i64, Path, description = "Number of the site"),
        ("collector_id" = i64, Path, description = "Number of the credential"),
    ),
    responses(
        (status = 204, description = "Revoked"),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`not_owner` or `forbidden_origin`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if the user may not see the site, or the credential belongs to another one", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn revoke_credential(
    State(app): State<AppState>,
    OwnerAccess(access): OwnerAccess,
    Path((_, collector)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let collector = CollectorId(parse_number(&collector).ok_or(ErrorCode::NotFound)?);
    let (app_, site) = (app.clone(), access.site);
    access::change(&app, async move {
        accounts::revoke_collector_of(&app_.pool, site, collector).await?;
        // Viewers are not shown any more what it said last.
        app_.hub.changed(site);
        Ok(((), NOBODY))
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Register another device for a home
///
/// For a device that has been replaced: the one that a collector has found takes the place of the present
/// one, and the collector is told to change to it. The readings of the old one stay. Nothing is ever
/// written to a device.
///
/// Doing it twice is no error. If the collector is not connected any more, it is told when it is again.
#[utoipa::path(
    post,
    path = "/sites/{id}/devices",
    params(("id" = i64, Path, description = "Number of the site")),
    request_body = NewDevice,
    responses(
        (status = 204, description = "Registered"),
        (status = 400, description = "`invalid_request`", body = ErrorBody),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`not_owner` or `forbidden_origin`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if the user may not see the site", body = ErrorBody),
        (status = 409, description = "`device_changed`: no collector reports this device any more, the home has another one than the one to be replaced, or a collector still reads that; `device_elsewhere`: it belongs to another home", body = ErrorBody),
        (status = 413, description = "`request_too_large`", body = ErrorBody),
        (status = 415, description = "`unsupported_media_type`", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn register_device(
    State(app): State<AppState>,
    OwnerAccess(access): OwnerAccess,
    Json(new): Json<NewDevice>,
) -> Result<StatusCode, ApiError> {
    let (app_, site) = (app.clone(), access.site);
    access::change(&app, async move {
        let app = app_;
        let collectors: Vec<_> = sqlx::query_scalar!(
            "SELECT id FROM collectors WHERE site_id = $1 AND revoked_at IS NULL ORDER BY id",
            site.0
        )
        .fetch_all(&app.pool)
        .await?;
        let others = seen(&app, collectors.iter().copied()).others;
        let is_wanted = |other: &hub::OtherDevice| key_of(site, other.id.as_bytes()) == new.key;
        let can_be_used = |other: &hub::OtherDevice| other.is_read || other.can_switch;
        let wanted = others
            .into_iter()
            .find(|other| is_wanted(other) && can_be_used(other));
        let Some(wanted) = wanted else {
            // The collector may have changed to it since the first time.
            let present = device::of_site(&app.pool, site).await?;
            return match present {
                Some(id) if key_of(site, &id) == new.key => Ok(((), NOBODY)),
                _ => Err(ErrorCode::DeviceChanged.into()),
            };
        };
        let is_in_use = || seen(&app, collectors).is_registered_in_use;
        let now = app.clock.now();
        let switched = device::switch(&app.pool, now, site, new.replaces, &wanted, is_in_use);
        match switched.await? {
            Switched::Done => {}
            Switched::NotAsExpected => return Err(ErrorCode::DeviceChanged.into()),
            Switched::OtherSite => return Err(ErrorCode::DeviceElsewhere.into()),
        }
        info!(site = site.0, "device replaced");
        app.hub.device_changed(site);
        Ok(((), NOBODY))
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Release the device of a home
///
/// For a device that is not that of the home, or has moved. It can then become that of another home. The
/// readings stay.
///
/// Collectors stop reading it and search for others. From now on no device is registered without a question:
/// what they find is in `other_device` of the settings. That is the same one if there is no other.
///
/// Doing it twice is no error, and never concerns the device that has taken its place.
#[utoipa::path(
    delete,
    path = "/sites/{id}/devices/{device_id}",
    params(
        ("id" = i64, Path, description = "Number of the site"),
        ("device_id" = i64, Path, description = "Number of the device"),
    ),
    responses(
        (status = 204, description = "Released"),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`not_owner` or `forbidden_origin`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if the user may not see the site, or the device belongs to another one", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn release_device(
    State(app): State<AppState>,
    OwnerAccess(access): OwnerAccess,
    Path((_, device)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let device = parse_number(&device).ok_or(ErrorCode::NotFound)?;
    let (app_, site) = (app.clone(), access.site);
    access::change(&app, async move {
        let now = app_.clock.now();
        accounts::release_device_of(&app_.pool, now, site, device).await?;
        info!(site = site.0, "device released");
        app_.hub.device_changed(site);
        Ok(((), NOBODY))
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
