//! From when to when there is data.

use axum::{Json, extract::State};
use serde::Serialize;
use sqlx::PgPool;
use utoipa::ToSchema;

use super::{
    access::SiteAccess,
    error::{ApiError, ErrorBody},
};
use crate::{SiteId, server::AppState};

/// The days between which there is data. There can be days without any in between.
#[derive(Debug, Serialize, ToSchema)]
pub struct Extent {
    /// In the time zone of the site. `null` if there is no data yet.
    #[schema(required, value_type = Option<String>, format = Date)]
    pub first_day: Option<jiff::civil::Date>,
    /// `null` if there is no data yet.
    #[schema(required, value_type = Option<String>, format = Date)]
    last_day: Option<jiff::civil::Date>,
}

/// The first and the last day with data
#[utoipa::path(
    get,
    path = "/sites/{id}/extent",
    params(("id" = i64, Path, description = "Number of the site")),
    responses(
        (status = 200, description = "The days", body = Extent),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if the user may not see the site", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn get_extent(
    State(app): State<AppState>,
    access: SiteAccess,
) -> Result<Json<Extent>, ApiError> {
    Ok(Json(read(&app.pool, access.site).await?))
}

/// Quick, however much data there is.
pub async fn read(pool: &PgPool, site: SiteId) -> sqlx::Result<Extent> {
    // PostgreSQL finds each of them in the index, without reading the days in between.
    let row = sqlx::query!(
        "SELECT min(day) AS first_day, max(day) AS last_day FROM rollup_1d WHERE site_id = $1",
        site.0
    )
    .fetch_one(pool)
    .await?;
    Ok(Extent {
        first_day: row.first_day.map(|day| day.to_jiff()),
        last_day: row.last_day.map(|day| day.to_jiff()),
    })
}
