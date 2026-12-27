use std::{
    io::{self, Write as _},
    net::SocketAddr,
    sync::{Arc, Mutex, Once},
    time::Duration,
};

use futures_util::{SinkExt as _, StreamExt as _};
use http_body_util::BodyExt as _;
use hyper::{
    HeaderMap, Request,
    client::conn::http1,
    http::{HeaderValue, response::Parts},
};
use hyper_util::rt::TokioIo;
use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx as _;
use nichikon_protocol::{
    Ack, COLLECTOR_PATH, CollectorMessage, Delivery, DeviceState, Hello, HexBytes, Live,
    PROTOCOL_VERSION, RawValues, Reject, Report, Sample, ServerMessage, Status, SwitchDevice,
    properties::{
        BATTERY, BATTERY_CHARGEABLE, BATTERY_CHARGED_AC, BATTERY_DISCHARGE_CAPACITY,
        BATTERY_DISCHARGEABLE, BATTERY_DISCHARGED_AC, BATTERY_HEALTH, BATTERY_MODE, BATTERY_POWER,
        BATTERY_SOC, FAULT_CODE, FAULT_STATUS, PCS, PCS_ENERGY_IN, PCS_ENERGY_OUT,
        PCS_GRID_CONNECTION, PCS_GRID_ENERGY, PCS_POWER_FLOW, SOLAR, SOLAR_GENERATED, SOLAR_POWER,
        SOLAR_RESTRAINT,
    },
};
use nichikon_server::{
    CollectorId, Server, ServerConfig, SiteId, Token,
    accounts::{create_collector, release_device},
    collector::device,
    db,
    hub::Hub,
    ingest::{self, Stored},
    minutes::{MinutePower, PowerRange},
    partitions,
};
use sqlx::{AssertSqlSafe, Connection as _, FromRow, PgConnection, PgPool, postgres::PgRow};
use tokio::{
    net::{TcpSocket, TcpStream},
    sync::{Semaphore, oneshot},
    task::JoinHandle,
    time::{sleep, timeout},
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, client_async,
    tungstenite::{Error, Message, client::IntoClientRequest as _, http::StatusCode},
};

/// Long enough for a busy machine, and reached only if a test fails.
pub const PATIENCE: Duration = Duration::from_secs(10);

/// Databases that the tests share. As many tests run at the same time.
const DATABASES: u32 = 4;

/// Runs a test with an empty database. Without a server for it, nothing is run, so everything that
/// is checked belongs into `test`. The same holds for the functions below.
pub async fn with_database(test: impl AsyncFnOnce(PgPool)) {
    with_database_url(async |url| {
        let pool = db::connect(&url).await.unwrap();
        partitions::create_upcoming(&pool, Timestamp::now())
            .await
            .unwrap();
        test(pool.clone()).await;
        pool.close().await;
    })
    .await;
}

pub async fn with_database_url(test: impl AsyncFnOnce(String)) {
    static FREE: Semaphore = Semaphore::const_new(DATABASES as usize);

    let Ok(server) = std::env::var("NICHIKON_TEST_DATABASE_URL") else {
        static SAY_ONCE: Once = Once::new();
        // Written directly, because the test harness hides what successful tests print.
        SAY_ONCE.call_once(|| {
            let _ = writeln!(
                std::io::stderr(),
                "\nSKIPPING all tests with a database: NICHIKON_TEST_DATABASE_URL is not set\n"
            );
        });
        return;
    };
    // Before connecting, so that the tests that wait do not use up the connections.
    let _permit = FREE.acquire().await.unwrap();
    let mut admin = PgConnection::connect(&server).await.unwrap();
    let name = borrow_database(&mut admin).await;
    let (base, _) = server.rsplit_once('/').unwrap();
    let url = format!("{base}/{name}");
    clear_database(&mut admin, &name, &url).await;
    // The database is given back when `admin` is closed, also if the test fails.
    test(url).await;
}

/// Reserves one of the databases for as long as the connection is open, and creates it if it does
/// not exist yet.
async fn borrow_database(admin: &mut PgConnection) -> String {
    // Another run of the tests may have some of them.
    let number = 'found: loop {
        for number in 1..=DATABASES {
            let is_free: bool =
                sqlx::query_scalar("SELECT pg_try_advisory_lock(hashtext('nichikon_test'), $1)")
                    .bind(number.cast_signed())
                    .fetch_one(&mut *admin)
                    .await
                    .unwrap();
            if is_free {
                break 'found number;
            }
        }
        sleep(Duration::from_millis(50)).await;
    };
    let name = format!("nichikon_test_{number}");
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT FROM pg_database WHERE datname = $1)")
            .bind(&name)
            .fetch_one(&mut *admin)
            .await
            .unwrap();
    if !exists {
        sqlx::query(AssertSqlSafe(format!("CREATE DATABASE {name}")))
            .execute(admin)
            .await
            .unwrap();
    }
    name
}

/// Removes whatever the last test left behind: connections, tables, and the ban on connecting.
async fn clear_database(admin: &mut PgConnection, name: &str, url: &str) {
    sqlx::query(AssertSqlSafe(format!(
        "ALTER DATABASE {name} ALLOW_CONNECTIONS true"
    )))
    .execute(&mut *admin)
    .await
    .unwrap();
    // Waits for the end of each, because they may hold locks.
    sqlx::query("SELECT pg_terminate_backend(pid, 5000) FROM pg_stat_activity WHERE datname = $1")
        .bind(name)
        .execute(admin)
        .await
        .unwrap();
    let mut connection = PgConnection::connect(url).await.unwrap();
    sqlx::raw_sql("DROP SCHEMA public CASCADE; CREATE SCHEMA public")
        .execute(&mut connection)
        .await
        .unwrap();
    connection.close().await.unwrap();
}

/// Runs a test with a server. The jobs for rollups, events and notifications run only once at the
/// start.
pub async fn with_server(
    configure: impl FnOnce(&mut ServerConfig),
    test: impl AsyncFnOnce(&TestServer),
) {
    with_database_url(async |url| run_server(url, configure, test).await).await;
}

/// Runs a server for as long as the test takes, and stops it. There can be several, one after the
/// other, on the same database.
pub async fn run_server(
    url: String,
    configure: impl FnOnce(&mut ServerConfig),
    test: impl AsyncFnOnce(&TestServer),
) {
    let mut config = ServerConfig::new("127.0.0.1:0".parse().unwrap(), url);
    config.rollup_interval = Duration::from_secs(3600);
    config.event_interval = Duration::from_secs(3600);
    config.notifications.interval = Duration::from_secs(3600);
    configure(&mut config);
    let server = Server::bind(config).await.unwrap();
    let (stop, stopped) = oneshot::channel::<()>();
    let test_server = TestServer {
        addr: server.local_addr().unwrap(),
        pool: server.pool(),
        hub: server.hub(),
    };
    let running: JoinHandle<_> = tokio::spawn(server.run(async {
        let _ = stopped.await;
    }));
    test(&test_server).await;
    drop(stop);
    timeout(PATIENCE, running)
        .await
        .expect("the server stops")
        .unwrap()
        .unwrap();
}

pub struct TestServer {
    pub addr: SocketAddr,
    pub pool: PgPool,
    pub hub: Hub,
}

impl TestServer {
    /// A connection to the database that the server does not know of. To hold a lock with it, start
    /// a transaction.
    pub async fn outside(&self) -> PgConnection {
        PgConnection::connect_with(&self.pool.connect_options())
            .await
            .unwrap()
    }

    /// Has a site have this device, as if its owner had decided so. Collectors are not told.
    pub async fn assign(&self, site: SiteId, device: u8) {
        let id = device_id(device);
        let replaced = device::replace(&self.pool, Timestamp::now(), site, &id);
        assert!(replaced.await.unwrap());
    }

    /// Waits until as many statements of the server wait for a lock.
    pub async fn wait_for_locks(&self, count: i64) {
        let waiting = async {
            let query = "SELECT count(*) FROM pg_stat_activity
                 WHERE datname = current_database() AND wait_event_type = 'Lock'";
            while sqlx::query_scalar::<_, i64>(query)
                .fetch_one(&self.pool)
                .await
                .unwrap()
                < count
            {
                sleep(Duration::from_millis(5)).await;
            }
        };
        timeout(PATIENCE, waiting).await.expect("the requests wait");
    }

    /// Revokes a token without telling the server.
    pub async fn revoke_silently(&self, collector: CollectorId) {
        sqlx::query("UPDATE collectors SET revoked_at = now() WHERE id = $1")
            .bind(collector.0)
            .execute(&self.pool)
            .await
            .unwrap();
    }

    /// Creates a site with one collector.
    pub async fn site(&self) -> TestSite {
        let site = create_site(&self.pool, "Asia/Tokyo").await;
        let (collector, token) = create_collector(&self.pool, site, "test").await.unwrap();
        TestSite {
            site,
            collector,
            token,
        }
    }

    pub async fn connect(&self, token: &Token) -> Client {
        self.try_connect(&format!("Bearer {}", token.expose()))
            .await
            .expect("the token is accepted")
    }

    /// Connects with a given header. Fails with the status that the server answers.
    pub async fn try_connect(&self, authorization: &str) -> Result<Client, StatusCode> {
        let url = format!("ws://{}{COLLECTOR_PATH}", self.addr);
        let mut request = url.into_client_request().unwrap();
        if !authorization.is_empty() {
            request
                .headers_mut()
                .insert("authorization", authorization.parse().unwrap());
        }
        // A small buffer, set before connecting, so that a client that does not read is noticed
        // soon. Linux would let it grow by many megabytes otherwise.
        let socket = TcpSocket::new_v4().unwrap();
        socket.set_recv_buffer_size(16 * 1024).unwrap();
        let stream = MaybeTlsStream::Plain(socket.connect(self.addr).await.unwrap());
        match client_async(request, stream).await {
            Ok((socket, _)) => Ok(Client {
                socket,
                last_seq: 0,
            }),
            Err(Error::Http(response)) => Err(response.status()),
            Err(error) => panic!("{error}"),
        }
    }

    /// Connects as a collector that has found the device with the given number.
    pub async fn connect_device(&self, token: &Token, device: u8) -> Client {
        let mut client = self.connect(token).await;
        client.introduce(&hello(Some(device))).await;
        client
    }

    pub async fn wait_until_offline(&self, site: SiteId) {
        let waiting = async {
            while self.hub.is_online(site) {
                sleep(Duration::from_millis(5)).await;
            }
        };
        timeout(PATIENCE, waiting).await.expect("it is offline");
    }
}

/// What the server answers to a plain HTTP request.
#[derive(Debug)]
pub struct Answer {
    pub status: u16,
    pub headers: HeaderMap,
    /// `Null` if there is no body.
    pub body: serde_json::Value,
}

impl TestServer {
    /// Sends a request on a connection of its own. The answer has to be JSON.
    pub async fn request(&self, request: Request<String>) -> Answer {
        Answer::of(self.request_bytes(request).await)
    }

    /// Like [`request`](Self::request), for an answer of any kind.
    pub async fn request_bytes(&self, request: Request<String>) -> (Parts, Vec<u8>) {
        self.open().await.request_bytes(request).await
    }

    pub async fn open(&self) -> Connection {
        let stream = TcpStream::connect(self.addr).await.unwrap();
        let (sender, connection) = http1::handshake(TokioIo::new(stream)).await.unwrap();
        Connection {
            host: self.addr.to_string().parse().unwrap(),
            sender,
            task: tokio::spawn(async move {
                let _ = connection.await;
            }),
        }
    }
}

impl Answer {
    pub fn of((head, body): (Parts, Vec<u8>)) -> Self {
        Self {
            status: head.status.as_u16(),
            headers: head.headers,
            body: if body.is_empty() {
                serde_json::Value::Null
            } else {
                serde_json::from_slice(&body).expect("the body is JSON")
            },
        }
    }
}

/// A connection for one request after the other. It is closed when this is dropped.
pub struct Connection {
    host: HeaderValue,
    sender: http1::SendRequest<String>,
    task: JoinHandle<()>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Connection {
    /// Whether another request can be sent. The server may have closed it after the last one.
    pub async fn is_open(&mut self) -> bool {
        self.sender.ready().await.is_ok()
    }

    pub async fn request_bytes(&mut self, mut request: Request<String>) -> (Parts, Vec<u8>) {
        let host = self.host.clone();
        request.headers_mut().entry("host").or_insert(host);
        let exchange = async {
            let response = self.sender.send_request(request).await.unwrap();
            let (head, body) = response.into_parts();
            let body = body.collect().await.unwrap().to_bytes();
            (head, body.to_vec())
        };
        timeout(PATIENCE, exchange).await.expect("an answer")
    }
}

pub struct TestSite {
    pub site: SiteId,
    pub collector: CollectorId,
    pub token: Token,
}

/// A site without members. Its owner does not matter for what happens to samples.
pub async fn create_site(pool: &PgPool, timezone: &str) -> SiteId {
    let id =
        sqlx::query_scalar("INSERT INTO sites (name, timezone) VALUES ('test', $1) RETURNING id")
            .bind(timezone)
            .fetch_one(pool)
            .await
            .unwrap();
    SiteId(id)
}

/// Plays the part of the collector.
pub struct Client {
    pub socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    last_seq: u64,
}

impl Client {
    pub async fn send(&mut self, message: &CollectorMessage) {
        self.send_text(message.to_json().unwrap()).await;
    }

    /// Sends `hello`, and says that the device named there has been found.
    pub async fn introduce(&mut self, hello: &CollectorMessage) {
        self.send(hello).await;
        let CollectorMessage::Hello(hello) = hello else {
            panic!("not hello: {hello:?}");
        };
        let mut found = status(DeviceState::Found);
        if let CollectorMessage::Status(status) = &mut found {
            status.device_id.clone_from(&hello.device_id);
            status.product_code.clone_from(&hello.product_code);
            status.serial_number.clone_from(&hello.serial_number);
        }
        self.send(&found).await;
    }

    pub async fn send_text(&mut self, text: impl Into<String>) {
        self.socket.send(Message::text(text.into())).await.unwrap();
    }

    /// Sends a stored report with the next number, and returns the number.
    pub async fn report(&mut self, samples: Vec<Sample>) -> u64 {
        self.last_seq += 1;
        self.send(&stored_report(self.last_seq, samples)).await;
        self.last_seq
    }

    /// Sends a stored report and waits until it is acked.
    pub async fn store(&mut self, samples: Vec<Sample>) {
        let seq = self.report(samples).await;
        assert_eq!(self.receive().await, ServerMessage::Ack(Ack { seq }));
    }

    pub async fn receive(&mut self) -> ServerMessage {
        self.receive_within(PATIENCE).await.expect("a message")
    }

    /// The next message other than those for live mode, and those that only confirm the device which the
    /// collector remembers. `None` if there is none in the given time.
    pub async fn receive_within(&mut self, time: Duration) -> Option<ServerMessage> {
        let message = async {
            loop {
                match self.receive_any().await {
                    ServerMessage::Live(_) => {}
                    ServerMessage::SwitchDevice(switch)
                        if switch.to.as_ref() == Some(&switch.from) => {}
                    message => return message,
                }
            }
        };
        timeout(time, message).await.ok()
    }

    /// The next message about the device to use, which has to be the next one but for live mode.
    pub async fn receive_switch(&mut self) -> SwitchDevice {
        let message = async {
            loop {
                match self.receive_any().await {
                    ServerMessage::Live(_) => {}
                    ServerMessage::SwitchDevice(switch) => return switch,
                    other => panic!("expected a message about the device, got {other:?}"),
                }
            }
        };
        timeout(PATIENCE, message).await.expect("a message")
    }

    /// The next command for live mode, which has to be the next message, or `None` if there is no
    /// message in the given time.
    pub async fn receive_live(&mut self, time: Duration) -> Option<Live> {
        match timeout(time, self.receive_any()).await.ok()? {
            ServerMessage::Live(live) => Some(live),
            other => panic!("expected a command for live mode, got {other:?}"),
        }
    }

    async fn receive_any(&mut self) -> ServerMessage {
        loop {
            match self.socket.next().await.expect("the connection is open") {
                Ok(Message::Text(text)) => return ServerMessage::from_json(&text).unwrap(),
                Ok(Message::Ping(_)) => {}
                other => panic!("expected a message, got {other:?}"),
            }
        }
    }

    pub async fn receive_reject(&mut self) -> Reject {
        match self.receive().await {
            ServerMessage::Reject(reject) => reject,
            other => panic!("expected a reject, got {other:?}"),
        }
    }

    /// Like [`closed`](Self::closed), but no message other than those for live mode may come before
    /// the end.
    pub async fn receive_end(&mut self) -> (u16, String) {
        let is_live =
            |text: &str| matches!(ServerMessage::from_json(text), Ok(ServerMessage::Live(_)));
        let close = async {
            loop {
                match self.socket.next().await {
                    Some(Ok(Message::Close(Some(frame)))) => {
                        return (frame.code.into(), frame.reason.to_string());
                    }
                    Some(Ok(Message::Text(text))) if is_live(&text) => {}
                    Some(Ok(Message::Ping(_))) => {}
                    other => panic!("expected a close frame, got {other:?}"),
                }
            }
        };
        timeout(PATIENCE, close).await.expect("the server closes")
    }

    /// Waits until the server closes the connection. Returns the close code and the reason.
    pub async fn closed(&mut self) -> (u16, String) {
        let close = async {
            loop {
                match self.socket.next().await {
                    Some(Ok(Message::Close(Some(frame)))) => {
                        return (frame.code.into(), frame.reason.to_string());
                    }
                    Some(Ok(Message::Ping(_) | Message::Text(_))) => {}
                    other => panic!("expected a close frame, got {other:?}"),
                }
            }
        };
        timeout(PATIENCE, close).await.expect("the server closes")
    }

    /// Waits for a reject of the whole connection and its end.
    pub async fn refused(&mut self) -> Reject {
        let reject = self.receive_reject().await;
        assert_eq!(reject.seq, None);
        self.closed().await;
        reject
    }
}

pub fn device_id(device: u8) -> HexBytes {
    HexBytes::new([&[0xFE, 0, 0, 0x6C][..], &[device; 13]].concat()).unwrap()
}

pub fn hello(device: Option<u8>) -> CollectorMessage {
    hello_at(Timestamp::now(), device)
}

pub fn hello_at(time: Timestamp, device: Option<u8>) -> CollectorMessage {
    CollectorMessage::Hello(Hello {
        protocol: PROTOCOL_VERSION,
        version: "0.0.0-test".to_owned(),
        time,
        device_id: device.map(device_id),
        product_code: device.map(|_| "TEST".to_owned()),
        serial_number: None,
        can_switch_device: false,
    })
}

pub fn stored_report(seq: u64, samples: Vec<Sample>) -> CollectorMessage {
    CollectorMessage::Report(Report {
        delivery: Delivery::Stored { seq },
        samples,
    })
}

pub fn live_report(samples: Vec<Sample>) -> CollectorMessage {
    CollectorMessage::Report(Report {
        delivery: Delivery::Live,
        samples,
    })
}

pub fn status(state: DeviceState) -> CollectorMessage {
    device_status(state, None)
}

pub fn device_status(state: DeviceState, device: Option<u8>) -> CollectorMessage {
    CollectorMessage::Status(Status {
        ts: Timestamp::now(),
        state,
        device_id: device.map(device_id),
        product_code: None,
        serial_number: None,
        ip: None,
        detail: None,
    })
}

/// Discharging with 1000 W and 4 kWh left.
pub fn discharging(ts: Timestamp) -> Sample {
    let mut sample = Values {
        battery_power: -1000,
        ..Values::default()
    }
    .at(ts);
    let battery = sample.raw.get_mut(&BATTERY.instance(1)).unwrap();
    for epc in [BATTERY_CHARGEABLE, BATTERY_DISCHARGEABLE] {
        battery.insert(epc, HexBytes::new(4000_u32.to_be_bytes()).unwrap());
    }
    sample
}

/// The values that tests care about. One that is `None` is left out of the sample.
#[derive(Debug, Clone, Copy)]
pub struct Values {
    pub soc: Option<u8>,
    pub battery_power: i32,
    pub pv_power: u16,
    pub grid_power: i32,
    pub house_power: i32,
    pub pv: Option<u32>,
    pub bought: u32,
    pub sold: u32,
    pub charged: u32,
    pub discharged: u32,
    pub pcs_in: Option<u32>,
    pub pcs_out: Option<u32>,
    pub restraint: Option<u8>,
    pub discharge_capacity: Option<u32>,
    /// Whether the battery reports a fault. The other parts say that they have none.
    pub fault: Option<bool>,
    pub fault_code: Option<u16>,
    pub dischargeable: Option<u32>,
    pub mode: Option<u8>,
    pub health: Option<u8>,
    /// The code of the PCS: 1 without the grid.
    pub grid_connection: Option<u8>,
}

impl Default for Values {
    fn default() -> Self {
        Self {
            soc: Some(50),
            battery_power: -200,
            pv_power: 1000,
            grid_power: 300,
            house_power: 900,
            pv: Some(0),
            bought: 0,
            sold: 0,
            charged: 0,
            discharged: 0,
            pcs_in: Some(0),
            pcs_out: Some(0),
            restraint: None,
            discharge_capacity: None,
            fault: None,
            fault_code: None,
            dischargeable: None,
            mode: None,
            health: None,
            grid_connection: None,
        }
    }
}

impl Values {
    /// All counters at the same value.
    pub fn counters(wh: u32) -> Self {
        Self {
            pv: Some(wh),
            bought: wh,
            sold: wh,
            charged: wh,
            discharged: wh,
            pcs_in: Some(wh),
            pcs_out: Some(wh),
            ..Self::default()
        }
    }

    pub fn at(self, ts: Timestamp) -> Sample {
        Sample {
            ts,
            raw: self.raw(),
        }
    }

    fn raw(self) -> RawValues {
        let bytes = |bytes: &[u8]| HexBytes::new(bytes).unwrap();
        let flow = [self.grid_power, self.house_power, 0, 0].map(i32::to_be_bytes);
        let grid = [self.bought, self.sold, 0, 0, 0, 0, 0, 0].map(u32::to_be_bytes);
        let mut solar = vec![(SOLAR_POWER, bytes(&self.pv_power.to_be_bytes()))];
        solar.extend(
            self.pv
                .map(|wh| (SOLAR_GENERATED, bytes(&wh.to_be_bytes()))),
        );
        solar.extend(self.restraint.map(|code| (SOLAR_RESTRAINT, bytes(&[code]))));
        let mut battery = vec![
            (BATTERY_POWER, bytes(&self.battery_power.to_be_bytes())),
            (BATTERY_CHARGED_AC, bytes(&self.charged.to_be_bytes())),
            (BATTERY_DISCHARGED_AC, bytes(&self.discharged.to_be_bytes())),
        ];
        battery.extend(self.soc.map(|percent| (BATTERY_SOC, bytes(&[percent]))));
        battery.extend(
            self.discharge_capacity
                .map(|wh| (BATTERY_DISCHARGE_CAPACITY, bytes(&wh.to_be_bytes()))),
        );
        battery.extend(
            self.dischargeable
                .map(|wh| (BATTERY_DISCHARGEABLE, bytes(&wh.to_be_bytes()))),
        );
        battery.extend(self.mode.map(|code| (BATTERY_MODE, bytes(&[code]))));
        battery.extend(
            self.health
                .map(|percent| (BATTERY_HEALTH, bytes(&[percent]))),
        );
        battery.extend(
            self.fault_code
                .map(|code| (FAULT_CODE, bytes(&code.to_be_bytes()))),
        );
        let mut pcs = vec![
            (PCS_POWER_FLOW, bytes(flow.as_flattened())),
            (PCS_GRID_ENERGY, bytes(grid.as_flattened())),
        ];
        for (epc, wh) in [(PCS_ENERGY_IN, self.pcs_in), (PCS_ENERGY_OUT, self.pcs_out)] {
            pcs.extend(wh.map(|wh| (epc, bytes(&wh.to_be_bytes()))));
        }
        pcs.extend(
            self.grid_connection
                .map(|code| (PCS_GRID_CONNECTION, bytes(&[code]))),
        );
        if let Some(fault) = self.fault {
            battery.push((FAULT_STATUS, bytes(&[if fault { 0x41 } else { 0x42 }])));
            solar.push((FAULT_STATUS, bytes(&[0x42])));
            pcs.push((FAULT_STATUS, bytes(&[0x42])));
        }
        RawValues::from([
            (BATTERY.instance(1), battery.into_iter().collect()),
            (SOLAR.instance(1), solar.into_iter().collect()),
            (PCS.instance(1), pcs.into_iter().collect()),
        ])
    }
}

pub fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

pub fn minutes(minutes: i64) -> SignedDuration {
    SignedDuration::from_mins(minutes)
}

/// The full minute before the present one or at it, moved by some minutes.
pub fn recent_minute(offset: i64) -> Timestamp {
    let now = Timestamp::now().as_second();
    Timestamp::from_second(now - now % 60).unwrap() + minutes(offset)
}

pub async fn count(pool: &PgPool, table: &'static str, site: SiteId) -> i64 {
    sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT count(*) FROM {table} WHERE site_id = $1"
    )))
    .bind(site.0)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// A site for tests that store samples without a connection.
pub struct Storage {
    pub pool: PgPool,
    pub site: SiteId,
    pub collector: CollectorId,
}

impl Storage {
    /// The site of a user, to store readings of any time.
    pub fn of(server: &TestServer, home: &TestSite) -> Self {
        Self {
            pool: server.pool.clone(),
            site: home.site,
            collector: home.collector,
        }
    }

    pub async fn new(pool: PgPool, timezone: &str) -> Self {
        let site = create_site(&pool, timezone).await;
        let (collector, _) = create_collector(&pool, site, "test").await.unwrap();
        Self {
            pool,
            site,
            collector,
        }
    }

    /// Stores samples as if it were a minute after the last one.
    pub async fn store(&self, samples: &[Sample]) -> Stored {
        let now = samples.iter().map(|sample| sample.ts).max().unwrap() + minutes(1);
        let (site, collector) = (self.site, self.collector);
        let stored = ingest::store(
            &self.pool,
            now,
            site,
            collector,
            SignedDuration::ZERO,
            samples,
        )
        .await
        .unwrap();
        assert_eq!(stored.refused, None);
        stored
    }

    /// Adds the average, minimum and maximum of the battery, the solar panels, the grid and the house
    /// to the stored reading of a minute, as from 60 readings. Without one, nothing is known of that
    /// power.
    pub async fn add_powers(&self, minute: Timestamp, powers: [Option<[i32; 3]>; 4]) {
        let powers = powers.map(|power| power.map(|[avg, min, max]| PowerRange { avg, min, max }));
        let [battery, pv, grid, house] = powers;
        let power = MinutePower {
            readings: 60,
            battery,
            pv,
            grid,
            house,
        };
        let finished = [(self.site, minute, power)];
        let stored = nichikon_server::minutes::store(&self.pool, &finished).await;
        assert_eq!(stored.unwrap(), finished);
    }

    /// Stores one sample with all counters at the same value.
    pub async fn store_counters(&self, ts: Timestamp, wh: u32) {
        self.store(&[Values::counters(wh).at(ts)]).await;
    }

    /// Binds a device as when a collector reports it at the given time. Returns whether it belongs
    /// to the site.
    pub async fn bind(&self, now: Timestamp, device: u8) -> bool {
        device::bind(&self.pool, now, self.site, &device_id(device), None, None)
            .await
            .unwrap()
    }

    /// Replaces the device of the site by another one, or by the same one.
    pub async fn rebind(&self, now: Timestamp, device: u8) {
        // By way of nothing, so that this works for the same one as well.
        release_device(&self.pool, now, self.site).await.unwrap();
        let id = device_id(device);
        let replaced = device::replace(&self.pool, now, self.site, &id);
        assert!(replaced.await.unwrap());
    }

    pub async fn roll_up(&self) -> usize {
        nichikon_server::rollup::run_pending(&self.pool)
            .await
            .unwrap()
    }

    pub async fn quarter(&self, start: Timestamp) -> Option<Bucket> {
        self.bucket("rollup_15m", start).await
    }

    pub async fn hour(&self, start: Timestamp) -> Option<Bucket> {
        self.bucket("rollup_1h", start).await
    }

    async fn bucket(&self, table: &'static str, start: Timestamp) -> Option<Bucket> {
        sqlx::query_as(AssertSqlSafe(format!(
            "SELECT samples, pv_wh, resets, implausible, gap_from FROM {table}
             WHERE site_id = $1 AND bucket_start = $2"
        )))
        .bind(self.site.0)
        .bind(start.to_sqlx())
        .fetch_optional(&self.pool)
        .await
        .unwrap()
        .map(Bucket::from_row)
    }

    /// Household energy of all buckets in order of time, for each of the three tiers.
    pub async fn house(&self) -> [Vec<Option<i64>>; 3] {
        let tiers = self.rows("house_wh").await;
        tiers.map(|rows| rows.into_iter().map(|(house,)| house).collect())
    }

    /// Readings with a restraint and capacity of all buckets in order of time, for each of the three
    /// tiers.
    pub async fn restraint_and_capacity(&self) -> [Vec<(i32, Option<i32>)>; 3] {
        self.rows("restrained, discharge_capacity_wh").await
    }

    /// Readings with a fault and with an empty battery, and the last fault code, of all buckets in
    /// order of time, for each of the three tiers.
    pub async fn faults_and_empty(&self) -> [Vec<(i32, i32, Option<i32>)>; 3] {
        self.rows("faulty, empty, fault_code_last").await
    }

    /// Readings without the grid and the last state of health of all buckets in order of time, for each of
    /// the three tiers.
    pub async fn islanded_and_health(&self) -> [Vec<(i32, Option<i16>)>; 3] {
        self.rows("islanded, health_last").await
    }

    /// The last mode and the highest power generated and used in an hour.
    pub async fn hour_mode_and_peaks(
        &self,
        start: Timestamp,
    ) -> (Option<i16>, Option<i32>, Option<i32>) {
        sqlx::query_as(
            "SELECT mode_last, pv_power_max, house_power_max FROM rollup_1h
             WHERE site_id = $1 AND bucket_start = $2",
        )
        .bind(self.site.0)
        .bind(start.to_sqlx())
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    /// The last charge of an hour, in percent and as energy.
    pub async fn hour_charge_last(&self, start: Timestamp) -> (Option<i16>, Option<i32>) {
        sqlx::query_as(
            "SELECT soc_last, dischargeable_last FROM rollup_1h
             WHERE site_id = $1 AND bucket_start = $2",
        )
        .bind(self.site.0)
        .bind(start.to_sqlx())
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    /// The number of quarters, hours and days in which another device begins.
    pub async fn replacements(&self) -> [usize; 3] {
        let rows = self.rows::<(bool,)>("device_replaced").await;
        rows.map(|tier| tier.iter().filter(|(replaced,)| *replaced).count())
    }

    /// Some columns of all buckets in order of time, for each of the three tiers.
    async fn rows<T>(&self, columns: &'static str) -> [Vec<T>; 3]
    where
        T: for<'r> FromRow<'r, PgRow> + Send + Unpin,
    {
        let mut tiers = [const { Vec::new() }; 3];
        let tables = [
            ("rollup_15m", "bucket_start"),
            ("rollup_1h", "bucket_start"),
            ("rollup_1d", "day"),
        ];
        for (tier, (table, key)) in tiers.iter_mut().zip(tables) {
            *tier = sqlx::query_as(AssertSqlSafe(format!(
                "SELECT {columns} FROM {table} WHERE site_id = $1 ORDER BY {key}"
            )))
            .bind(self.site.0)
            .fetch_all(&self.pool)
            .await
            .unwrap();
        }
        tiers
    }

    pub async fn day(&self, day: &str) -> Option<Bucket> {
        sqlx::query_as(
            "SELECT samples, pv_wh, resets, implausible, gap_from FROM rollup_1d
             WHERE site_id = $1 AND day = $2::text::date",
        )
        .bind(self.site.0)
        .bind(day)
        .fetch_optional(&self.pool)
        .await
        .unwrap()
        .map(Bucket::from_row)
    }
}

type BucketRow = (i32, Option<i64>, i32, i32, Option<jiff_sqlx::Timestamp>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bucket {
    pub samples: i32,
    pub pv: Option<i64>,
    pub resets: i32,
    pub implausible: i32,
    pub gap_from: Option<Timestamp>,
}

impl Bucket {
    /// A bucket in which nothing unusual happened.
    pub fn plain(samples: i32, pv: i64) -> Option<Self> {
        Some(Self {
            samples,
            pv: Some(pv),
            resets: 0,
            implausible: 0,
            gap_from: None,
        })
    }

    fn from_row((samples, pv, resets, implausible, gap_from): BucketRow) -> Self {
        Self {
            samples,
            pv,
            resets,
            implausible,
            gap_from: gap_from.map(jiff_sqlx::Timestamp::to_jiff),
        }
    }
}

/// Everything that is logged on this thread, on which a whole test runs, until this is dropped.
pub struct Log {
    text: Arc<Mutex<Vec<u8>>>,
    _guard: tracing::subscriber::DefaultGuard,
}

impl Log {
    /// Captures all levels, except of the WebSocket library, as the program does.
    pub fn capture() -> Self {
        // While there is only one subscriber, other threads can switch messages off for it.
        let _ = tracing::subscriber::set_global_default(tracing_subscriber::registry());
        let text = Arc::default();
        let writer = LogWriter(Arc::clone(&text));
        let subscriber = tracing_subscriber::fmt()
            .with_env_filter("trace,tungstenite=info")
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        Self {
            text,
            _guard: tracing::subscriber::set_default(subscriber),
        }
    }

    pub fn text(&self) -> String {
        String::from_utf8(self.text.lock().unwrap().clone()).unwrap()
    }
}

#[derive(Clone)]
struct LogWriter(Arc<Mutex<Vec<u8>>>);

impl io::Write for LogWriter {
    fn write(&mut self, text: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(text)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
