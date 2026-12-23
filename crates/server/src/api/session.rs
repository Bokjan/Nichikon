//! Sessions of logged-in browsers.
//!
//! A session ends 90 days after it was last used. That time is written at most once an hour, and
//! the cookie is sent again at the same moment, so the browser and the database forget it together.

use std::sync::{Arc, Mutex, PoisonError};

use axum::{
    extract::FromRequestParts,
    http::{HeaderMap, HeaderValue, header, request::Parts},
};
use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx as _;
use sqlx::PgPool;
use tracing::warn;

use super::{
    account::Account,
    error::{ApiError, ErrorCode},
};
use crate::{UserId, server::AppState, token::SessionToken};

/// Name of the cookie. The prefix makes browsers insist on `Secure`, on `Path=/` and on having no
/// `Domain`, so that no other host of the same domain can set it.
pub const COOKIE: &str = "__Host-nichikon_session";
/// Browsers refuse the prefix without `Secure`.
const INSECURE_COOKIE: &str = "nichikon_session";

/// Time without use after which a session ends.
const LIFETIME: SignedDuration = SignedDuration::from_hours(90 * 24);
/// Time after which another use is written down.
const RENEWAL: SignedDuration = SignedDuration::from_hours(1);

/// How the cookie is written and read.
#[derive(Debug, Clone, Copy)]
pub struct Cookies {
    /// Whether the cookie also works over plain HTTP.
    pub insecure: bool,
}

impl Cookies {
    /// The value of `Set-Cookie` for a session that is used now.
    pub fn set(self, token: &SessionToken) -> HeaderValue {
        self.header(token.expose(), LIFETIME)
    }

    /// The value of `Set-Cookie` that makes the browser forget the session.
    pub fn clear(self) -> HeaderValue {
        self.header("", SignedDuration::ZERO)
    }

    /// The session of a request. `None` if there is none or the cookie cannot be one.
    pub fn read(self, headers: &HeaderMap) -> Option<SessionToken> {
        // Bytes, because the cookies of other programs on the same host may contain anything.
        headers
            .get_all(header::COOKIE)
            .iter()
            .flat_map(|value| value.as_bytes().split(|&b| b == b';'))
            // Only what may stand between two cookies. With all of Unicode's white space removed,
            // another host of the same domain could set one that looks like ours, since the name
            // that the browser checks for the prefix is a different one.
            .filter_map(|pair| {
                let pair = str::from_utf8(pair).ok()?;
                pair.trim_matches([' ', '\t']).split_once('=')
            })
            .find(|(name, _)| *name == self.name())
            .and_then(|(_, value)| SessionToken::parse(value))
    }

    fn name(self) -> &'static str {
        if self.insecure {
            INSECURE_COOKIE
        } else {
            COOKIE
        }
    }

    fn header(self, value: &str, lifetime: SignedDuration) -> HeaderValue {
        let name = self.name();
        let secure = if self.insecure { "" } else { "; Secure" };
        let seconds = lifetime.as_secs();
        let text =
            format!("{name}={value}; Path=/; Max-Age={seconds}; HttpOnly; SameSite=Strict{secure}");
        let mut header = HeaderValue::try_from(text).expect("all of it is ASCII");
        // Keeps it out of `Debug`.
        header.set_sensitive(true);
        header
    }
}

/// The user who sent a request. As an argument of a handler, it refuses requests without a valid
/// session.
pub struct CurrentUser {
    pub id: UserId,
    pub account: Account,
}

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, app: &AppState) -> Result<Self, ApiError> {
        let token = app
            .cookies
            .read(&parts.headers)
            .ok_or(ErrorCode::Unauthenticated)?;
        let now = app.clock.now();
        let session = find(&app.pool, &token, now)
            .await?
            .ok_or(ErrorCode::Unauthenticated)?;
        if now.duration_since(session.last_used_at) >= RENEWAL
            && renew(&app.pool, &token, now).await?
            && let Some(renewed) = parts.extensions.get::<RenewedCookie>()
        {
            renewed.put(app.cookies.set(&token));
        }
        Ok(session.user)
    }
}

/// Takes the cookie from where the session is checked to the response, which does not exist yet at
/// that time.
#[derive(Clone, Default)]
pub struct RenewedCookie(Arc<Mutex<Option<HeaderValue>>>);

impl RenewedCookie {
    fn put(&self, cookie: HeaderValue) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(cookie);
    }

    pub fn take(&self) -> Option<HeaderValue> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

struct Session {
    user: CurrentUser,
    last_used_at: Timestamp,
}

async fn find(
    pool: &PgPool,
    token: &SessionToken,
    now: Timestamp,
) -> sqlx::Result<Option<Session>> {
    let row = sqlx::query!(
        "SELECT u.id, u.username, u.is_admin, s.last_used_at
         FROM sessions s JOIN users u ON u.id = s.user_id
         WHERE s.token_hash = $1 AND s.last_used_at > $2",
        &token.hash(),
        (now - LIFETIME).to_sqlx()
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|row| Session {
        user: CurrentUser {
            id: UserId(row.id),
            account: Account {
                username: row.username,
                is_admin: row.is_admin,
            },
        },
        last_used_at: row.last_used_at.to_jiff(),
    }))
}

/// Writes down that a session is used now. Returns whether that was necessary: of several requests
/// at the same time, only one does it.
async fn renew(pool: &PgPool, token: &SessionToken, now: Timestamp) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "UPDATE sessions SET last_used_at = $2 WHERE token_hash = $1 AND last_used_at <= $3",
        &token.hash(),
        now.to_sqlx(),
        (now - RENEWAL).to_sqlx()
    )
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Creates a session. The one that the browser had before is deleted, since nobody can use it any
/// more once its cookie has been replaced. The user may have been deleted since the password was
/// checked, and then the login fails as for any unknown user.
pub async fn create(
    pool: &PgPool,
    user: UserId,
    now: Timestamp,
    replaced: Option<&SessionToken>,
) -> Result<SessionToken, ApiError> {
    let token = SessionToken::generate()?;
    let mut tx = pool.begin().await?;
    if let Some(replaced) = replaced {
        delete(&mut *tx, replaced).await?;
    }
    sqlx::query!(
        "INSERT INTO sessions (token_hash, user_id, created_at, last_used_at)
         VALUES ($1, $2, $3, $3)",
        &token.hash(),
        user.0,
        now.to_sqlx()
    )
    .execute(&mut *tx)
    .await
    .map_err(|error| match error.as_database_error() {
        Some(database) if database.is_foreign_key_violation() => {
            warn!("login refused: the user has just been deleted");
            ErrorCode::InvalidCredentials.into()
        }
        _ => ApiError::from(error),
    })?;
    tx.commit().await?;
    Ok(token)
}

/// Ends a session. It is no error if there is none.
pub async fn delete(
    connection: impl sqlx::PgExecutor<'_>,
    token: &SessionToken,
) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM sessions WHERE token_hash = $1", &token.hash())
        .execute(connection)
        .await?;
    Ok(())
}

/// Deletes the sessions that have expired. They are refused even before that.
pub async fn delete_expired(pool: &PgPool, now: Timestamp) -> sqlx::Result<()> {
    sqlx::query!(
        "DELETE FROM sessions WHERE last_used_at <= $1",
        (now - LIFETIME).to_sqlx()
    )
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECURE: Cookies = Cookies { insecure: false };
    const INSECURE: Cookies = Cookies { insecure: true };

    fn read(cookies: Cookies, headers: &[&[u8]]) -> Option<String> {
        let headers = headers
            .iter()
            .map(|value| (header::COOKIE, HeaderValue::from_bytes(value).unwrap()))
            .collect();
        cookies.read(&headers).map(|token| token.expose().into())
    }

    #[test]
    fn cookies_have_all_attributes() {
        let token = SessionToken::generate().unwrap();
        let value = token.expose();
        assert_eq!(
            SECURE.set(&token),
            format!(
                "__Host-nichikon_session={value}; Path=/; Max-Age=7776000; HttpOnly; \
                 SameSite=Strict; Secure"
            )
        );
        assert_eq!(
            INSECURE.set(&token),
            format!("nichikon_session={value}; Path=/; Max-Age=7776000; HttpOnly; SameSite=Strict")
        );
        assert_eq!(
            SECURE.clear(),
            "__Host-nichikon_session=; Path=/; Max-Age=0; HttpOnly; SameSite=Strict; Secure"
        );
        assert!(!format!("{:?}", SECURE.set(&token)).contains(value));
    }

    #[test]
    fn the_cookie_is_found_among_others() {
        let token = "0f".repeat(32);
        let own = format!("{COOKIE}={token}");
        let found = Some(token.clone());
        assert_eq!(read(SECURE, &[own.as_bytes()]), found);
        let others = [b"a=\xff; b; ", own.as_bytes(), b";c=d=e"].concat();
        assert_eq!(read(SECURE, &[&others]), found);
        assert_eq!(read(SECURE, &[b"a=b", own.as_bytes()]), found);
        assert_eq!(read(INSECURE, &[own.as_bytes()]), None, "other name");
    }

    #[test]
    fn other_white_space_belongs_to_the_name() {
        let own = format!("{COOKIE}={}", "0f".repeat(32));
        let planted = format!("{COOKIE}={}", "ab".repeat(32));
        for space in ['\u{a0}', '\u{85}', '\u{2000}', '\u{3000}'] {
            let planted = format!("{space}{planted}");
            assert_eq!(read(SECURE, &[planted.as_bytes()]), None);
            for both in [format!("{planted}; {own}"), format!("{own}; {planted}")] {
                assert_eq!(read(SECURE, &[both.as_bytes()]), Some("0f".repeat(32)));
            }
        }
        let padded = format!("a=b;\t {own} \t; c=d");
        assert_eq!(read(SECURE, &[padded.as_bytes()]), Some("0f".repeat(32)));
    }

    #[test]
    fn malformed_cookies_are_none() {
        let token = "0f".repeat(32);
        for wrong in [
            String::new(),
            COOKIE.to_owned(),
            format!("{COOKIE}="),
            format!("{COOKIE}={}", &token[1..]),
            format!("{COOKIE}={token}0"),
            format!("{COOKIE}={}", token.to_uppercase()),
            format!("nichikon_session={token}"),
            format!("x{COOKIE}={token}"),
        ] {
            assert_eq!(read(SECURE, &[wrong.as_bytes()]), None, "{wrong}");
        }
    }
}
