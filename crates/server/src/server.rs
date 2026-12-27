use std::{
    collections::HashMap,
    convert::Infallible,
    future::pending,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use anyhow::{Context as _, anyhow};
use axum::{Router, http::HeaderValue, routing::any};
use hyper::{
    Request,
    body::Incoming,
    server::conn::http1,
    service::{Service as _, service_fn},
};
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    service::TowerToHyperService,
};
use nichikon_protocol::COLLECTOR_PATH;
use sqlx::{PgPool, postgres::PgListener};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{Mutex, Notify},
    task::{Id, JoinSet},
    time::{MissedTickBehavior, interval, sleep, timeout},
};
use tokio_util::{sync::CancellationToken, task::TaskTracker};
use tracing::{debug, error, info, warn};

use crate::{
    Clock, ConnectionLimits, NotificationTiming, ServerConfig, SiteId,
    accounts::{self, CHANGED_CHANNEL},
    api::{self, Attempts, Cookies, Passwords, Streams},
    client::{Peer, RefusalLog, TrustedProxies},
    collector, db,
    events::Recorder,
    hub::Hub,
    invitations,
    minutes::{self, Finished, Minutes},
    notifier::{Courier, Teller},
    partitions, push, resets, rollup,
    weather::{Forecasts, Guesses},
};

/// Time for a client to take the rest of the last answer on its connection.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);

/// Lets a handler say that its answer is the last one on the connection and has ended. Each request
/// has one among its extensions.
///
/// Without this, a client that has vanished without a word would keep the connection for as long as
/// the network tries to reach it, which takes many minutes, and hold up the end of the server.
#[derive(Debug, Clone, Default)]
pub(crate) struct ConnectionEnd(CancellationToken);

impl ConnectionEnd {
    /// The answer has ended. Has to be said in its headers too, or the client could send another
    /// request.
    pub fn announce(&self) {
        self.0.cancel();
    }
}

/// What the request handlers need.
#[derive(Clone)]
pub(crate) struct AppState {
    pub pool: PgPool,
    pub hub: Hub,
    pub minutes: Arc<Minutes>,
    pub clock: Clock,
    pub limits: ConnectionLimits,
    pub cookies: Cookies,
    /// Wrong passwords at the login, by the name that was typed.
    pub attempts: Arc<Attempts>,
    /// The same by the address from which they came.
    pub address_attempts: Arc<Attempts>,
    /// Wrong passwords of users who are logged in and want to change theirs. Apart from the logins, so
    /// that neither of them can keep a user from the other.
    pub password_attempts: Arc<Attempts>,
    pub passwords: Passwords,
    pub trusted_proxies: Arc<TrustedProxies>,
    pub refused_logins: Arc<RefusalLog>,
    pub refused_collectors: Arc<RefusalLog>,
    /// Addresses of push services that are not known.
    pub refused_push_services: Arc<RefusalLog>,
    /// Sends notifications. `None` without a key.
    pub push: Option<Arc<push::Sender>>,
    /// Notifications that users have sent to themselves for a test. All of them count, and as many are allowed
    /// as wrong passwords.
    pub push_tests: Arc<Attempts>,
    /// Postal codes that users have set.
    pub postal_codes: Arc<Attempts>,
    pub forecasts: Arc<Forecasts>,
    pub guesses: Arc<Guesses>,
    pub streams: Arc<Streams>,
    /// Cancelled when the server is to stop.
    pub shutdown: CancellationToken,
    /// Everything that has to finish before the server ends.
    pub tasks: TaskTracker,
    /// Which build of the pages is part of the program, if any.
    pub page_version: Option<HeaderValue>,
}

#[cfg(test)]
impl AppState {
    /// For tests that need no database.
    pub fn without_database(limits: crate::LoginLimits) -> Self {
        AppState {
            // Not needed, and nothing answers there.
            pool: sqlx::postgres::PgPoolOptions::new()
                .connect_lazy("postgres://nobody@127.0.0.1:1/none")
                .unwrap(),
            hub: Hub::new(crate::LiveTiming::default()),
            minutes: Default::default(),
            clock: Clock::default(),
            limits: ConnectionLimits::default(),
            cookies: Cookies { insecure: false },
            attempts: Arc::new(Attempts::new(limits)),
            address_attempts: Arc::new(Attempts::of_addresses(limits)),
            password_attempts: Arc::new(Attempts::new(limits)),
            passwords: Passwords::new(limits),
            trusted_proxies: Default::default(),
            refused_logins: Arc::new(RefusalLog::new("logins")),
            refused_collectors: Arc::new(RefusalLog::new("collectors")),
            refused_push_services: Arc::new(RefusalLog::new("push services")),
            push: None,
            push_tests: Arc::new(Attempts::new(limits)),
            postal_codes: Arc::new(Attempts::of_postal_codes(limits)),
            forecasts: Arc::new(Forecasts::new(
                &crate::WeatherService::default(),
                crate::WeatherTiming::default(),
                Clock::default(),
                Default::default(),
                Default::default(),
            )),
            guesses: Default::default(),
            streams: Arc::new(Streams::new(0)),
            shutdown: Default::default(),
            tasks: Default::default(),
            page_version: None,
        }
    }
}

/// The jobs that go on until the server stops, with their names.
struct EndlessJobs {
    tasks: TaskTracker,
    running: JoinSet<()>,
    names: HashMap<Id, &'static str>,
}

impl EndlessJobs {
    /// `tasks` waits for them as well.
    fn new(tasks: &TaskTracker) -> Self {
        Self {
            tasks: tasks.clone(),
            running: JoinSet::new(),
            names: HashMap::new(),
        }
    }

    fn start(&mut self, name: &'static str, job: impl Future<Output = ()> + Send + 'static) {
        let started = self.running.spawn(self.tasks.track_future(job));
        self.names.insert(started.id(), name);
    }

    /// Waits until one of them ends. Before the server stops, that is always a mistake in the program.
    async fn failure(&mut self) -> anyhow::Error {
        let (id, error) = match self.running.join_next_with_id().await {
            Some(Ok((id, ()))) => (id, anyhow!("it has ended by itself")),
            Some(Err(error)) => (error.id(), error.into()),
            None => pending().await,
        };
        let name = self.names.get(&id).copied().unwrap_or_default();
        error.context(format!("the job \"{name}\" does not run any more"))
    }
}

/// A server that is ready to run.
pub struct Server {
    listener: TcpListener,
    app: AppState,
    /// Connections to the database for the periodic jobs.
    jobs: PgPool,
    config: ServerConfig,
}

impl Server {
    /// Connects to the database, applies the migrations and starts listening. Requests are
    /// answered only once [`run`](Self::run) is called.
    pub async fn bind(config: ServerConfig) -> anyhow::Result<Self> {
        config.retention.validate()?;
        let pool = db::connect_with(&config.database_url, config.limits.step_timeout).await?;
        partitions::create_upcoming(&pool, config.clock.now())
            .await
            .context("cannot create partitions")?;
        let listener = TcpListener::bind(config.listen)
            .await
            .with_context(|| format!("cannot listen on {}", config.listen))?;
        let jobs = db::for_jobs(&pool);
        let push = config.push_key.clone();
        let push =
            push.map(|key| push::Sender::new(key, config.push_services.clone(), config.clock));
        let (tasks, shutdown) = (TaskTracker::new(), CancellationToken::new());
        let forecasts = Forecasts::new(
            &config.weather_service,
            config.weather,
            config.clock,
            tasks.clone(),
            shutdown.clone(),
        );
        let app = AppState {
            pool,
            hub: Hub::new(config.live),
            minutes: Arc::new(Minutes::new(config.live.interval)),
            clock: config.clock,
            limits: config.limits,
            cookies: Cookies {
                insecure: config.insecure_cookies,
            },
            attempts: Arc::new(Attempts::new(config.login)),
            address_attempts: Arc::new(Attempts::of_addresses(config.login)),
            password_attempts: Arc::new(Attempts::new(config.login)),
            passwords: Passwords::new(config.login),
            trusted_proxies: Arc::new(TrustedProxies::new(config.trusted_proxies.clone())),
            refused_logins: Arc::new(RefusalLog::new("logins")),
            refused_collectors: Arc::new(RefusalLog::new("collectors")),
            refused_push_services: Arc::new(RefusalLog::new("push services")),
            push: push.map(Arc::new),
            push_tests: Arc::new(Attempts::new(config.login)),
            postal_codes: Arc::new(Attempts::of_postal_codes(config.login)),
            forecasts: Arc::new(forecasts),
            guesses: Default::default(),
            streams: Arc::new(Streams::new(config.limits.streams_per_user)),
            shutdown,
            tasks,
            #[cfg(feature = "web")]
            page_version: crate::web::version(crate::web::FILES),
            #[cfg(not(feature = "web"))]
            page_version: None,
        };
        Ok(Self {
            listener,
            app,
            jobs,
            config,
        })
    }

    /// The address the server listens on.
    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// The live state.
    pub fn hub(&self) -> Hub {
        self.app.hub.clone()
    }

    /// The database.
    pub fn pool(&self) -> PgPool {
        self.app.pool.clone()
    }

    /// Runs until `shutdown` completes, then closes all connections and stops the jobs. Does the same, and
    /// returns an error, if one of the jobs fails for good, since nobody would notice that otherwise.
    pub async fn run(self, shutdown: impl Future<Output = ()>) -> anyhow::Result<()> {
        let Self {
            listener,
            app,
            jobs,
            config,
        } = self;
        info!(address = %listener.local_addr()?, "listening");
        if config.insecure_cookies {
            warn!("session cookies are also sent over plain HTTP, which is for development only");
        }
        let mut endless = EndlessJobs::new(&app.tasks);
        let rollups = run_rollups(app.clone(), jobs.clone(), config.rollup_interval);
        endless.start("rollups", rollups);
        let maintenance = run_maintenance(app.clone(), jobs.clone(), config.clone());
        endless.start("maintenance", maintenance);
        let events = run_events(app.clone(), config.event_interval, config.event_tolerance);
        endless.start("events", events);
        if let Some(sender) = &app.push {
            let new = Arc::new(Notify::new());
            let teller = run_teller(
                app.clone(),
                Arc::clone(sender),
                config.notifications,
                Arc::clone(&new),
            );
            endless.start("teller", teller);
            // The rest of the time is for everything else, and for writing down what became of them.
            let farewell = config.shutdown_timeout / 2;
            let courier = Courier::new(
                app.clone(),
                Arc::clone(sender),
                config.notifications,
                farewell,
            );
            endless.start("courier", courier.run(new));
        }
        let watch = watch_collectors(app.clone(), config.revocation_check_interval);
        endless.start("watch_collectors", watch);

        let router = router(&app);
        #[cfg(feature = "web")]
        let router = {
            let pages = crate::web::router(crate::web::FILES, !config.no_service_worker);
            router.fallback_service(pages)
        };
        // The jobs are only looked at until here, since all of them end below.
        let result = tokio::select! {
            biased;
            () = shutdown => Ok(()),
            error = endless.failure() => Err(error),
            never = accept(&listener, &router, &app) => match never {},
        };

        match &result {
            Ok(()) => info!("shutting down"),
            Err(error) => error!("shutting down, because {error:#}"),
        }
        drop(listener);
        app.shutdown.cancel();
        app.tasks.close();
        // Closing the database has to be within the limit too, since it waits for statements that
        // nobody is interested in any more. What is cut off here is lost for nobody: PostgreSQL
        // rolls it back, a collector sends again what was not acked, and a job runs again later.
        let finish = async {
            app.tasks.wait().await;
            // No more readings can come. A minute that has only begun is mostly lost otherwise.
            store_minutes(&app, app.minutes.remaining()).await;
            tokio::join!(app.pool.close(), jobs.close());
        };
        if timeout(config.shutdown_timeout, finish).await.is_err() {
            warn!("some connections or jobs did not finish in time");
        }
        result
    }
}

/// Everything but the pages.
fn router(app: &AppState) -> Router {
    Router::new()
        .route(COLLECTOR_PATH, any(collector::upgrade))
        .nest_service("/api", api::router(app))
        .with_state(app.clone())
}

/// Accepts connections. `axum::serve` would do, but it sets no time limit for the headers.
async fn accept(listener: &TcpListener, router: &Router, app: &AppState) -> Infallible {
    loop {
        match listener.accept().await {
            Ok((stream, peer)) => {
                app.tasks.spawn(serve(
                    stream,
                    peer.ip(),
                    router.clone(),
                    app.limits.header_timeout,
                    app.shutdown.clone(),
                ));
            }
            Err(error) => {
                // Mostly a lack of file descriptors, which takes a moment to get better.
                error!(%error, "cannot accept a connection");
                sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

async fn serve(
    stream: TcpStream,
    peer: IpAddr,
    router: Router,
    header_timeout: Duration,
    shutdown: CancellationToken,
) {
    // Acks and live commands are small and should not wait for more data.
    let _ = stream.set_nodelay(true);
    let end = ConnectionEnd::default();
    let router = TowerToHyperService::new(router);
    let service = service_fn(|mut request: Request<Incoming>| {
        request.extensions_mut().insert(end.clone());
        request.extensions_mut().insert(Peer(peer));
        router.call(request)
    });
    let connection = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(header_timeout)
        .serve_connection(TokioIo::new(stream), service)
        .with_upgrades();
    tokio::pin!(connection);
    let served = async {
        tokio::select! {
            result = &mut connection => result,
            () = shutdown.cancelled() => {
                connection.as_mut().graceful_shutdown();
                connection.await
            }
        }
    };
    let given_up = async {
        end.0.cancelled().await;
        sleep(CLOSE_TIMEOUT).await;
    };
    tokio::select! {
        result = served => {
            if let Err(error) = result {
                debug!(%error, "HTTP connection failed");
            }
        }
        () = given_up => debug!("a client did not take the end of its answer"),
    }
}

async fn store_minutes(app: &AppState, finished: Vec<Finished>) {
    match minutes::store(&app.pool, &finished).await {
        Ok(stored) => app.minutes.stored(&stored),
        Err(error) => error!(%error, "cannot store the average power of the last minutes"),
    }
}

/// Stores the minutes that are over and calculates the rollups, in this order, so that these have the
/// powers of the minutes at once.
async fn run_rollups(app: AppState, jobs: PgPool, period: Duration) {
    repeat(&app, period, || async {
        store_minutes(&app, app.minutes.finished(app.clock.now())).await;
        match rollup::run_pending(&jobs).await {
            Ok(0) => {}
            Ok(buckets) => debug!(buckets, "rollups calculated"),
            Err(error) => error!(%error, "cannot calculate rollups"),
        }
    })
    .await;
}

/// Records when homes are offline or their device is missing.
async fn run_events(app: AppState, period: Duration, tolerance: Duration) {
    // Never locked twice at the same time. It only lets the job change what it remembers.
    let recorder = Mutex::new(Recorder::new(tolerance));
    repeat(&app, period, || async {
        if let Err(error) = recorder.lock().await.run(&app).await {
            error!(%error, "cannot record which homes are offline");
        }
    })
    .await;
}

/// Decides what users are told, and says so to whoever sends it.
async fn run_teller(
    app: AppState,
    sender: Arc<push::Sender>,
    timing: NotificationTiming,
    new: Arc<Notify>,
) {
    // As for the events.
    let teller = Mutex::new(Teller::new(&timing, &app.hub));
    repeat(&app, timing.interval, || async {
        match teller.lock().await.run(&app, &sender).await {
            Ok(true) => new.notify_one(),
            Ok(false) => {}
            Err(error) => error!(%error, "cannot look for what is to be told"),
        }
    })
    .await;
}

async fn run_maintenance(app: AppState, jobs: PgPool, config: ServerConfig) {
    repeat(&app, config.maintenance_interval, || async {
        let now = app.clock.now();
        if let Err(error) = partitions::create_upcoming(&jobs, now).await {
            error!(%error, "cannot create partitions");
        }
        if let Err(error) = partitions::drop_expired(&jobs, now, config.retention).await {
            error!(%error, "cannot drop expired partitions");
        }
        if let Err(error) = api::delete_expired_sessions(&jobs, now).await {
            error!(%error, "cannot delete expired sessions");
        }
        if let Err(error) = resets::delete_expired(&jobs, now).await {
            error!(%error, "cannot delete expired links for a new password");
        }
        if let Err(error) = invitations::delete_expired(&jobs, now).await {
            error!(%error, "cannot delete expired invitations");
        }
    })
    .await;
}

/// Runs a job at once and then periodically, until the server stops. A running job is finished.
async fn repeat<F: Future<Output = ()>>(app: &AppState, period: Duration, job: impl Fn() -> F) {
    let mut interval = interval(period);
    interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
    while app
        .shutdown
        .run_until_cancelled(interval.tick())
        .await
        .is_some()
    {
        job().await;
    }
}

/// Closes the connections of collectors whose tokens have been revoked, and has those of a site compare
/// their device with that of the site after an administrator has released it.
async fn watch_collectors(app: AppState, check_interval: Duration) {
    let watch = async {
        loop {
            if let Err(error) = listen_for_changes(&app, check_interval).await {
                error!(%error, "cannot listen for revoked tokens and released devices");
            }
            sleep(Duration::from_secs(1)).await;
        }
    };
    app.shutdown.run_until_cancelled(watch).await;
}

/// Ends when the connection to the database is lost, and has to be called again then.
async fn listen_for_changes(app: &AppState, check_interval: Duration) -> sqlx::Result<()> {
    let mut listener = PgListener::connect_with(&app.pool).await?;
    // Otherwise it could connect again without saying so, if the limit below cuts it short.
    listener.eager_reconnect(false);
    listener.listen(CHANGED_CHANNEL).await?;
    // Something may have been announced before.
    let mut released = app.hub.connected_sites();
    loop {
        // After each kind of wake-up, look at the table: an announcement can get lost while the
        // connection to the database is down.
        let connected = app.hub.connected_collectors();
        for collector in accounts::revoked_among(&app.pool, &connected).await? {
            info!(collector = collector.0, "token revoked");
            app.hub.revoke(collector);
        }
        for site in released.drain() {
            app.hub.device_changed(site);
        }
        if let Ok(received) = timeout(check_interval, listener.try_recv()).await {
            match received? {
                // Empty if a token was revoked.
                Some(announced) => released.extend(announced.payload().parse().map(SiteId)),
                None => return Ok(()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::{Extension, body::Body, http::header, routing::get};
    use tokio::{
        io::{AsyncReadExt as _, AsyncWriteExt as _},
        net::TcpSocket,
        time::Instant,
    };

    use super::*;
    use crate::{LoginLimits, api::routes_of};

    #[tokio::test]
    async fn there_is_nothing_beside_the_api_and_the_collectors() {
        let app = AppState::without_database(LoginLimits::default());
        let mut paths = routes_of(&router(&app));
        paths.retain(|path, _| path != "/api" && !path.starts_with("/api/"));
        assert_eq!(paths.keys().collect::<Vec<_>>(), [COLLECTOR_PATH]);
    }

    /// Runs a server without a database, in which the job for the rollups panics at once.
    async fn run_with_a_broken_job(shutdown: impl Future<Output = ()>) -> anyhow::Result<()> {
        let mut config = ServerConfig::new("127.0.0.1:0".parse().unwrap(), String::new());
        // Nothing can be repeated without a pause.
        config.rollup_interval = Duration::ZERO;
        config.shutdown_timeout = Duration::from_millis(100);
        let app = AppState::without_database(LoginLimits::default());
        let stop = app.shutdown.clone();
        let server = Server {
            listener: TcpListener::bind(config.listen).await.unwrap(),
            jobs: app.pool.clone(),
            app,
            config,
        };
        let result = timeout(Duration::from_secs(10), server.run(shutdown)).await;
        assert!(stop.is_cancelled(), "the others are stopped in order");
        result.expect("the server stops")
    }

    #[tokio::test]
    async fn the_server_stops_with_an_error_if_a_job_panics() {
        let error = run_with_a_broken_job(pending()).await.unwrap_err();
        let error = format!("{error:#}");
        assert!(error.contains("\"rollups\""), "{error}");
        assert!(error.contains("panicked"), "{error}");
        // Not if it was to stop anyway.
        run_with_a_broken_job(async {}).await.unwrap();
    }

    #[tokio::test]
    async fn a_job_that_ends_by_itself_has_failed_too() {
        let mut jobs = EndlessJobs::new(&TaskTracker::new());
        jobs.start("endless", pending());
        let nothing = timeout(Duration::from_millis(50), jobs.failure()).await;
        assert!(nothing.is_err());
        jobs.start("short", async {});
        let error = format!("{:#}", jobs.failure().await);
        assert!(error.contains("\"short\""), "{error}");
    }

    /// A connection between two sockets that take little before they make the sender wait.
    async fn narrow_connection() -> (TcpStream, TcpStream) {
        let socket = || {
            let socket = TcpSocket::new_v4().unwrap();
            socket.set_send_buffer_size(4096).unwrap();
            socket.set_recv_buffer_size(4096).unwrap();
            socket
        };
        let listener = socket();
        listener.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let listener = listener.listen(1).unwrap();
        let address = listener.local_addr().unwrap();
        let (client, accepted) = tokio::join!(socket().connect(address), listener.accept());
        (client.unwrap(), accepted.unwrap().0)
    }

    /// Serves an answer that is far too large for the network and has ended as far as the handler is
    /// concerned. Returns how long the server took, and what the client got.
    async fn serve_last_answer(reads: bool, shutdown: CancellationToken) -> (Duration, usize) {
        const SIZE: usize = 4 * 1024 * 1024;
        let answer = async |Extension(end): Extension<ConnectionEnd>| {
            end.announce();
            (
                [(header::CONNECTION, "close")],
                Body::from(vec![b'x'; SIZE]),
            )
        };
        let router = Router::new().route("/", get(answer));
        let (mut client, accepted) = narrow_connection().await;
        client
            .write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n")
            .await
            .unwrap();
        let started = Instant::now();
        let served = async {
            let peer = accepted.peer_addr().unwrap().ip();
            serve(accepted, peer, router, Duration::from_secs(10), shutdown).await;
            started.elapsed()
        };
        let received = async {
            let mut received = Vec::new();
            if reads {
                client.read_to_end(&mut received).await.unwrap();
            }
            received.len()
        };
        let result = timeout(Duration::from_secs(10), async {
            tokio::join!(served, received)
        });
        result.await.expect("the connection is given up")
    }

    #[tokio::test]
    async fn a_client_that_does_not_take_the_last_answer_is_given_up() {
        let shutdown = CancellationToken::new();
        let (waiting, _) = serve_last_answer(false, shutdown.clone()).await;
        assert!(waiting >= CLOSE_TIMEOUT, "{waiting:?}");
        // While the server is stopping as well, or it would take all the time that it has for that.
        let stop = async {
            sleep(Duration::from_millis(200)).await;
            shutdown.cancel();
        };
        let ((waiting, _), ()) = tokio::join!(serve_last_answer(false, shutdown.clone()), stop);
        assert!(waiting >= CLOSE_TIMEOUT, "{waiting:?}");
    }

    #[tokio::test]
    async fn a_client_that_reads_gets_all_of_the_last_answer() {
        let (time, received) = serve_last_answer(true, CancellationToken::new()).await;
        assert!(received > 4 * 1024 * 1024);
        assert!(time < CLOSE_TIMEOUT, "{time:?}");
    }
}
