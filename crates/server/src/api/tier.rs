//! How fine the data is that is left of a time.

use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx as _;
use sqlx::PgPool;

use crate::{
    SiteId,
    partitions::{self, ROLLUP_15M, SAMPLES_1M},
};

/// So much time without readings is not worth mentioning. It is enough for those that are lost when a
/// collector is started again or the network fails for a moment.
pub const TOLERANCE: SignedDuration = SignedDuration::from_mins(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    Minute,
    Quarter,
    Hour,
}

impl Tier {
    pub fn step(self) -> SignedDuration {
        SignedDuration::from_mins(match self {
            Self::Minute => 1,
            Self::Quarter => 15,
            Self::Hour => 60,
        })
    }
}

/// The finest tier that has lost none of its data of this period, but none that is finer than
/// `finest`. So all of an answer is equally fine.
pub async fn choose(
    pool: &PgPool,
    site: SiteId,
    finest: Tier,
    start: Timestamp,
    end: Timestamp,
) -> sqlx::Result<Tier> {
    if finest == Tier::Minute && !has_lost_data(pool, SAMPLES_1M, site, start, end).await? {
        return Ok(Tier::Minute);
    }
    if finest != Tier::Hour && !has_lost_data(pool, ROLLUP_15M, site, start, end).await? {
        return Ok(Tier::Quarter);
    }
    Ok(Tier::Hour)
}

/// Whether the table had data of the site in this period that has been dropped.
///
/// The retention settings alone cannot tell. Data stays up to a month longer, since whole months
/// are dropped, or even longer while rollups are pending. And if the settings have been raised,
/// what was dropped before does not come back. So this looks at the partitions: they are dropped
/// from the oldest one on, and what is before the oldest one that is left is gone.
///
/// But there may also have never been anything, if the server was set up later. A coarser tier would
/// show nothing more then. The hourly rollups are never dropped, so they know.
async fn has_lost_data(
    pool: &PgPool,
    table: &str,
    site: SiteId,
    start: Timestamp,
    end: Timestamp,
) -> sqlx::Result<bool> {
    let oldest = partitions::oldest(pool, table).await?;
    let end = oldest.map_or(end, |oldest| oldest.min(end));
    if end <= start {
        return Ok(false);
    }
    has_readings(pool, site, Some(start), end).await
}

/// Whether the site has ever had a reading from `start`, or from any time, up to `end`.
///
/// This looks at whole hours of the site, and takes those that start in this time. An hour that goes on
/// after `end` therefore counts as a whole. For a midnight of the site, that makes no difference. For
/// the start of a partition, which is a midnight in UTC, it does in zones such as +05:30: if the very
/// first readings of a site are in this one hour, a coarser tier than necessary is chosen.
pub async fn has_readings(
    pool: &PgPool,
    site: SiteId,
    start: Option<Timestamp>,
    end: Timestamp,
) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (
               SELECT FROM rollup_1h
               WHERE site_id = $1 AND bucket_start >= coalesce($2, '-infinity'::timestamptz)
                 AND bucket_start < $3 AND samples > 0
           ) AS "has_readings!""#,
        site.0,
        start.map(|start| start.to_sqlx()) as _,
        end.to_sqlx()
    )
    .fetch_one(pool)
    .await
}
