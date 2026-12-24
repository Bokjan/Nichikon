//! What only the owner of a home sees and changes: the credentials of its collectors, and its device.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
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
    hub::Refusal,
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
    /// Set if the last device that a collector found does not become that of the home.
    #[schema(required)]
    refused_device: Option<RefusedDevice>,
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
    let refusal = app.hub.last_refusal(site);
    Ok(Json(SiteSettings {
        credentials: credentials(&app, site).await?,
        device: device(&app, site).await?,
        refused_device: refused_device(&app, site).await?,
        refused_connection: refusal.map(|(refusal, at)| RefusedConnection {
            reason: refusal.into(),
            at,
        }),
        has_reading: current::newest(&app, site).await?.is_some(),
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

async fn device(app: &AppState, site: SiteId) -> sqlx::Result<Option<Device>> {
    let row = sqlx::query!(
        "SELECT id, product_code, serial_number, bound_at FROM devices
         WHERE site_id = $1 AND released_at IS NULL",
        site.0
    )
    .fetch_optional(&app.pool)
    .await?;
    Ok(row.map(|row| Device {
        id: row.id,
        product_code: row.product_code,
        serial_number: row.serial_number,
        bound_at: row.bound_at.into(),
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

/// Release the device of a home
///
/// For a device that has been replaced or has moved. The next one that a collector finds becomes that of
/// the home, and this one can become that of another home. The readings stay.
///
/// Refused while a collector of the home is connected, because that would bind the same device again.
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
        (status = 409, description = "`collector_connected`", body = ErrorBody),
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
        let is_allowed = || !app_.hub.is_online(site);
        if !accounts::release_device_of(&app_.pool, site, device, is_allowed).await? {
            return Err(ErrorCode::CollectorConnected.into());
        }
        info!(site = site.0, "device released");
        Ok(((), NOBODY))
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
