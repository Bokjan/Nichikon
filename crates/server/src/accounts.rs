//! Users, sites, who may see which site, and the tokens of collectors.

use std::fmt;

use anyhow::{Context as _, bail, ensure};
use argon2::{Argon2, PasswordHasher as _};
use jiff::{Timestamp, tz::TimeZone};
use nichikon_protocol::MAX_TEXT_CHARS;
use serde::Serialize;
use sqlx::{PgExecutor, PgPool};
use utoipa::ToSchema;

use crate::{CollectorId, SiteId, Token, UserId};

/// Channel on which the server hears that a token has been revoked, also by another process.
pub(crate) const REVOKED_CHANNEL: &str = "nichikon_collector_revoked";

pub(crate) const MIN_PASSWORD_CHARS: usize = 8;
/// Nobody types that many. Only there so that nobody can have a whole book hashed.
pub(crate) const MAX_PASSWORD_BYTES: usize = 1024;
/// Of upper case, lower case, digits and symbols.
const MIN_PASSWORD_KINDS: usize = 3;

/// Why something cannot be a new password.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnfitPassword {
    InvalidCharacters,
    TooShort,
    TooLong,
    TooSimple,
}

impl fmt::Display for UnfitPassword {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidCharacters => f.write_str(
                "a password can only have the letters A to Z and a to z, digits, and the symbols of \
                 an English keyboard, but no spaces",
            ),
            Self::TooShort => {
                write!(f, "a password needs at least {MIN_PASSWORD_CHARS} characters")
            }
            Self::TooLong => {
                write!(f, "a password can have at most {MAX_PASSWORD_BYTES} characters")
            }
            Self::TooSimple => write!(
                f,
                "a password needs at least {MIN_PASSWORD_KINDS} of these: upper case letters, lower \
                 case letters, digits, symbols"
            ),
        }
    }
}

impl std::error::Error for UnfitPassword {}

/// The rule for every new password, whoever sets it and wherever. Not for those that exist: they go on
/// working.
///
/// The pages have the same rule (`web/src/api/passwordRule.ts`). `tests/passwords.json` has examples for
/// the tests of both.
pub(crate) fn check_password(password: &str) -> Result<(), UnfitPassword> {
    // First, because the other reasons would make no sense for a text in another script. From here on,
    // each character is one byte.
    if !password.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(UnfitPassword::InvalidCharacters);
    }
    if password.len() < MIN_PASSWORD_CHARS {
        return Err(UnfitPassword::TooShort);
    }
    if password.len() > MAX_PASSWORD_BYTES {
        return Err(UnfitPassword::TooLong);
    }
    let kinds = [
        u8::is_ascii_uppercase,
        u8::is_ascii_lowercase,
        u8::is_ascii_digit,
        u8::is_ascii_punctuation,
    ];
    let used = kinds
        .iter()
        .filter(|kind| password.as_bytes().iter().any(kind));
    if used.count() < MIN_PASSWORD_KINDS {
        return Err(UnfitPassword::TooSimple);
    }
    Ok(())
}

/// The hash that is stored for a password. Takes a lot of memory and a processor, on purpose.
pub(crate) fn hash_password(password: &str) -> anyhow::Result<String> {
    let hash = Argon2::default()
        .hash_password(password.as_bytes())
        .context("cannot hash the password")?;
    Ok(hash.to_string())
}

/// What a user may do with a site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// May see the site and manage it.
    Owner,
    /// May see the site.
    Viewer,
}

impl Role {
    fn from_column(role: &str) -> Self {
        match role {
            "owner" => Self::Owner,
            _ => Self::Viewer,
        }
    }
}

/// The role of a user in a site, or `None` if the user may not even see it.
///
/// Every request that names a site has to go through this check. Being an administrator makes no
/// difference.
pub async fn role(pool: &PgPool, user: UserId, site: SiteId) -> sqlx::Result<Option<Role>> {
    let role = sqlx::query_scalar!(
        "SELECT role FROM site_members WHERE site_id = $1 AND user_id = $2",
        site.0,
        user.0
    )
    .fetch_optional(pool)
    .await?;
    Ok(role.as_deref().map(Role::from_column))
}

/// Why a user has not been created.
#[derive(Debug)]
pub enum CreateUserError {
    InvalidName,
    UnfitPassword(UnfitPassword),
    NameTaken,
    Database(sqlx::Error),
    /// The hash cannot be calculated.
    Hash(anyhow::Error),
}

impl fmt::Display for CreateUserError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName => f.write_str(
                "a user name consists of 1 to 254 letters, digits and the characters . _ @ + -",
            ),
            Self::UnfitPassword(reason) => reason.fmt(f),
            Self::NameTaken => f.write_str("this user name is taken"),
            Self::Database(error) => error.fmt(f),
            Self::Hash(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for CreateUserError {}

impl From<sqlx::Error> for CreateUserError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

/// Creates a user. Names are not case sensitive.
///
/// For commands only, because it calculates the hash right here. A handler of the API has to wait for its
/// turn (`api::passwords`) between [`check_new_user`] and [`insert_user`].
pub async fn create_user(
    pool: &PgPool,
    username: &str,
    password: &str,
    is_admin: bool,
) -> Result<UserId, CreateUserError> {
    let username = check_new_user(username, password)?;
    let hash = hash_password(password).map_err(CreateUserError::Hash)?;
    insert_user(pool, &username, &hash, is_admin).await
}

/// Whether there can be a user with this name and password. Returns the name as it is stored.
pub(crate) fn check_new_user(username: &str, password: &str) -> Result<String, CreateUserError> {
    let username = username.to_lowercase();
    if !is_username(&username) {
        return Err(CreateUserError::InvalidName);
    }
    check_password(password).map_err(CreateUserError::UnfitPassword)?;
    Ok(username)
}

/// Adds a user with a name from [`check_new_user`] and the hash of the password.
pub(crate) async fn insert_user(
    connection: impl PgExecutor<'_>,
    username: &str,
    password_hash: &str,
    is_admin: bool,
) -> Result<UserId, CreateUserError> {
    let id = sqlx::query_scalar!(
        "INSERT INTO users (username, password_hash, is_admin) VALUES ($1, $2, $3)
         ON CONFLICT DO NOTHING RETURNING id",
        username,
        password_hash,
        is_admin
    )
    .fetch_optional(connection)
    .await?;
    id.map(UserId).ok_or(CreateUserError::NameTaken)
}

fn is_username(name: &str) -> bool {
    let allowed = |c: char| c.is_ascii_alphanumeric() || "._@+-".contains(c);
    (1..=254).contains(&name.len()) && name.chars().all(allowed)
}

/// What is needed to log a user in.
pub(crate) struct Credentials {
    pub id: i64,
    pub username: String,
    pub is_admin: bool,
    pub password_hash: String,
}

/// Finds a user by the name in lower case.
pub(crate) async fn credentials(
    pool: &PgPool,
    username: &str,
) -> sqlx::Result<Option<Credentials>> {
    // Not only to save the query: PostgreSQL reports an error for a zero byte.
    if !is_username(username) {
        return Ok(None);
    }
    sqlx::query_as!(
        Credentials,
        "SELECT id, username, is_admin, password_hash FROM users WHERE username = $1",
        username
    )
    .fetch_optional(pool)
    .await
}

/// The hash of the password that a user has now. `None` if there is no such user any more.
pub(crate) async fn password_hash(pool: &PgPool, user: UserId) -> sqlx::Result<Option<String>> {
    sqlx::query_scalar!("SELECT password_hash FROM users WHERE id = $1", user.0)
        .fetch_optional(pool)
        .await
}

/// Finds a user by the name, which is not case sensitive.
pub async fn find_user(pool: &PgPool, username: &str) -> anyhow::Result<UserId> {
    let id = sqlx::query_scalar!(
        "SELECT id FROM users WHERE username = $1",
        username.to_lowercase()
    )
    .fetch_optional(pool)
    .await?
    .context("there is no user with this name")?;
    Ok(UserId(id))
}

/// A site that a user may see.
#[derive(Serialize, ToSchema)]
pub(crate) struct Site {
    pub id: i64,
    pub name: String,
    /// IANA name of the time zone that decides where a day starts.
    #[schema(example = "Asia/Tokyo")]
    pub timezone: String,
    /// What the user may do with the site.
    pub role: Role,
}

/// The sites that a user is a member of. As in [`role`], being an administrator makes no
/// difference.
pub(crate) async fn sites_of(pool: &PgPool, user: UserId) -> sqlx::Result<Vec<Site>> {
    let rows = sqlx::query!(
        "SELECT s.id, s.name, s.timezone, m.role
         FROM site_members m JOIN sites s ON s.id = m.site_id
         WHERE m.user_id = $1 ORDER BY s.id",
        user.0
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| Site {
            id: row.id,
            name: row.name,
            timezone: row.timezone,
            role: Role::from_column(&row.role),
        })
        .collect())
}

/// A site, for a user who has this role in it. `None` if it has just been deleted.
pub(crate) async fn site(pool: &PgPool, site: SiteId, role: Role) -> sqlx::Result<Option<Site>> {
    let row = sqlx::query!("SELECT name, timezone FROM sites WHERE id = $1", site.0)
        .fetch_optional(pool)
        .await?;
    Ok(row.map(|row| Site {
        id: site.0,
        name: row.name,
        timezone: row.timezone,
        role,
    }))
}

/// Creates a site that belongs to the given user.
pub async fn create_site(
    pool: &PgPool,
    owner: &str,
    name: &str,
    timezone: &str,
) -> anyhow::Result<SiteId> {
    check_name(name)?;
    let zone = TimeZone::get(timezone).context("unknown time zone")?;
    let timezone = zone.iana_name().context("the time zone has no name")?;
    let mut tx = pool.begin().await?;
    let owner = sqlx::query_scalar!(
        "SELECT id FROM users WHERE username = $1",
        owner.to_lowercase()
    )
    .fetch_optional(&mut *tx)
    .await?
    .context("there is no user with this name")?;
    let id = sqlx::query_scalar!(
        "INSERT INTO sites (name, timezone) VALUES ($1, $2) RETURNING id",
        name,
        timezone
    )
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query!(
        "INSERT INTO site_members (site_id, user_id, role) VALUES ($1, $2, 'owner')",
        id,
        owner
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(SiteId(id))
}

/// Creates a collector for a site. The token cannot be read again later.
pub async fn create_collector(
    pool: &PgPool,
    site: SiteId,
    name: &str,
) -> anyhow::Result<(CollectorId, Token)> {
    check_name(name)?;
    let token = Token::generate()?;
    let id = sqlx::query_scalar!(
        "INSERT INTO collectors (site_id, name, token_hash)
         SELECT id, $2, $3 FROM sites WHERE id = $1 RETURNING id",
        site.0,
        name,
        &token.hash()
    )
    .fetch_optional(pool)
    .await?
    .context("there is no site with this number")?;
    Ok((CollectorId(id), token))
}

/// Makes a token useless, and has the server close its connection. Revoking twice is no error.
pub async fn revoke_collector(pool: &PgPool, collector: CollectorId) -> anyhow::Result<()> {
    let mut tx = pool.begin().await?;
    let result = sqlx::query!(
        "UPDATE collectors SET revoked_at = coalesce(revoked_at, now()) WHERE id = $1",
        collector.0
    )
    .execute(&mut *tx)
    .await?;
    if result.rows_affected() == 0 {
        bail!("there is no collector with this number");
    }
    // Delivered when the transaction is committed, so the server is sure to see the change.
    sqlx::query("SELECT pg_notify($1, '')")
        .bind(REVOKED_CHANNEL)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Takes the device away from a site, so that the next one a collector reports is bound to it, and
/// the device can be bound to another site. For a device that has been replaced or has moved. The
/// readings stay. If the same device is bound again, its energy is counted on without a gap.
///
/// A collector that is connected goes on until it reports a device again. If that is still the old
/// one, it is bound again.
pub async fn release_device(pool: &PgPool, site: SiteId) -> anyhow::Result<()> {
    let result = sqlx::query!(
        "UPDATE devices SET released_at = now() WHERE site_id = $1 AND released_at IS NULL",
        site.0
    )
    .execute(pool)
    .await?;
    ensure!(
        result.rows_affected() == 1,
        "there is no site with this number, or it has no device"
    );
    Ok(())
}

/// Finds the collector that a token belongs to. `None` if the token is unknown or revoked.
pub(crate) async fn authenticate(
    pool: &PgPool,
    token: &Token,
) -> sqlx::Result<Option<(CollectorId, SiteId)>> {
    let row = sqlx::query!(
        "SELECT id, site_id FROM collectors WHERE token_hash = $1 AND revoked_at IS NULL",
        &token.hash()
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|row| (CollectorId(row.id), SiteId(row.site_id))))
}

/// Which of the given collectors have been revoked or deleted.
pub(crate) async fn revoked_among(
    pool: &PgPool,
    collectors: &[CollectorId],
) -> sqlx::Result<Vec<CollectorId>> {
    let ids: Vec<i64> = collectors.iter().map(|collector| collector.0).collect();
    let valid = sqlx::query_scalar!(
        "SELECT id FROM collectors WHERE id = ANY($1) AND revoked_at IS NULL",
        &ids
    )
    .fetch_all(pool)
    .await?;
    Ok(collectors
        .iter()
        .copied()
        .filter(|collector| !valid.contains(&collector.0))
        .collect())
}

/// A user, for listing.
#[derive(Debug)]
pub struct UserInfo {
    pub id: i64,
    pub username: String,
    pub is_admin: bool,
}

/// A site, for listing.
#[derive(Debug)]
pub struct SiteInfo {
    pub id: i64,
    pub name: String,
    pub timezone: String,
    pub owners: Vec<String>,
    pub viewers: Vec<String>,
    /// Whether a device is bound to the site.
    pub has_device: bool,
    /// Whether the last device that a collector reported was refused.
    pub device_refused: bool,
    /// The site that has the refused device, if any.
    pub refused_device_site: Option<i64>,
}

/// A collector, for listing.
#[derive(Debug)]
pub struct CollectorInfo {
    pub id: i64,
    pub site_id: i64,
    pub name: String,
    pub version: Option<String>,
    pub device_state: Option<String>,
    pub last_seen_at: Option<Timestamp>,
    pub revoked_at: Option<Timestamp>,
}

/// All users.
pub async fn list_users(pool: &PgPool) -> sqlx::Result<Vec<UserInfo>> {
    sqlx::query_as!(
        UserInfo,
        "SELECT id, username, is_admin FROM users ORDER BY id"
    )
    .fetch_all(pool)
    .await
}

/// All sites.
pub async fn list_sites(pool: &PgPool) -> sqlx::Result<Vec<SiteInfo>> {
    sqlx::query_as!(
        SiteInfo,
        r#"SELECT s.id, s.name, s.timezone,
                  coalesce(array_agg(u.username ORDER BY u.username)
                           FILTER (WHERE m.role = 'owner'), '{}') AS "owners!",
                  coalesce(array_agg(u.username ORDER BY u.username)
                           FILTER (WHERE m.role = 'viewer'), '{}') AS "viewers!",
                  EXISTS (SELECT FROM devices d
                          WHERE d.site_id = s.id AND d.released_at IS NULL) AS "has_device!",
                  s.refused_device IS NOT NULL AS "device_refused!",
                  (SELECT d.site_id FROM devices d
                   WHERE d.unique_id = s.refused_device AND d.released_at IS NULL)
                      AS refused_device_site
           FROM sites s
           LEFT JOIN site_members m ON m.site_id = s.id
           LEFT JOIN users u ON u.id = m.user_id
           GROUP BY s.id ORDER BY s.id"#
    )
    .fetch_all(pool)
    .await
}

/// All collectors, including revoked ones.
pub async fn list_collectors(pool: &PgPool) -> sqlx::Result<Vec<CollectorInfo>> {
    let rows = sqlx::query!(
        "SELECT id, site_id, name, version, device_state, last_seen_at, revoked_at
         FROM collectors ORDER BY id"
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| CollectorInfo {
            id: row.id,
            site_id: row.site_id,
            name: row.name,
            version: row.version,
            device_state: row.device_state,
            last_seen_at: row.last_seen_at.map(Into::into),
            revoked_at: row.revoked_at.map(Into::into),
        })
        .collect())
}

fn check_name(name: &str) -> anyhow::Result<()> {
    ensure!(
        !name.trim().is_empty()
            && name.chars().count() <= MAX_TEXT_CHARS
            && !name.contains(char::is_control),
        "a name needs 1 to {MAX_TEXT_CHARS} characters without line breaks"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exactly_these_characters_are_allowed() {
        const SYMBOLS: &str = "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~";
        assert_eq!(SYMBOLS.len(), 32);
        for c in ('\0'..='\u{ff}').chain(['Ａ', '１', '！', 'あ']) {
            let is_allowed = c.is_ascii_alphanumeric() || SYMBOLS.contains(c);
            // Fits the rule without it.
            let expected = if is_allowed {
                Ok(())
            } else {
                Err(UnfitPassword::InvalidCharacters)
            };
            assert_eq!(check_password(&format!("Abcdefg1{c}")), expected, "{c:?}");
        }
        // Each of them also counts as a symbol.
        for symbol in SYMBOLS.chars() {
            assert_eq!(check_password(&format!("Abcdefg{symbol}")), Ok(()));
        }
    }

    #[test]
    fn a_password_can_have_1024_characters() {
        let long = |length: usize| format!("Ab1{}", "x".repeat(length - 3));
        assert_eq!(check_password(&long(1024)), Ok(()));
        assert_eq!(check_password(&long(1025)), Err(UnfitPassword::TooLong));
        assert_eq!(
            check_password(&"x".repeat(1025)),
            Err(UnfitPassword::TooLong)
        );
    }
}
