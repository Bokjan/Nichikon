//! Delivers samples to the server.
//!
//! # Where a sample is until it is stored by the server
//!
//! * **Connected:** in memory, until the report that carries it is acked. No sample is written to
//!   disk, which spares the SD card.
//! * **Not connected:** in the [`Spool`] on disk. When a connection is lost, the samples that were
//!   not acked are written there at once.
//!
//! A crash or power cut therefore only loses samples that were sent and not yet acked. Normally
//! that is none, or one for a moment each minute. If the connection is dead without anybody
//! noticing, it is what [`SILENCE_LIMIT`] and [`ACK_LIMIT`] allow: up to three.
//!
//! # Order
//!
//! New samples are sent as they come. The backlog is sent oldest first in between, one report at
//! a time: the next one follows when the server has stored the last one. So neither a long
//! backlog nor a slow server delays current data by more than one report.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::pin::pin;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use jiff::{SignedDuration, Timestamp};
use nichikon_protocol::{
    CollectorMessage, Delivery, Hello, HexBytes, MAX_BACKFILL, MAX_CLOCK_SKEW, MAX_RECONNECT_PAUSE,
    MAX_SAMPLES_PER_REPORT, MessageError, PROTOCOL_VERSION, REPLACED_REASON, Reject, RejectCode,
    Report, Sample, SerialNumber, ServerMessage, Status, SwitchDevice, raw_size,
};
use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, MissedTickBehavior, interval_at, sleep, timeout, timeout_at};
use tokio_tungstenite::tungstenite::{self, Message};

use crate::clock::{Clock, ClockStamp, Evidence, Verdict, random};
use crate::link::{ConnectError, Network, Server, Socket};
use crate::schedule::LiveMode;
use crate::spool::{Spool, Stored};

/// What the log says about the connection. `service.rs` looks for these, to tell how it is.
pub(crate) const CONNECTED: &str = "connected to the server";
pub(crate) const UNREACHABLE: &str = "cannot connect to the server";
pub(crate) const LOST: &str = "lost the connection to the server";
pub(crate) const REFUSED: &str = "the server refused the credential";
pub(crate) const REPLACED: &str = "another collector with the same credential has connected";
pub(crate) const REJECTED: &str = "the server refused the connection";

const PING_INTERVAL: Duration = Duration::from_secs(20);
/// A connection on which nothing arrives for this long is dead: pings are not answered either.
const SILENCE_LIMIT: Duration = Duration::from_secs(60);
/// How long the server may take to store a report. After that, the samples are safer on disk.
const ACK_LIMIT: Duration = Duration::from_secs(120);
/// Limit for passing one message to the system. Short enough to save everything in the ten seconds
/// that Docker allows for stopping, even if the connection hangs.
const SEND_LIMIT: Duration = Duration::from_secs(7);
/// Samples this close to the age limit are not sent any more, because the whole report would be
/// refused if one of them became too old on the way.
const AGE_MARGIN: Duration = Duration::from_secs(5 * 60);
/// Samples held in memory at most while the disk cannot be written.
const MAX_HELD: usize = 24 * 60;
/// Size of these samples at most. With the known device, a day of them has a third of it, but a
/// sample may be sixteen times as large. In memory they need several times their size.
const MAX_HELD_BYTES: usize = 8 * 1024 * 1024;
/// A connection that lasts this long is not one of a series that ends each time for the same
/// reason. Longer than any pause, because a competing collector is silent during its own.
const STABLE: Duration = Duration::from_secs(2 * 60 * 60);
/// Longest sleep while waiting to reconnect, to notice a corrected clock soon.
const NAP: Duration = Duration::from_secs(10);

/// Identity of the device, for `hello`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    /// Unique ID.
    pub id: HexBytes,
    /// Product code, if the device told it.
    pub product_code: Option<String>,
    /// Serial number, if the device told one.
    pub serial_number: Option<SerialNumber>,
    /// Whether the file with the device to use names this one. If not, it is only used for want of
    /// a better one, because the file cannot be read or written.
    pub is_certain: bool,
}

/// What the reading side passes on.
#[derive(Debug)]
pub(crate) enum Event {
    /// A sample for a full minute.
    Sample(Stored),
    /// A sample to show at once.
    Live(Sample),
    /// The state of the device has changed.
    Status(Status),
    /// The device was found, or there is news about which one is to be used.
    Device(DeviceInfo),
}

/// What the server wants the reading side to do.
pub(crate) struct Commands {
    pub(crate) live: watch::Sender<Option<LiveMode>>,
    /// Only the last one matters.
    pub(crate) switch: watch::Sender<Option<SwitchDevice>>,
}

/// Why a connection ended.
#[derive(Debug)]
enum End {
    /// The program is stopping.
    Shutdown,
    Lost(String),
    /// Another connection with the same token has taken the place of this one.
    Replaced,
    Refused(Reject),
    /// The server has compared its clock with a setting of ours that is no longer in use.
    ClockChanged,
}

impl From<tungstenite::Error> for End {
    fn from(error: tungstenite::Error) -> Self {
        Self::Lost(error.to_string())
    }
}

/// A report that was sent and neither acked nor rejected.
struct InFlight {
    seq: u64,
    sent: Instant,
    source: Source,
    samples: Vec<Stored>,
}

/// Where samples come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Memory,
    /// They are still there.
    Spool,
}

/// A file of the spool that is being sent, in several reports if it is too large for one.
struct Sending {
    number: u64,
    rest: VecDeque<Stored>,
}

/// State of one connection.
struct Session<S> {
    socket: Socket<S>,
    /// The setting of the clock that `hello` told the server.
    clock: ClockStamp,
    /// Whether the server has handled a report, which it only does if it accepted `hello`.
    confirmed: bool,
    seq: u64,
    in_flight: VecDeque<InFlight>,
    file: Option<Sending>,
    /// Whether samples were held back that can be sent later.
    has_early: bool,
    /// Whether nothing in the spool can be sent at the moment.
    spool_done: bool,
}

pub(crate) struct Uplink<'a, C, N> {
    clock: &'a C,
    server: &'a Server<N>,
    events: mpsc::Receiver<Event>,
    commands: Commands,
    spool: Spool,
    /// Checks of the disk that failed in a row.
    disk_failures: u32,
    /// Samples that are neither sent nor on disk.
    held: VecDeque<Stored>,
    evidence: Evidence,
    device: Option<DeviceInfo>,
    status: Option<Status>,
}

impl<'a, C: Clock, N: Network> Uplink<'a, C, N> {
    pub(crate) fn new(
        clock: &'a C,
        server: &'a Server<N>,
        events: mpsc::Receiver<Event>,
        commands: Commands,
        spool: Spool,
        evidence: Evidence,
        device: Option<DeviceInfo>,
    ) -> Self {
        Self {
            clock,
            server,
            events,
            commands,
            spool,
            disk_failures: 0,
            held: VecDeque::new(),
            evidence,
            device,
            status: None,
        }
    }

    /// Keeps connecting until the reading side is gone. Then everything undelivered is on disk.
    pub(crate) async fn run(mut self) {
        let mut backoff = Backoff::default();
        loop {
            let (clock, server) = (self.clock, self.server);
            let stamp = clock.stamp();
            let Some(result) = self.meanwhile(server.connect()).await else {
                return;
            };
            let pause = match result {
                Err(error @ ConnectError::Unauthorized(_)) => {
                    let pause = backoff.next(Trouble::Unauthorized);
                    tracing::error!(
                        %error,
                        ?pause,
                        "{REFUSED}; it may be mistyped or revoked. Data is kept on disk"
                    );
                    pause
                }
                Err(error) => {
                    let pause = backoff.next(Trouble::Unreachable);
                    tracing::warn!(%error, ?pause, "{UNREACHABLE}");
                    pause
                }
                Ok(socket) => {
                    tracing::info!("{CONNECTED}");
                    let begin = Instant::now();
                    let (end, confirmed) = self.session(socket).await;
                    // A lost connection says nothing about the next one, but after the others the
                    // same is likely to happen again, even if it went well for a while.
                    let is_lost = matches!(end, End::Lost(_) | End::ClockChanged);
                    if confirmed && (is_lost || begin.elapsed() >= STABLE) {
                        backoff = Backoff::default();
                    }
                    match end {
                        End::Shutdown => return,
                        End::Lost(reason) => {
                            let pause = backoff.next(Trouble::Unreachable);
                            tracing::warn!(reason, ?pause, "{LOST}");
                            pause
                        }
                        End::Replaced => {
                            // Never our own next connection: this one would be gone by then.
                            let pause = backoff.next(Trouble::Replaced);
                            tracing::error!(
                                ?pause,
                                "{REPLACED} and taken the place of this one. Stop one of them, \
                                 or issue a credential for each. Data is kept on disk"
                            );
                            pause
                        }
                        End::Refused(reject) => {
                            let pause = backoff.next(Trouble::Refused);
                            self.explain(&reject, pause);
                            pause
                        }
                        End::ClockChanged => {
                            tracing::warn!("the clock was changed; connecting again to compare it");
                            Duration::from_secs(1)
                        }
                    }
                }
            };
            let waiting = async {
                let end = Instant::now() + pause;
                while Instant::now() < end {
                    sleep(NAP.min(end - Instant::now())).await;
                    // A wrong clock may have been the reason, also for a failed TLS handshake.
                    if !clock.stamp().agrees_with(&stamp) {
                        tracing::info!("the clock was changed; connecting again");
                        break;
                    }
                }
            };
            if self.meanwhile(waiting).await.is_none() {
                return;
            }
        }
    }

    fn explain(&self, reject: &Reject, pause: Duration) {
        let detail = reject.detail.as_deref();
        if reject.code == RejectCode::ClockSkew {
            let here = self.clock.now();
            let ahead_seconds = reject
                .server_time
                .map(|there| here.duration_since(there).as_secs());
            tracing::error!(
                %here,
                server = reject.server_time.map(tracing::field::display),
                ahead_seconds,
                detail,
                ?pause,
                "{REJECTED}, because the clocks differ; check the time synchronisation of this \
                 computer. Data is kept on disk"
            );
        } else {
            let code = &reject.code;
            tracing::error!(?code, detail, ?pause, "{REJECTED}");
        }
    }

    /// Waits for something while there is no connection, and stores samples that arrive in the
    /// meantime. `None` means that the program is stopping.
    async fn meanwhile<F: Future>(&mut self, future: F) -> Option<F::Output> {
        let mut future = pin!(future);
        loop {
            tokio::select! {
                output = &mut future => return Some(output),
                event = self.events.recv() => {
                    // Live samples have no value without a connection.
                    self.note(event?);
                    self.persist();
                }
            }
        }
    }

    /// Finds out whether the disk works again. Nothing else does while there is a connection.
    fn check_disk(&mut self, session: &mut Session<N::Stream>) {
        match self.spool.check() {
            Ok(()) => {
                tracing::info!("the data directory can be used again");
                self.disk_failures = 0;
                session.spool_done = false;
            }
            Err(error) => {
                // This is called every minute.
                if self.disk_failures.is_multiple_of(60) {
                    tracing::error!(%error, "still cannot write to the data directory");
                }
                self.disk_failures += 1;
            }
        }
    }

    /// Takes in an event and returns the live sample if it was one.
    fn note(&mut self, event: Event) -> Option<Sample> {
        match event {
            Event::Sample(mut stored) => {
                let found = self.spool.take_confirmed_time();
                if let Some(time) = found {
                    self.evidence.learn_of(time);
                }
                stored.too_early = self.evidence.contradicts(stored.sample.ts);
                self.held.push_back(stored);
                if found.is_some() {
                    // The disk was not readable at first, but the samples on it were there before
                    // any of these was taken.
                    for held in &mut self.held {
                        held.too_early |= self.evidence.contradicts(held.sample.ts);
                    }
                }
            }
            Event::Status(status) => self.status = Some(status),
            Event::Device(device) => self.device = Some(device),
            Event::Live(sample) => return Some(sample),
        }
        None
    }

    /// Returns samples that were not delivered. They are older than those that are held.
    fn put_back(
        &mut self,
        samples: impl IntoIterator<Item = Stored, IntoIter: DoubleEndedIterator>,
    ) {
        for stored in samples.into_iter().rev() {
            self.held.push_front(stored);
        }
    }

    /// Moves samples from memory to disk.
    fn persist(&mut self) {
        if self.held.is_empty() {
            return;
        }
        for stored in &mut self.held {
            // A stamp only matters as long as the clock is in doubt.
            let evidence = &self.evidence;
            let is_in_doubt = |clock: &ClockStamp| evidence.judge(clock, None) != Verdict::Right;
            stored.clock = stored.clock.take().filter(is_in_doubt);
            stored.too_early &= stored.clock.is_some();
            // The same goes for the device.
            let certain = self.device.as_ref().filter(|device| device.is_certain);
            let is_in_doubt = |id: &HexBytes| certain.is_none_or(|device| device.id != *id);
            stored.device = stored.device.take().filter(is_in_doubt);
        }
        match self.spool.append(&mut self.held) {
            Ok(()) => {
                tracing::debug!(waiting = self.spool.len(), "stored samples on disk");
                self.evidence.save();
            }
            Err(error) => {
                tracing::error!(%error, "cannot store samples on disk; keeping them in memory");
                drop_excess(&mut self.held);
            }
        }
    }

    /// Uses a connection until it ends. Also returns whether the server accepted it.
    async fn session(&mut self, socket: Socket<N::Stream>) -> (End, bool) {
        let mut session = Session {
            socket,
            clock: self.clock.stamp(),
            confirmed: false,
            seq: 0,
            in_flight: VecDeque::new(),
            file: None,
            has_early: false,
            spool_done: false,
        };
        let Err(end) = self.talk(&mut session).await;
        // Nobody can receive live samples now.
        self.commands.live.send_replace(None);
        for report in session.in_flight.into_iter().rev() {
            if report.source == Source::Memory {
                self.put_back(report.samples);
            }
        }
        self.spool.reopen();
        self.persist();
        if matches!(end, End::Shutdown) {
            let _ = timeout(Duration::from_secs(1), session.socket.close(None)).await;
        }
        (end, session.confirmed)
    }

    async fn talk(&mut self, session: &mut Session<N::Stream>) -> Result<Infallible, End> {
        let device = self.device.clone();
        let hello = Hello {
            protocol: PROTOCOL_VERSION,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            time: self.clock.now(),
            device_id: device.as_ref().map(|device| device.id.clone()),
            product_code: device.as_ref().and_then(|d| d.product_code.clone()),
            serial_number: device.and_then(|device| device.serial_number),
            can_switch_device: true,
        };
        session.send(&CollectorMessage::Hello(hello)).await?;
        if let Some(status) = self.status.clone() {
            session.send(&CollectorMessage::Status(status)).await?;
        }
        let mut ping = interval_at(Instant::now() + PING_INTERVAL, PING_INTERVAL);
        ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut heard = Instant::now();
        loop {
            self.send_held(session).await?;
            self.send_backlog(session).await?;
            tokio::select! {
                event = self.events.recv() => {
                    self.handle_event(session, event.ok_or(End::Shutdown)?).await?;
                }
                message = timeout_at(heard + SILENCE_LIMIT, session.socket.next()) => {
                    heard = Instant::now();
                    match message {
                        Ok(Some(message)) => self.handle_message(session, message?)?,
                        Ok(None) => return Err(End::Lost("closed".into())),
                        Err(_) => return Err(End::Lost("nothing heard from the server".into())),
                    }
                }
                _ = ping.tick() => {
                    let oldest = session.in_flight.front();
                    if oldest.is_some_and(|report| report.sent.elapsed() > ACK_LIMIT) {
                        return Err(End::Lost("the server does not store reports".into()));
                    }
                    session.transmit(Message::Ping(Vec::new().into())).await?;
                }
            }
        }
    }

    async fn handle_event(
        &mut self,
        session: &mut Session<N::Stream>,
        event: Event,
    ) -> Result<(), End> {
        let status = match &event {
            Event::Status(status) => Some(status.clone()),
            _ => None,
        };
        if matches!(event, Event::Sample(_)) {
            if self.spool.has_failed() {
                self.check_disk(session);
            }
            if session.has_early {
                session.has_early = false;
                session.spool_done = false;
            }
        }
        if let Some(sample) = self.note(event) {
            let report = Report {
                delivery: Delivery::Live,
                samples: vec![sample],
            };
            session.send(&CollectorMessage::Report(report)).await?;
        }
        if let Some(status) = status {
            session.send(&CollectorMessage::Status(status)).await?;
        }
        if self.clock.stamp().agrees_with(&session.clock) {
            Ok(())
        } else {
            Err(End::ClockChanged)
        }
    }

    fn handle_message(
        &mut self,
        session: &mut Session<N::Stream>,
        message: Message,
    ) -> Result<(), End> {
        let text = match message {
            Message::Text(text) => text,
            Message::Close(Some(frame)) if frame.reason.as_str() == REPLACED_REASON => {
                return Err(End::Replaced);
            }
            Message::Close(frame) => {
                let reason = frame.map_or_else(String::new, |frame| {
                    format!(" ({}, {:?})", frame.code, frame.reason.as_str())
                });
                return Err(End::Lost(format!("closed by the server{reason}")));
            }
            Message::Binary(_) => {
                tracing::warn!("ignoring a binary message");
                return Ok(());
            }
            Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => return Ok(()),
        };
        match ServerMessage::from_json(&text) {
            Ok(ServerMessage::Ack(ack)) => {
                if ack.seq == 0 || ack.seq > session.seq {
                    tracing::warn!(seq = ack.seq, "ignoring an ack for a report never sent");
                    return Ok(());
                }
                self.confirm(session);
                while session
                    .in_flight
                    .pop_front_if(|report| report.seq <= ack.seq)
                    .is_some()
                {}
            }
            Ok(ServerMessage::Reject(reject)) => {
                // If the clocks differ, the one of the server may be wrong, so this never condemns
                // samples. The server ends the connection then; an older one named the report.
                let is_about_clocks = reject.code == RejectCode::ClockSkew;
                let Some(seq) = reject.seq.filter(|_| !is_about_clocks) else {
                    return Err(End::Refused(reject));
                };
                self.confirm(session);
                let position = session.in_flight.iter().position(|r| r.seq == seq);
                if let Some(report) = position.and_then(|index| session.in_flight.remove(index)) {
                    let (code, detail) = (&reject.code, reject.detail.as_deref());
                    let samples = report.samples.len();
                    tracing::error!(
                        ?code,
                        detail,
                        samples,
                        "the server refused a report; dropping it"
                    );
                }
            }
            Ok(ServerMessage::Live(live)) => {
                let (interval, ttl) = live.effective();
                let until = Instant::now() + ttl;
                tracing::debug!(?interval, ?ttl, "live mode");
                self.commands
                    .live
                    .send_replace(Some(LiveMode { interval, until }));
            }
            Ok(ServerMessage::SwitchDevice(switch)) => {
                self.commands.switch.send_replace(Some(switch));
            }
            Err(MessageError::UnknownType(name)) => {
                tracing::debug!(name, "ignoring a message of an unknown type");
            }
            Err(error) => tracing::warn!(%error, "ignoring a message from the server"),
        }
        Ok(())
    }

    /// Notes that the server has accepted the clock.
    fn confirm(&mut self, session: &mut Session<N::Stream>) {
        if !session.confirmed {
            session.confirmed = true;
            session.spool_done = false;
            self.evidence.add(&session.clock);
            if !self.spool.is_empty() {
                // The samples there may depend on it even after a restart.
                self.evidence.save();
            }
        }
        if self.clock.stamp().agrees_with(&session.clock) {
            self.evidence.confirm_time(self.clock.now());
        }
    }

    /// Sends what is in memory: the current sample, or more if the disk could not be written.
    async fn send_held(&mut self, session: &mut Session<N::Stream>) -> Result<(), End> {
        if self.held.is_empty() {
            return Ok(());
        }
        // Only if the disk cannot be written, samples from before a change of the clock can be
        // among these.
        let held = self.held.drain(..).collect();
        let sorted = self.sort_out(session, held);
        let mut usable = sorted.usable.into();
        self.held.extend(sorted.early);
        if session.confirmed {
            sorted.useless.explain("dropping");
        } else {
            self.held.extend(sorted.useless.samples);
        }
        loop {
            match session.report(&mut usable, Source::Memory).await {
                Ok(true) => {}
                Ok(false) => return Ok(()),
                Err(end) => {
                    self.put_back(usable);
                    return Err(end);
                }
            }
        }
    }

    /// Sends the oldest file of the spool, unless a part of it is on the way already.
    async fn send_backlog(&mut self, session: &mut Session<N::Stream>) -> Result<(), End> {
        let is_backlog = |report: &InFlight| report.source == Source::Spool;
        if session.spool_done || session.in_flight.iter().any(is_backlog) {
            return Ok(());
        }
        loop {
            if let Some(mut file) = session.file.take() {
                if session.report(&mut file.rest, Source::Spool).await? {
                    session.file = Some(file);
                    return Ok(());
                }
                if !session.confirmed {
                    // Nothing of it was sent, so it is not certain that the rest is of no use.
                    session.spool_done = true;
                    return Ok(());
                }
                self.spool.remove(file.number);
                if self.spool.is_empty() {
                    tracing::info!("all stored samples were delivered");
                }
            }
            session.file = self.next_file(session);
            if session.file.is_none() {
                session.spool_done = true;
                return Ok(());
            }
        }
    }

    /// Finds the oldest file of the spool with samples that can be sent.
    fn next_file(&mut self, session: &mut Session<N::Stream>) -> Option<Sending> {
        for number in self.spool.segments() {
            let stored = match self.spool.read(number) {
                Ok(stored) => stored,
                Err(error) => {
                    tracing::error!(%error, "cannot read stored samples");
                    continue;
                }
            };
            let sorted = self.sort_out(session, stored);
            if !sorted.early.is_empty() {
                // The file is deleted as a whole, so it has to wait as a whole.
                session.has_early = true;
                continue;
            }
            if sorted.usable.is_empty() {
                // Until the server has accepted our clock, the samples may be right and the clock
                // wrong. After that it is certain that they are of no use.
                if session.confirmed {
                    sorted.useless.explain("deleting");
                    self.spool.remove(number);
                }
                continue;
            }
            // The file is deleted when the server has stored the others, and accepted our clock
            // by doing so.
            sorted.useless.explain("not sending");
            if sorted.uncertain > 0 {
                tracing::warn!(
                    samples = sorted.uncertain,
                    "sending samples although nothing confirms their time: the computer was \
                     restarted before the server could compare the clocks"
                );
            }
            tracing::info!(samples = sorted.usable.len(), "sending stored samples");
            self.spool.close(number);
            let rest = sorted.usable.into();
            return Some(Sending { number, rest });
        }
        None
    }

    /// Decides which samples can be sent on this connection.
    ///
    /// Samples of a device that turned out to be the wrong one are not sent. This can only happen
    /// if the file with the device to use was unreadable for a while.
    ///
    /// Samples of a boot about which nothing is known are sent. Their time may be wrong if the
    /// computer has no battery-backed clock, but most likely it is right, and up to seven days
    /// would be lost otherwise. The damage is small if it is wrong: such a clock is slow, so the
    /// samples end up in the time of the power cut, where the counters in them still add up. Among
    /// older samples they would not, but those are recognised, see [`Evidence::contradicts`]. There
    /// are two exceptions: older samples whose own time was never confirmed, and those of the last
    /// hour in which the server was in reach, unless later ones with a right time are on the disk.
    fn sort_out(&self, session: &Session<N::Stream>, samples: Vec<Stored>) -> Sorted {
        let now = self.clock.now();
        let distance = |limit: Duration| SignedDuration::try_from(limit).unwrap_or_default();
        let ago = distance(MAX_BACKFILL - AGE_MARGIN);
        let oldest = now.checked_sub(ago).unwrap_or(Timestamp::MIN);
        let ahead = distance(MAX_CLOCK_SKEW);
        let newest = now.checked_add(ahead).unwrap_or(Timestamp::MAX);

        let mut sorted = Sorted::default();
        let device = self.device.as_ref();
        for stored in samples {
            let ts = stored.sample.ts;
            let is_same = |id: &HexBytes| device.is_some_and(|device| device.id == *id);
            if !stored.device.as_ref().is_none_or(is_same) {
                if device.is_some_and(|device| device.is_certain) {
                    sorted.useless.foreign += 1;
                    sorted.useless.samples.push(stored);
                } else {
                    // This one may be the right device, and the one in use the wrong one.
                    sorted.early.push(stored);
                }
                continue;
            }
            let clock = stored.clock.as_ref();
            let verdict = clock.map_or(Verdict::Right, |clock| {
                self.evidence.judge(clock, Some(&session.clock))
            });
            // A sample was taken in the past, but after everything that was known at that time. If
            // it claims something else, its clock was wrong.
            let is_impossible = verdict == Verdict::Unknown && (ts > newest || stored.too_early);
            if verdict == Verdict::Wrong || is_impossible {
                sorted.useless.wrong += 1;
                sorted.useless.samples.push(stored);
            } else if ts > now {
                sorted.early.push(stored);
            } else if ts <= oldest {
                sorted.useless.old += 1;
                sorted.useless.samples.push(stored);
            } else {
                sorted.uncertain += usize::from(verdict == Verdict::Unknown);
                sorted.usable.push(stored);
            }
        }
        sorted
    }
}

/// Drops the oldest samples until the others may be kept in memory.
fn drop_excess(held: &mut VecDeque<Stored>) {
    let size = |stored: &Stored| raw_size(&stored.sample.raw);
    let mut bytes: usize = held.iter().map(size).sum();
    while held.len() > MAX_HELD || bytes > MAX_HELD_BYTES {
        bytes -= held.pop_front().as_ref().map_or(bytes, size);
    }
}

/// Samples by what can be done with them.
#[derive(Default)]
struct Sorted {
    usable: Vec<Stored>,
    /// How many of the usable ones may have a wrong time.
    uncertain: usize,
    /// They have to wait: until their time has come, because the clock was set back and the server
    /// would refuse them, or until it is known which device is the right one.
    early: Vec<Stored>,
    useless: Useless,
}

/// Samples that are of no use if the server accepts our clock and our device.
#[derive(Default)]
struct Useless {
    samples: Vec<Stored>,
    foreign: usize,
    wrong: usize,
    old: usize,
}

impl Useless {
    fn explain(&self, action: &str) {
        if self.foreign > 0 {
            tracing::error!(
                samples = self.foreign,
                "{action} samples of a device that should not have been used"
            );
        }
        if self.wrong > 0 {
            tracing::warn!(
                samples = self.wrong,
                "{action} samples that were taken while the clock was wrong"
            );
        }
        if self.old > 0 {
            tracing::warn!(
                samples = self.old,
                "{action} samples that are older than seven days"
            );
        }
    }
}

impl<S> Session<S>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    async fn transmit(&mut self, message: Message) -> Result<(), End> {
        match timeout(SEND_LIMIT, self.socket.send(message)).await {
            Ok(result) => Ok(result?),
            Err(_) => Err(End::Lost("the server does not read".into())),
        }
    }

    async fn send(&mut self, message: &CollectorMessage) -> Result<(), End> {
        match message.to_json() {
            Ok(text) => self.transmit(Message::text(text)).await,
            Err(error) => {
                // Everything is built within the limits, so this is a mistake in this program.
                tracing::error!(%error, "cannot send a message");
                Ok(())
            }
        }
    }

    /// Moves samples into one report to be stored, as many as it can take, and sends it. `false`
    /// means that there is nothing left to send.
    async fn report(
        &mut self,
        samples: &mut VecDeque<Stored>,
        source: Source,
    ) -> Result<bool, End> {
        // The server insists on numbers without a gap, so a number only counts as used once the
        // message is complete.
        let seq = self.seq + 1;
        let mut count = samples.len().min(MAX_SAMPLES_PER_REPORT);
        while count > 0 {
            let report = Report {
                delivery: Delivery::Stored { seq },
                samples: samples
                    .iter()
                    .take(count)
                    .map(|stored| stored.sample.clone())
                    .collect(),
            };
            match CollectorMessage::Report(report).to_json() {
                Ok(text) => {
                    self.seq = seq;
                    self.in_flight.push_back(InFlight {
                        seq,
                        sent: Instant::now(),
                        source,
                        samples: samples.drain(..count).collect(),
                    });
                    self.transmit(Message::text(text)).await?;
                    return Ok(true);
                }
                Err(_) if count > 1 => count = count.div_ceil(2),
                Err(error) => {
                    tracing::error!(%error, "dropping a sample that cannot be sent");
                    samples.pop_front();
                    count = samples.len().min(MAX_SAMPLES_PER_REPORT);
                }
            }
        }
        Ok(false)
    }
}

/// Kinds of failure that need different patience.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trouble {
    /// May be over at any moment.
    Unreachable,
    /// The server is there but does not want this collector as it is.
    Refused,
    /// Two collectors compete for one place, and whoever connects drives the other one away.
    Replaced,
    /// Somebody has to change the configuration.
    Unauthorized,
}

/// Growing pauses between attempts.
#[derive(Debug, Default)]
struct Backoff {
    last: Option<Trouble>,
    failures: u32,
}

impl Backoff {
    fn next(&mut self, trouble: Trouble) -> Duration {
        if self.last != Some(trouble) {
            *self = Self {
                last: Some(trouble),
                failures: 0,
            };
        }
        let (first, longest) = match trouble {
            Trouble::Unreachable => (1, MAX_RECONNECT_PAUSE.as_secs()),
            Trouble::Refused => (60, 15 * 60),
            Trouble::Replaced => (10 * 60, 60 * 60),
            Trouble::Unauthorized => (5 * 60, 60 * 60),
        };
        let seconds = (first << self.failures.min(12)).min(longest);
        self.failures += 1;
        // Collectors must not all come back at the same moment after the server was restarted.
        let jitter = 0.5 + (random() % 1000) as f64 / 2000.0;
        Duration::from_secs(seconds).mul_f64(jitter)
    }
}

#[cfg(test)]
mod tests {
    use nichikon_protocol::{Epc, RawValues, properties};

    use super::*;

    #[test]
    fn samples_in_memory_are_limited_by_number_and_size() {
        let held = |count: i64, values: u8| -> VecDeque<Stored> {
            let value = HexBytes::new([1; 255]).unwrap();
            let values = (0x80..0x80 + values).map(|epc| (Epc::new(epc).unwrap(), value.clone()));
            let object = properties::SOLAR.instance(1);
            let raw = RawValues::from([(object, values.collect())]);
            let sample = |minute| Sample {
                ts: Timestamp::from_second(minute * 60).unwrap(),
                raw: raw.clone(),
            };
            let stored = |minute| Stored {
                sample: sample(minute),
                too_early: false,
                device: None,
                clock: None,
            };
            (0..count).map(stored).collect()
        };
        // About 2 kB each, as with the known device, and as large as they can be.
        for (values, expected) in [(4, MAX_HELD), (63, MAX_HELD_BYTES / (12 + 63 * 518))] {
            let mut samples = held(2000, values);
            drop_excess(&mut samples);
            assert_eq!(samples.len(), expected);
            let newest = samples.back().unwrap().sample.ts;
            assert_eq!(newest.as_second(), 1999 * 60);
            drop_excess(&mut samples);
            assert_eq!(samples.len(), expected);
        }
    }

    #[test]
    fn pauses_grow_up_to_a_limit() {
        let mut backoff = Backoff::default();
        let mut pauses = |trouble, count| -> Vec<f64> {
            (0..count)
                .map(|_| backoff.next(trouble).as_secs_f64())
                .collect()
        };
        let unreachable = pauses(Trouble::Unreachable, 40);
        for (index, pause) in unreachable.iter().enumerate() {
            let full = f64::from(1 << index.min(12)).min(45.0);
            assert!((full / 2.0..=full).contains(pause), "{index}: {pause}");
        }
        // Many collectors that wait for the same server do not come all at once.
        let longest = &unreachable[10..];
        assert!(longest.iter().any(|pause| *pause < 33.0), "{longest:?}");
        assert!(longest.iter().any(|pause| *pause > 34.0), "{longest:?}");
        assert!((150.0..=300.0).contains(&pauses(Trouble::Unauthorized, 1)[0]));
        assert!((1800.0..=3600.0).contains(&pauses(Trouble::Unauthorized, 9)[8]));
        assert!((0.5..=1.0).contains(&pauses(Trouble::Unreachable, 1)[0]));
    }
}
