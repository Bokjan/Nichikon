//! Links with which others get to see a home, or get an account.
//!
//! The owner of a home issues those for the home, and administrators those for the server only. Whoever
//! opens a link can create an account with it. That of a home also lets them see the home, for which
//! somebody who has an account already needs no new one.
//!
//! A link works once and for seven days. It also stops working when the user who has issued it does not own
//! the home or is no administrator any more: nobody can keep a way in for later.

use std::fmt;

use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx as _;
use sqlx::{PgConnection, PgExecutor, PgPool};

use crate::{
    LinkToken, SiteId, UserId,
    accounts::{self, SiteError},
};

/// Time for which a link is valid.
const LIFETIME: SignedDuration = SignedDuration::from_hours(7 * 24);

/// How many people one home can be shared with. Invitations that can still be used count as people, so
/// that whoever has been invited always finds a place.
pub(crate) const MAX_VIEWERS: usize = 20;
/// How many invitations to the server one administrator can have open.
pub(crate) const MAX_OPEN: usize = 20;

/// What an invitation is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// An account, and nothing else.
    Server,
    /// To see this home.
    Site(SiteId),
}

impl Scope {
    fn from_column(site: Option<i64>) -> Self {
        site.map_or(Self::Server, |site| Self::Site(SiteId(site)))
    }

    fn column(self) -> Option<i64> {
        match self {
            Self::Server => None,
            Self::Site(site) => Some(site.0),
        }
    }
}

/// Why an invitation has not been issued.
#[derive(Debug)]
pub enum IssueError {
    /// The note is not fit to be shown on one line.
    InvalidNote,
    /// There are as many as are allowed, see [`MAX_VIEWERS`] and [`MAX_OPEN`].
    TooMany,
    /// The home or the user has just been deleted.
    Gone,
    Database(sqlx::Error),
    /// The system has no random numbers.
    Token(anyhow::Error),
}

impl fmt::Display for IssueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidNote => f.write_str("the note does not fit on one line"),
            Self::TooMany => f.write_str("there are too many invitations; withdraw one first"),
            Self::Gone => f.write_str("the home or the user does not exist any more"),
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

/// An invitation that can still be used, for the side that has issued it.
#[derive(Debug)]
pub struct Open {
    pub id: i64,
    pub note: Option<String>,
    pub issued_by: String,
    pub created_at: Timestamp,
    pub expires_at: Timestamp,
}

/// A new invitation.
#[derive(Debug)]
pub struct Issued {
    pub id: i64,
    /// Cannot be read again later.
    pub token: LinkToken,
    pub expires_at: Timestamp,
}

/// Issues an invitation.
///
/// `issuer` has to own the home, or to be an administrator. Otherwise nobody can use the link.
pub async fn issue(
    pool: &PgPool,
    scope: Scope,
    issuer: UserId,
    note: Option<&str>,
    now: Timestamp,
) -> Result<Issued, IssueError> {
    // An empty field of a form is no note.
    let note = note.filter(|note| !note.trim().is_empty());
    let note = note.map(accounts::check_name).transpose();
    let note = note.map_err(|_: SiteError| IssueError::InvalidNote)?;
    let token = LinkToken::generate().map_err(IssueError::Token)?;
    let expires_at = now + LIFETIME;

    let mut tx = pool.begin().await?;
    // Two requests at the same time must not both get the last place.
    let locked = match scope {
        Scope::Server => {
            sqlx::query_scalar!(
                "SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE",
                issuer.0
            )
            .fetch_optional(&mut *tx)
            .await?
        }
        Scope::Site(site) => {
            sqlx::query_scalar!(
                "SELECT id FROM sites WHERE id = $1 FOR NO KEY UPDATE",
                site.0
            )
            .fetch_optional(&mut *tx)
            .await?
        }
    };
    locked.ok_or(IssueError::Gone)?;
    if is_full(&mut tx, scope, issuer, now).await? {
        return Err(IssueError::TooMany);
    }
    let id = sqlx::query_scalar!(
        "INSERT INTO invitations (site_id, issued_by, note, token_hash, created_at, expires_at)
         SELECT $1, id, $3, $4, $5, $6 FROM users WHERE id = $2 RETURNING id",
        scope.column(),
        issuer.0,
        note,
        &token.hash(),
        now.to_sqlx(),
        expires_at.to_sqlx()
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(IssueError::Gone)?;
    tx.commit().await?;
    Ok(Issued {
        id,
        token,
        expires_at,
    })
}

/// An invitation becomes a viewer in a single step ([`take`] and [`add_viewer`] in one transaction), and
/// one query sees both or neither. So whoever has a valid invitation never meets this limit.
async fn is_full(
    connection: &mut PgConnection,
    scope: Scope,
    issuer: UserId,
    now: Timestamp,
) -> sqlx::Result<bool> {
    let (count, limit) = match scope {
        Scope::Server => {
            let count = sqlx::query_scalar!(
                r#"SELECT count(*) AS "count!" FROM invitations
                   WHERE site_id IS NULL AND issued_by = $1 AND expires_at > $2"#,
                issuer.0,
                now.to_sqlx()
            );
            (count.fetch_one(connection).await?, MAX_OPEN)
        }
        Scope::Site(site) => {
            let count = sqlx::query_scalar!(
                r#"SELECT (SELECT count(*) FROM site_members
                           WHERE site_id = $1 AND role = 'viewer')
                        + (SELECT count(*) FROM invitations
                           WHERE site_id = $1 AND expires_at > $2) AS "count!""#,
                site.0,
                now.to_sqlx()
            );
            (count.fetch_one(connection).await?, MAX_VIEWERS)
        }
    };
    Ok(usize::try_from(count).is_ok_and(|count| count >= limit))
}

/// The invitations for a home, or all of those for the server, that can still be used. The oldest first.
pub async fn list(pool: &PgPool, scope: Scope, now: Timestamp) -> sqlx::Result<Vec<Open>> {
    // The condition is the same as in `find`.
    let rows = sqlx::query!(
        "SELECT i.id, i.note, u.username, i.created_at, i.expires_at
         FROM invitations i JOIN users u ON u.id = i.issued_by
         WHERE i.site_id IS NOT DISTINCT FROM $1 AND i.expires_at > $2
           AND CASE WHEN i.site_id IS NULL THEN u.is_admin ELSE EXISTS (
                   SELECT FROM site_members m
                   WHERE m.site_id = i.site_id AND m.user_id = u.id AND m.role = 'owner'
               ) END
         ORDER BY i.id",
        scope.column(),
        now.to_sqlx()
    )
    .fetch_all(pool)
    .await?;
    let open = rows.into_iter().map(|row| Open {
        id: row.id,
        note: row.note,
        issued_by: row.username,
        created_at: row.created_at.into(),
        expires_at: row.expires_at.into(),
    });
    Ok(open.collect())
}

/// Makes an invitation useless. Returns `false` if there is none with this number for the home or the server.
/// It may just have been used, which its issuer has to hear of.
pub async fn withdraw(pool: &PgPool, scope: Scope, id: i64) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "DELETE FROM invitations WHERE id = $1 AND site_id IS NOT DISTINCT FROM $2",
        id,
        scope.column()
    )
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// What somebody who has the link learns.
#[derive(Debug)]
pub(crate) struct Found {
    pub scope: Scope,
    /// `None` if the invitation is only for the server.
    pub site_name: Option<String>,
    pub issued_by: String,
    pub expires_at: Timestamp,
}

/// Finds an invitation. `None` if it is unknown, used, withdrawn or expired, or if whoever has issued it may
/// not do so any more. Nobody is told which of these it is.
pub(crate) async fn find(
    connection: impl PgExecutor<'_>,
    token: &LinkToken,
    now: Timestamp,
) -> sqlx::Result<Option<Found>> {
    // The condition is the same as in `list`.
    let row = sqlx::query!(
        r#"SELECT i.site_id, s.name AS "site_name?", u.username, i.expires_at
           FROM invitations i JOIN users u ON u.id = i.issued_by LEFT JOIN sites s ON s.id = i.site_id
           WHERE i.token_hash = $1 AND i.expires_at > $2
             AND CASE WHEN i.site_id IS NULL THEN u.is_admin ELSE EXISTS (
                     SELECT FROM site_members m
                     WHERE m.site_id = i.site_id AND m.user_id = u.id AND m.role = 'owner'
                 ) END"#,
        &token.hash(),
        now.to_sqlx()
    )
    .fetch_optional(connection)
    .await?;
    Ok(row.map(|row| Found {
        scope: Scope::from_column(row.site_id),
        site_name: row.site_name,
        issued_by: row.username,
        expires_at: row.expires_at.into(),
    }))
}

/// Uses an invitation up, and returns what it is for. `None` as in [`find`], and also if somebody else has
/// just been faster: the one who comes second waits here until the first one has finished.
pub(crate) async fn take(
    connection: &mut PgConnection,
    token: &LinkToken,
    now: Timestamp,
) -> sqlx::Result<Option<Scope>> {
    let Some(found) = find(&mut *connection, token, now).await? else {
        return Ok(None);
    };
    let result = sqlx::query!(
        "DELETE FROM invitations WHERE token_hash = $1",
        &token.hash()
    )
    .execute(connection)
    .await?;
    Ok((result.rows_affected() == 1).then_some(found.scope))
}

/// Lets a user see a home. Returns `false` if that is the case already.
pub(crate) async fn add_viewer(
    connection: impl PgExecutor<'_>,
    site: SiteId,
    user: UserId,
    now: Timestamp,
) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "INSERT INTO site_members (site_id, user_id, role, created_at) VALUES ($1, $2, 'viewer', $3)
         ON CONFLICT DO NOTHING",
        site.0,
        user.0,
        now.to_sqlx()
    )
    .execute(connection)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Deletes the invitations that have expired. They are refused even before that.
pub(crate) async fn delete_expired(pool: &PgPool, now: Timestamp) -> sqlx::Result<()> {
    sqlx::query!(
        "DELETE FROM invitations WHERE expires_at <= $1",
        now.to_sqlx()
    )
    .execute(pool)
    .await?;
    Ok(())
}
