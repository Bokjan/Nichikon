//! What administrators do for this server: its users, invitations to it, and links for a new password.
//!
//! Nothing here says anything about a home. But an administrator can get into any account with a link for a
//! new password, and nothing prevents that. The only trace is that the user is logged out everywhere, and that
//! the password that they know does not work any more. They need another link then, so their account says that
//! the password was set with a link in either case. Whoever thinks that they have forgotten it does not notice.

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
    access::{self, AdminAccess, parse_number},
    error::{ApiError, ErrorBody, ErrorCode},
    invitations::{self, Invitations, IssuedInvitation, NewInvitation},
    session,
    sites::NOBODY,
};
use crate::{
    UserId,
    accounts::{self, UserInfo},
    invitations::Scope,
    resets,
    server::AppState,
};

#[derive(Serialize, ToSchema)]
pub struct Users {
    /// In the order of their numbers.
    users: Vec<User>,
}

/// A user, as administrators see them. Without anything about homes.
#[derive(Serialize, ToSchema)]
pub struct User {
    id: i64,
    username: String,
    is_admin: bool,
    #[schema(value_type = String, format = DateTime)]
    created_at: Timestamp,
    /// User name of the one whose invitation it was. `null` if the account was created with a command.
    #[schema(required)]
    invited_by: Option<String>,
}

impl From<UserInfo> for User {
    fn from(user: UserInfo) -> Self {
        Self {
            id: user.id,
            username: user.username,
            is_admin: user.is_admin,
            created_at: user.created_at,
            invited_by: user.invited_by,
        }
    }
}

/// A new link for a password, with its secret, which cannot be read again.
// Without `Debug`, because of the token.
#[derive(Serialize, ToSchema)]
pub struct IssuedReset {
    /// Belongs behind the `#` in the address of the page `/password-reset`.
    #[schema(format = Password)]
    token: String,
    #[schema(value_type = String, format = DateTime)]
    expires_at: Timestamp,
}

/// All users
///
/// Only for administrators.
#[utoipa::path(
    get,
    path = "/admin/users",
    responses(
        (status = 200, description = "The users", body = Users),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`not_admin`", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn list_users(
    State(app): State<AppState>,
    AdminAccess(_): AdminAccess,
) -> Result<Json<Users>, ApiError> {
    let users = accounts::list_users(&app.pool).await?;
    let users = users.into_iter().map(User::from).collect();
    Ok(Json(Users { users }))
}

/// Issue a link for a new password
///
/// Only for administrators. The answer is the only place where the token of the link can be read. It works
/// once and for 24 hours, and replaces the former one. A new password of the administrator withdraws it. Until
/// it is used, nothing changes for the user.
#[utoipa::path(
    post,
    path = "/admin/users/{id}/password-reset",
    params(("id" = i64, Path, description = "Number of the user")),
    responses(
        (status = 201, description = "Issued", body = IssuedReset),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`not_admin` or `forbidden_origin`", body = ErrorBody),
        (status = 404, description = "`not_found`", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn issue_reset(
    State(app): State<AppState>,
    AdminAccess(admin): AdminAccess,
    Path(user): Path<String>,
) -> Result<(StatusCode, Json<IssuedReset>), ApiError> {
    let user = parse_number(&user).ok_or(ErrorCode::NotFound)?;
    let (pool, now) = (app.pool.clone(), app.clock.now());
    let issued = access::change(&app, async move {
        let mut tx = pool.begin().await?;
        let (token, expires_at) = resets::issue(&mut tx, UserId(user), Some(admin.id), now).await?;
        // As with an invitation: a new password may just have ended the session.
        if !session::is_valid(&mut *tx, &admin.session, now).await? {
            return Err(ErrorCode::Unauthenticated.into());
        }
        tx.commit().await?;
        // So that it can be found out later who has let somebody into an account.
        info!(user, by = admin.id.0, "link for a new password issued");
        let token = token.expose().to_owned();
        Ok((IssuedReset { token, expires_at }, NOBODY))
    });
    Ok((StatusCode::CREATED, Json(issued.await?)))
}

/// The invitations to this server
///
/// Only for administrators, who see those of each other as well.
#[utoipa::path(
    get,
    path = "/admin/invitations",
    responses(
        (status = 200, description = "Those that can still be used, possibly none", body = Invitations),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`not_admin`", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn list_invitations(
    State(app): State<AppState>,
    AdminAccess(_): AdminAccess,
) -> Result<Json<Invitations>, ApiError> {
    invitations::list(&app, Scope::Server).await
}

/// Invite somebody to this server
///
/// Only for administrators. The answer is the only place where the token of the link can be read. It works
/// once and for seven days. Every administrator can have 20 open invitations.
#[utoipa::path(
    post,
    path = "/admin/invitations",
    request_body = NewInvitation,
    responses(
        (status = 201, description = "Issued", body = IssuedInvitation),
        (status = 400, description = "`invalid_name`, if the note is not fit, or `invalid_request`", body = ErrorBody),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`not_admin` or `forbidden_origin`", body = ErrorBody),
        (status = 409, description = "`too_many_invitations`", body = ErrorBody),
        (status = 413, description = "`request_too_large`", body = ErrorBody),
        (status = 415, description = "`unsupported_media_type`", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn invite_to_server(
    State(app): State<AppState>,
    AdminAccess(admin): AdminAccess,
    Json(new): Json<NewInvitation>,
) -> Result<(StatusCode, Json<IssuedInvitation>), ApiError> {
    invitations::issue(&app, Scope::Server, admin, new).await
}

/// Withdraw an invitation to this server
///
/// Only for administrators, also if another one has issued it.
#[utoipa::path(
    delete,
    path = "/admin/invitations/{invitation_id}",
    params(("invitation_id" = i64, Path, description = "Number of the invitation")),
    responses(
        (status = 204, description = "Withdrawn"),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`not_admin` or `forbidden_origin`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if it has been used", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn withdraw_invitation(
    State(app): State<AppState>,
    AdminAccess(_): AdminAccess,
    Path(invitation): Path<String>,
) -> Result<StatusCode, ApiError> {
    invitations::withdraw(&app, Scope::Server, &invitation).await
}
