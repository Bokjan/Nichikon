//! Which device belongs to which site.

use jiff::Timestamp;
use jiff_sqlx::ToSqlx as _;
use nichikon_protocol::{HexBytes, SerialNumber};
use sqlx::{PgConnection, PgExecutor, PgPool};
use tracing::warn;

use crate::{SiteId, hub::OtherDevice, ingest::lock_site};

/// The identification number of the device that the site has.
pub(crate) async fn of_site(pool: &PgPool, site: SiteId) -> sqlx::Result<Option<Vec<u8>>> {
    // The lock waits for the end of a change that has already looked for connections.
    sqlx::query_scalar!(
        "SELECT unique_id FROM devices WHERE site_id = $1 AND released_at IS NULL FOR SHARE",
        site.0
    )
    .fetch_optional(pool)
    .await
}

/// The site that has a device.
pub(crate) async fn owner(pool: &PgPool, unique_id: &HexBytes) -> sqlx::Result<Option<SiteId>> {
    let owner = sqlx::query_scalar!(
        "SELECT site_id FROM devices WHERE unique_id = $1 AND released_at IS NULL",
        unique_id.as_bytes()
    );
    Ok(owner.fetch_optional(pool).await?.map(SiteId))
}

/// When the site has last lost this device. `None` if it never had it.
pub(crate) async fn released_at(
    pool: &PgPool,
    site: SiteId,
    unique_id: &HexBytes,
) -> sqlx::Result<Option<Timestamp>> {
    let released = sqlx::query_scalar!(
        "SELECT max(released_at) FROM devices WHERE site_id = $1 AND unique_id = $2",
        site.0,
        unique_id.as_bytes()
    );
    Ok(released.fetch_one(pool).await?.map(Into::into))
}

/// Whether the site has this device. If so, keeps what else is known about it.
///
/// Never binds it: that a collector remembers a device does not mean that it is still there.
pub(crate) async fn confirm(
    pool: &PgPool,
    site: SiteId,
    unique_id: &HexBytes,
    product_code: Option<&str>,
    serial_number: Option<&SerialNumber>,
) -> sqlx::Result<bool> {
    let known = sqlx::query!(
        "UPDATE devices SET product_code = coalesce($3, product_code),
                            serial_number = coalesce($4, serial_number)
         WHERE site_id = $1 AND unique_id = $2 AND released_at IS NULL",
        site.0,
        unique_id.as_bytes(),
        product_code,
        serial_number.map(SerialNumber::expose)
    )
    .execute(pool)
    .await?;
    Ok(known.rows_affected() == 1)
}

/// How a change of the device by the owner of a site has ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Switched {
    /// The site has the new device, perhaps already before.
    Done,
    /// The site has another device than the one to be replaced, or that one is still being read.
    NotAsExpected,
    /// The new device belongs to another site.
    OtherSite,
}

/// Replaces the device of a site, given by its number in the table, by one that a collector has
/// reported. `None` if the site has none.
///
/// `is_in_use` is asked whether the present device is still being read, while nobody else can bind one.
pub(crate) async fn switch(
    pool: &PgPool,
    now: Timestamp,
    site: SiteId,
    from: Option<i64>,
    to: &OtherDevice,
    is_in_use: impl FnOnce() -> bool,
) -> sqlx::Result<Switched> {
    let mut tx = pool.begin().await?;
    lock_site(&mut tx, site).await?;
    let present = sqlx::query!(
        "SELECT id, unique_id FROM devices WHERE site_id = $1 AND released_at IS NULL FOR UPDATE",
        site.0
    )
    .fetch_optional(&mut *tx)
    .await?;
    if present
        .as_ref()
        .is_some_and(|d| d.unique_id == to.id.as_bytes())
    {
        return Ok(Switched::Done);
    }
    let present = present.map(|device| device.id);
    if present != from || (present.is_some() && is_in_use()) {
        return Ok(Switched::NotAsExpected);
    }
    // Before giving up the old one. Two homes that exchange their devices would otherwise wait for each
    // other: each has released what the other one wants.
    let owner = sqlx::query_scalar!(
        "SELECT site_id FROM devices WHERE unique_id = $1 AND released_at IS NULL",
        to.id.as_bytes()
    )
    .fetch_optional(&mut *tx)
    .await?;
    if owner.is_some() {
        return Ok(Switched::OtherSite);
    }
    sqlx::query!(
        "UPDATE devices SET released_at = $2 WHERE id = $1",
        present,
        now.to_sqlx()
    )
    .execute(&mut *tx)
    .await?;
    let number = to.serial_number.as_ref().map(SerialNumber::expose);
    let code = to.product_code.as_deref();
    if !insert(&mut tx, now, site, &to.id, code, number).await? {
        // Dropping the transaction keeps the old one.
        return Ok(Switched::OtherSite);
    }
    sqlx::query!(
        "UPDATE sites SET refused_device = NULL WHERE id = $1",
        site.0
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Switched::Done)
}

/// Gives a site another device, or the same one again, as its owner would. Returns `false` if it belongs to
/// another site.
///
/// For programs without a collector that reports the device.
pub async fn replace(
    pool: &PgPool,
    now: Timestamp,
    site: SiteId,
    unique_id: &HexBytes,
) -> sqlx::Result<bool> {
    let present = sqlx::query_scalar!(
        "SELECT id FROM devices WHERE site_id = $1 AND released_at IS NULL",
        site.0
    )
    .fetch_optional(pool)
    .await?;
    let device = OtherDevice {
        id: unique_id.clone(),
        product_code: None,
        serial_number: None,
        is_read: true,
        can_switch: false,
    };
    let switched = switch(pool, now, site, present, &device, || false).await?;
    Ok(switched == Switched::Done)
}

/// Binds the device to the site if it is the first one of the site and has no other site. Returns whether
/// they belong together.
///
/// A site that has had a device only gets another one from its owner, with [`switch`]. Otherwise a device
/// that has just been released, perhaps because it is that of a neighbour, would be back at once.
///
/// If not, the log says which site has the device. That is for the operator only: a collector must
/// not learn anything about other sites.
pub async fn bind(
    pool: &PgPool,
    now: Timestamp,
    site: SiteId,
    unique_id: &HexBytes,
    product_code: Option<&str>,
    serial_number: Option<&SerialNumber>,
) -> sqlx::Result<bool> {
    let serial_number = serial_number.map(SerialNumber::expose);
    let mut tx = pool.begin().await?;
    // No reading may be stored between looking for the last one and binding the device.
    lock_site(&mut tx, site).await?;
    let known = sqlx::query!(
        "UPDATE devices SET product_code = coalesce($3, product_code),
                            serial_number = coalesce($4, serial_number)
         WHERE site_id = $1 AND unique_id = $2 AND released_at IS NULL",
        site.0,
        unique_id.as_bytes(),
        product_code,
        serial_number
    )
    .execute(&mut *tx)
    .await?;
    let bound = known.rows_affected() == 1
        || !had_any(&mut *tx, site).await?
            && insert(&mut tx, now, site, unique_id, product_code, serial_number).await?;
    sqlx::query!(
        "UPDATE sites SET refused_device = $2
         WHERE id = $1 AND refused_device IS DISTINCT FROM $2",
        site.0,
        (!bound).then(|| unique_id.as_bytes())
    )
    .execute(&mut *tx)
    .await?;
    if !bound {
        let owner = sqlx::query_scalar!(
            "SELECT site_id FROM devices WHERE unique_id = $1 AND released_at IS NULL",
            unique_id.as_bytes()
        )
        .fetch_optional(&mut *tx)
        .await?;
        match owner {
            Some(owner) => warn!(site = site.0, owner, "the device belongs to another site"),
            None => warn!(
                site = site.0,
                "the site has a different device, or its owner has to confirm this one"
            ),
        }
    }
    tx.commit().await?;
    Ok(bound)
}

/// Whether the site has or had a device.
pub(crate) async fn had_any(executor: impl PgExecutor<'_>, site: SiteId) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT FROM devices WHERE site_id = $1) AS "had_any!""#,
        site.0
    )
    .fetch_one(executor)
    .await
}

/// Returns `false` if the site has another device or the device has another site.
async fn insert(
    connection: &mut PgConnection,
    now: Timestamp,
    site: SiteId,
    unique_id: &HexBytes,
    product_code: Option<&str>,
    serial_number: Option<&str>,
) -> sqlx::Result<bool> {
    // Devices that were released before they gave a reading. If the one before them comes back,
    // nothing has changed.
    sqlx::query!(
        "DELETE FROM devices WHERE site_id = $1 AND released_at IS NOT NULL
             AND coalesce(previous_until, 'epoch')
                 >= coalesce((SELECT ts FROM site_latest WHERE site_id = $1), 'epoch')",
        site.0
    )
    .execute(&mut *connection)
    .await?;
    // Errors about duplicate keys contain the key, and the identification number must not get into
    // a log. DO NOTHING avoids them.
    let inserted = sqlx::query!(
        "INSERT INTO devices (site_id, unique_id, product_code, serial_number, bound_at,
                              previous_until)
         VALUES ($1, $2, $3, $4, $5, (
             SELECT CASE WHEN last.unique_id <> $2 THEN latest.ts END
             FROM devices last JOIN site_latest latest USING (site_id)
             WHERE last.site_id = $1 ORDER BY last.id DESC LIMIT 1
         ))
         ON CONFLICT DO NOTHING",
        site.0,
        unique_id.as_bytes(),
        product_code,
        serial_number,
        now.to_sqlx()
    )
    .execute(connection)
    .await?;
    Ok(inserted.rows_affected() == 1)
}
