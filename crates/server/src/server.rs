use std::{convert::Infallible, net::SocketAddr, time::Duration};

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
    collector, db,
    hub::Hub,
    partitions, rollup,
};

/// Time for a client to send the headers of its request.
const HEADER_TIMEOUT: Duration = Duration::from_secs(10);

/// Time for connections and jobs to finish when the server is stopped.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(20);

/// Revocations are announced at once. This is only for the case that an announcement got lost.
const REVOCATION_CHECK_INTERVAL: Duration = Duration::from_secs(60);

/// What the request handlers need.
#[derive(Clone)]
pub(crate) struct AppState {
    pub pool: PgPool,
    pub hub: Hub,
    pub clock: Clock,
    pub limits: ConnectionLimits,
    /// Cancelled when the server is to stop.
    pub shutdown: CancellationToken,
    /// Everything that has to finish before the server ends.
    pub tasks: TaskTracker,
}

/// A server that is ready to run.
pub struct Server {
    listener: TcpListener,
    app: AppState,
    config: ServerConfig,
}

impl Server {
    /// Connects to the database, applies the migrations and starts listening. Requests are
    /// answered only once [`run`](Self::run) is called.
    pub async fn bind(config: ServerConfig) -> anyhow::Result<Self> {
        config.retention.validate()?;
        let pool = db::connect(&config.database_url).await?;
        partitions::create_upcoming(&pool, config.clock.now())
            .await
            .context("cannot create partitions")?;
        let listener = TcpListener::bind(config.listen)
            .await
            .with_context(|| format!("cannot listen on {}", config.listen))?;
        let app = AppState {
            pool,
            hub: Hub::new(config.live),
            clock: config.clock,
            limits: config.limits,
            shutdown: CancellationToken::new(),
            tasks: TaskTracker::new(),
        };
        Ok(Self {
            listener,
            app,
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
            config,
        } = self;
        info!(address = %listener.local_addr()?, "listening");
        let tasks = &app.tasks;
        tasks.spawn(run_rollups(app.clone(), config.rollup_interval));
        tasks.spawn(run_maintenance(app.clone(), config.clone()));
        tasks.spawn(watch_revocations(app.clone()));

        let router = Router::new()
            .route(COLLECTOR_PATH, any(collector::upgrade))
            .with_state(app.clone());
        tokio::select! {
            () = shutdown => {}
            never = accept(&listener, &router, &app) => match never {},
        }

        info!("shutting down");
        drop(listener);
        app.shutdown.cancel();
        app.tasks.close();
        if timeout(SHUTDOWN_TIMEOUT, app.tasks.wait()).await.is_err() {
            warn!("some connections or jobs did not finish in time");
        }
        app.pool.close().await;
        Ok(())
    }
}

/// Accepts connections. `axum::serve` would do, but it sets no time limit for the headers.
async fn accept(listener: &TcpListener, router: &Router, app: &AppState) -> Infallible {
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                app.tasks
                    .spawn(serve(stream, router.clone(), app.shutdown.clone()));
            }
            Err(error) => {
                // Mostly a lack of file descriptors, which takes a moment to get better.
                error!(%error, "cannot accept a connection");
                sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

async fn serve(stream: TcpStream, router: Router, shutdown: CancellationToken) {
    // Acks and live commands are small and should not wait for more data.
    let _ = stream.set_nodelay(true);
    let connection = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(HEADER_TIMEOUT)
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

async fn run_rollups(app: AppState, period: Duration) {
    repeat(&app, period, || async {
        match rollup::run_pending(&app.pool).await {
            Ok(0) => {}
            Ok(buckets) => debug!(buckets, "rollups calculated"),
            Err(error) => error!(%error, "cannot calculate rollups"),
        }
    })
    .await;
}

async fn run_maintenance(app: AppState, config: ServerConfig) {
    repeat(&app, config.maintenance_interval, || async {
        let now = app.clock.now();
        if let Err(error) = partitions::create_upcoming(&app.pool, now).await {
            error!(%error, "cannot create partitions");
        }
        if let Err(error) = partitions::drop_expired(&app.pool, now, config.retention).await {
            error!(%error, "cannot drop expired partitions");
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
async fn watch_revocations(app: AppState) {
    let watch = async {
        loop {
            if let Err(error) = listen_for_revocations(&app).await {
                error!(%error, "cannot listen for revoked tokens");
            }
            sleep(Duration::from_secs(1)).await;
        }
    };
    app.shutdown.run_until_cancelled(watch).await;
}

async fn listen_for_revocations(app: &AppState) -> sqlx::Result<()> {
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
        if let Ok(result) = timeout(REVOCATION_CHECK_INTERVAL, listener.try_recv()).await {
            result?;
        }
    }
}
