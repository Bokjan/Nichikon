//! What is known about the weather of each cell, and when the service may be asked again. No connections here.

use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use tokio::{sync::watch, time::Instant};
use tracing::warn;

use super::{Cell, Sky};
use crate::WeatherTiming;

/// The time for which [`WeatherTiming::requests_per_hour`] holds.
const HOUR: Duration = Duration::from_secs(60 * 60);

/// Only in memory. After a restart, the service is asked again.
pub(super) struct Cache {
    timing: WeatherTiming,
    contents: Mutex<Contents>,
}

#[derive(Default)]
struct Contents {
    cells: HashMap<Cell, Entry>,
    /// When the last requests began, the oldest first.
    requests: VecDeque<Instant>,
    /// After failures that are not about a cell.
    service: Pause,
    /// Whether the log says already that there have been too many.
    is_limit_logged: bool,
}

#[derive(Default)]
struct Entry {
    /// The last weather, and when it was received.
    known: Option<(Instant, Sky)>,
    /// After failures that are only about this cell.
    pause: Pause,
    /// Ends when the request that is on its way is over.
    running: Option<watch::Receiver<()>>,
}

/// The time after failures in which nobody asks.
#[derive(Default)]
struct Pause {
    /// How many there have been in a row.
    failures: u32,
    until: Option<Instant>,
}

impl Pause {
    fn is_on(&self, now: Instant) -> bool {
        self.until.is_some_and(|until| now < until)
    }

    fn extend(&mut self, now: Instant, timing: &WeatherTiming) {
        let times = 2_u32.saturating_pow(self.failures);
        let pause = timing.first_pause.saturating_mul(times);
        self.until = Some(now + pause.min(timing.longest_pause));
        self.failures += 1;
    }
}

/// What has become of a [`Turn`].
enum End {
    Success(Sky),
    FailureOfCell,
    FailureOfService,
    NotAsked,
}

/// What to do for somebody who wants to know the weather.
pub(super) enum Step {
    /// What [`Cache::usable`] has is all that there is for now.
    Take,
    /// Somebody else has asked already. Wait until this ends.
    Wait(watch::Receiver<()>),
    /// Ask the service.
    Ask(Turn),
}

impl Cache {
    pub fn new(timing: WeatherTiming) -> Self {
        Self {
            timing,
            contents: Mutex::default(),
        }
    }

    pub fn step(self: &Arc<Self>, cell: Cell) -> Step {
        let now = Instant::now();
        let mut contents = self.lock();
        let contents = &mut *contents;
        if let Some(entry) = contents.cells.get(&cell) {
            if let Some(running) = &entry.running {
                return Step::Wait(running.clone());
            }
            let is_fresh = |(received, _): &(Instant, Sky)| now < *received + self.timing.fresh;
            if entry.known.as_ref().is_some_and(is_fresh) || entry.pause.is_on(now) {
                return Step::Take;
            }
        }
        if contents.service.is_on(now) {
            return Step::Take;
        }
        if !contents.has_room(now, self.timing.requests_per_hour) {
            return Step::Take;
        }
        let forgotten = self.timing.valid.max(2 * self.timing.longest_pause);
        contents.cells.retain(|_, entry| {
            let last = entry.pause.until.max(entry.known.map(|(at, _)| at));
            entry.running.is_some() || last.is_some_and(|last| now < last + forgotten)
        });
        let (over, running) = watch::channel(());
        contents.cells.entry(cell).or_default().running = Some(running);
        contents.requests.push_back(now);
        Step::Ask(Turn {
            cache: Arc::clone(self),
            cell,
            is_over: false,
            over,
        })
    }

    /// The last weather of a cell, unless it is too old.
    pub fn usable(&self, cell: Cell) -> Option<Sky> {
        let (received, sky) = self.lock().cells.get(&cell)?.known?;
        (Instant::now() < received + self.timing.valid).then_some(sky)
    }

    /// Returns whether a new pause for the service has begun.
    fn finish(&self, cell: Cell, end: End) -> bool {
        let now = Instant::now();
        let mut contents = self.lock();
        let Contents { cells, service, .. } = &mut *contents;
        let entry = cells.entry(cell).or_default();
        entry.running = None;
        match end {
            End::Success(sky) => {
                *entry = Entry {
                    known: Some((now, sky)),
                    ..Entry::default()
                };
                // Not by one that began before the pause and was only slower than the one that failed.
                if !service.is_on(now) {
                    *service = Pause::default();
                }
            }
            End::FailureOfCell => entry.pause.extend(now, &self.timing),
            End::FailureOfService if !service.is_on(now) => {
                service.extend(now, &self.timing);
                return true;
            }
            End::FailureOfService | End::NotAsked => {}
        }
        false
    }

    fn lock(&self) -> MutexGuard<'_, Contents> {
        self.contents.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Contents {
    fn has_room(&mut self, now: Instant, limit: usize) -> bool {
        while self.requests.front().is_some_and(|at| *at + HOUR <= now) {
            self.requests.pop_front();
        }
        let has_room = self.requests.len() < limit;
        if !has_room && !self.is_limit_logged {
            warn!(
                limit,
                "as many requests for the weather as are allowed in an hour"
            );
        }
        self.is_limit_logged = !has_room;
        has_room
    }
}

/// The right to ask for the weather of one cell. Nobody else does so until it is dropped, which counts as a failure
/// of this cell if nothing else has been said. So a request that is broken off blocks nothing.
pub(super) struct Turn {
    cache: Arc<Cache>,
    cell: Cell,
    is_over: bool,
    /// Whoever waits is woken when this is dropped, which is after everything has been written down.
    over: watch::Sender<()>,
}

impl Turn {
    pub fn cell(&self) -> Cell {
        self.cell
    }

    /// Ends when this is over.
    pub fn end(&self) -> watch::Receiver<()> {
        self.over.subscribe()
    }

    /// Whether the service may still be asked. To be looked at after waiting, since another request may have failed
    /// meanwhile.
    pub fn may_ask(&self) -> bool {
        !self.cache.lock().service.is_on(Instant::now())
    }

    pub fn success(self, sky: Sky) {
        self.close(End::Success(sky));
    }

    /// Nobody asks for any cell for some time. Returns whether that is new: of several requests at the same time,
    /// only the first one that fails counts.
    pub fn failure_of_service(self) -> bool {
        self.close(End::FailureOfService)
    }

    /// The service has not been asked, so nothing is known about it or the cell.
    pub fn give_back(self) {
        self.close(End::NotAsked);
    }

    fn close(mut self, end: End) -> bool {
        self.is_over = true;
        self.cache.finish(self.cell, end)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        if !self.is_over {
            self.cache.finish(self.cell, End::FailureOfCell);
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::advance;

    use super::*;
    use crate::weather::PostalCode;

    const MINUTE: Duration = Duration::from_secs(60);

    fn cell(code: &str) -> Cell {
        PostalCode::parse(code).unwrap().cell().unwrap()
    }

    fn cloudy(cloud_cover: u8) -> Sky {
        Sky {
            cloud_cover: Some(cloud_cover),
            ..Sky::default()
        }
    }

    fn cache(change: impl FnOnce(&mut WeatherTiming)) -> Arc<Cache> {
        let mut timing = WeatherTiming::default();
        change(&mut timing);
        Arc::new(Cache::new(timing))
    }

    fn ask(cache: &Arc<Cache>, cell: Cell) -> Option<Turn> {
        match cache.step(cell) {
            Step::Ask(turn) => Some(turn),
            Step::Take => None,
            Step::Wait(_) => panic!("nobody is asking"),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_service_is_asked_again_after_15_minutes() {
        let (cache, tokyo) = (cache(|_| {}), cell("1000001"));
        assert_eq!(cache.usable(tokyo), None);
        ask(&cache, tokyo).unwrap().success(cloudy(10));
        advance(15 * MINUTE - Duration::from_millis(1)).await;
        assert!(ask(&cache, tokyo).is_none());
        assert_eq!(cache.usable(tokyo), Some(cloudy(10)));
        // Of another place, nothing is known.
        let sapporo = cell("0600001");
        assert_eq!(cache.usable(sapporo), None);
        assert!(ask(&cache, sapporo).is_some());

        advance(Duration::from_millis(1)).await;
        ask(&cache, tokyo).unwrap().success(cloudy(20));
        assert_eq!(cache.usable(tokyo), Some(cloudy(20)));
    }

    #[tokio::test(start_paused = true)]
    async fn weather_is_used_for_an_hour_if_there_is_no_newer_one() {
        let (cache, tokyo) = (cache(|_| {}), cell("1000001"));
        ask(&cache, tokyo).unwrap().success(cloudy(10));
        advance(15 * MINUTE).await;
        drop(ask(&cache, tokyo).unwrap());
        advance(45 * MINUTE - Duration::from_millis(1)).await;
        assert_eq!(cache.usable(tokyo), Some(cloudy(10)));
        advance(Duration::from_millis(1)).await;
        assert_eq!(cache.usable(tokyo), None);
    }

    #[tokio::test(start_paused = true)]
    async fn pauses_grow_with_every_failure_and_end_with_a_success() {
        let (cache, tokyo) = (cache(|_| {}), cell("1000001"));
        let fail = async |minutes: u32| {
            drop(ask(&cache, tokyo).expect("the pause is over"));
            advance(minutes * MINUTE - Duration::from_millis(1)).await;
            assert!(ask(&cache, tokyo).is_none(), "{minutes}");
            advance(Duration::from_millis(1)).await;
        };
        for minutes in [5, 10, 20, 40, 60, 60] {
            fail(minutes).await;
        }
        ask(&cache, tokyo).unwrap().success(cloudy(10));
        advance(15 * MINUTE).await;
        fail(5).await;
        assert!(ask(&cache, tokyo).is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn a_failure_of_the_service_pauses_all_cells() {
        let cache = cache(|_| {});
        let [tokyo, sapporo, osaka] = ["1000001", "0600001", "5300001"].map(cell);
        ask(&cache, osaka).unwrap().success(cloudy(10));
        advance(15 * MINUTE).await;
        for minutes in [5, 10, 20, 40, 60, 60] {
            // Three at the same time. The others began before it was known.
            let turns = [tokyo, sapporo, osaka].map(|cell| ask(&cache, cell).unwrap());
            let [first, second, third] = turns;
            assert!(first.may_ask());
            assert!(first.failure_of_service());
            assert!(!second.may_ask() && !second.failure_of_service());
            third.give_back();
            advance(minutes * MINUTE - Duration::from_millis(1)).await;
            for cell in [tokyo, sapporo, osaka, cell("9000001")] {
                assert!(ask(&cache, cell).is_none(), "{minutes}");
            }
            advance(Duration::from_millis(1)).await;
        }
        // One that failed only for itself pauses no other.
        drop(ask(&cache, tokyo).unwrap());
        assert!(ask(&cache, tokyo).is_none());

        // A success ends it, but not while there is a pause.
        let (slow, failing) = (ask(&cache, sapporo).unwrap(), ask(&cache, osaka).unwrap());
        assert!(failing.failure_of_service());
        slow.success(cloudy(20));
        assert_eq!(cache.usable(sapporo), Some(cloudy(20)));
        advance(60 * MINUTE - Duration::from_millis(1)).await;
        assert!(ask(&cache, osaka).is_none());
        advance(Duration::from_millis(1)).await;
        ask(&cache, osaka).unwrap().success(cloudy(30));
        assert!(ask(&cache, tokyo).unwrap().failure_of_service());
        advance(5 * MINUTE).await;
        assert!(ask(&cache, tokyo).is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn only_one_asks_and_the_others_learn_of_the_end() {
        let (cache, tokyo) = (cache(|_| {}), cell("1000001"));
        for is_success in [true, false] {
            let turn = ask(&cache, tokyo).unwrap();
            let mut own = turn.end();
            let Step::Wait(mut other) = cache.step(tokyo) else {
                panic!("it is on its way");
            };
            assert!(!other.has_changed().unwrap());
            if is_success {
                turn.success(cloudy(10));
            } else {
                drop(turn);
            }
            assert!(own.changed().await.is_err() && other.changed().await.is_err());
            assert!(matches!(cache.step(tokyo), Step::Take));
            advance(15 * MINUTE).await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn there_are_only_so_many_requests_in_an_hour() {
        let cache = cache(|timing| timing.requests_per_hour = 2);
        let [tokyo, sapporo, osaka] = ["1000001", "0600001", "5300001"].map(cell);
        ask(&cache, tokyo).unwrap().success(cloudy(10));
        advance(30 * MINUTE).await;
        ask(&cache, sapporo).unwrap().success(cloudy(20));
        assert!(ask(&cache, osaka).is_none());
        // What there is goes on being used.
        assert!(ask(&cache, tokyo).is_none());
        assert_eq!(cache.usable(tokyo), Some(cloudy(10)));
        advance(30 * MINUTE).await;
        assert!(ask(&cache, osaka).is_some());
        assert!(ask(&cache, tokyo).is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn what_nobody_asks_for_any_more_is_forgotten() {
        let cache = cache(|_| {});
        let count = || cache.lock().cells.len();
        for (index, code) in ["1000001", "0600001", "5300001"].into_iter().enumerate() {
            let turn = ask(&cache, cell(code)).unwrap();
            if index == 0 {
                turn.success(cloudy(10));
            }
        }
        assert_eq!(count(), 3);
        advance(3 * 60 * MINUTE).await;
        drop(ask(&cache, cell("9000001")));
        assert_eq!(count(), 1);
        assert!(cache.lock().requests.len() == 1);
    }
}
