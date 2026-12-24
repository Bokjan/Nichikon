//! Login, logout, who is logged in, and the password.

use axum::{
    Json,
    extract::State,
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header},
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};
use utoipa::ToSchema;

use super::{
    attempts::Name,
    error::{ApiError, ErrorBody, ErrorCode},
    session::{self, CurrentUser, Permission},
};
use crate::{UserId, accounts, client::Client, server::AppState};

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
    /// When the present password was set.
    #[schema(value_type = String, format = DateTime)]
    pub password_set_at: Timestamp,
    /// Whether that was done with a link of an administrator. If the user knows nothing of it, somebody else
    /// has been in the account.
    pub password_set_with_link: bool,
}

/// What a new password has changed.
#[derive(Serialize, ToSchema)]
pub struct PasswordSet {
    pub account: Account,
    /// How many invitations of the user have been withdrawn that could still have been used.
    #[schema(minimum = 0)]
    pub withdrawn_invitations: usize,
    /// The same for links with which others could have set a new password. Only administrators issue those.
    #[schema(minimum = 0)]
    pub withdrawn_resets: usize,
}

/// The present password and the one that replaces it.
// Without `Debug`, because of the passwords.
#[derive(Deserialize, ToSchema)]
pub struct PasswordChange {
    #[schema(format = Password)]
    current_password: String,
    /// At least 3 of upper case, lower case, digits and symbols, and nothing but printable ASCII without
    /// spaces.
    #[schema(format = Password, min_length = 8, max_length = 1024)]
    new_password: String,
}

/// How many logins have been ended.
#[derive(Serialize, ToSchema)]
pub struct EndedSessions {
    /// Without those that had expired.
    #[schema(minimum = 0)]
    ended: usize,
}

pub type SetCookie = [(HeaderName, HeaderValue); 1];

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
        (status = 429, description = "`too_many_attempts` with this user name or from this address", body = ErrorBody, headers(
            ("Retry-After" = u32, description = "Seconds until the next attempt is possible")
        )),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    ),
    security(())
)]
pub async fn login(
    State(app): State<AppState>,
    client: Client,
    headers: HeaderMap,
    Json(login): Json<Login>,
) -> Result<(SetCookie, Json<Account>), ApiError> {
    // The name must not get into the log: people type passwords into this field.
    let username = login.username.to_lowercase();
    let name = Name::new(&username);
    let address = client.counted().map(Name::at);
    let refused = |reason: &str| {
        if app.refused_logins.has_room() {
            warn!(address = %client.address, "login refused: {reason}");
        }
    };
    let too_many = |error| {
        refused("too many wrong passwords");
        ApiError::from(error)
    };
    if let Some(address) = address {
        app.address_attempts.check(address).map_err(too_many)?;
    }
    app.attempts.check(name).map_err(too_many)?;

    let user = accounts::credentials(&app.pool, &username).await?;
    let Some(turn) = app.passwords.turn().await else {
        refused("too many at the same time");
        return Err(ErrorCode::Unavailable.into());
    };
    if let Some(address) = address {
        app.address_attempts.begin(address).map_err(too_many)?;
    }
    // From here on, this attempt counts for the address until it turns out not to be a failure.
    let not_failed = || {
        if let Some(address) = address {
            app.address_attempts.take_back(address);
        }
    };
    if let Err(error) = app.attempts.begin(name) {
        not_failed();
        return Err(too_many(error));
    }
    let hash = user.as_ref().map(|user| user.password_hash.clone());
    let valid = turn.verify(login.password, hash).await?;
    let Some(user) = user.filter(|_| valid) else {
        refused("wrong user name or password");
        return Err(ErrorCode::InvalidCredentials.into());
    };
    app.attempts.succeeded(name);
    not_failed();

    let replaced = app.cookies.read(&headers);
    let id = UserId(user.id);
    let token = session::create(&app, id, user.password_hash, replaced).await?;
    info!(user = id.0, "logged in");
    let account = Account {
        username: user.username,
        is_admin: user.is_admin,
        password_set_at: user.password_set_at,
        password_set_with_link: user.password_set_with_link,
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

/// Change the password
///
/// Ends all other sessions of the user, and replaces the one of this browser by a new one. Withdraws all
/// invitations that the user has issued.
#[utoipa::path(
    post,
    path = "/account/password",
    request_body = PasswordChange,
    responses(
        (status = 200, description = "Changed", body = PasswordSet, headers(
            ("Set-Cookie" = String, description = "The new session")
        )),
        (status = 400, description = "`password_too_short`, `password_too_long`, `password_too_simple`, `password_invalid_characters` or `invalid_request`", body = ErrorBody),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`wrong_password`, if the present one is a different one, or `forbidden_origin`", body = ErrorBody),
        (status = 413, description = "`request_too_large`", body = ErrorBody),
        (status = 415, description = "`unsupported_media_type`", body = ErrorBody),
        (status = 429, description = "`too_many_attempts` with a wrong password", body = ErrorBody, headers(
            ("Retry-After" = u32, description = "Seconds until the next attempt is possible")
        )),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn change_password(
    State(app): State<AppState>,
    user: CurrentUser,
    Json(change): Json<PasswordChange>,
) -> Result<(SetCookie, Json<PasswordSet>), ApiError> {
    accounts::check_password(&change.new_password)?;
    let name = Name::of(user.id);
    app.password_attempts.check(name)?;

    let hash = accounts::password_hash(&app.pool, user.id).await?;
    let Some(turn) = app.passwords.turn().await else {
        warn!("change of a password refused: too many at the same time");
        return Err(ErrorCode::Unavailable.into());
    };
    app.password_attempts.begin(name)?;
    let new = turn.replace(change.current_password, hash, change.new_password);
    let Some(new) = new.await? else {
        warn!(
            user = user.id.0,
            "change of a password refused: wrong password"
        );
        return Err(ErrorCode::WrongPassword.into());
    };
    // Already here, because the database can still fail.
    app.password_attempts.succeeded(name);

    let permission = Permission::Session(user.session);
    let (token, set) = session::set_password(&app, user.id, new, permission).await?;
    Ok(([(header::SET_COOKIE, app.cookies.set(&token))], Json(set)))
}

/// Log out all other browsers
///
/// The session of this one goes on.
#[utoipa::path(
    delete,
    path = "/account/sessions",
    responses(
        (status = 200, description = "How many there were", body = EndedSessions),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`forbidden_origin`", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn end_other_sessions(
    State(app): State<AppState>,
    user: CurrentUser,
) -> Result<Json<EndedSessions>, ApiError> {
    let ended = session::end_others(&app, user.id, user.session).await?;
    Ok(Json(EndedSessions { ended }))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::response::IntoResponse as _;
    use tokio::time::Instant;

    use super::*;
    use crate::{LoginLimits, token::SessionToken};

    /// Allows one wrong password and calculates no hashes.
    fn app() -> AppState {
        AppState::without_database(LoginLimits {
            failures: 1,
            hashes: 0,
            ..LoginLimits::default()
        })
    }

    fn client() -> Client {
        Client::at("192.0.2.1".parse().unwrap())
    }

    fn assert_refused_at_once<T>(answer: Result<T, ApiError>, started: Instant) {
        let response = answer.map(|_| ()).unwrap_err().into_response();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers()[header::RETRY_AFTER], "900");
        assert_eq!(started.elapsed(), Duration::ZERO);
    }

    #[tokio::test(start_paused = true)]
    async fn a_name_at_the_limit_does_not_wait_for_its_turn() {
        let app = app();
        app.attempts.begin(Name::new("alice")).unwrap();
        let started = Instant::now();
        let request = Login {
            username: "Alice".to_owned(),
            password: "made up password".to_owned(),
        };
        let answer = login(State(app), client(), HeaderMap::new(), Json(request)).await;
        assert_refused_at_once(answer, started);
    }

    #[tokio::test(start_paused = true)]
    async fn neither_does_an_address_at_the_limit() {
        let app = AppState::without_database(LoginLimits {
            failures_per_address: 1,
            hashes: 0,
            ..LoginLimits::default()
        });
        let address = Name::at(client().counted().unwrap());
        app.address_attempts.begin(address).unwrap();
        let started = Instant::now();
        let request = Login {
            username: "alice".to_owned(),
            password: "made up password".to_owned(),
        };
        let answer = login(State(app), client(), HeaderMap::new(), Json(request)).await;
        assert_refused_at_once(answer, started);
    }

    #[tokio::test(start_paused = true)]
    async fn neither_does_a_user_who_changes_the_password() {
        let app = app();
        app.password_attempts.begin(Name::of(UserId(1))).unwrap();
        let started = Instant::now();
        let user = CurrentUser {
            id: UserId(1),
            session: SessionToken::generate().unwrap(),
            account: Account {
                username: "alice".to_owned(),
                is_admin: false,
                password_set_at: Timestamp::UNIX_EPOCH,
                password_set_with_link: false,
            },
        };
        let request = PasswordChange {
            current_password: "made up password".to_owned(),
            new_password: "Another-password".to_owned(),
        };
        let answer = change_password(State(app), user, Json(request)).await;
        assert_refused_at_once(answer, started);
    }
}
