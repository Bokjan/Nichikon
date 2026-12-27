//! Users, sites, who may see which site, and the tokens of collectors.

use std::fmt;

use anyhow::Context as _;
use argon2::{Argon2, PasswordHasher as _};
use icu_properties::{
    CodePointMapData, CodePointSetData,
    props::{BidiControl, DefaultIgnorableCodePoint, GeneralCategory, GeneralCategoryGroup},
};
use jiff::{Timestamp, tz::TimeZone};
use jiff_sqlx::ToSqlx as _;
use serde::Serialize;
use sqlx::{PgConnection, PgExecutor, PgPool};
use utoipa::ToSchema;

use crate::{CollectorId, SiteId, Token, UserId, weather::PostalCode};

/// Channel on which the server hears that a token has been revoked, or that a site has lost its device,
/// also by another process. For a device, the message is the number of the site; for a token, it is empty.
pub(crate) const CHANGED_CHANNEL: &str = "nichikon_collectors_changed";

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

/// Somebody with whom a site is shared.
pub(crate) struct Viewer {
    pub id: i64,
    pub username: String,
    /// When the invitation was accepted.
    pub since: Timestamp,
}

/// Everybody with whom a site is shared, the first ones first.
pub(crate) async fn viewers(pool: &PgPool, site: SiteId) -> sqlx::Result<Vec<Viewer>> {
    let rows = sqlx::query!(
        "SELECT u.id, u.username, m.created_at
         FROM site_members m JOIN users u ON u.id = m.user_id
         WHERE m.site_id = $1 AND m.role = 'viewer' ORDER BY m.created_at, u.id",
        site.0
    )
    .fetch_all(pool)
    .await?;
    let viewers = rows.into_iter().map(|row| Viewer {
        id: row.id,
        username: row.username,
        since: row.created_at.into(),
    });
    Ok(viewers.collect())
}

/// What has become of a role that was to end.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RoleEnd {
    Ended,
    /// Nothing has changed, see [`Role::Owner`]: without an owner, nobody could manage the site any more.
    IsOwner,
    /// There was none.
    None,
}

/// Ends the sharing of a site with one user.
pub(crate) async fn end_sharing(
    pool: &PgPool,
    site: SiteId,
    user: UserId,
) -> sqlx::Result<RoleEnd> {
    let result = sqlx::query!(
        "DELETE FROM site_members WHERE site_id = $1 AND user_id = $2 AND role = 'viewer'",
        site.0,
        user.0
    )
    .execute(pool)
    .await?;
    if result.rows_affected() == 1 {
        return Ok(RoleEnd::Ended);
    }
    Ok(match role(pool, user, site).await? {
        Some(Role::Owner) => RoleEnd::IsOwner,
        _ => RoleEnd::None,
    })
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
            Self::NameTaken => f.write_str(
                "this user name is taken, or one that differs only in upper and lower case",
            ),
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

/// Creates a user. The name is stored as it is given.
///
/// For commands only, because it calculates the hash right here. A handler of the API has to wait for its
/// turn (`api::passwords`) between [`check_new_user`] and [`insert_user`].
pub async fn create_user(
    pool: &PgPool,
    username: &str,
    password: &str,
    is_admin: bool,
) -> Result<UserId, CreateUserError> {
    check_new_user(username, password)?;
    let hash = hash_password(password).map_err(CreateUserError::Hash)?;
    insert_user(pool, username, &hash, is_admin, None, Timestamp::now()).await
}

/// Whether there can be a user with this name and password.
pub(crate) fn check_new_user(username: &str, password: &str) -> Result<(), CreateUserError> {
    if !is_username(username) {
        return Err(CreateUserError::InvalidName);
    }
    check_password(password).map_err(CreateUserError::UnfitPassword)
}

/// Whether nobody else can have this name, because there is a user with it or with one that differs only in
/// case. It saves a hash, but does not reserve the name.
pub(crate) async fn is_taken(pool: &PgPool, username: &str) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT FROM users WHERE lower(username) = lower($1)) AS "is_taken!""#,
        username
    )
    .fetch_one(pool)
    .await
}

/// Adds a user with a name from [`check_new_user`] and the hash of the password.
pub(crate) async fn insert_user(
    connection: impl PgExecutor<'_>,
    username: &str,
    password_hash: &str,
    is_admin: bool,
    invited_by: Option<UserId>,
    now: Timestamp,
) -> Result<UserId, CreateUserError> {
    let id = sqlx::query_scalar!(
        "INSERT INTO users (username, password_hash, is_admin, invited_by, created_at, password_set_at)
         VALUES ($1, $2, $3, $4, $5, $5)
         ON CONFLICT DO NOTHING RETURNING id",
        username,
        password_hash,
        is_admin,
        invited_by.map(|user| user.0),
        now.to_sqlx()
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
    pub password_set_at: Timestamp,
    pub password_set_with_link: bool,
}

/// Finds a user by exactly this name.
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
        "SELECT id, username, is_admin, password_hash, password_set_at, password_set_with_link
         FROM users WHERE lower(username) = lower($1) AND username = $1",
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

/// There is no user with a name. For commands only: nobody else may learn which names exist.
#[derive(Debug)]
pub struct UnknownUser {
    /// The name of a user that differs only in case.
    similar: Option<String>,
}

impl fmt::Display for UnknownUser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("there is no user with this name")?;
        if let Some(name) = &self.similar {
            write!(
                f,
                ", but there is {name:?}: upper and lower case are different"
            )?;
        }
        Ok(())
    }
}

impl std::error::Error for UnknownUser {}

/// Finds a user by exactly this name.
pub async fn find_user(pool: &PgPool, username: &str) -> anyhow::Result<UserId> {
    Ok(find_exactly(pool, username).await??)
}

async fn find_exactly(pool: &PgPool, username: &str) -> sqlx::Result<Result<UserId, UnknownUser>> {
    let user = sqlx::query!(
        "SELECT id, username FROM users WHERE lower(username) = lower($1)",
        username
    )
    .fetch_optional(pool)
    .await?;
    Ok(match user {
        Some(user) if user.username == username => Ok(UserId(user.id)),
        other => Err(UnknownUser {
            similar: other.map(|user| user.username),
        }),
    })
}

/// Sites that one user can own. Few people have more homes, and nobody can fill the database with them.
pub(crate) const MAX_SITES: usize = 10;
/// Tokens of one site that are valid at the same time.
pub(crate) const MAX_COLLECTORS: i64 = 10;
/// Tokens of one site that have been revoked and are kept.
const KEPT_REVOKED: i64 = 10;
/// Fits on a phone in a few lines.
pub(crate) const MAX_NAME_CHARS: usize = 50;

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
    /// User name of the owner, if the site is somebody else's. Two homes that are shared with the user can
    /// have the same name.
    #[schema(required)]
    pub shared_by: Option<String>,
}

/// The sites that a user is a member of. As in [`role`], being an administrator makes no
/// difference.
pub(crate) async fn sites_of(pool: &PgPool, user: UserId) -> sqlx::Result<Vec<Site>> {
    let rows = sqlx::query!(
        r#"SELECT s.id, s.name, s.timezone, m.role,
                  (SELECT u.username FROM site_members o JOIN users u ON u.id = o.user_id
                   WHERE o.site_id = s.id AND o.role = 'owner' AND m.role = 'viewer'
                   ORDER BY u.id LIMIT 1) AS shared_by
           FROM site_members m JOIN sites s ON s.id = m.site_id
           WHERE m.user_id = $1 ORDER BY s.id"#,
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
            shared_by: row.shared_by,
        })
        .collect())
}

/// A site, for a user who has this role in it. `None` if it has just been deleted.
pub(crate) async fn site(pool: &PgPool, site: SiteId, role: Role) -> sqlx::Result<Option<Site>> {
    let row = sqlx::query!(
        "SELECT name, timezone,
                (SELECT u.username FROM site_members o JOIN users u ON u.id = o.user_id
                 WHERE o.site_id = s.id AND o.role = 'owner' ORDER BY u.id LIMIT 1) AS owner
         FROM sites s WHERE id = $1",
        site.0
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|row| Site {
        id: site.0,
        name: row.name,
        timezone: row.timezone,
        role,
        shared_by: row.owner.filter(|_| role == Role::Viewer),
    }))
}

/// Why a site, or something that belongs to one, has not been changed.
#[derive(Debug)]
pub enum SiteError {
    InvalidName,
    InvalidTimezone,
    /// The user has another site with this name.
    NameTaken,
    UnknownUser(UnknownUser),
    UnknownSite,
    /// Also one of a different site, if the site has been given.
    UnknownCollector,
    /// There is none, or the site never had the one that was given.
    UnknownDevice,
    TooManySites,
    TooManyCollectors,
    Database(sqlx::Error),
    /// The system has no random numbers.
    Token(anyhow::Error),
}

impl fmt::Display for SiteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName => write!(
                f,
                "a name needs 1 to {MAX_NAME_CHARS} characters without line breaks"
            ),
            Self::InvalidTimezone => f.write_str("unknown time zone"),
            Self::NameTaken => f.write_str("this user already has a site with this name"),
            Self::UnknownUser(error) => error.fmt(f),
            Self::UnknownSite => f.write_str("there is no site with this number"),
            Self::UnknownCollector => f.write_str("there is no collector with this number"),
            Self::UnknownDevice => {
                f.write_str("there is no site with this number, or it has no device")
            }
            Self::TooManySites => write!(f, "a user can have at most {MAX_SITES} sites"),
            Self::TooManyCollectors => write!(
                f,
                "a site can have at most {MAX_COLLECTORS} collectors; revoke one first"
            ),
            Self::Database(error) => error.fmt(f),
            Self::Token(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for SiteError {}

impl From<sqlx::Error> for SiteError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

/// Creates a site that belongs to the user with the given name.
pub async fn create_site(
    pool: &PgPool,
    owner: &str,
    name: &str,
    timezone: &str,
) -> Result<SiteId, SiteError> {
    let owner = find_exactly(pool, owner).await?;
    let site = add_site(pool, owner.map_err(SiteError::UnknownUser)?, name, timezone).await?;
    Ok(SiteId(site.id))
}

/// Creates a site that belongs to the given user.
///
/// Sites cannot be deleted, so their number is limited. That no two of them have the same name also
/// keeps a request that is sent twice from leaving a second one behind for ever.
pub(crate) async fn add_site(
    pool: &PgPool,
    owner: UserId,
    name: &str,
    timezone: &str,
) -> Result<Site, SiteError> {
    let name = check_name(name)?;
    let zone = TimeZone::get(timezone).map_err(|_| SiteError::InvalidTimezone)?;
    let timezone = zone.iana_name().ok_or(SiteError::InvalidTimezone)?;
    let mut tx = pool.begin().await?;
    let others = lock_sites_of(&mut tx, owner).await?;
    if others.iter().any(|(_, other)| is_same_name(other, name)) {
        return Err(SiteError::NameTaken);
    }
    if others.len() >= MAX_SITES {
        return Err(SiteError::TooManySites);
    }
    let id = sqlx::query_scalar!(
        "INSERT INTO sites (name, timezone) VALUES ($1, $2) RETURNING id",
        name,
        timezone
    )
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query!(
        "INSERT INTO site_members (site_id, user_id, role, notify_fault, notify_islanded,
                                   notify_collector_offline, notify_device_not_found)
         VALUES ($1, $2, 'owner', true, true, true, true)",
        id,
        owner.0
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Site {
        id,
        name: name.to_owned(),
        timezone: timezone.to_owned(),
        role: Role::Owner,
        shared_by: None,
    })
}

/// Changes the name of a site for everybody who sees it. The user is the one who asks for it, and owns
/// the site.
pub(crate) async fn rename_site(
    pool: &PgPool,
    owner: UserId,
    site: SiteId,
    name: &str,
) -> Result<Site, SiteError> {
    let name = check_name(name)?;
    let mut tx = pool.begin().await?;
    let mut others = lock_sites_of(&mut tx, owner).await?.into_iter();
    if others.any(|(id, other)| id != site.0 && is_same_name(&other, name)) {
        return Err(SiteError::NameTaken);
    }
    let timezone = sqlx::query_scalar!(
        "UPDATE sites SET name = $2 WHERE id = $1 RETURNING timezone",
        site.0,
        name
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(SiteError::UnknownSite)?;
    tx.commit().await?;
    Ok(Site {
        id: site.0,
        name: name.to_owned(),
        timezone,
        role: Role::Owner,
        shared_by: None,
    })
}

/// The postal code of a site. Only for its owner, and to look up the weather.
pub(crate) async fn postal_code(pool: &PgPool, site: SiteId) -> sqlx::Result<Option<PostalCode>> {
    let code = sqlx::query_scalar!("SELECT postal_code FROM sites WHERE id = $1", site.0)
        .fetch_optional(pool)
        .await?;
    Ok(code.flatten().and_then(|code| PostalCode::parse(&code)))
}

/// Changes the postal code of a site, or removes it.
pub(crate) async fn set_postal_code(
    pool: &PgPool,
    site: SiteId,
    code: Option<PostalCode>,
) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE sites SET postal_code = $2 WHERE id = $1",
        site.0,
        code.map(PostalCode::expose)
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Number and name of the sites that belong to a user. Until the end of the transaction, nobody else can
/// add one or rename them in the name of this user.
async fn lock_sites_of(
    connection: &mut PgConnection,
    owner: UserId,
) -> Result<Vec<(i64, String)>, SiteError> {
    sqlx::query_scalar!(
        "SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE",
        owner.0
    )
    .fetch_optional(&mut *connection)
    .await?
    .ok_or(SiteError::UnknownUser(UnknownUser { similar: None }))?;
    let sites = sqlx::query!(
        "SELECT s.id, s.name FROM site_members m JOIN sites s ON s.id = m.site_id
         WHERE m.user_id = $1 AND m.role = 'owner'",
        owner.0
    )
    .fetch_all(connection)
    .await?;
    Ok(sites.into_iter().map(|row| (row.id, row.name)).collect())
}

/// Creates a collector for a site. The token cannot be read again later.
///
/// Of those that have been revoked, only the last ones are kept, for the list of the administrator.
pub async fn create_collector(
    pool: &PgPool,
    site: SiteId,
    name: &str,
) -> Result<(CollectorId, Token), SiteError> {
    let name = check_name(name)?;
    let token = Token::generate().map_err(SiteError::Token)?;
    let mut tx = pool.begin().await?;
    sqlx::query_scalar!(
        "SELECT id FROM sites WHERE id = $1 FOR NO KEY UPDATE",
        site.0
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(SiteError::UnknownSite)?;
    let valid = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM collectors WHERE site_id = $1 AND revoked_at IS NULL"#,
        site.0
    )
    .fetch_one(&mut *tx)
    .await?;
    if valid >= MAX_COLLECTORS {
        return Err(SiteError::TooManyCollectors);
    }
    sqlx::query!(
        "DELETE FROM collectors WHERE id IN (
             SELECT id FROM collectors WHERE site_id = $1 AND revoked_at IS NOT NULL
             ORDER BY revoked_at DESC, id DESC OFFSET $2
         )",
        site.0,
        KEPT_REVOKED
    )
    .execute(&mut *tx)
    .await?;
    let id = sqlx::query_scalar!(
        "INSERT INTO collectors (site_id, name, token_hash) VALUES ($1, $2, $3) RETURNING id",
        site.0,
        name,
        &token.hash()
    )
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok((CollectorId(id), token))
}

/// Makes a token useless, and has the server close its connection. Revoking twice is no error.
pub async fn revoke_collector(pool: &PgPool, collector: CollectorId) -> Result<(), SiteError> {
    revoke(pool, None, collector).await
}

/// Like [`revoke_collector`], but only if the collector belongs to this site.
pub(crate) async fn revoke_collector_of(
    pool: &PgPool,
    site: SiteId,
    collector: CollectorId,
) -> Result<(), SiteError> {
    revoke(pool, Some(site), collector).await
}

async fn revoke(
    pool: &PgPool,
    site: Option<SiteId>,
    collector: CollectorId,
) -> Result<(), SiteError> {
    let mut tx = pool.begin().await?;
    let result = sqlx::query!(
        "UPDATE collectors SET revoked_at = coalesce(revoked_at, now())
         WHERE id = $1 AND site_id = coalesce($2, site_id)",
        collector.0,
        site.map(|site| site.0)
    )
    .execute(&mut *tx)
    .await?;
    if result.rows_affected() == 0 {
        return Err(SiteError::UnknownCollector);
    }
    // Delivered when the transaction is committed, so the server is sure to see the change. It looks for
    // all that have been revoked, so nothing more has to be said.
    sqlx::query("SELECT pg_notify($1, '')")
        .bind(CHANGED_CHANNEL)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Takes the device away from a site, so that another site can have it. For a device that has been
/// replaced or has moved. The readings stay. If the same device is registered again, its energy is counted
/// on without a gap.
///
/// The server hears of it through PostgreSQL. Collectors that read the device are told to stop, and the
/// owner of the site decides about the next one, also if that is the same.
pub async fn release_device(pool: &PgPool, now: Timestamp, site: SiteId) -> Result<(), SiteError> {
    let mut tx = pool.begin().await?;
    let result = sqlx::query!(
        "UPDATE devices SET released_at = $2 WHERE site_id = $1 AND released_at IS NULL",
        site.0,
        now.to_sqlx()
    )
    .execute(&mut *tx)
    .await?;
    if result.rows_affected() == 0 {
        return Err(SiteError::UnknownDevice);
    }
    // Delivered when the transaction is committed.
    sqlx::query("SELECT pg_notify($1, $2)")
        .bind(CHANGED_CHANNEL)
        .bind(site.0.to_string())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Like [`release_device`], but only this device, given by its number in the table. So it never hits one
/// that has taken its place, and releasing it twice is no error. Collectors are not told.
pub(crate) async fn release_device_of(
    pool: &PgPool,
    now: Timestamp,
    site: SiteId,
    device: i64,
) -> Result<(), SiteError> {
    let result = sqlx::query!(
        "UPDATE devices SET released_at = coalesce(released_at, $3) WHERE id = $1 AND site_id = $2",
        device,
        site.0,
        now.to_sqlx()
    )
    .execute(pool)
    .await?;
    if result.rows_affected() == 0 {
        return Err(SiteError::UnknownDevice);
    }
    Ok(())
}

/// To whom a token belongs.
pub(crate) enum TokenOwner {
    Collector(CollectorId, SiteId),
    /// It has been revoked. The owner of the site can be told that somebody still uses it.
    Revoked(SiteId),
    Unknown,
}

/// Finds the collector that a token belongs to.
pub(crate) async fn authenticate(pool: &PgPool, token: &Token) -> sqlx::Result<TokenOwner> {
    let row = sqlx::query!(
        r#"SELECT id, site_id, revoked_at IS NOT NULL AS "is_revoked!"
           FROM collectors WHERE token_hash = $1"#,
        &token.hash()
    )
    .fetch_optional(pool)
    .await?;
    Ok(match row {
        Some(row) if row.is_revoked => TokenOwner::Revoked(SiteId(row.site_id)),
        Some(row) => TokenOwner::Collector(CollectorId(row.id), SiteId(row.site_id)),
        None => TokenOwner::Unknown,
    })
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
    pub created_at: Timestamp,
    /// Name of the user whose invitation it was. `None` for those that were created with a command.
    pub invited_by: Option<String>,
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
    let rows = sqlx::query!(
        r#"SELECT u.id, u.username, u.is_admin, u.created_at, i.username AS "invited_by?"
           FROM users u LEFT JOIN users i ON i.id = u.invited_by ORDER BY u.id"#
    )
    .fetch_all(pool)
    .await?;
    let users = rows.into_iter().map(|row| UserInfo {
        id: row.id,
        username: row.username,
        is_admin: row.is_admin,
        created_at: row.created_at.into(),
        invited_by: row.invited_by,
    });
    Ok(users.collect())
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

/// The name of a site or a collector as it is stored: without the space around it, on one line, and with
/// something to see. Characters that change the direction of the text are refused, because they would
/// also turn around what follows the name on a screen.
pub(crate) fn check_name(name: &str) -> Result<&str, SiteError> {
    let is_direction = CodePointSetData::new::<BidiControl>();
    let is_line_break = |c| matches!(c, '\u{2028}' | '\u{2029}');
    let name = name.trim();
    let is_right = visible_part(name).any(is_visible)
        && name.chars().count() <= MAX_NAME_CHARS
        && !name
            .chars()
            .any(|c| c.is_control() || is_direction.contains(c) || is_line_break(c));
    is_right.then_some(name).ok_or(SiteError::InvalidName)
}

/// A name without the characters that show nothing by themselves. Some are needed inside of a name, as
/// in an emoji made of several, but none makes a difference that people could see.
fn visible_part(name: &str) -> impl Iterator<Item = char> + '_ {
    let is_ignorable = CodePointSetData::new::<DefaultIgnorableCodePoint>();
    name.chars().filter(move |c| !is_ignorable.contains(*c))
}

/// Whether a character shows something even if it is alone.
fn is_visible(c: char) -> bool {
    // The only symbol without any ink.
    const EMPTY_BRAILLE: char = '\u{2800}';
    let group = CodePointMapData::<GeneralCategory>::new().get(c);
    let shows = GeneralCategoryGroup::Letter
        .union(GeneralCategoryGroup::Number)
        .union(GeneralCategoryGroup::Punctuation)
        .union(GeneralCategoryGroup::Symbol)
        // For characters that are newer than these tables.
        .union(GeneralCategoryGroup::Unassigned);
    shows.contains(group) && c != EMPTY_BRAILLE
}

/// Whether two names look the same.
fn is_same_name(a: &str, b: &str) -> bool {
    visible_part(a).eq(visible_part(b))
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
    fn names_are_one_line_with_something_to_see() {
        for (name, expected) in [
            ("自宅", "自宅"),
            (" \u{3000}Home of Alice\n", "Home of Alice"),
            ("👨\u{200d}👩\u{200d}👧 の家", "👨\u{200d}👩\u{200d}👧 の家"),
            ("<b>'\"&", "<b>'\"&"),
            // A country flag made of letters, one made of tags, a heart in colour, a digit in a box, and a
            // kanji in one of its forms.
            ("🇯🇵", "🇯🇵"),
            (
                "🏴\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}",
                "🏴\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}",
            ),
            ("❤\u{fe0f}", "❤\u{fe0f}"),
            ("1\u{fe0f}\u{20e3}", "1\u{fe0f}\u{20e3}"),
            ("葛\u{e0100}城の家", "葛\u{e0100}城の家"),
            ("か\u{3099}", "か\u{3099}"),
            ("집", "집"),
            ("!", "!"),
            (&"家".repeat(50), &"家".repeat(50)),
        ] {
            assert_eq!(check_name(name).unwrap(), expected);
        }
        for name in [
            "",
            " \u{3000}\t",
            "\u{200b}",
            "\u{feff}\u{2060}",
            "\u{2800}",
            "\u{115f}",
            "\u{1160}",
            "\u{3164}",
            "\u{ffa0}",
            "\u{fe0f}",
            "\u{34f}",
            "\u{180e}",
            "\u{e0020}",
            "\u{200d}",
            "\u{ad}",
            "\u{301}",
            "\u{3099}",
            "\u{e000}",
            "a\nb",
            "a\tb",
            "a\0",
            "a\u{7f}",
            "a\u{85}b",
            "a\u{2028}b",
            "a\u{2029}b",
            "a\u{202e}b",
            "a\u{61c}b",
            "a\u{200e}b",
            "a\u{200f}b",
            "a\u{2067}b",
            &"家".repeat(51),
        ] {
            assert!(check_name(name).is_err(), "{name:?}");
        }
    }

    #[test]
    fn names_that_look_the_same_are_the_same() {
        for same in ["家", "家\u{200b}", "\u{2060}家", "家\u{fe0f}", "\u{ad}家"] {
            assert!(
                is_same_name("家", same) && is_same_name(same, "家"),
                "{same:?}"
            );
        }
        for (a, b) in [("家", "家2"), ("Home", "home"), ("家", "宅"), ("a b", "ab")] {
            assert!(!is_same_name(a, b), "{a} {b}");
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
