//! Login, logout, and who is logged in.

use axum::{
    Json,
    extract::State,
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header},
};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};
use utoipa::ToSchema;

use super::{
    attempts::{Name, TooMany},
    error::{ApiError, ErrorBody, ErrorCode},
    session::{self, CurrentUser},
};
use crate::{UserId, accounts, server::AppState};

/// Who wants to log in.
// Without `Debug`, because of the password.
#[derive(Deserialize, ToSchema)]
pub struct Login {
    /// Not case sensitive.
    username: String,
    #[schema(format = Password)]
    password: String,
}

/// The logged-in user.
#[derive(Serialize, ToSchema)]
pub struct Account {
    pub username: String,
    /// May invite users to this server. Gives no access to other people's sites.
    pub is_admin: bool,
}

type SetCookie = [(HeaderName, HeaderValue); 1];

/// Log in
///
/// Always starts a new session. One that the browser had before ends.
#[utoipa::path(
    post,
    path = "/auth/login",
    request_body = Login,
    responses(
        (status = 200, description = "Logged in", body = Account, headers(
            ("Set-Cookie" = String, description = "The session")
        )),
        (status = 400, description = "`invalid_request`", body = ErrorBody),
        (status = 401, description = "`invalid_credentials`, also if there is no such user", body = ErrorBody),
        (status = 403, description = "`forbidden_origin`", body = ErrorBody),
        (status = 413, description = "`request_too_large`", body = ErrorBody),
        (status = 415, description = "`unsupported_media_type`", body = ErrorBody),
        (status = 429, description = "`too_many_attempts` with this user name", body = ErrorBody, headers(
            ("Retry-After" = u32, description = "Seconds until the next attempt is possible")
        )),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    ),
    security(())
)]
pub async fn login(
    State(app): State<AppState>,
    headers: HeaderMap,
    Json(login): Json<Login>,
) -> Result<(SetCookie, Json<Account>), ApiError> {
    // The name must not get into the log: people type passwords into this field.
    let username = login.username.to_lowercase();
    let name = Name::new(&username);
    let too_many = |TooMany(wait)| ApiError::too_many_attempts(wait);
    app.attempts.check(name).map_err(too_many)?;

    let user = accounts::credentials(&app.pool, &username).await?;
    let Some(turn) = app.passwords.turn().await else {
        warn!("login refused: too many at the same time");
        return Err(ErrorCode::Unavailable.into());
    };
    app.attempts.begin(name).map_err(too_many)?;
    let hash = user.as_ref().map(|user| user.password_hash.clone());
    let valid = turn.verify(login.password, hash).await?;
    let Some(user) = user.filter(|_| valid) else {
        warn!("login refused: wrong user name or password");
        return Err(ErrorCode::InvalidCredentials.into());
    };
    app.attempts.succeeded(name);

    let replaced = app.cookies.read(&headers);
    let id = UserId(user.id);
    let token = session::create(&app, id, replaced).await?;
    info!(user = id.0, "logged in");
    let account = Account {
        username: user.username,
        is_admin: user.is_admin,
    };
    Ok((
        [(header::SET_COOKIE, app.cookies.set(&token))],
        Json(account),
    ))
}

/// Log out
///
/// Also succeeds if nobody is logged in.
#[utoipa::path(
    post,
    path = "/auth/logout",
    responses(
        (status = 204, description = "Logged out", headers(
            ("Set-Cookie" = String, description = "Removes the session")
        )),
        (status = 403, description = "`forbidden_origin`", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    ),
    security((), ("session" = []))
)]
pub async fn logout(
    State(app): State<AppState>,
    headers: HeaderMap,
) -> Result<(StatusCode, SetCookie), ApiError> {
    if let Some(token) = app.cookies.read(&headers) {
        session::delete(&app, token).await?;
    }
    Ok((
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, app.cookies.clear())],
    ))
}

/// Who is logged in
#[utoipa::path(
    get,
    path = "/account",
    responses(
        (status = 200, description = "The user", body = Account),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn get_account(user: CurrentUser) -> Json<Account> {
    Json(user.account)
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, time::Duration};

    use axum::response::IntoResponse as _;
    use sqlx::postgres::PgPoolOptions;
    use tokio::time::Instant;

    use super::*;
    use crate::{
        Clock, ConnectionLimits, LiveTiming, LoginLimits,
        api::{Attempts, Cookies, Passwords, Streams},
        hub::Hub,
    };

    #[tokio::test(start_paused = true)]
    async fn a_name_at_the_limit_does_not_wait_for_its_turn() {
        let limits = LoginLimits {
            failures: 1,
            hashes: 0,
            ..LoginLimits::default()
        };
        let app = AppState {
            // Not needed, and nothing answers there.
            pool: PgPoolOptions::new()
                .connect_lazy("postgres://nobody@127.0.0.1:1/none")
                .unwrap(),
            hub: Hub::new(LiveTiming::default()),
            minutes: Default::default(),
            clock: Clock::default(),
            limits: ConnectionLimits::default(),
            cookies: Cookies { insecure: false },
            attempts: Arc::new(Attempts::new(limits)),
            passwords: Passwords::new(limits),
            streams: Arc::new(Streams::new(0)),
            shutdown: Default::default(),
            tasks: Default::default(),
        };
        app.attempts.begin(Name::new("alice")).unwrap();
        let started = Instant::now();
        let request = Login {
            username: "Alice".to_owned(),
            password: "made up password".to_owned(),
        };
        let answer = login(State(app), HeaderMap::new(), Json(request)).await;
        let response = answer.map(|_| ()).unwrap_err().into_response();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers()[header::RETRY_AFTER], "900");
        assert_eq!(started.elapsed(), Duration::ZERO);
    }
}
