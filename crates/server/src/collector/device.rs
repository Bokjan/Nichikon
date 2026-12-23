use nichikon_protocol::HexBytes;
use sqlx::PgPool;

use crate::SiteId;

/// Whether the site has a device.
pub async fn is_bound(pool: &PgPool, site: SiteId) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT FROM devices WHERE site_id = $1) AS "bound!""#,
        site.0
    )
    .fetch_one(pool)
    .await
}

/// Binds the device to the site if neither is bound yet. Returns whether they belong together.
pub async fn bind(
    pool: &PgPool,
    site: SiteId,
    unique_id: &HexBytes,
    product_code: Option<&str>,
) -> sqlx::Result<bool> {
    // Errors about duplicate keys contain the key, and the identification number must not get into
    // a log. DO NOTHING avoids them.
    sqlx::query!(
        "INSERT INTO devices (site_id, unique_id, product_code) VALUES ($1, $2, $3)
         ON CONFLICT DO NOTHING",
        site.0,
        unique_id.as_bytes(),
        product_code
    )
    .execute(pool)
    .await?;
    let updated = sqlx::query!(
        "UPDATE devices SET product_code = coalesce($3, product_code)
         WHERE site_id = $1 AND unique_id = $2",
        site.0,
        unique_id.as_bytes(),
        product_code
    )
    .execute(pool)
    .await?;
    Ok(updated.rows_affected() == 1)
}
