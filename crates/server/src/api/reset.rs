//! Links for a new password, see [`resets`].

use axum::{
    Json,
    extract::State,
    http::{HeaderMap, header},
};
use serde::{Deserialize, Serialize};
use tracing::warn;
use utoipa::ToSchema;

use super::{
    account::{PasswordSet, SetCookie},
    error::{ApiError, ErrorBody, ErrorCode},
    session::{self, Permission},
};
use crate::{LinkToken, UserId, accounts, resets, server::AppState};

/// What follows the `#` in a link for a new password.
// Without `Debug`, because of the token.
#[derive(Deserialize, ToSchema)]
pub struct ResetLink {
    #[schema(format = Password)]
    token: String,
}

/// For whom a link is.
#[derive(Serialize, ToSchema)]
pub struct ResetUser {
    username: String,
}

/// A link and the password that it is used for.
// Without `Debug`, because of both.
#[derive(Deserialize, ToSchema)]
pub struct PasswordReset {
    #[schema(format = Password)]
    token: String,
    /// At least 3 of upper case, lower case, digits and symbols, and nothing but printable ASCII without
    /// spaces.
    #[schema(format = Password, min_length = 8, max_length = 1024)]
    new_password: String,
}

/// Find out for whom a link is
///
/// Does not use it up.
#[utoipa::path(
    post,
    path = "/password-resets/lookup",
    request_body = ResetLink,
    responses(
        (status = 200, description = "The link is valid", body = ResetUser),
        (status = 400, description = "`invalid_request`", body = ErrorBody),
        (status = 403, description = "`forbidden_origin`", body = ErrorBody),
        (status = 404, description = "`invalid_link`, whatever the reason", body = ErrorBody),
        (status = 413, description = "`request_too_large`", body = ErrorBody),
        (status = 415, description = "`unsupported_media_type`", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    ),
    security(())
)]
pub async fn lookup_reset(
    State(app): State<AppState>,
    Json(link): Json<ResetLink>,
) -> Result<Json<ResetUser>, ApiError> {
    let (_, _, username) = find_reset(&app, &link.token).await?;
    Ok(Json(ResetUser { username }))
}

/// Set a new password with a link
///
/// Uses the link up, ends all sessions of the user, and logs this browser in. A session that it had
/// before ends, as with a login. Withdraws all invitations that the user has issued.
#[utoipa::path(
    post,
    path = "/password-resets/complete",
    request_body = PasswordReset,
    responses(
        (status = 200, description = "Changed and logged in", body = PasswordSet, headers(
            ("Set-Cookie" = String, description = "The session")
        )),
        (status = 400, description = "`password_too_short`, `password_too_long`, `password_too_simple`, `password_invalid_characters` or `invalid_request`", body = ErrorBody),
        (status = 403, description = "`forbidden_origin`", body = ErrorBody),
        (status = 404, description = "`invalid_link`, whatever the reason", body = ErrorBody),
        (status = 413, description = "`request_too_large`", body = ErrorBody),
        (status = 415, description = "`unsupported_media_type`", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    ),
    security(())
)]
pub async fn complete_reset(
    State(app): State<AppState>,
    headers: HeaderMap,
    Json(reset): Json<PasswordReset>,
) -> Result<(SetCookie, Json<PasswordSet>), ApiError> {
    accounts::check_password(&reset.new_password)?;
    // Before the hash, so that only those with a valid link can have one calculated. Nobody can guess
    // 256 bits, so the attempts are not counted.
    let (token, user, _) = find_reset(&app, &reset.token).await?;
    let Some(turn) = app.passwords.turn().await else {
        warn!("password not set with a link: too many at the same time");
        return Err(ErrorCode::Unavailable.into());
    };
    let new = turn.hash(reset.new_password).await?;

    let replaced = app.cookies.read(&headers);
    let permission = Permission::Link { token, replaced };
    let (session, set) = session::set_password(&app, user, new, permission).await?;
    Ok(([(header::SET_COOKIE, app.cookies.set(&session))], Json(set)))
}

async fn find_reset(app: &AppState, token: &str) -> Result<(LinkToken, UserId, String), ApiError> {
    let token = LinkToken::parse(token).ok_or(ErrorCode::InvalidLink)?;
    let found = resets::find(&app.pool, &token, app.clock.now()).await?;
    let (user, username) = found.ok_or(ErrorCode::InvalidLink)?;
    Ok((token, user, username))
}
