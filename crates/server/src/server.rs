use std::{convert::Infallible, net::SocketAddr, sync::Arc, time::Duration};

use anyhow::Context as _;
use axum::{Router, routing::any};
use hyper::server::conn::http1;
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    service::TowerToHyperService,
};
use nichikon_protocol::COLLECTOR_PATH;
use sqlx::{PgPool, postgres::PgListener};
use tokio::{
    net::{TcpListener, TcpStream},
    time::{MissedTickBehavior, interval, sleep, timeout},
};
use tokio_util::{sync::CancellationToken, task::TaskTracker};
use tracing::{debug, error, info, warn};

use crate::{
    Clock, ConnectionLimits, ServerConfig,
    accounts::{self, REVOKED_CHANNEL},
    api::{self, Attempts, Cookies, Passwords},
    collector, db,
    hub::Hub,
    partitions, rollup,
};

/// What the request handlers need.
#[derive(Clone)]
pub(crate) struct AppState {
    pub pool: PgPool,
    pub hub: Hub,
    pub clock: Clock,
    pub limits: ConnectionLimits,
    pub cookies: Cookies,
    pub attempts: Arc<Attempts>,
    pub passwords: Passwords,
    /// Cancelled when the server is to stop.
    pub shutdown: CancellationToken,
    /// Everything that has to finish before the server ends.
    pub tasks: TaskTracker,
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
        let app = AppState {
            pool,
            hub: Hub::new(config.live),
            clock: config.clock,
            limits: config.limits,
            cookies: Cookies {
                insecure: config.insecure_cookies,
            },
            attempts: Arc::new(Attempts::new(config.login)),
            passwords: Passwords::new(config.login),
            shutdown: CancellationToken::new(),
            tasks: TaskTracker::new(),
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

    /// Runs until `shutdown` completes, then closes all connections and stops the jobs.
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
        let tasks = &app.tasks;
        tasks.spawn(run_rollups(
            app.clone(),
            jobs.clone(),
            config.rollup_interval,
        ));
        tasks.spawn(run_maintenance(app.clone(), jobs.clone(), config.clone()));
        tasks.spawn(watch_revocations(
            app.clone(),
            config.revocation_check_interval,
        ));

        let router = Router::new()
            .route(COLLECTOR_PATH, any(collector::upgrade))
            .nest_service("/api", api::router(&app))
            .with_state(app.clone());
        tokio::select! {
            () = shutdown => {}
            never = accept(&listener, &router, &app) => match never {},
        }

        info!("shutting down");
        drop(listener);
        app.shutdown.cancel();
        app.tasks.close();
        // Closing the database has to be within the limit too, since it waits for statements that
        // nobody is interested in any more. What is cut off here is lost for nobody: PostgreSQL
        // rolls it back, a collector sends again what was not acked, and a job runs again later.
        let finish = async {
            app.tasks.wait().await;
            tokio::join!(app.pool.close(), jobs.close());
        };
        if timeout(config.shutdown_timeout, finish).await.is_err() {
            warn!("some connections or jobs did not finish in time");
        }
        Ok(())
    }
}

/// Accepts connections. `axum::serve` would do, but it sets no time limit for the headers.
async fn accept(listener: &TcpListener, router: &Router, app: &AppState) -> Infallible {
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                app.tasks.spawn(serve(
                    stream,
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
    router: Router,
    header_timeout: Duration,
    shutdown: CancellationToken,
) {
    // Acks and live commands are small and should not wait for more data.
    let _ = stream.set_nodelay(true);
    let connection = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(header_timeout)
        .serve_connection(TokioIo::new(stream), TowerToHyperService::new(router))
        .with_upgrades();
    tokio::pin!(connection);
    let result = tokio::select! {
        result = &mut connection => result,
        () = shutdown.cancelled() => {
            connection.as_mut().graceful_shutdown();
            connection.await
        }
    };
    if let Err(error) = result {
        debug!(%error, "HTTP connection failed");
    }
}

async fn run_rollups(app: AppState, jobs: PgPool, period: Duration) {
    repeat(&app, period, || async {
        match rollup::run_pending(&jobs).await {
            Ok(0) => {}
            Ok(buckets) => debug!(buckets, "rollups calculated"),
            Err(error) => error!(%error, "cannot calculate rollups"),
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

/// Closes the connections of collectors whose tokens have been revoked.
async fn watch_revocations(app: AppState, check_interval: Duration) {
    let watch = async {
        loop {
            if let Err(error) = listen_for_revocations(&app, check_interval).await {
                error!(%error, "cannot listen for revoked tokens");
            }
            sleep(Duration::from_secs(1)).await;
        }
    };
    app.shutdown.run_until_cancelled(watch).await;
}

async fn listen_for_revocations(app: &AppState, check_interval: Duration) -> sqlx::Result<()> {
    let mut listener = PgListener::connect_with(&app.pool).await?;
    listener.listen(REVOKED_CHANNEL).await?;
    loop {
        // After each kind of wake-up, look at the table: an announcement can get lost while the
        // connection to the database is down.
        let connected = app.hub.connected_collectors();
        for collector in accounts::revoked_among(&app.pool, &connected).await? {
            info!(collector = collector.0, "token revoked");
            app.hub.revoke(collector);
        }
        if let Ok(result) = timeout(check_interval, listener.try_recv()).await {
            result?;
        }
    }
}
