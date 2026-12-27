//! The browsers that get notifications, and what a member of a home wants to know.
//!
//! A subscription belongs to a session, and the database deletes it together with that. So nothing else has to
//! be done where a session ends. One that has expired can still be there, and so can one that was made for
//! another key of this server: whoever sends anything asks the function `usable_push_subscriptions`
//! (migration `0008`), as [`of_session`] does.
//!
//! A session can have several: Safari on a Mac hands its cookies to the web app that is added to the Dock. A browser
//! names its own with the [`AddressHash`], since the address never goes out again.
//!
//! # Locks
//!
//! [`register`] locks the user, then the session, as everything does that ends sessions (`api::session`), and
//! only then touches subscriptions. Deleting a session also waits for its subscription, so in another order two
//! of them could wait for each other.

use jiff::Timestamp;
use jiff_sqlx::ToSqlx as _;
use sqlx::{PgExecutor, PgPool};

use crate::{
    SiteId, UserId,
    api::sessions_used_after,
    push::{Address, BrowserKeys, Sender, Subscription},
    token::SessionToken,
};

/// Subscriptions of one user. More than anybody has devices; those that are not used any more can stay for
/// 90 days.
const MAX_PER_USER: i64 = 20;

/// Any number that nothing else in this database uses for a lock.
const LOCK: i64 = 0x7075_7368;

/// SHA-256 of an address exactly as the browser has written it.
pub(crate) type AddressHash = [u8; 32];

/// What a browser wants to have registered.
pub(crate) struct Registration {
    pub to: Subscription,
    pub address_hash: AddressHash,
    /// The one that the same browser had before and has given up.
    pub replaces: Option<AddressHash>,
    /// Of the page that it has open.
    pub origin: String,
}

/// What has become of a registration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Registered {
    /// It was there already.
    Before,
    Now,
    /// The session has just ended.
    NoSession,
}

/// A subscription to which something may be sent now.
pub(crate) struct Usable {
    pub id: i64,
    pub to: Subscription,
    pub address_hash: Vec<u8>,
    pub origin: String,
}

/// Those of this session, without any whose push service is not accepted any more.
pub(crate) async fn of_session(
    connection: impl PgExecutor<'_>,
    sender: &Sender,
    session: &SessionToken,
    now: Timestamp,
) -> sqlx::Result<Vec<Usable>> {
    let rows = sqlx::query!(
        r#"SELECT id AS "id!", address AS "address!", address_hash AS "address_hash!",
                  browser_key AS "browser_key!", browser_secret AS "browser_secret!", origin AS "origin!"
           FROM usable_push_subscriptions($1, $2) WHERE session_hash = $3"#,
        sender.public_key(),
        sessions_used_after(now).to_sqlx(),
        &session.hash()
    )
    .fetch_all(connection)
    .await?;
    let usable = rows.into_iter().filter_map(|row| {
        let to = Subscription {
            address: sender.address(&row.address).ok()?,
            keys: BrowserKeys::restore(&row.browser_key, &row.browser_secret)?,
        };
        Some(Usable {
            id: row.id,
            to,
            address_hash: row.address_hash,
            origin: row.origin,
        })
    });
    Ok(usable.collect())
}

/// The one of this session that has this address.
pub(crate) async fn find(
    connection: impl PgExecutor<'_>,
    sender: &Sender,
    session: &SessionToken,
    address: &AddressHash,
    now: Timestamp,
) -> sqlx::Result<Option<Usable>> {
    let own = of_session(connection, sender, session, now).await?;
    Ok(own.into_iter().find(|own| own.address_hash == address))
}

/// Registers a browser of a session. If another session has the same address, it loses that: it is the same
/// browser, in which somebody has logged in anew. If the user has too many, the oldest go.
///
/// One that takes the place of another keeps what that was told, because it is the same browser with the same
/// notifications on its screen. If several have registered by themselves, each knows only what it was told itself.
///
/// Nothing is written if nothing has changed.
pub(crate) async fn register(
    pool: &PgPool,
    sender: &Sender,
    user: UserId,
    session: &SessionToken,
    new: &Registration,
    now: Timestamp,
) -> sqlx::Result<Registered> {
    let known = find(pool, sender, session, &new.address_hash, now).await?;
    let is_known = known.is_some_and(|known| known.to == new.to && known.origin == new.origin);
    let old = new.replaces.filter(|old| *old != new.address_hash);
    if is_known && old.is_none() {
        return Ok(Registered::Before);
    }

    let mut tx = pool.begin().await?;
    sqlx::query!(
        "SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE",
        user.0
    )
    .fetch_optional(&mut *tx)
    .await?;
    let is_valid = sqlx::query_scalar!(
        "SELECT user_id FROM sessions WHERE token_hash = $1 AND user_id = $2 AND last_used_at > $3
         FOR KEY SHARE",
        &session.hash(),
        user.0,
        sessions_used_after(now).to_sqlx()
    )
    .fetch_optional(&mut *tx)
    .await?
    .is_some();
    if !is_valid {
        return Ok(Registered::NoSession);
    }
    // Of two that want the same address, or each that of the other, one is after the other.
    sqlx::query!("SELECT pg_advisory_xact_lock($1)", LOCK)
        .fetch_one(&mut *tx)
        .await?;
    let address = new.to.address.expose();
    sqlx::query!(
        "DELETE FROM push_subscriptions WHERE address = $1 AND session_hash <> $2",
        address,
        &session.hash()
    )
    .execute(&mut *tx)
    .await?;
    if let Some(old) = old {
        sqlx::query!(
            "UPDATE push_subscriptions SET address = $3, address_hash = $4
             WHERE session_hash = $1 AND address_hash = $2
               AND NOT EXISTS (SELECT FROM push_subscriptions WHERE address = $3)",
            &session.hash(),
            &old,
            address,
            &new.address_hash
        )
        .execute(&mut *tx)
        .await?;
        // Only if the new one was there already.
        sqlx::query!(
            "DELETE FROM push_subscriptions
             WHERE session_hash = $1 AND address_hash = $2 AND address <> $3",
            &session.hash(),
            &old,
            address
        )
        .execute(&mut *tx)
        .await?;
    }
    let (key, secret) = new.to.keys.expose();
    // With another key of this server, the browser could not get anything until now.
    sqlx::query!(
        "INSERT INTO push_subscriptions AS old
             (session_hash, address, address_hash, browser_key, browser_secret, origin, server_key,
              registered_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         ON CONFLICT (address) DO UPDATE
         SET address_hash = excluded.address_hash,
             browser_key = excluded.browser_key, browser_secret = excluded.browser_secret,
             origin = excluded.origin, server_key = excluded.server_key,
             registered_at = CASE WHEN old.server_key = excluded.server_key
                 THEN old.registered_at ELSE excluded.registered_at END",
        &session.hash(),
        address,
        &new.address_hash,
        key,
        secret,
        new.origin,
        sender.public_key(),
        now.to_sqlx()
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "DELETE FROM push_subscriptions WHERE id IN (
             SELECT p.id FROM push_subscriptions p JOIN sessions s ON s.token_hash = p.session_hash
             WHERE s.user_id = $1
             ORDER BY p.address = $2 DESC, p.registered_at DESC, p.id DESC OFFSET $3
         )",
        user.0,
        address,
        MAX_PER_USER
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Registered::Now)
}

/// Ends one of a session. Returns whether it was there.
pub(crate) async fn remove(
    pool: &PgPool,
    session: &SessionToken,
    address: &AddressHash,
) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "DELETE FROM push_subscriptions WHERE session_hash = $1 AND address_hash = $2",
        &session.hash(),
        address
    )
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Ends one that the push service does not know any more, unless the browser has registered another address in
/// the meantime.
pub(crate) async fn remove_gone(pool: &PgPool, id: i64, address: &Address) -> sqlx::Result<()> {
    sqlx::query!(
        "DELETE FROM push_subscriptions WHERE id = $1 AND address = $2",
        id,
        address.expose()
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Of what a member of a home wants to be notified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Wishes {
    pub fault: bool,
    pub islanded: bool,
    pub collector_offline: bool,
    pub device_not_found: bool,
}

/// `None` if the user is no member.
pub(crate) async fn wishes(
    pool: &PgPool,
    site: SiteId,
    user: UserId,
) -> sqlx::Result<Option<Wishes>> {
    sqlx::query_as!(
        Wishes,
        "SELECT notify_fault AS fault, notify_islanded AS islanded,
                notify_collector_offline AS collector_offline,
                notify_device_not_found AS device_not_found
         FROM site_members WHERE site_id = $1 AND user_id = $2",
        site.0,
        user.0
    )
    .fetch_optional(pool)
    .await
}

/// Returns `false` if the user is no member.
pub(crate) async fn set_wishes(
    pool: &PgPool,
    site: SiteId,
    user: UserId,
    wishes: Wishes,
) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "UPDATE site_members
         SET notify_fault = $3, notify_islanded = $4, notify_collector_offline = $5,
             notify_device_not_found = $6
         WHERE site_id = $1 AND user_id = $2",
        site.0,
        user.0,
        wishes.fault,
        wishes.islanded,
        wishes.collector_offline,
        wishes.device_not_found
    )
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}
