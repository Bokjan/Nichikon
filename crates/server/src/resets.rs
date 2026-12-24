//! Links with which users who have forgotten their password set a new one.
//!
//! An administrator has a link issued, on the page for administrators or with a command, and passes it on.
//! It works once and for a day, and a new one for the same user replaces it. Setting a password in any way
//! deletes it too (`api::session::set_password`), because it could otherwise undo that for as long as it is
//! valid. The same goes for the links that the user has issued for others: whoever has been in the account of
//! an administrator must not keep a way into another one.

use std::fmt;

use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx as _;
use sqlx::{PgConnection, PgExecutor, PgPool};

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
///
/// `issuer` is the administrator who does it, `None` for a command. From here to the end of the transaction,
/// nobody can set a new password for the issuer, which would withdraw the link. So the caller has to check
/// only now whether the issuer is still logged in.
pub async fn issue(
    connection: &mut PgConnection,
    user: UserId,
    issuer: Option<UserId>,
    now: Timestamp,
) -> Result<(LinkToken, Timestamp), IssueError> {
    if let Some(issuer) = issuer {
        sqlx::query_scalar!(
            "SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE",
            issuer.0
        )
        .fetch_optional(&mut *connection)
        .await?;
    }
    let token = LinkToken::generate().map_err(IssueError::Token)?;
    let expires_at = now + LIFETIME;
    sqlx::query_scalar!(
        "INSERT INTO password_resets (user_id, token_hash, expires_at, issued_by)
         SELECT id, $2, $3, $4 FROM users WHERE id = $1
         ON CONFLICT (user_id) DO UPDATE
         SET token_hash = excluded.token_hash, expires_at = excluded.expires_at,
             issued_by = excluded.issued_by
         RETURNING user_id",
        user.0,
        &token.hash(),
        expires_at.to_sqlx(),
        issuer.map(|issuer| issuer.0)
    )
    .fetch_optional(connection)
    .await?
    .ok_or(IssueError::UnknownUser)?;
    Ok((token, expires_at))
}

/// The user for whom a link is, with the name. `None` if it is unknown, used, replaced or expired, or if
/// whoever has issued it is no administrator any more, which nobody is told apart.
pub(crate) async fn find(
    pool: &PgPool,
    token: &LinkToken,
    now: Timestamp,
) -> sqlx::Result<Option<(UserId, String)>> {
    let row = sqlx::query!(
        "SELECT u.id, u.username FROM password_resets r JOIN users u ON u.id = r.user_id
         WHERE r.token_hash = $1 AND r.expires_at > $2
           AND (r.issued_by IS NULL
                OR EXISTS (SELECT FROM users i WHERE i.id = r.issued_by AND i.is_admin))",
        &token.hash(),
        now.to_sqlx()
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|row| (UserId(row.id), row.username)))
}

/// The links that are useless after a new password.
pub(crate) struct Withdrawn {
    /// The hash of the one for the user. Whoever sets the password with a link may do so only if it is still
    /// that one.
    pub own: Option<Vec<u8>>,
    /// How many of those that the user has issued for others had not expired.
    pub for_others: usize,
}

/// Deletes the link for a user who gets a new password, and those that the user has issued for others.
pub(crate) async fn withdraw(
    connection: impl PgExecutor<'_>,
    user: UserId,
    now: Timestamp,
) -> sqlx::Result<Withdrawn> {
    // In a fixed order, for two administrators who have issued a link for each other.
    let links = sqlx::query!(
        r#"DELETE FROM password_resets WHERE user_id IN (
             SELECT user_id FROM password_resets WHERE user_id = $1 OR issued_by = $1
             ORDER BY user_id FOR UPDATE
         ) RETURNING user_id, token_hash, expires_at > $2 AS "was_open!""#,
        user.0,
        now.to_sqlx()
    )
    .fetch_all(connection)
    .await?;
    let mut withdrawn = Withdrawn {
        own: None,
        for_others: 0,
    };
    for link in links {
        if link.user_id == user.0 {
            withdrawn.own = Some(link.token_hash);
        } else if link.was_open {
            withdrawn.for_others += 1;
        }
    }
    Ok(withdrawn)
}

/// Deletes the links that have expired. They are refused even before that.
///
/// One that somebody else is about to delete is left out. Waiting for it while holding others could block
/// both for good.
pub(crate) async fn delete_expired(pool: &PgPool, now: Timestamp) -> sqlx::Result<()> {
    sqlx::query!(
        "DELETE FROM password_resets WHERE user_id IN (
             SELECT user_id FROM password_resets WHERE expires_at <= $1 FOR UPDATE SKIP LOCKED
         )",
        now.to_sqlx()
    )
    .execute(pool)
    .await?;
    Ok(())
}
