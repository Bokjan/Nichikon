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
    /// Whether the log says already that there have been too many.
    is_limit_logged: bool,
}

#[derive(Default)]
struct Entry {
    /// The last weather, and when it was received.
    known: Option<(Instant, Sky)>,
    /// How often it has failed since then.
    failures: u32,
    paused_until: Option<Instant>,
    /// Ends when the request that is on its way is over.
    running: Option<watch::Receiver<()>>,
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
            let is_paused = entry.paused_until.is_some_and(|until| now < until);
            if entry.known.as_ref().is_some_and(is_fresh) || is_paused {
                return Step::Take;
            }
        }
        if !contents.has_room(now, self.timing.requests_per_hour) {
            return Step::Take;
        }
        let forgotten = self.timing.valid.max(2 * self.timing.longest_pause);
        contents.cells.retain(|_, entry| {
            let last = entry.paused_until.max(entry.known.map(|(at, _)| at));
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

    /// `None` stands for a failure.
    fn finish(&self, cell: Cell, sky: Option<Sky>) {
        let now = Instant::now();
        let mut contents = self.lock();
        let entry = contents.cells.entry(cell).or_default();
        entry.running = None;
        if let Some(sky) = sky {
            *entry = Entry {
                known: Some((now, sky)),
                ..Entry::default()
            };
        } else {
            let times = 2_u32.saturating_pow(entry.failures);
            let pause = self.timing.first_pause.saturating_mul(times);
            entry.paused_until = Some(now + pause.min(self.timing.longest_pause));
            entry.failures += 1;
        }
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
/// if there was no [`success`](Self::success). So a request that is broken off blocks nothing.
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

    pub fn success(mut self, sky: Sky) {
        self.is_over = true;
        self.cache.finish(self.cell, Some(sky));
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        if !self.is_over {
            self.cache.finish(self.cell, None);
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
