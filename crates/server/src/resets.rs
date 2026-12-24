//! Links with which users who have forgotten their password set a new one.
//!
//! An administrator has a link issued, on the page for administrators or with a command, and passes it on.
//! It works once and for a day, and a new one for the same user replaces it. Setting a password in any way
//! deletes it too (`api::session::set_password`), because it could otherwise undo that for as long as it is
//! valid.

use std::fmt;

use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx as _;
use sqlx::{PgExecutor, PgPool};

use crate::{LinkToken, UserId};

/// The page for these links. The token follows after a `#`, because browsers do not send that part, so
/// it cannot get into the log of a server or a proxy.
///
/// Only the path: the server does not know under which address it can be reached. The pages know theirs.
/// `web/src/links.ts` has the same path.
pub const PAGE: &str = "/password-reset";

/// Time for which a link is valid.
const LIFETIME: SignedDuration = SignedDuration::from_hours(24);

/// Why a link has not been issued.
#[derive(Debug)]
pub enum IssueError {
    UnknownUser,
    Database(sqlx::Error),
    /// The system has no random numbers.
    Token(anyhow::Error),
}

impl fmt::Display for IssueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownUser => f.write_str("there is no user with this number"),
            Self::Database(error) => error.fmt(f),
            Self::Token(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for IssueError {}

impl From<sqlx::Error> for IssueError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

/// Issues a link for a user, and makes the former one useless. Returns also when it expires.
///
/// Nothing else changes: until the link is used, the user can go on with the present password.
pub async fn issue(
    pool: &PgPool,
    user: UserId,
    now: Timestamp,
) -> Result<(LinkToken, Timestamp), IssueError> {
    let token = LinkToken::generate().map_err(IssueError::Token)?;
    let expires_at = now + LIFETIME;
    sqlx::query_scalar!(
        "INSERT INTO password_resets (user_id, token_hash, expires_at)
         SELECT id, $2, $3 FROM users WHERE id = $1
         ON CONFLICT (user_id) DO UPDATE
         SET token_hash = excluded.token_hash, expires_at = excluded.expires_at
         RETURNING user_id",
        user.0,
        &token.hash(),
        expires_at.to_sqlx()
    )
    .fetch_optional(pool)
    .await?
    .ok_or(IssueError::UnknownUser)?;
    Ok((token, expires_at))
}

/// The user for whom a link is, with the name. `None` if it is unknown, used, replaced or expired,
/// which nobody is told apart.
pub(crate) async fn find(
    pool: &PgPool,
    token: &LinkToken,
    now: Timestamp,
) -> sqlx::Result<Option<(UserId, String)>> {
    let row = sqlx::query!(
        "SELECT u.id, u.username FROM password_resets r JOIN users u ON u.id = r.user_id
         WHERE r.token_hash = $1 AND r.expires_at > $2",
        &token.hash(),
        now.to_sqlx()
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|row| (UserId(row.id), row.username)))
}

/// Uses up a link that has been found valid. Returns `false` if it has been used, replaced or withdrawn
/// since.
pub(crate) async fn take(connection: impl PgExecutor<'_>, token: &LinkToken) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "DELETE FROM password_resets WHERE token_hash = $1",
        &token.hash()
    )
    .execute(connection)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Makes the link of a user useless, if there is one.
pub(crate) async fn withdraw(connection: impl PgExecutor<'_>, user: UserId) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM password_resets WHERE user_id = $1", user.0)
        .execute(connection)
        .await?;
    Ok(())
}

/// Deletes the links that have expired. They are refused even before that.
pub(crate) async fn delete_expired(pool: &PgPool, now: Timestamp) -> sqlx::Result<()> {
    sqlx::query!(
        "DELETE FROM password_resets WHERE expires_at <= $1",
        now.to_sqlx()
    )
    .execute(pool)
    .await?;
    Ok(())
}
