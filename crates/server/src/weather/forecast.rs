use std::sync::Arc;

use tokio::{sync::Semaphore, time::timeout};
use tokio_util::{sync::CancellationToken, task::TaskTracker};
use tracing::warn;

use super::{
    Cell, Sky,
    cache::{Cache, Step},
    service::{self, WeatherService},
};
use crate::{Clock, WeatherTiming, outgoing::Client};

/// The weather from the service, which is asked as rarely as possible.
pub(crate) struct Forecasts {
    /// `None` if there is no service.
    client: Option<Arc<Client>>,
    cache: Arc<Cache>,
    /// For requests at the same time.
    turns: Arc<Semaphore>,
    timing: WeatherTiming,
    clock: Clock,
    /// Where requests go on when nobody waits any more.
    tasks: TaskTracker,
    shutdown: CancellationToken,
}

impl Forecasts {
    /// Connects to nothing yet. Requests are made as `tasks`, and broken off at the `shutdown`.
    pub fn new(
        service: &WeatherService,
        timing: WeatherTiming,
        clock: Clock,
        tasks: TaskTracker,
        shutdown: CancellationToken,
    ) -> Self {
        Self {
            client: service.client().map(Arc::new),
            cache: Arc::new(Cache::new(timing)),
            turns: Arc::new(Semaphore::new(timing.requests_at_once)),
            timing,
            clock,
            tasks,
            shutdown,
        }
    }

    /// The present weather of a cell. `None` if it is not known.
    ///
    /// Waits only for a moment if the service has to be asked. If that takes longer, there is what was known
    /// before, and the answer is for whoever asks next.
    pub async fn at(&self, cell: Cell) -> Option<Sky> {
        let client = self.client.as_ref()?;
        let over = match self.cache.step(cell) {
            Step::Take => None,
            Step::Wait(over) => Some(over),
            Step::Ask(turn) => {
                let over = turn.end();
                let (client, turns) = (Arc::clone(client), Arc::clone(&self.turns));
                let clock = self.clock;
                let request = async move {
                    let _permit = turns.acquire().await;
                    if !turn.may_ask() {
                        return turn.give_back();
                    }
                    match service::fetch(&client, turn.cell(), clock.now()).await {
                        Ok(sky) => turn.success(sky),
                        // Never where. With the pause for all, one line stands for all of them.
                        Err(failure) if failure.is_of_service() => {
                            if turn.failure_of_service() {
                                warn!(%failure, "no weather from the service");
                            }
                        }
                        Err(failure) => warn!(%failure, "no weather from the service for a place"),
                    }
                };
                let shutdown = self.shutdown.clone();
                self.tasks
                    .spawn(async move { shutdown.run_until_cancelled(request).await });
                Some(over)
            }
        };
        if let Some(mut over) = over {
            // Never says anything, so this is its end.
            let _ = timeout(self.timing.wait, over.changed()).await;
        }
        self.cache.usable(cell)
    }
}
