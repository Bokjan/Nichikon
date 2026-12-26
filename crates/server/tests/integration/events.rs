//! What the server writes down about homes that are offline and devices that do not answer. Every case is a unit
//! test in `src/events.rs`; here, collectors, stops and failures are real, and only the times are short.

use std::{slice::from_ref, time::Duration};

use jiff::{SignedDuration, Timestamp};
use nichikon_protocol::{CollectorMessage, DeviceState};
use nichikon_server::{Server, ServerConfig, SiteId, accounts};
use sqlx::{Connection as _, PgConnection, PgPool};
use tokio::{
    runtime::Runtime,
    task::spawn_blocking,
    time::{sleep, timeout},
};

use crate::common::{
    Client, PATIENCE, TestServer, TestSite, Values, count, device_status, hello, recent_minute,
    run_server, status, with_database_url, with_server,
};

const TOLERANCE: Duration = Duration::from_millis(400);
/// Time for collectors to come back after a start.
const GRACE: Duration = Duration::from_millis(900);
/// Long enough for everything that could be written to be written.
const LONG: Duration = Duration::from_millis(1500);

fn quick(config: &mut ServerConfig) {
    config.event_interval = Duration::from_millis(20);
    config.event_tolerance = TOLERANCE;
    config.live.lost_grace = Duration::from_millis(50);
    config.live.start_grace = GRACE;
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Event {
    id: i64,
    kind: String,
    start: Timestamp,
    end: Option<Timestamp>,
}

async fn events(pool: &PgPool, site: SiteId) -> Vec<Event> {
    type Row = (
        i64,
        String,
        jiff_sqlx::Timestamp,
        Option<jiff_sqlx::Timestamp>,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, kind, started_at, ended_at FROM site_events WHERE site_id = $1 ORDER BY id",
    )
    .bind(site.0)
    .fetch_all(pool)
    .await
    .unwrap();
    let event = |(id, kind, start, end): Row| Event {
        id,
        kind,
        start: start.to_jiff(),
        end: end.map(jiff_sqlx::Timestamp::to_jiff),
    };
    rows.into_iter().map(event).collect()
}

/// Waits for the last event of the home to go on, or to have ended.
async fn wait_for(pool: &PgPool, site: SiteId, goes_on: bool) -> Event {
    let waiting = async {
        loop {
            if let Some(last) = events(pool, site).await.pop()
                && last.end.is_none() == goes_on
            {
                return last;
            }
            sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(PATIENCE, waiting).await.expect("an event")
}

/// When the server has last looked at all homes.
async fn checked_at(connection: &mut PgConnection) -> Timestamp {
    let at: jiff_sqlx::Timestamp = sqlx::query_scalar("SELECT checked_at FROM event_recording")
        .fetch_one(connection)
        .await
        .unwrap();
    at.to_jiff()
}

/// A collector that is connected and has said that its device answers.
async fn online(server: &TestServer, home: &TestSite, device: u8) -> Client {
    let mut client = server.connect_device(&home.token, device).await;
    client.store(vec![]).await;
    client
}

fn status_at(state: DeviceState, device: Option<u8>, ts: Timestamp) -> CollectorMessage {
    let mut message = device_status(state, device);
    if let CollectorMessage::Status(status) = &mut message {
        status.ts = ts;
    }
    message
}

/// As exactly as the database keeps it.
fn stored(ts: Timestamp) -> Timestamp {
    Timestamp::from_microsecond(ts.as_microsecond()).unwrap()
}

fn seconds_ago(seconds: i64) -> Timestamp {
    stored(Timestamp::now() - SignedDuration::from_secs(seconds))
}

#[tokio::test]
async fn a_lost_connection_is_recorded_and_stays_when_the_readings_are_sent_later() {
    with_server(quick, async |server| {
        let home = server.site().await;
        let other = server.site().await;
        let _other = online(server, &other, 2).await;
        let mut client = online(server, &home, 1).await;
        client
            .store(vec![Values::default().at(recent_minute(-5))])
            .await;
        // Shorter than what is recorded.
        drop(client);
        server.wait_until_offline(home.site).await;
        let client = online(server, &home, 1).await;
        sleep(LONG).await;
        assert_eq!(events(&server.pool, home.site).await, []);

        let before = Timestamp::now();
        drop(client);
        server.wait_until_offline(home.site).await;
        let after = Timestamp::now();
        let event = wait_for(&server.pool, home.site, true).await;
        assert_eq!(event.kind, "collector_offline");
        assert!(stored(before) <= event.start && event.start <= after);

        let before = Timestamp::now();
        let mut client = online(server, &home, 1).await;
        let ended = wait_for(&server.pool, home.site, false).await;
        assert!(ended.end.unwrap() >= stored(before));
        assert_eq!((ended.id, ended.start), (event.id, event.start));
        let late = (-4..=0).map(|minute| Values::default().at(recent_minute(minute)));
        client.store(late.collect()).await;
        assert_eq!(count(&server.pool, "samples_1m", home.site).await, 6);
        sleep(LONG).await;
        assert_eq!(events(&server.pool, home.site).await, [ended]);
        assert_eq!(events(&server.pool, other.site).await, []);
    })
    .await;
}

#[tokio::test]
async fn a_server_that_is_started_again_knows_what_went_on_before() {
    with_database_url(async |url| {
        let mut outside = PgConnection::connect(&url).await.unwrap();
        let mut home = None;
        run_server(url.clone(), quick, async |server| {
            let new = server.site().await;
            let _client = online(server, &new, 1).await;
            home = Some(new);
            sleep(TOLERANCE).await;
        })
        .await;
        let home = home.unwrap();
        // Longer than what is recorded, but the home has nothing to do with it.
        sleep(TOLERANCE * 2).await;
        run_server(url.clone(), quick, async |server| {
            // Late enough to be recorded if it was not expected back.
            sleep(TOLERANCE * 3 / 2).await;
            let _client = online(server, &home, 1).await;
            sleep(LONG).await;
            assert_eq!(events(&server.pool, home.site).await, []);
        })
        .await;

        sleep(TOLERANCE).await;
        let started = Timestamp::now();
        let mut event = None;
        run_server(url.clone(), quick, async |server| {
            let running = Timestamp::now();
            let new = wait_for(&server.pool, home.site, true).await;
            assert!(stored(started) <= new.start && new.start <= running + TOLERANCE);
            event = Some(new);
        })
        .await;
        let event = event.unwrap();

        run_server(url.clone(), quick, async |server| {
            sleep(LONG).await;
            assert_eq!(events(&server.pool, home.site).await, from_ref(&event));
        })
        .await;

        let last = checked_at(&mut outside).await;
        sleep(TOLERANCE).await;
        run_server(url, quick, async |server| {
            // What cannot be written at first is still the same when it can.
            sqlx::raw_sql(
                "CREATE FUNCTION refuse() RETURNS trigger LANGUAGE plpgsql AS
                     $$ BEGIN RAISE EXCEPTION 'refused'; END $$;
                 CREATE TRIGGER refuse BEFORE UPDATE ON site_events
                     FOR EACH ROW EXECUTE FUNCTION refuse()",
            )
            .execute(&server.pool)
            .await
            .unwrap();
            let _client = online(server, &home, 1).await;
            sleep(TOLERANCE / 2).await;
            assert_eq!(events(&server.pool, home.site).await, from_ref(&event));
            sqlx::raw_sql("DROP TRIGGER refuse ON site_events")
                .execute(&server.pool)
                .await
                .unwrap();
            let ended = wait_for(&server.pool, home.site, false).await;
            assert_eq!((ended.id, ended.end), (event.id, Some(last)));
            sleep(LONG).await;
            assert_eq!(events(&server.pool, home.site).await, [ended]);
        })
        .await;
    })
    .await;
}

/// The program is gone from one moment to the next.
#[tokio::test]
async fn a_server_that_has_crashed_knows_as_much_as_one_that_was_stopped() {
    with_database_url(async |url| {
        let mut config = ServerConfig::new("127.0.0.1:0".parse().unwrap(), url.clone());
        quick(&mut config);
        let crashing = Runtime::new().unwrap();
        let handle = crashing.handle().clone();
        let bound = spawn_blocking(move || handle.block_on(Server::bind(config))).await;
        let running = bound.unwrap().unwrap();
        let server = TestServer {
            addr: running.local_addr().unwrap(),
            pool: running.pool(),
            hub: running.hub(),
        };
        crashing.spawn(running.run(std::future::pending()));
        let mut outside = PgConnection::connect(&url).await.unwrap();
        let pool = PgPool::connect(&url).await.unwrap();
        let [offline, back, gone] = [
            server.site().await,
            server.site().await,
            server.site().await,
        ];
        drop(online(&server, &offline, 1).await);
        let _clients = [
            online(&server, &back, 2).await,
            online(&server, &gone, 3).await,
        ];
        let event = wait_for(&pool, offline.site, true).await;
        drop(server);
        crashing.shutdown_background();
        sleep(TOLERANCE).await;
        let last = checked_at(&mut outside).await;
        assert!(last > event.start && last < Timestamp::now() - TOLERANCE / 2);

        let started = Timestamp::now();
        run_server(url, quick, async |server| {
            let _clients = [
                online(server, &offline, 1).await,
                online(server, &back, 2).await,
            ];
            let ended = wait_for(&pool, offline.site, false).await;
            assert_eq!((ended.id, ended.end), (event.id, Some(last)));
            let new = wait_for(&pool, gone.site, true).await;
            assert!(new.start >= stored(started));
            assert_eq!(events(&pool, back.site).await, []);
        })
        .await;
        pool.close().await;
    })
    .await;
}

/// The job is waiting for the database when the server closes the connections, and then sees that they are gone.
#[tokio::test]
async fn connections_that_the_server_closes_when_it_stops_are_not_lost_ones() {
    with_database_url(async |url| {
        let mut home = None;
        let configure = |config: &mut ServerConfig| {
            quick(config);
            // Whatever is seen would be written at once.
            config.event_tolerance = Duration::ZERO;
            config.live.lost_grace = Duration::ZERO;
            config.live.start_grace = Duration::ZERO;
        };
        let mut unlocked = None;
        run_server(url.clone(), configure, async |server| {
            let new = server.site().await;
            let mut client = online(server, &new, 1).await;
            home = Some(new.site);
            tokio::spawn(async move { client.closed().await });
            let mut outside = server.outside().await;
            sqlx::raw_sql("BEGIN; LOCK TABLE event_recording IN ACCESS EXCLUSIVE MODE")
                .execute(&mut outside)
                .await
                .unwrap();
            server.wait_for_locks(1).await;
            let hub = server.hub.clone();
            unlocked = Some(tokio::spawn(async move {
                while hub.is_online(new.site) {
                    sleep(Duration::from_millis(5)).await;
                }
                sqlx::raw_sql("ROLLBACK")
                    .execute(&mut outside)
                    .await
                    .unwrap();
            }));
        })
        .await;
        unlocked.unwrap().await.unwrap();
        let pool = PgPool::connect(&url).await.unwrap();
        assert_eq!(events(&pool, home.unwrap()).await, []);
        pool.close().await;
    })
    .await;
}

#[tokio::test]
async fn a_device_is_missing_for_the_time_that_the_collector_says() {
    with_server(quick, async |server| {
        let home = server.site().await;
        // As if it had been there for longer. Nothing can be known about the time before.
        sqlx::raw_sql(
            "UPDATE sites SET created_at = created_at - interval '1 hour';
             UPDATE event_recording SET since = since - interval '1 hour'",
        )
        .execute(&server.pool)
        .await
        .unwrap();
        let mut client = online(server, &home, 1).await;
        let not_found = async |client: &mut Client, since| {
            client
                .send(&status_at(DeviceState::NotFound, Some(1), since))
                .await;
            let event = wait_for(&server.pool, home.site, true).await;
            assert_eq!(
                (event.kind.as_str(), event.start),
                ("device_not_found", since)
            );
            event
        };
        let first = not_found(&mut client, seconds_ago(300)).await;
        // It goes on while the collector is away, and the device comes back in that time.
        drop(client);
        server.wait_until_offline(home.site).await;
        sleep(TOLERANCE / 2).await;
        assert_eq!(events(&server.pool, home.site).await, [first]);
        let found = seconds_ago(200);
        let mut client = server.connect(&home.token).await;
        client.send(&hello(Some(1))).await;
        client
            .send(&status_at(DeviceState::Found, Some(1), found))
            .await;
        let ended = wait_for(&server.pool, home.site, false).await;
        assert_eq!(ended.end, Some(found));

        not_found(&mut client, seconds_ago(100)).await;
        let other = seconds_ago(50);
        client
            .send(&status_at(DeviceState::OtherDeviceFound, Some(2), other))
            .await;
        let ended = wait_for(&server.pool, home.site, false).await;
        assert_eq!(ended.end, Some(other));

        not_found(&mut client, seconds_ago(40)).await;
        let released = stored(Timestamp::now());
        accounts::release_device(&server.pool, released, home.site)
            .await
            .unwrap();
        let ended = wait_for(&server.pool, home.site, false).await;
        assert_eq!(ended.end, Some(released));
        // The collector still says that it does not answer.
        client.send(&status(DeviceState::NotFound)).await;
        sleep(LONG).await;
        assert_eq!(events(&server.pool, home.site).await.pop(), Some(ended));
    })
    .await;
}

#[tokio::test]
async fn what_happens_while_the_database_fails_is_recorded_afterwards() {
    with_server(quick, async |server| {
        let home = server.site().await;
        let client = online(server, &home, 1).await;
        sleep(TOLERANCE).await;
        let rename = async |from: &str, to: &str| {
            let rename = format!("ALTER TABLE {from} RENAME TO {to}");
            sqlx::raw_sql(sqlx::AssertSqlSafe(rename))
                .execute(&server.pool)
                .await
                .unwrap();
        };
        rename("event_recording", "elsewhere").await;
        let before = Timestamp::now();
        drop(client);
        server.wait_until_offline(home.site).await;
        let after = Timestamp::now();
        sleep(LONG).await;
        assert_eq!(events(&server.pool, home.site).await, []);
        rename("elsewhere", "event_recording").await;
        let event = wait_for(&server.pool, home.site, true).await;
        assert!(stored(before) <= event.start && event.start <= after);
        let _client = online(server, &home, 1).await;
        let ended = wait_for(&server.pool, home.site, false).await;
        assert_eq!(ended.start, event.start);
    })
    .await;
}
