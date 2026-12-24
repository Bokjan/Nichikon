//! Stores a long past at once. The server itself never does that; `nichikon-history` does, which makes
//! up some years for development.
//!
//! Storing every reading and calculating the rollups from what is stored would take many minutes for
//! some years, and most of the readings would be dropped at once. So here the readings are in memory,
//! and only those that are to stay are stored. Everything else is as usual: the same functions
//! calculate the rollups, and [`drop_expired`](crate::partitions::drop_expired) can follow.

use jiff::civil::Date;
use sqlx::PgPool;

use crate::{
    Reading, SiteId, db,
    minutes::{self, Finished, MinutePower},
    rollup,
};

/// Calculates the rollups of the days from `first` up to, but not including, `next`, and stores the
/// readings of these days if `keep` is set. Nothing is marked in `rollup_dirty`.
///
/// `readings` come with the powers within their minutes. They are in order of time and all have all
/// counters. They go beyond the days, as far as energy needs it: at least from the last one that is
/// half an hour older than the start until a quarter of an hour after the end. The partitions have to
/// exist, and a device that has been replaced has to be known.
pub async fn store_days(
    pool: &PgPool,
    site: SiteId,
    readings: &[(Reading, MinutePower)],
    first: Date,
    next: Date,
    keep: bool,
) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    let days = rollup::calculate_days(&mut tx, site, readings, first, next).await?;
    if keep {
        let is_within = |ts| days.start <= ts && ts < days.end;
        let kept = readings.iter().filter(|(reading, _)| is_within(reading.ts));
        let mut powers: Vec<Finished> = Vec::new();
        for (reading, power) in kept {
            db::insert_reading(&mut tx, site, reading).await?;
            powers.push((site, reading.ts, *power));
        }
        minutes::add(&mut tx, &powers).await?;
    }
    tx.commit().await
}
