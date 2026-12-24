use axum::{Json, extract::State, http::StatusCode};
use serde::{Deserialize, Serialize};
use tracing::info;
use utoipa::ToSchema;

use super::{
    access::{self, OwnerAccess},
    error::{ApiError, ErrorBody},
    session::CurrentUser,
};
use crate::{
    UserId,
    accounts::{self, Site},
    server::AppState,
};

#[derive(Serialize, ToSchema)]
pub struct Sites {
    /// In the order of their numbers.
    sites: Vec<Site>,
}

/// The sites that the user may see
///
/// Being an administrator makes no difference.
#[utoipa::path(
    get,
    path = "/sites",
    responses(
        (status = 200, description = "The sites, possibly none", body = Sites),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn list_sites(
    State(app): State<AppState>,
    user: CurrentUser,
) -> Result<Json<Sites>, ApiError> {
    let sites = accounts::sites_of(&app.pool, user.id).await?;
    Ok(Json(Sites { sites }))
}

/// Whom a change concerns that takes no access away.
pub const NOBODY: [UserId; 0] = [];

/// A home to add.
#[derive(Deserialize, ToSchema)]
pub struct NewSite {
    /// Without the space around it. One line, with something to see.
    #[schema(min_length = 1, max_length = 50)]
    name: String,
    /// IANA name of the time zone that decides where a day starts. Cannot be changed later.
    #[schema(example = "Asia/Tokyo")]
    timezone: String,
}

/// A new name for a home.
#[derive(Deserialize, ToSchema)]
pub struct SiteName {
    /// Without the space around it. One line, with something to see.
    #[schema(min_length = 1, max_length = 50)]
    name: String,
}

/// Add a home
///
/// It belongs to the user. Every user can have ten, each with a name of its own.
#[utoipa::path(
    post,
    path = "/sites",
    request_body = NewSite,
    responses(
        (status = 201, description = "Added", body = Site),
        (status = 400, description = "`invalid_name`, `invalid_timezone` or `invalid_request`", body = ErrorBody),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`forbidden_origin`", body = ErrorBody),
        (status = 409, description = "`name_taken` by another home of the user, or `too_many_sites`", body = ErrorBody),
        (status = 413, description = "`request_too_large`", body = ErrorBody),
        (status = 415, description = "`unsupported_media_type`", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn create_site(
    State(app): State<AppState>,
    user: CurrentUser,
    Json(new): Json<NewSite>,
) -> Result<(StatusCode, Json<Site>), ApiError> {
    let pool = app.pool.clone();
    let site = access::change(&app, async move {
        let site = accounts::add_site(&pool, user.id, &new.name, &new.timezone).await?;
        info!(user = user.id.0, site = site.id, "site added");
        Ok((site, NOBODY))
    });
    Ok((StatusCode::CREATED, Json(site.await?)))
}

/// Rename a home
///
/// For everybody who sees it.
#[utoipa::path(
    patch,
    path = "/sites/{id}",
    params(("id" = i64, Path, description = "Number of the site")),
    request_body = SiteName,
    responses(
        (status = 200, description = "Renamed", body = Site),
        (status = 400, description = "`invalid_name` or `invalid_request`", body = ErrorBody),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`not_owner` or `forbidden_origin`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if the user may not see the site", body = ErrorBody),
        (status = 409, description = "`name_taken` by another home of the user", body = ErrorBody),
        (status = 413, description = "`request_too_large`", body = ErrorBody),
        (status = 415, description = "`unsupported_media_type`", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn rename_site(
    State(app): State<AppState>,
    OwnerAccess(access): OwnerAccess,
    Json(new): Json<SiteName>,
) -> Result<Json<Site>, ApiError> {
    let pool = app.pool.clone();
    let site = access::change(&app, async move {
        let site = accounts::rename_site(&pool, access.user.id, access.site, &new.name).await?;
        info!(site = site.id, "site renamed");
        Ok((site, NOBODY))
    });
    Ok(Json(site.await?))
}
