use axum::{Json, extract::State};
use serde::Serialize;
use utoipa::ToSchema;

use super::{
    error::{ApiError, ErrorBody},
    session::CurrentUser,
};
use crate::{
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
