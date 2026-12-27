//! A collector between the simulated device and a fake server.
//!
//! The collector and the server share a runtime whose time is paused: it jumps to the next timer
//! whenever nothing is left to do, so hours pass in moments and always in the same way. Real
//! sockets do not go with that, because the runtime does not know that an answer is on the way.
//! Therefore
//!
//! * the WebSocket runs over a stream in memory, and
//! * the simulator and the ECHONET Lite client run in a second runtime with real time. The first
//!   one waits for them in a blocking task, during which its time stands still.

use std::collections::{BTreeMap, HashSet};
use std::io;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::Path;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use jiff::{SignedDuration, Timestamp};
use nichikon_collector::clock::{Clock, ClockStamp, build_time};
use nichikon_collector::config::Token;
use nichikon_collector::device::{Device, EchonetDevice, Reach};
use nichikon_collector::link::{Network, Server};
use nichikon_collector::spool;
use nichikon_echonet::{Client, ClientConfig, Eoj, Epc, GetReply, Node, Outcome, UniqueId};
use nichikon_protocol::{
    Ack, CollectorMessage, Delivery, Hello, Live, MAX_CLOCK_SKEW, MAX_SAMPLES_PER_REPORT,
    ObjectCode, REPLACED_REASON, Reject, RejectCode, Sample, ServerMessage, Status,
};
use nichikon_simulator::{Simulator, SimulatorConfig, made_up_id};
use tempfile::TempDir;
use tokio::io::DuplexStream;
use tokio::runtime::Runtime;
use tokio::sync::{mpsc, oneshot};
use tokio::task::{JoinHandle, LocalSet, spawn_blocking, spawn_local};
use tokio::time::{Instant, sleep};
use tokio_tungstenite::accept_hdr_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

pub const TOKEN: &str = "token-of-the-test";

static REAL_TIME: LazyLock<Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
});

/// Runs something with real sockets while the time of the caller stands still.
async fn in_real_time<T: Send + 'static>(future: impl Future<Output = T> + Send + 'static) -> T {
    spawn_blocking(|| REAL_TIME.block_on(future)).await.unwrap()
}

pub async fn simulator(id: &[u8; 13]) -> Arc<Simulator> {
    let unique_id = made_up_id(id);
    let config = SimulatorConfig {
        unique_id,
        ..SimulatorConfig::default()
    };
    Arc::new(in_real_time(Simulator::start(config)).await.unwrap())
}

/// The real client, limited to the given simulators.
pub struct Home {
    inner: Arc<EchonetDevice>,
    pub searches: AtomicUsize,
    /// Extra time for each request, in milliseconds of the paused clock.
    pub delay_ms: AtomicI64,
    /// Number of the next requests without a second attempt that get lost.
    pub lose_once: AtomicUsize,
    /// Objects that do not answer these requests at all.
    pub silent_once: Mutex<Vec<Eoj>>,
}

impl Home {
    pub async fn new(simulators: &[&Arc<Simulator>]) -> Self {
        let addrs = simulators
            .iter()
            .map(|simulator| simulator.addr())
            .collect();
        let client = in_real_time(Client::bind(ClientConfig {
            local: SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0),
            timeout: Duration::from_millis(60),
            ..ClientConfig::default()
        }));
        Self {
            inner: Arc::new(
                EchonetDevice::new(client.await.unwrap(), Reach::Only(addrs))
                    .with_search_wait(Duration::from_millis(100)),
            ),
            searches: AtomicUsize::new(0),
            delay_ms: AtomicI64::new(0),
            lose_once: AtomicUsize::new(0),
            silent_once: Mutex::default(),
        }
    }

    async fn delay(&self) {
        let millis = self.delay_ms.load(Ordering::Relaxed);
        if millis > 0 {
            sleep(Duration::from_millis(millis as u64)).await;
        }
    }
}

impl Device for Home {
    async fn identify(&self, addr: SocketAddrV4) -> Option<Node> {
        self.delay().await;
        let inner = Arc::clone(&self.inner);
        in_real_time(async move { inner.identify(addr).await }).await
    }

    async fn get(&self, addr: SocketAddrV4, eoj: Eoj, epcs: &[Epc]) -> Option<GetReply> {
        self.delay().await;
        let inner = Arc::clone(&self.inner);
        let epcs = epcs.to_vec();
        in_real_time(async move { inner.get(addr, eoj, &epcs).await }).await
    }

    async fn get_once(&self, addr: SocketAddrV4, eoj: Eoj, epcs: &[Epc]) -> Option<GetReply> {
        self.delay().await;
        let left = self.lose_once.load(Ordering::Relaxed);
        self.lose_once
            .store(left.saturating_sub(1), Ordering::Relaxed);
        if left > 0 || self.silent_once.lock().unwrap().contains(&eoj) {
            // As long as the real client waits.
            sleep(ClientConfig::default().timeout).await;
            return None;
        }
        let inner = Arc::clone(&self.inner);
        let epcs = epcs.to_vec();
        in_real_time(async move { inner.get_once(addr, eoj, &epcs).await }).await
    }

    async fn search(&self, id: Option<UniqueId>, last: Option<SocketAddrV4>) -> Outcome {
        self.searches.fetch_add(1, Ordering::Relaxed);
        let inner = Arc::clone(&self.inner);
        in_real_time(async move { inner.search(id, last).await }).await
    }
}

/// A clock that follows the paused time and can be wrong.
#[derive(Clone)]
pub struct TestClock {
    start: Instant,
    /// The true time at the start.
    base: Timestamp,
    error_ms: Arc<AtomicI64>,
    boot: String,
}

impl TestClock {
    /// Starts five seconds after a full minute, a day after this program was built.
    pub fn new() -> Self {
        let day = build_time().as_second() / 86_400 + 2;
        Self {
            start: Instant::now(),
            base: Timestamp::from_second(day * 86_400 + 5).unwrap(),
            error_ms: Arc::default(),
            boot: "boot-1".into(),
        }
    }

    /// The same clock after the computer was restarted.
    pub fn rebooted(&self) -> Self {
        Self {
            boot: format!("{}+", self.boot),
            ..self.clone()
        }
    }

    /// Makes the collector's clock wrong by this many seconds.
    pub fn set_error(&self, seconds: i64) {
        self.error_ms.store(seconds * 1000, Ordering::Relaxed);
    }

    pub fn truth(&self) -> Timestamp {
        self.base + self.start.elapsed()
    }

    /// The full minute that lies this many minutes after the one before the start.
    pub fn minute(&self, number: i64) -> Timestamp {
        self.base + SignedDuration::from_secs(number * 60 - 5)
    }

    /// Waits until this many seconds after the full minute of the given number.
    pub async fn wait_until(&self, minute: i64, seconds: i64) {
        let target = self.minute(minute) + SignedDuration::from_secs(seconds);
        let wait = target.duration_since(self.truth());
        sleep(Duration::try_from(wait).expect("that time is over")).await;
    }
}

impl Clock for TestClock {
    fn now(&self) -> Timestamp {
        let error = self.error_ms.load(Ordering::Relaxed);
        self.truth() + SignedDuration::from_millis(error)
    }

    fn stamp(&self) -> ClockStamp {
        let steady = self.start.elapsed().as_millis() as i64;
        ClockStamp {
            boot: self.boot.clone(),
            offset_ms: self.now().as_millisecond() - steady,
        }
    }
}

/// What the server does and what it has seen.
#[derive(Default)]
pub struct ServerState {
    pub down: bool,
    /// HTTP status to refuse connections with.
    pub refuse: Option<u16>,
    /// Neither store nor ack a report, nor any later one on the same connection.
    pub ignore_reports: bool,
    /// Time to store a report.
    pub delay: Duration,
    /// Store reports but lose the acks.
    pub lose_acks: bool,
    /// Numbers of reports to refuse, on any connection.
    pub reject: HashSet<u64>,
    /// Give a difference of the clocks as the reason for that.
    pub reject_for_clock: bool,
    /// Refuse the collector's clock even if it is right.
    pub reject_clock: bool,
    /// Close a connection when the next one is opened, as the real server does.
    pub replace: bool,
    /// Do not even answer pings.
    pub frozen: bool,

    /// Attempts to connect, with their times.
    pub dialed: Vec<Instant>,
    pub hellos: Vec<Hello>,
    pub statuses: Vec<Status>,
    /// Stored reports in the order received, as connection, number and samples.
    pub reports: Vec<(usize, u64, Vec<Sample>)>,
    /// What a database would hold.
    pub stored: BTreeMap<Timestamp, Sample>,
    pub live: Vec<(Instant, Sample)>,
    pub rejects_sent: usize,
    to_collector: Option<mpsc::UnboundedSender<ServerMessage>>,
    replaced: Option<oneshot::Sender<()>>,
    connection: Option<JoinHandle<()>>,
}

#[derive(Clone)]
pub struct FakeServer {
    state: Arc<Mutex<ServerState>>,
    clock: TestClock,
}

impl FakeServer {
    pub fn new(clock: &TestClock) -> Self {
        Self {
            state: Arc::default(),
            clock: clock.clone(),
        }
    }

    pub fn state(&self) -> MutexGuard<'_, ServerState> {
        self.state.lock().unwrap()
    }

    /// Cuts the connection and refuses new ones.
    pub fn stop(&self) {
        self.state().down = true;
        self.cut();
    }

    pub fn start(&self) {
        self.state().down = false;
    }

    /// Cuts the connection without a word.
    pub fn cut(&self) {
        let connection = self.state().connection.take();
        connection.expect("not connected").abort();
    }

    pub fn send(&self, message: ServerMessage) {
        let sender = self.state().to_collector.clone();
        sender.expect("not connected").send(message).unwrap();
    }

    pub fn send_live(&self, interval_secs: u32, ttl_secs: u32) {
        self.send(ServerMessage::Live(Live {
            interval_secs,
            ttl_secs,
        }));
    }

    /// Times of the stored samples in the order received, with repetitions.
    pub fn received(&self) -> Vec<Timestamp> {
        let state = self.state();
        let samples = state.reports.iter().flat_map(|(_, _, samples)| samples);
        samples.map(|sample| sample.ts).collect()
    }

    /// Times of the samples that a database would hold.
    pub fn stored(&self) -> Vec<Timestamp> {
        self.state().stored.keys().copied().collect()
    }

    /// Seconds between the live samples.
    pub fn live_gaps(&self) -> Vec<f64> {
        let state = self.state();
        let gap = |pair: &[(Instant, Sample)]| (pair[1].0 - pair[0].0).as_secs_f64();
        state.live.windows(2).map(gap).collect()
    }

    async fn serve(
        self,
        stream: DuplexStream,
        mut outgoing: mpsc::UnboundedReceiver<ServerMessage>,
        mut replaced: oneshot::Receiver<()>,
    ) {
        let refuse = self.state().refuse;
        let check = |request: &Request, response: Response| -> Result<Response, ErrorResponse> {
            assert_eq!(request.uri().path(), "/collector/v1");
            assert_eq!(
                request.headers()["authorization"],
                format!("Bearer {TOKEN}").as_str()
            );
            match refuse {
                None => Ok(response),
                Some(status) => {
                    let mut response = ErrorResponse::new(None);
                    *response.status_mut() = status.try_into().unwrap();
                    Err(response)
                }
            }
        };
        let Ok(mut socket) = accept_hdr_async(stream, check).await else {
            return;
        };
        let connection = self.state().hellos.len();
        let mut last_seq = 0;
        loop {
            while self.state().frozen {
                sleep(Duration::from_secs(1)).await;
            }
            let answer = tokio::select! {
                biased;
                Ok(()) = &mut replaced => {
                    let frame = CloseFrame {
                        code: CloseCode::Policy,
                        reason: REPLACED_REASON.into(),
                    };
                    let _ = socket.close(Some(frame)).await;
                    while let Some(Ok(_)) = socket.next().await {}
                    return;
                }
                message = outgoing.recv() => match message {
                    Some(message) => Some(message),
                    None => return,
                },
                message = socket.next() => match message {
                    Some(Ok(Message::Text(text))) => {
                        let message = CollectorMessage::from_json(&text).unwrap();
                        if matches!(message, CollectorMessage::Report(_)) {
                            let delay = self.state().delay;
                            sleep(delay).await;
                        }
                        self.receive(connection, &mut last_seq, message)
                    }
                    Some(Ok(_)) => None,
                    Some(Err(_)) | None => return,
                },
            };
            if let Some(answer) = answer {
                let text = answer.to_json().unwrap();
                if socket.send(Message::text(text)).await.is_err() {
                    return;
                }
                if matches!(&answer, ServerMessage::Reject(reject) if reject.seq.is_none()) {
                    let _ = socket.close(None).await;
                    return;
                }
            }
        }
    }

    fn receive(
        &self,
        connection: usize,
        last_seq: &mut u64,
        message: CollectorMessage,
    ) -> Option<ServerMessage> {
        let now = self.clock.truth();
        let mut state = self.state();
        let is_first = state.hellos.len() == connection;
        assert_eq!(is_first, matches!(message, CollectorMessage::Hello(_)));
        match message {
            CollectorMessage::Hello(hello) => {
                let skew = hello.time.duration_since(now).unsigned_abs();
                state.hellos.push(hello);
                (skew > MAX_CLOCK_SKEW || state.reject_clock).then(|| {
                    state.rejects_sent += 1;
                    ServerMessage::Reject(Reject {
                        code: RejectCode::ClockSkew,
                        seq: None,
                        server_time: Some(now),
                        detail: None,
                    })
                })
            }
            CollectorMessage::Status(status) => {
                state.statuses.push(status);
                None
            }
            CollectorMessage::Report(report) => {
                let Delivery::Stored { seq } = report.delivery else {
                    assert_eq!(report.samples.len(), 1);
                    let sample = report.samples.into_iter().next().unwrap();
                    state.live.push((Instant::now(), sample));
                    return None;
                };
                if *last_seq == u64::MAX {
                    return None;
                }
                *last_seq += 1;
                assert_eq!(seq, *last_seq);
                assert!((1..=MAX_SAMPLES_PER_REPORT).contains(&report.samples.len()));
                assert!(report.samples.is_sorted_by(|a, b| a.ts < b.ts));
                if state.reject.contains(&seq) {
                    state.rejects_sent += 1;
                    return Some(ServerMessage::Reject(Reject {
                        code: if state.reject_for_clock {
                            RejectCode::ClockSkew
                        } else {
                            RejectCode::InvalidMessage
                        },
                        seq: Some(seq),
                        server_time: None,
                        detail: None,
                    }));
                }
                if state.ignore_reports {
                    // An ack for a later report would cover this one.
                    *last_seq = u64::MAX;
                    return None;
                }
                for sample in &report.samples {
                    assert_eq!(sample.ts.as_second() % 60, 0);
                    assert_eq!(sample.ts.subsec_nanosecond(), 0);
                    assert!(sample.ts <= now + MAX_CLOCK_SKEW, "from the future");
                    state.stored.entry(sample.ts).or_insert(sample.clone());
                }
                state.reports.push((connection, seq, report.samples));
                (!state.lose_acks).then_some(ServerMessage::Ack(Ack { seq }))
            }
        }
    }
}

impl Network for FakeServer {
    type Stream = DuplexStream;

    async fn dial(&self) -> io::Result<DuplexStream> {
        let mut state = self.state();
        state.dialed.push(Instant::now());
        if state.down {
            return Err(io::ErrorKind::ConnectionRefused.into());
        }
        let (ours, theirs) = tokio::io::duplex(64 * 1024);
        let (sender, receiver) = mpsc::unbounded_channel();
        state.to_collector = Some(sender);
        let (replace, replaced) = oneshot::channel();
        if let Some(old) = state.replaced.replace(replace)
            && state.replace
        {
            let _ = old.send(());
        }
        state.connection = Some(tokio::spawn(self.clone().serve(theirs, receiver, replaced)));
        Ok(ours)
    }
}

/// A running collector.
pub struct Collector {
    stop: oneshot::Sender<()>,
    task: JoinHandle<()>,
}

impl Collector {
    pub fn start(dir: &Path, clock: &TestClock, home: &Arc<Home>, server: &FakeServer) -> Self {
        let url = "http://localhost".parse().unwrap();
        let (dir, clock, home) = (dir.to_owned(), clock.clone(), Arc::clone(home));
        let server = Server::new(server.clone(), &url, &Token::new(TOKEN).unwrap());
        let (stop, stopped) = oneshot::channel::<()>();
        let task = spawn_local(async move {
            let shutdown = async {
                let _ = stopped.await;
            };
            nichikon_collector::run(&dir, &clock, &*home, &server, shutdown)
                .await
                .unwrap();
        });
        Self { stop, task }
    }

    /// Stops in an orderly way, as after SIGTERM.
    pub async fn stop(self) {
        self.stop.send(()).unwrap();
        self.task.await.unwrap();
    }

    /// Stops as in a power cut.
    pub async fn kill(self) {
        self.task.abort();
        assert!(self.task.await.unwrap_err().is_cancelled());
    }
}

/// Everything that a usual test needs.
pub struct World {
    pub dir: TempDir,
    pub clock: TestClock,
    pub simulator: Arc<Simulator>,
    pub home: Arc<Home>,
    pub server: FakeServer,
}

impl World {
    pub async fn new() -> Self {
        let simulator = simulator(b"DEVICE-A-0001").await;
        let home = Arc::new(Home::new(&[&simulator]).await);
        Self::with(simulator, home)
    }

    pub fn with(simulator: Arc<Simulator>, home: Arc<Home>) -> Self {
        let clock = TestClock::new();
        Self {
            dir: tempfile::tempdir().unwrap(),
            server: FakeServer::new(&clock),
            clock,
            simulator,
            home,
        }
    }

    pub fn start(&self) -> Collector {
        Collector::start(self.dir.path(), &self.clock, &self.home, &self.server)
    }

    /// Full minutes by number.
    pub fn minutes(&self, numbers: impl IntoIterator<Item = i64>) -> Vec<Timestamp> {
        let minute = |number| self.clock.minute(number);
        numbers.into_iter().map(minute).collect()
    }

    /// Names and contents of the files with undelivered samples.
    pub fn spool_files(&self) -> Vec<(String, String)> {
        let Ok(entries) = std::fs::read_dir(spool::directory(self.dir.path())) else {
            return Vec::new();
        };
        let mut files: Vec<_> = entries
            .map(|entry| {
                let path = entry.unwrap().path();
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                (name, std::fs::read_to_string(path).unwrap())
            })
            .collect();
        files.sort();
        files
    }

    pub fn spooled(&self) -> usize {
        let files = self.spool_files();
        files.iter().map(|(_, text)| text.lines().count()).sum()
    }
}

/// Runs a test, which has to be in a runtime with paused time. Afterwards, the simulators must
/// not have received anything but Get requests.
pub async fn check<F: Future<Output = Vec<Arc<Simulator>>>>(test: F) {
    // The collector's futures stay on one thread, so they cannot be spawned the usual way.
    let simulators = LocalSet::new().run_until(test).await;
    assert!(!simulators.is_empty());
    for simulator in simulators {
        assert!(simulator.get_count() > 0);
        assert_eq!(simulator.rejected(), []);
    }
}

/// Values of one object in the stored sample with the given index.
pub fn values_of(world: &World, index: usize, eoj: Eoj) -> BTreeMap<u8, Vec<u8>> {
    let state = world.server.state();
    let samples: Vec<_> = state.reports.iter().flat_map(|(_, _, s)| s).collect();
    let values = samples[index].raw.get(&ObjectCode::from_bytes(eoj.bytes()));
    let values = values.into_iter().flatten();
    values
        .map(|(epc, value)| (epc.get(), value.as_bytes().to_vec()))
        .collect()
}
