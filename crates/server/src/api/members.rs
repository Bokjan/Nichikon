//! With whom a home is shared.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use jiff::Timestamp;
use serde::Serialize;
use tracing::info;
use utoipa::ToSchema;

use super::{
    access::{self, OwnerAccess, SiteAccess, parse_number},
    error::{ApiError, ErrorBody, ErrorCode},
};
use crate::{
    SiteId, UserId,
    accounts::{self, RoleEnd, Viewer},
    server::AppState,
};

#[derive(Serialize, ToSchema)]
pub struct Members {
    /// Those with whom the home is shared, without the owner. The first ones first.
    viewers: Vec<Member>,
}

/// Somebody who can see a home of somebody else.
#[derive(Serialize, ToSchema)]
pub struct Member {
    /// Number of the user.
    id: i64,
    username: String,
    /// When they accepted the invitation.
    #[schema(value_type = String, format = DateTime)]
    since: Timestamp,
}

impl From<Viewer> for Member {
    fn from(viewer: Viewer) -> Self {
        Self {
            id: viewer.id,
            username: viewer.username,
            since: viewer.since,
        }
    }
}

/// With whom a home is shared
///
/// Only for its owner. The others do not learn who else can see it.
#[utoipa::path(
    get,
    path = "/sites/{id}/members",
    params(("id" = i64, Path, description = "Number of the site")),
    responses(
        (status = 200, description = "The users, possibly none", body = Members),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`not_owner`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if the user may not see the site", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn list_members(
    State(app): State<AppState>,
    OwnerAccess(access): OwnerAccess,
) -> Result<Json<Members>, ApiError> {
    let viewers = accounts::viewers(&app.pool, access.site).await?;
    let viewers = viewers.into_iter().map(Member::from).collect();
    Ok(Json(Members { viewers }))
}

/// Stop sharing a home with a user
///
/// Only for its owner. What the user is watching ends at once.
#[utoipa::path(
    delete,
    path = "/sites/{id}/members/{user_id}",
    params(
        ("id" = i64, Path, description = "Number of the site"),
        ("user_id" = i64, Path, description = "Number of the user"),
    ),
    responses(
        (status = 204, description = "Not shared any more"),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`not_owner` or `forbidden_origin`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if the home is not shared with this user, or the user may not see the site", body = ErrorBody),
        (status = 409, description = "`owner_cannot_leave`", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn remove_member(
    State(app): State<AppState>,
    OwnerAccess(access): OwnerAccess,
    Path((_, user)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let user = parse_number(&user).ok_or(ErrorCode::NotFound)?;
    end_sharing(&app, access.site, UserId(user)).await
}

/// Leave a home of somebody else
///
/// The user cannot see it any more, until the owner invites them again.
#[utoipa::path(
    delete,
    path = "/sites/{id}/membership",
    params(("id" = i64, Path, description = "Number of the site")),
    responses(
        (status = 204, description = "Left"),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`forbidden_origin`", body = ErrorBody),
        (status = 404, description = "`not_found`, if the user cannot see the site, or not any more", body = ErrorBody),
        (status = 409, description = "`owner_cannot_leave`", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn leave_site(
    State(app): State<AppState>,
    access: SiteAccess,
) -> Result<StatusCode, ApiError> {
    end_sharing(&app, access.site, access.user.id).await
}

async fn end_sharing(app: &AppState, site: SiteId, user: UserId) -> Result<StatusCode, ApiError> {
    let pool = app.pool.clone();
    access::change(app, async move {
        match accounts::end_sharing(&pool, site, user).await? {
            RoleEnd::Ended => {
                info!(site = site.0, user = user.0, "sharing ended");
                Ok(((), [user]))
            }
            RoleEnd::IsOwner => Err(ErrorCode::OwnerCannotLeave.into()),
            RoleEnd::None => Err(ErrorCode::NotFound.into()),
        }
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
