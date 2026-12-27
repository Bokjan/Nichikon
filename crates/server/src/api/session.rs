//! Sessions of logged-in browsers.
//!
//! A session ends 90 days after it was last used. That time is written at most once an hour, and
//! the cookie is sent again at the same moment, so the browser and the database forget it together.
//!
//! # A new password
//!
//! It ends all sessions of the user ([`set_password`]). To miss none, whatever adds one or ends all of
//! a user first locks the row of the user, and the sessions only after that. So a login either is
//! complete before the change, which then ends its session, or sees that its password does not count any
//! more.
//!
//! With a link, the browser may also have had a session of somebody else, which ends too. Two such
//! changes could each wait for a session that the other one has deleted, so the rows of both users are
//! locked, in the order of their numbers. The clean-up ([`delete_expired`]) locks no users, and never
//! waits for a session.
//!
//! A new password also withdraws the invitations of the user, so that nobody who has been in the account
//! keeps a way in. Whoever issues one locks the row of the user as well, and looks after that whether the
//! session is still there.
//!
//! Whoever accepts an invitation (`api::invitations`) locks it, and then the session that the browser had. So
//! a new password takes the invitations before the sessions. The session that is added is that of a user who
//! is new, whom nobody else can know.

use std::sync::{Arc, Mutex, PoisonError};

use axum::{
    extract::{FromRequestParts, OptionalFromRequestParts},
    http::{HeaderMap, HeaderValue, header, request::Parts},
};
use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx as _;
use sqlx::{PgConnection, PgExecutor, PgPool};
use tracing::{info, warn};

use super::{
    access,
    account::{Account, PasswordSet},
    attempts::Name,
    error::{ApiError, ErrorCode},
};
use crate::{LinkToken, UserId, invitations, resets, server::AppState, token::SessionToken};

/// Name of the cookie. The prefix makes browsers insist on `Secure`, on `Path=/` and on having no
/// `Domain`, so that no other host of the same domain can set it.
pub const COOKIE: &str = "__Host-nichikon_session";
/// Browsers refuse the prefix without `Secure`.
const INSECURE_COOKIE: &str = "nichikon_session";

/// Time without use after which a session ends.
const LIFETIME: SignedDuration = SignedDuration::from_hours(90 * 24);
/// Time after which another use is written down.
const RENEWAL: SignedDuration = SignedDuration::from_hours(1);

/// The last use of a session that is valid at this time has to be later than this.
pub fn used_after(now: Timestamp) -> Timestamp {
    now - LIFETIME
}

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

    /// The name of the cookie.
    pub fn name(self) -> &'static str {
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
///
/// As an `Option`, it accepts them too. Nobody is logged in then.
pub struct CurrentUser {
    pub id: UserId,
    /// To check later whether the session still exists.
    pub session: SessionToken,
    pub account: Account,
}

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, app: &AppState) -> Result<Self, ApiError> {
        let user = Self::find(parts, app).await?;
        user.ok_or(ErrorCode::Unauthenticated.into())
    }
}

impl OptionalFromRequestParts<AppState> for CurrentUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        app: &AppState,
    ) -> Result<Option<Self>, ApiError> {
        Self::find(parts, app).await
    }
}

impl CurrentUser {
    async fn find(parts: &Parts, app: &AppState) -> Result<Option<Self>, ApiError> {
        let Some(token) = app.cookies.read(&parts.headers) else {
            return Ok(None);
        };
        let now = app.clock.now();
        let Some(session) = find(&app.pool, &token, now).await? else {
            return Ok(None);
        };
        if now.duration_since(session.last_used_at) >= RENEWAL
            && renew(&app.pool, &token, now).await?
            && let Some(renewed) = parts.extensions.get::<RenewedCookie>()
        {
            renewed.put(app.cookies.set(&token));
        }
        Ok(Some(Self {
            id: session.user,
            session: token,
            account: session.account,
        }))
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
    user: UserId,
    account: Account,
    last_used_at: Timestamp,
}

async fn find(
    connection: impl PgExecutor<'_>,
    token: &SessionToken,
    now: Timestamp,
) -> sqlx::Result<Option<Session>> {
    let row = sqlx::query!(
        "SELECT u.id, u.username, u.is_admin, u.password_set_at, u.password_set_with_link,
                s.last_used_at
         FROM sessions s JOIN users u ON u.id = s.user_id
         WHERE s.token_hash = $1 AND s.last_used_at > $2",
        &token.hash(),
        used_after(now).to_sqlx()
    )
    .fetch_optional(connection)
    .await?;
    Ok(row.map(|row| Session {
        user: UserId(row.id),
        account: Account {
            username: row.username,
            is_admin: row.is_admin,
            password_set_at: row.password_set_at.into(),
            password_set_with_link: row.password_set_with_link,
        },
        last_used_at: row.last_used_at.to_jiff(),
    }))
}

/// Whether a session that has been valid still is. Does not count as using it.
pub async fn is_valid(
    connection: impl PgExecutor<'_>,
    token: &SessionToken,
    now: Timestamp,
) -> sqlx::Result<bool> {
    Ok(find(connection, token, now).await?.is_some())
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

/// Creates a session after a login. The one that the browser had before is deleted, since nobody can use
/// it any more once its cookie has been replaced.
///
/// `password_hash` is what the password has been compared with. If the user has another one by now, or has
/// been deleted, the login fails as for a wrong password.
pub async fn create(
    app: &AppState,
    user: UserId,
    password_hash: String,
    replaced: Option<SessionToken>,
) -> Result<SessionToken, ApiError> {
    let (pool, now) = (app.pool.clone(), app.clock.now());
    access::change(app, async move {
        let mut tx = pool.begin().await?;
        // Waits for a change that is under way, and makes the next one wait.
        let is_current = sqlx::query_scalar!(
            "SELECT id FROM users WHERE id = $1 AND password_hash = $2 FOR SHARE",
            user.0,
            password_hash
        )
        .fetch_optional(&mut *tx)
        .await?
        .is_some();
        if !is_current {
            warn!("login refused: the password has just been changed, or the user deleted");
            return Err(ErrorCode::InvalidCredentials.into());
        }
        let (token, logged_out) = start(&mut tx, user, now, replaced).await?;
        tx.commit().await?;
        Ok((token, logged_out))
    })
    .await
}

/// Starts a session as part of something bigger, in place of the one that the browser had. Returns also whose
/// that was. What has to be locked before is said at the top.
pub async fn start(
    connection: &mut PgConnection,
    user: UserId,
    now: Timestamp,
    replaced: Option<SessionToken>,
) -> Result<(SessionToken, Option<UserId>), ApiError> {
    let logged_out = match replaced {
        Some(replaced) => delete_row(&mut *connection, &replaced).await?,
        None => None,
    };
    let token = SessionToken::generate()?;
    sqlx::query!(
        "INSERT INTO sessions (token_hash, user_id, created_at, last_used_at)
         VALUES ($1, $2, $3, $3)",
        &token.hash(),
        user.0,
        now.to_sqlx()
    )
    .execute(connection)
    .await?;
    Ok((token, logged_out))
}

/// What entitles somebody to set a new password.
pub enum Permission {
    /// The session in which the present password has been given.
    Session(SessionToken),
    /// A link for the user. The browser may have had a session before, also one of somebody else.
    Link {
        token: LinkToken,
        replaced: Option<SessionToken>,
    },
}

/// Sets a new password, ends all sessions of the user, withdraws the links that they have issued, and starts a
/// new session for the browser that has asked for it. All of it or nothing.
///
/// This is the only way to change a password. Whoever could do so has shown who they are, so the failures
/// that have been counted for the user are forgotten.
pub async fn set_password(
    app: &AppState,
    user: UserId,
    password_hash: String,
    permission: Permission,
) -> Result<(SessionToken, PasswordSet), ApiError> {
    let (pool, now) = (app.pool.clone(), app.clock.now());
    let with_link = matches!(permission, Permission::Link { .. });
    let (logins, changes) = (app.attempts.clone(), app.password_attempts.clone());
    access::change(app, async move {
        let replaced = match &permission {
            Permission::Link { replaced, .. } => replaced.as_ref().map(SessionToken::hash),
            Permission::Session(_) => None,
        };
        let mut tx = pool.begin().await?;
        // Everybody whose sessions end, see above.
        sqlx::query_scalar!(
            "SELECT id FROM users
             WHERE id = $1 OR id = (SELECT user_id FROM sessions WHERE token_hash = $2)
             ORDER BY id FOR NO KEY UPDATE",
            user.0,
            replaced.as_ref().map(|hash| hash.as_slice())
        )
        .fetch_all(&mut *tx)
        .await?;
        // Without the permission, it is rolled back.
        let account = sqlx::query_as!(
            Account,
            "UPDATE users
             SET password_hash = $2, password_set_at = $3, password_set_with_link = $4 WHERE id = $1
             RETURNING username, is_admin, password_set_at, password_set_with_link",
            user.0,
            password_hash,
            now.to_sqlx(),
            with_link
        )
        .fetch_optional(&mut *tx)
        .await?;
        let links = resets::withdraw(&mut *tx, user, now).await?;
        // It may have been lost since it was looked at, for example by the same change elsewhere.
        let (is_valid, refusal, replaced) = match permission {
            Permission::Session(session) => {
                let session = find(&mut *tx, &session, now).await?;
                (session.is_some(), ErrorCode::Unauthenticated, None)
            }
            Permission::Link { token, replaced } => {
                let is_valid = links.own.is_some_and(|link| link == token.hash());
                (is_valid, ErrorCode::InvalidLink, replaced)
            }
        };
        let account = account.filter(|_| is_valid).ok_or(refusal)?;
        let withdrawn_invitations = invitations::withdraw_all(&mut *tx, user, now).await?;
        sqlx::query!("DELETE FROM sessions WHERE user_id = $1", user.0)
            .execute(&mut *tx)
            .await?;
        let (token, logged_out) = start(&mut tx, user, now, replaced).await?;
        tx.commit().await?;
        info!(
            user = user.0,
            with_link,
            invitations = withdrawn_invitations,
            resets = links.for_others,
            "password changed"
        );
        changes.succeeded(Name::of(user));
        logins.succeeded(Name::new(&account.username));
        let logged_out = [Some(user), logged_out].into_iter().flatten();
        let set = PasswordSet {
            account,
            withdrawn_invitations,
            withdrawn_resets: links.for_others,
        };
        Ok(((token, set), logged_out))
    })
    .await
}

/// Ends all sessions of a user except this one. Returns how many of them could still have been used.
pub async fn end_others(
    app: &AppState,
    user: UserId,
    own: SessionToken,
) -> Result<usize, ApiError> {
    let (pool, now) = (app.pool.clone(), app.clock.now());
    access::change(app, async move {
        let mut tx = pool.begin().await?;
        // Without the lock, two browsers that do this at the same time would both be logged out.
        sqlx::query!(
            "SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE",
            user.0
        )
        .fetch_optional(&mut *tx)
        .await?;
        if find(&mut *tx, &own, now).await?.is_none() {
            return Err(ErrorCode::Unauthenticated.into());
        }
        let ended = sqlx::query_scalar!(
            r#"DELETE FROM sessions WHERE user_id = $1 AND token_hash <> $2
               RETURNING last_used_at > $3 AS "was_valid!""#,
            user.0,
            &own.hash(),
            used_after(now).to_sqlx()
        )
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        let count = ended.into_iter().filter(|was_valid| *was_valid).count();
        info!(user = user.0, sessions = count, "other sessions ended");
        Ok((count, [user]))
    })
    .await
}

/// Ends a session and whatever is being watched with it. It is no error if there is none.
pub async fn delete(app: &AppState, token: SessionToken) -> Result<(), ApiError> {
    let pool = app.pool.clone();
    access::change(app, async move {
        let user = delete_row(&pool, &token).await?;
        Ok(((), user))
    })
    .await
}

/// Returns whose session it was.
async fn delete_row(
    connection: impl sqlx::PgExecutor<'_>,
    token: &SessionToken,
) -> sqlx::Result<Option<UserId>> {
    let user = sqlx::query_scalar!(
        "DELETE FROM sessions WHERE token_hash = $1 RETURNING user_id",
        &token.hash()
    )
    .fetch_optional(connection)
    .await?;
    Ok(user.map(UserId))
}

/// Deletes the sessions that have expired. They are refused even before that.
///
/// One that somebody else is about to delete is left out. Waiting for it while holding others could block
/// both for good.
pub async fn delete_expired(pool: &PgPool, now: Timestamp) -> sqlx::Result<()> {
    sqlx::query!(
        "DELETE FROM sessions WHERE token_hash IN (
             SELECT token_hash FROM sessions WHERE last_used_at <= $1 FOR UPDATE SKIP LOCKED
         )",
        used_after(now).to_sqlx()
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
