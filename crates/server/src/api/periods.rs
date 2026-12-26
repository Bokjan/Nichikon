//! When something was different from usual: restraint, faults, times without the grid, missing readings,
//! and which mode was selected.

use std::collections::BTreeMap;

use axum::{Json, extract::State};
use jiff::{Timestamp, ToSpan as _};
use jiff_sqlx::ToSqlx as _;
use nichikon_decoder::{GridConnection, OutputRestraint};
use serde::Serialize;
use sqlx::PgPool;
use utoipa::ToSchema;

use super::{
    access::SiteAccess,
    current::Mode,
    error::{ApiError, ErrorBody, ErrorCode},
    period::{Dates, MAX_YEARS, last_full_minute},
    tier::{self, TOLERANCE, Tier},
};
use crate::{SiteId, db::column, rollup::calendar, server::AppState};

/// Up to here, every minute is looked at, if it is still there.
pub const MAX_DAYS_BY_MINUTE: i32 = 31;
/// Up to here, every quarter of an hour. As long as they are usually kept.
const MAX_YEARS_BY_QUARTER: i32 = 3;

/// Most periods of one kind in an answer. A month in which something changes every hour or two fits.
pub const MAX_PER_KIND: usize = 500;

/// When something was different from usual.
#[derive(Debug, Serialize, ToSchema)]
pub struct Periods {
    /// In order of their start. Those of different kinds can overlap.
    periods: Vec<Period>,
    /// Kinds that have more periods than fit into an answer. Only the newest 500 of each are listed.
    /// Shorter periods of time have all.
    truncated: Vec<PeriodKind>,
}

/// A time in which something was the case without a break. It is cut off where the time that was
/// asked for starts and ends, and at the last full minute before the present.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Period {
    kind: PeriodKind,
    #[schema(value_type = String, format = DateTime)]
    start: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    end: Timestamp,
    /// Only for the kind `mode`, otherwise `null`.
    #[schema(required)]
    mode: Option<Mode>,
    /// Only for the kind `fault`: the code that the device gives. What the codes mean is not public.
    /// `null` also if the device gave none.
    #[schema(required)]
    code: Option<i32>,
}

/// `restraint`: the output of the solar panels was restrained. `fault`: the device reported a fault.
/// `islanded`: the home was supplied without the grid; the device does not say why. `mode`: which operation
/// mode was selected. `missing`: there are no readings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PeriodKind {
    Restraint,
    Fault,
    Islanded,
    Mode,
    Missing,
}

/// Times of restraint, faults, supply without the grid and missing readings, and of each operation mode
///
/// For up to 100 years. The times are as exact as the data that is left: to the minute for up to 31
/// days, and to 15 minutes or an hour for more or older ones. There, restraint, a fault and
/// supply without the grid take up the whole step in which they occurred, the mode is the last one of
/// the step, and readings count as missing if there are less than half of them.
///
/// Up to 3 minutes without readings are not listed, and do not end the other periods.
#[utoipa::path(
    get,
    path = "/sites/{id}/periods",
    params(("id" = i64, Path, description = "Number of the site"), Dates),
    responses(
        (status = 200, description = "The periods", body = Periods),
        (status = 400, description = "`invalid_request`, also if the time is too long", body = ErrorBody),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if the user may not see the site", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn get_periods(
    State(app): State<AppState>,
    access: SiteAccess,
    dates: Dates,
) -> Result<Json<Periods>, ApiError> {
    if dates.is_longer_than(MAX_YEARS.years()) {
        return Err(ErrorCode::InvalidRequest.into());
    }
    let (pool, site) = (&app.pool, access.site);
    let zone = calendar::zone_of(site, &access.details(&app).await?.timezone);
    let (start, end) = dates.bounds(&zone)?;
    let tier = tier::choose(pool, site, finest(&dates), start, end).await?;
    let until = end.min(last_full_minute(app.clock.now()));
    let sections = read(pool, site, tier, start, until).await?;
    let missing_from = if tier::has_readings(pool, site, None, start).await? {
        Some(start)
    } else {
        // Before the first reading of all, nothing is missing. Its row can be sparse for that reason.
        sections.first().map(|first| match first.is_sparse {
            true => (first.start + tier.step()).min(first.end),
            false => first.start,
        })
    };
    Ok(Json(Periods::new(
        periods(&sections, missing_from, until),
        MAX_PER_KIND,
    )))
}

/// How finely so many days are looked at, if the data is still there.
pub fn finest(dates: &Dates) -> Tier {
    if dates.days() <= MAX_DAYS_BY_MINUTE {
        Tier::Minute
    } else if !dates.is_longer_than(MAX_YEARS_BY_QUARTER.years()) {
        Tier::Quarter
    } else {
        Tier::Hour
    }
}

/// What the readings say about the time from `start` up to `until`.
pub async fn read(
    pool: &PgPool,
    site: SiteId,
    tier: Tier,
    start: Timestamp,
    until: Timestamp,
) -> sqlx::Result<Vec<Section>> {
    let changes = match tier {
        Tier::Minute => read_minutes(pool, site, start, until).await?,
        Tier::Quarter => read_quarters(pool, site, start, until).await?,
        Tier::Hour => read_hours(pool, site, start, until).await?,
    };
    Ok(sections(&changes, tier, until))
}

/// A row that differs from the one before it, that does not follow it directly, or that is the last one.
struct Change {
    ts: jiff_sqlx::Timestamp,
    /// The row before it.
    previous: Option<jiff_sqlx::Timestamp>,
    restrained: Option<bool>,
    fault: Option<bool>,
    code: Option<i32>,
    mode: Option<i16>,
    islanded: Option<bool>,
    /// Whether most readings of the row are missing.
    is_sparse: bool,
}

async fn read_minutes(
    pool: &PgPool,
    site: SiteId,
    start: Timestamp,
    until: Timestamp,
) -> sqlx::Result<Vec<Change>> {
    sqlx::query!(
        r#"WITH states AS (
               SELECT ts, output_restraint AS restraint, fault, fault_code AS code,
                      operation_mode AS mode, grid_connection AS connection
               FROM samples_1m WHERE site_id = $1 AND ts >= $2 AND ts < $3
           ), steps AS (
               SELECT *, lag(ts) OVER w AS previous, lead(ts) OVER w AS next,
                      ROW(restraint, fault, code, mode, connection) IS DISTINCT FROM
                          lag(ROW(restraint, fault, code, mode, connection)) OVER w AS is_different
               FROM states WINDOW w AS (ORDER BY ts)
           )
           SELECT ts AS "ts!", previous, restraint, fault, code, mode, connection
           FROM steps
           WHERE is_different OR next IS NULL OR previous IS NULL
              OR ts > previous + interval '1 minute'
           ORDER BY ts"#,
        site.0,
        start.to_sqlx(),
        until.to_sqlx()
    )
    .map(|row| Change {
        ts: row.ts,
        previous: row.previous,
        restrained: row
            .restraint
            .and_then(column::to_restraint)
            .map(OutputRestraint::is_restrained),
        fault: row.fault,
        code: row.code,
        mode: row.mode,
        islanded: row
            .connection
            .and_then(column::to_connection)
            .map(GridConnection::is_islanded),
        is_sparse: false,
    })
    .fetch_all(pool)
    .await
}

async fn read_quarters(
    pool: &PgPool,
    site: SiteId,
    start: Timestamp,
    until: Timestamp,
) -> sqlx::Result<Vec<Change>> {
    sqlx::query_as!(
        Change,
        r#"WITH states AS (
               SELECT bucket_start AS ts, restrained > 0 AS restrained, faulty > 0 AS fault,
                      fault_code_last AS code, mode_last AS mode, islanded > 0 AS islanded,
                      samples * interval '2 minutes'
                          < least(bucket_start + interval '15 minutes', $3) - bucket_start
                          AS is_sparse
               FROM rollup_15m WHERE site_id = $1 AND bucket_start >= $2 AND bucket_start < $3
           ), steps AS (
               SELECT *, lag(ts) OVER w AS previous, lead(ts) OVER w AS next,
                      ROW(restrained, fault, code, mode, islanded, is_sparse) IS DISTINCT FROM
                          lag(ROW(restrained, fault, code, mode, islanded, is_sparse)) OVER w AS is_different
               FROM states WINDOW w AS (ORDER BY ts)
           )
           SELECT ts AS "ts!", previous, restrained, fault, code, mode, islanded,
                  is_sparse AS "is_sparse!"
           FROM steps
           WHERE is_different OR next IS NULL OR previous IS NULL
              OR ts > previous + interval '15 minutes'
           ORDER BY ts"#,
        site.0,
        start.to_sqlx(),
        until.to_sqlx()
    )
    .fetch_all(pool)
    .await
}

/// An hour is shorter where the clocks change in the middle of it. Then the next one starts early.
async fn read_hours(
    pool: &PgPool,
    site: SiteId,
    start: Timestamp,
    until: Timestamp,
) -> sqlx::Result<Vec<Change>> {
    sqlx::query_as!(
        Change,
        r#"WITH states AS (
               SELECT bucket_start AS ts, restrained > 0 AS restrained, faulty > 0 AS fault,
                      fault_code_last AS code, mode_last AS mode, islanded > 0 AS islanded,
                      samples * interval '2 minutes'
                          < least(bucket_start + interval '1 hour', $3,
                                  lead(bucket_start) OVER (ORDER BY bucket_start)) - bucket_start
                          AS is_sparse
               FROM rollup_1h WHERE site_id = $1 AND bucket_start >= $2 AND bucket_start < $3
           ), steps AS (
               SELECT *, lag(ts) OVER w AS previous, lead(ts) OVER w AS next,
                      ROW(restrained, fault, code, mode, islanded, is_sparse) IS DISTINCT FROM
                          lag(ROW(restrained, fault, code, mode, islanded, is_sparse)) OVER w AS is_different
               FROM states WINDOW w AS (ORDER BY ts)
           )
           SELECT ts AS "ts!", previous, restrained, fault, code, mode, islanded,
                  is_sparse AS "is_sparse!"
           FROM steps
           WHERE is_different OR next IS NULL OR previous IS NULL
              OR ts > previous + interval '1 hour'
           ORDER BY ts"#,
        site.0,
        start.to_sqlx(),
        until.to_sqlx()
    )
    .fetch_all(pool)
    .await
}

/// A time in which everything stayed the same. Unknown values are `None`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Section {
    pub start: Timestamp,
    pub end: Timestamp,
    pub restrained: Option<bool>,
    pub fault: Option<bool>,
    pub code: Option<i32>,
    pub mode: Option<Mode>,
    pub islanded: Option<bool>,
    /// Whether most readings of its rows are missing.
    pub is_sparse: bool,
    /// Whether its rows are single readings. Coarser ones say only that something was the case at any time, and
    /// neither when it was over nor whether that is known.
    pub is_exact: bool,
}

/// Each change begins a section, which lasts until the end of the last row before the next change.
fn sections(changes: &[Change], tier: Tier, until: Timestamp) -> Vec<Section> {
    let ends = changes.iter().skip(1).map(|next| {
        let last = next.previous.unwrap_or(next.ts).to_jiff();
        (last + tier.step()).min(next.ts.to_jiff())
    });
    let end = changes
        .last()
        .map(|last| (last.ts.to_jiff() + tier.step()).min(until));
    changes
        .iter()
        .zip(ends.chain(end))
        .map(|(change, end)| Section {
            start: change.ts.to_jiff(),
            end,
            restrained: change.restrained,
            fault: change.fault,
            code: change.code,
            mode: change.mode.map(|code| column::to_mode(code).into()),
            islanded: change.islanded,
            is_sparse: change.is_sparse,
            is_exact: tier == Tier::Minute,
        })
        .collect()
}

/// All periods, each kind in order of time. `missing_from` is when readings begin to be expected.
fn periods(sections: &[Section], missing_from: Option<Timestamp>, until: Timestamp) -> Vec<Period> {
    let restraint = join(
        sections,
        |section| section.restrained.map(|is| is.then_some(())),
        |(), ()| Some(()),
    );
    let faults = faults(sections);
    let islanded = islanded(sections);
    let modes = join(
        sections,
        |section| section.mode.map(Some),
        |mode, next| (mode == next).then_some(*mode),
    );
    let restraint = restraint.into_iter().map(|run| Period {
        kind: PeriodKind::Restraint,
        start: run.start,
        end: run.end,
        mode: None,
        code: None,
    });
    let faults = faults.into_iter().map(|run| Period {
        kind: PeriodKind::Fault,
        start: run.start,
        end: run.end,
        mode: None,
        code: run.value,
    });
    let islanded = islanded.into_iter().map(|run| Period {
        kind: PeriodKind::Islanded,
        start: run.start,
        end: run.end,
        mode: None,
        code: None,
    });
    let modes = modes.into_iter().map(|run| Period {
        kind: PeriodKind::Mode,
        start: run.start,
        end: run.end,
        mode: Some(run.value),
        code: None,
    });
    let missing = missing_from.map(|from| missing(sections, from, until));
    restraint
        .chain(faults)
        .chain(islanded)
        .chain(modes)
        .chain(missing.into_iter().flatten())
        .collect()
}

/// The times with a fault, and its code. If that is not known all the time, it is still the same fault.
pub fn faults(sections: &[Section]) -> Vec<Run<Option<i32>>> {
    join(
        sections,
        |section| section.fault.map(|is| is.then_some(section.code)),
        |code, next| (code.is_none() || next.is_none() || code == next).then_some(code.or(*next)),
    )
}

/// The times without the grid.
pub fn islanded(sections: &[Section]) -> Vec<Run<()>> {
    join(
        sections,
        |section| section.islanded.map(|is| is.then_some(())),
        |(), ()| Some(()),
    )
}

/// A time in which something had the same value.
pub struct Run<V> {
    pub start: Timestamp,
    pub end: Timestamp,
    pub value: V,
    /// Whether readings say that it was not the case any more right after the end. Otherwise there are none,
    /// they have another value, or they are only known in steps.
    pub has_ended: bool,
}

/// Puts together the sections for which `value` gives a value. `None` means that nothing is known, and
/// `Some(None)` that it was not the case. Only the latter ends a period at once.
///
/// `merge` makes one value of two that belong to the same period, and `None` of others.
fn join<V>(
    sections: &[Section],
    value: impl Fn(&Section) -> Option<Option<V>>,
    merge: impl Fn(&V, &V) -> Option<V>,
) -> Vec<Run<V>> {
    let mut runs: Vec<Run<V>> = Vec::new();
    let mut is_open = false;
    let mut was_exact = false;
    for section in sections {
        let Some(value) = value(section) else {
            continue;
        };
        let was_open = std::mem::replace(&mut is_open, value.is_some());
        let last = runs.last_mut();
        let last =
            last.filter(|last| was_open && section.start.duration_since(last.end) <= TOLERANCE);
        let Some(value) = value else {
            if let Some(last) = last {
                last.has_ended = was_exact;
            }
            continue;
        };
        was_exact = section.is_exact;
        match last.and_then(|last| Some((merge(&last.value, &value)?, last))) {
            Some((merged, last)) => {
                last.end = section.end;
                last.value = merged;
            }
            None => runs.push(Run {
                start: section.start,
                end: section.end,
                value,
                has_ended: false,
            }),
        }
    }
    runs
}

/// The times between sections, together with those that have only few readings.
fn missing(sections: &[Section], from: Timestamp, until: Timestamp) -> Vec<Period> {
    let measured = sections.iter().filter(|section| !section.is_sparse);
    let starts = std::iter::once(from).chain(measured.clone().map(|section| section.end));
    let ends = measured
        .map(|section| section.start)
        .chain(std::iter::once(until));
    starts
        .zip(ends)
        .filter(|(start, end)| end.duration_since(*start) > TOLERANCE)
        .map(|(start, end)| Period {
            kind: PeriodKind::Missing,
            start,
            end,
            mode: None,
            code: None,
        })
        .collect()
}

impl Periods {
    /// `periods` has each kind in order of time.
    fn new(periods: Vec<Period>, max_per_kind: usize) -> Self {
        let (mut periods, truncated) = keep_newest(periods, max_per_kind, |period| period.kind);
        periods.sort_by_key(|period| (period.start, period.kind));
        Self { periods, truncated }
    }
}

/// Keeps only the last ones of each kind, and tells which kinds had more. The order stays.
pub fn keep_newest<T, K: Copy + Ord>(
    mut all: Vec<T>,
    max_per_kind: usize,
    kind_of: impl Fn(&T) -> K,
) -> (Vec<T>, Vec<K>) {
    let mut excess = BTreeMap::new();
    for one in &all {
        *excess.entry(kind_of(one)).or_insert(0_usize) += 1;
    }
    excess.retain(|_, count| {
        *count = count.saturating_sub(max_per_kind);
        *count > 0
    });
    let truncated = excess.keys().copied().collect();
    all.retain(|one| match excess.get_mut(&kind_of(one)) {
        Some(left) if *left > 0 => {
            *left -= 1;
            false
        }
        _ => true,
    });
    (all, truncated)
}

#[cfg(test)]
mod tests {
    use jiff::SignedDuration;

    use super::*;

    fn minute(minute: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + minute * 60).unwrap()
    }

    /// Nothing special, from one minute up to another.
    fn section(start: i64, end: i64) -> Section {
        Section {
            start: minute(start),
            end: minute(end),
            restrained: Some(false),
            fault: Some(false),
            code: None,
            mode: None,
            islanded: Some(false),
            is_sparse: false,
            is_exact: true,
        }
    }

    fn restrained(start: i64, end: i64) -> Section {
        Section {
            restrained: Some(true),
            ..section(start, end)
        }
    }

    fn fault(start: i64, end: i64, code: Option<i32>) -> Section {
        Section {
            fault: Some(true),
            code,
            ..section(start, end)
        }
    }

    fn mode(start: i64, end: i64, mode: Option<Mode>) -> Section {
        Section {
            mode,
            ..section(start, end)
        }
    }

    /// The periods, if no readings are expected at any time.
    /// Kind, first minute, minute after the last one, mode and code.
    type Found = (PeriodKind, i64, i64, Option<Mode>, Option<i32>);

    fn found(sections: &[Section]) -> Vec<Found> {
        let minutes = |ts: Timestamp| ts.duration_since(minute(0)).as_secs() / 60;
        periods(sections, None, minute(1000))
            .into_iter()
            .map(|p| (p.kind, minutes(p.start), minutes(p.end), p.mode, p.code))
            .collect()
    }

    #[test]
    fn periods_end_where_it_was_not_the_case() {
        use PeriodKind::Restraint;
        let sections = [
            restrained(0, 10),
            section(10, 11),
            restrained(11, 20),
            // Not known, and then no readings, but together only for three minutes.
            Section {
                restrained: None,
                ..section(20, 22)
            },
            restrained(23, 30),
            // Four minutes.
            restrained(34, 40),
        ];
        assert_eq!(
            found(&sections),
            [
                (Restraint, 0, 10, None, None),
                (Restraint, 11, 30, None, None),
                (Restraint, 34, 40, None, None),
            ]
        );
    }

    #[test]
    fn times_without_the_grid_do_not_depend_on_the_rest() {
        use PeriodKind::{Fault, Islanded};
        let islanded = |section| Section {
            islanded: Some(true),
            ..section
        };
        let sections = [
            islanded(section(0, 10)),
            islanded(fault(10, 20, None)),
            // Not known for up to three minutes, as after a reading in which the property is missing.
            Section {
                islanded: None,
                ..section(20, 23)
            },
            islanded(section(23, 30)),
            section(30, 31),
            islanded(section(31, 32)),
        ];
        assert_eq!(
            found(&sections),
            [
                (Fault, 10, 20, None, None),
                (Islanded, 0, 30, None, None),
                (Islanded, 31, 32, None, None),
            ]
        );
    }

    #[test]
    fn a_fault_has_the_code_that_is_known() {
        use PeriodKind::Fault;
        let sections = [
            fault(0, 1, None),
            fault(1, 5, Some(7)),
            fault(5, 6, None),
            fault(6, 8, Some(7)),
            fault(8, 9, Some(9)),
            section(9, 10),
            fault(10, 11, None),
        ];
        assert_eq!(
            found(&sections),
            [
                (Fault, 0, 8, None, Some(7)),
                (Fault, 8, 9, None, Some(9)),
                (Fault, 10, 11, None, None),
            ]
        );
    }

    #[test]
    fn only_a_reading_that_says_so_ends_a_period() {
        let islanded_at = |start, end, is_exact| Section {
            islanded: Some(true),
            is_exact,
            ..section(start, end)
        };
        let unknown = |start, end| Section {
            islanded: None,
            ..section(start, end)
        };
        let ended = |sections: &[Section]| -> Vec<bool> {
            let runs = islanded(sections);
            runs.iter().map(|run| run.has_ended).collect()
        };
        let without = |start, end| islanded_at(start, end, true);
        assert_eq!(ended(&[without(0, 10), section(10, 20)]), [true]);
        assert_eq!(ended(&[without(0, 10), section(13, 20)]), [true]);
        let gap = [without(0, 10), section(14, 20), without(20, 21)];
        assert_eq!(ended(&gap), [false, false]);
        assert_eq!(ended(&[without(0, 10), unknown(10, 20)]), [false]);
        let late = [without(0, 10), unknown(10, 14), section(14, 20)];
        assert_eq!(ended(&late), [false]);
        // The readings may have stopped within the step.
        let coarse = islanded_at(0, 60, false);
        assert_eq!(ended(&[coarse.clone(), section(60, 120)]), [false]);
        let seen_by_the_minute = [coarse, without(60, 70), section(70, 80)];
        assert_eq!(ended(&seen_by_the_minute), [true]);

        // The other code may hide the first one.
        let codes = [fault(0, 5, Some(7)), fault(5, 9, Some(9)), section(9, 10)];
        let runs = faults(&codes);
        let runs: Vec<_> = runs.iter().map(|run| (run.value, run.has_ended)).collect();
        assert_eq!(runs, [(Some(7), false), (Some(9), true)]);
    }

    #[test]
    fn a_mode_lasts_until_another_one_or_a_gap() {
        let sections = [
            mode(0, 5, Some(Mode::Green)),
            mode(5, 7, None),
            mode(7, 9, Some(Mode::Green)),
            mode(9, 12, Some(Mode::Selling)),
            mode(12, 13, Some(Mode::Green)),
            mode(17, 18, Some(Mode::Green)),
        ];
        let kind = PeriodKind::Mode;
        assert_eq!(
            found(&sections),
            [
                (kind, 0, 9, Some(Mode::Green), None),
                (kind, 9, 12, Some(Mode::Selling), None),
                (kind, 12, 13, Some(Mode::Green), None),
                (kind, 17, 18, Some(Mode::Green), None),
            ]
        );
    }

    #[test]
    fn more_than_three_minutes_without_readings_are_missing() {
        let sparse = |start, end| Section {
            is_sparse: true,
            ..section(start, end)
        };
        let gaps = |sections: &[Section], from| -> Vec<(i64, i64)> {
            let minutes = |ts: Timestamp| ts.duration_since(minute(0)).as_secs() / 60;
            missing(sections, minute(from), minute(100))
                .iter()
                .map(|p| (minutes(p.start), minutes(p.end)))
                .collect()
        };
        assert_eq!(gaps(&[], 0), [(0, 100)]);
        assert_eq!(gaps(&[section(0, 100)], 0), []);
        assert_eq!(gaps(&[section(3, 40), section(43, 97)], 0), []);
        assert_eq!(
            gaps(&[section(4, 40), section(44, 96)], 0),
            [(0, 4), (40, 44), (96, 100)]
        );
        // Those with few readings count as well, and together with what is beside them.
        assert_eq!(
            gaps(&[section(0, 15), sparse(15, 30), section(60, 100)], 0),
            [(15, 60)]
        );
        assert_eq!(gaps(&[sparse(0, 15), section(15, 100)], 15), []);
    }

    #[test]
    fn a_section_lasts_until_the_last_row_before_the_next_change() {
        let change = |ts, previous: Option<i64>| Change {
            ts: minute(ts).to_sqlx(),
            previous: previous.map(|previous| minute(previous).to_sqlx()),
            restrained: None,
            fault: None,
            code: None,
            mode: Some(2),
            islanded: None,
            is_sparse: false,
        };
        let ends = |changes: &[Change], tier, until| -> Vec<Timestamp> {
            let sections = sections(changes, tier, minute(until));
            assert!(sections.iter().all(|s| s.mode == Some(Mode::Green)));
            sections.iter().map(|section| section.end).collect()
        };
        let changes = [change(0, None), change(5, Some(4)), change(20, Some(9))];
        assert_eq!(ends(&changes, Tier::Minute, 100), [5, 10, 21].map(minute));
        // The present is within the last step.
        let changes = [change(0, None), change(60, Some(15))];
        assert_eq!(ends(&changes, Tier::Quarter, 70), [30, 70].map(minute));
        // An hour that ends early, because the clocks change.
        let changes = [change(0, None), change(30, Some(0))];
        assert_eq!(ends(&changes, Tier::Hour, 100), [30, 90].map(minute));
        assert_eq!(ends(&[], Tier::Hour, 100), []);
    }

    #[test]
    fn only_the_newest_periods_of_a_kind_are_kept() {
        let period = |kind, start| Period {
            kind,
            start: minute(start),
            end: minute(start) + SignedDuration::from_mins(1),
            mode: None,
            code: None,
        };
        use PeriodKind::{Fault, Missing, Restraint};
        let all = [
            period(Restraint, 0),
            period(Restraint, 2),
            period(Restraint, 4),
            period(Fault, 1),
            period(Missing, 2),
            period(Missing, 5),
        ];
        let answer = Periods::new(all.to_vec(), 2);
        assert_eq!(answer.truncated, [Restraint]);
        assert_eq!(
            answer.periods,
            [
                period(Fault, 1),
                period(Restraint, 2),
                period(Missing, 2),
                period(Restraint, 4),
                period(Missing, 5),
            ]
        );
        assert_eq!(Periods::new(all.to_vec(), 3).truncated, []);
    }
}
