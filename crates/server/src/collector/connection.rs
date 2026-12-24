use std::{convert::Infallible, future::Future, time::Duration};

use axum::extract::ws::{CloseFrame, Message, WebSocket, close_code};
use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx as _;
use nichikon_decoder::decode;
use nichikon_protocol::{
    Ack, CollectorMessage, Delivery, DeviceState, Hello, HexBytes, Live, MAX_CLOCK_SKEW,
    MessageError, NORMAL_INTERVAL, PROTOCOL_VERSION, REPLACED_REASON, Reject, RejectCode, Report,
    Sample, ServerMessage, Status, SwitchDevice, report_seq,
};
use tokio::time::{Instant, MissedTickBehavior, interval, sleep, timeout};
use tracing::{debug, error, info, warn};

use super::device;
use crate::{
    CollectorId, ConnectionLimits, Reading, SiteId,
    hub::{ClockReference, Disconnect, OtherDevice, Refusal, SeenDevice, Session},
    ingest::{self, StoreError},
    server::AppState,
};

/// Age up to which a sample is shown to viewers as current. A stored sample carries the time of
/// the full minute and arrives some seconds later, and one of them may be late.
const FRESH: Duration = NORMAL_INTERVAL.saturating_mul(2);

/// Time for the collector to read the last message and confirm the end of the connection.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);

/// How a connection ends.
#[derive(Debug)]
enum End {
    /// The other side is gone or does not take messages any more.
    Gone,
    /// The server refuses to work with the collector and says why.
    Refused(RejectCode, &'static str),
    /// The server closes the connection for a reason that the protocol has no message for.
    Closed(u16, &'static str),
}

/// Serves one collector until the connection ends.
pub async fn run(socket: WebSocket, app: AppState, collector: CollectorId, site: SiteId) {
    let session = app.hub.connect(collector, site);
    let mut connection = Connection {
        throttle: Throttle::new(&app.limits),
        clock: ClockReference::new(app.clock.now()),
        socket,
        app,
        collector,
        site,
        last_seq: 0,
        accepted: Accepted::Nothing,
        remembered: None,
        status: None,
        can_switch: false,
    };
    let Err(end) = connection.serve(session).await;
    info!(
        site = site.0,
        collector = collector.0,
        ?end,
        "collector disconnected"
    );
    connection.finish(end).await;
}

/// Which samples of the collector belong to the site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Accepted {
    /// The device is not known to be that of the site. A stored sample ends the connection, and the
    /// collector keeps it.
    Nothing,
    /// The device was that of the site until this time by the clock of the server. Later samples are
    /// dropped.
    Until(Timestamp),
    All,
}

struct Connection {
    socket: WebSocket,
    app: AppState,
    collector: CollectorId,
    site: SiteId,
    throttle: Throttle,
    /// The collector's clock according to `hello`. Until then, the server's own.
    clock: ClockReference,
    /// Number of the last stored report that was handled.
    last_seq: u64,
    accepted: Accepted,
    /// The device that the collector reads or, if it is missing, waits for.
    remembered: Option<HexBytes>,
    /// What it has said last about devices.
    status: Option<Status>,
    /// Whether it can be told which device to use.
    can_switch: bool,
}

impl Connection {
    async fn serve(&mut self, mut session: Session) -> Result<Infallible, End> {
        let shutdown = self.app.shutdown.clone();
        let limits = self.app.limits;
        tokio::select! {
            biased;
            reason = &mut session.disconnected => return Err(disconnected(reason.ok())),
            () = shutdown.cancelled() => return Err(SHUTTING_DOWN),
            result = self.hello() => result?,
        }
        session.accept();

        // The stored readings are enough for one a minute.
        let timing = self.app.hub.timing();
        let is_live = timing.interval < NORMAL_INTERVAL;
        // The first tick comes at once.
        let mut renewal = interval(timing.renewal);
        renewal.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut ping = interval(limits.ping_interval);
        ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut last_heard = Instant::now();
        loop {
            tokio::select! {
                biased;
                reason = &mut session.disconnected => return Err(disconnected(reason.ok())),
                () = shutdown.cancelled() => return Err(SHUTTING_DOWN),
                Ok(()) = session.device_changes.changed() => self.compare_devices().await?,
                _ = renewal.tick(), if is_live => self.start_live().await?,
                _ = ping.tick() => {
                    if last_heard.elapsed() > limits.idle_timeout {
                        return Err(End::Closed(close_code::POLICY, "no sign of life"));
                    }
                    self.send(Message::Ping(Default::default())).await?;
                }
                message = self.receive() => {
                    self.handle(message?).await?;
                    last_heard = Instant::now();
                }
            }
        }
    }

    /// Waits for `hello` and checks it.
    async fn hello(&mut self) -> Result<(), End> {
        // Only for the message. That the database is slow is not the collector's fault, and has a
        // limit and an entry in the log of its own.
        let received = timeout(self.app.limits.hello_timeout, self.receive_hello()).await;
        let hello = received.map_err(|_| End::Closed(close_code::POLICY, "no hello in time"))??;
        self.clock = ClockReference::new(hello.time);
        self.accept(hello).await
    }

    async fn receive_hello(&mut self) -> Result<Hello, End> {
        loop {
            let Some(text) = text_of(self.receive().await?)? else {
                continue;
            };
            match CollectorMessage::from_json(&text) {
                Ok(CollectorMessage::Hello(hello)) => return Ok(hello),
                Err(MessageError::UnknownType(_)) => debug!("skipped a message of unknown type"),
                Ok(_) => return Err(invalid("the first message must be hello")),
                Err(_) => return Err(invalid("hello cannot be read")),
            }
        }
    }

    async fn accept(&mut self, hello: Hello) -> Result<(), End> {
        if hello.protocol != PROTOCOL_VERSION {
            let refusal = if hello.protocol < PROTOCOL_VERSION {
                Refusal::CollectorTooOld
            } else {
                Refusal::CollectorTooNew
            };
            self.tell_owner(refusal);
            return Err(End::Refused(
                RejectCode::UnsupportedProtocol,
                "this server speaks a different version of the protocol",
            ));
        }
        let now = self.app.clock.now();
        if hello.time.duration_since(now).unsigned_abs() > MAX_CLOCK_SKEW {
            self.tell_owner(Refusal::ClockSkew);
            return Err(End::Refused(
                RejectCode::ClockSkew,
                "the clocks of the collector and the server differ too much",
            ));
        }
        self.can_switch = hello.can_switch_device;
        if let Some(id) = &hello.device_id {
            // What it remembers may be gone, so this does not bind anything. If the device is there, a
            // status says so.
            let pool = self.app.pool.clone();
            let (code, number) = (hello.product_code.as_deref(), &hello.serial_number);
            let confirming = device::confirm(&pool, self.site, id, code, number.as_ref());
            self.database(confirming).await?;
        }
        self.remembered.clone_from(&hello.device_id);
        self.compare_devices().await?;
        // The token may have been revoked between the check of the request and the registration
        // of the connection, and then nobody has told this connection.
        let pool = self.app.pool.clone();
        let update = sqlx::query!(
            "UPDATE collectors SET last_seen_at = $2, version = $3
             WHERE id = $1 AND revoked_at IS NULL",
            self.collector.0,
            now.to_sqlx(),
            hello.version
        )
        .execute(&pool);
        if self.database(update).await?.rows_affected() == 0 {
            return Err(disconnected(Some(Disconnect::Revoked)));
        }
        info!(
            site = self.site.0,
            collector = self.collector.0,
            version = hello.version,
            device_known = hello.device_id.is_some(),
            "collector connected"
        );
        Ok(())
    }

    /// Has the owner of the site see why the connection is refused. The collector is told as well, but its
    /// log is hard to get at. That the device is refused is in the database, see [`device::bind`].
    fn tell_owner(&self, refusal: Refusal) {
        let now = self.app.clock.now();
        self.app.hub.refused(self.site, refusal, now);
    }

    /// Compares the device of the collector with that of the site: decides which samples are accepted, notes
    /// for the owner of the site what the collector has found, and tells the collector which device to use.
    ///
    /// This follows from the database and the last message of the collector alone. It is done after each
    /// `hello` and `status` and whenever the device of the site has been changed, so nothing is lost if a
    /// message is, if the collector was not connected at that moment, or if the site has two of them.
    async fn compare_devices(&mut self) -> Result<(), End> {
        match self.status.clone() {
            Some(status) if is_read(&status) => self.compare_read(status).await,
            status => self.compare_missing(status).await,
        }
    }

    /// For a collector that reads a device.
    async fn compare_read(&mut self, status: Status) -> Result<(), End> {
        let Some(id) = status.device_id.clone() else {
            return Ok(());
        };
        let pool = self.app.pool.clone();
        let (code, number) = (status.product_code.as_deref(), &status.serial_number);
        let now = self.app.clock.now();
        let binding = device::bind(&pool, now, self.site, &id, code, number.as_ref());
        if self.database(binding).await? {
            self.accepted = Accepted::All;
            self.saw(Some(SeenDevice::Registered));
            return Ok(());
        }
        self.accepted = self.until_released(&id).await?;
        self.saw(Some(self.other_device(id.clone(), &status, true)));
        if !self.can_switch {
            return Err(End::Refused(
                RejectCode::DeviceMismatch,
                "this site has a different device, the device belongs to a different site, or the \
                 owner of the site has to confirm it",
            ));
        }
        self.tell(id, None).await
    }

    /// For a collector that waits for a device, or has not said yet whether it is there.
    async fn compare_missing(&mut self, status: Option<Status>) -> Result<(), End> {
        let pool = self.app.pool.clone();
        let present = self.database(device::of_site(&pool, self.site)).await?;
        let is_present = |id: &HexBytes| present.as_deref() == Some(id.as_bytes());
        let is_remembered = self.remembered.as_ref().is_some_and(is_present);
        let found = status
            .as_ref()
            .filter(|status| status.state == DeviceState::OtherDeviceFound)
            .and_then(|status| status.device_id.clone());
        match &status {
            Some(status) => {
                let found = found.clone();
                self.saw(found.map(|id| self.other_device(id, status, false)));
            }
            None => {
                let hub = &self.app.hub;
                hub.remembers_registered(self.collector, is_remembered);
            }
        }
        // A device that was found for the site although the collector waits for another one.
        let replacement = found.filter(|id| is_present(id) && !is_remembered);
        self.accepted = match (&self.remembered, self.accepted) {
            // What it still has of the old device may have been read after that was replaced. This ends
            // when the new one is found.
            (Some(_), Accepted::Until(until)) if is_remembered => Accepted::Until(until),
            (Some(_), _) if is_remembered => Accepted::All,
            (Some(id), _) => match self.until_released(&id.clone()).await? {
                // One that the site never had, or that was released before it gave a reading and is not
                // in the table any more.
                Accepted::Nothing if replacement.is_some() => Accepted::Until(Timestamp::MIN),
                accepted => accepted,
            },
            // It has not found any since it was set up, so this is from before it lost its memory.
            (None, _) if present.is_some() => Accepted::All,
            (None, _) => Accepted::Nothing,
        };
        // It may have been told before not to use the one that it remembers.
        let remembered = self.remembered.clone();
        let to = replacement.or(remembered.clone().filter(|_| is_remembered));
        match (remembered, to) {
            (Some(from), Some(to)) if self.can_switch && status.is_some() => {
                self.remembered = Some(to.clone());
                self.tell(from, Some(to)).await
            }
            _ => Ok(()),
        }
    }

    /// What is accepted of a device that is not that of the site.
    async fn until_released(&mut self, id: &HexBytes) -> Result<Accepted, End> {
        let pool = self.app.pool.clone();
        let released = self.database(device::released_at(&pool, self.site, id));
        Ok(released.await?.map_or(Accepted::Nothing, Accepted::Until))
    }

    /// Tells the collector which device to use instead of the one that it remembers.
    async fn tell(&mut self, from: HexBytes, to: Option<HexBytes>) -> Result<(), End> {
        let (site, collector) = (self.site.0, self.collector.0);
        match &to {
            None => info!(
                site,
                collector, "telling the collector not to use its device"
            ),
            // It is told this whenever it does not find its device, so it means nothing special.
            Some(to) if *to == from => debug!(site, collector, "confirming the device"),
            Some(_) => info!(
                site,
                collector, "telling the collector to change to another device"
            ),
        }
        let switch = SwitchDevice { from, to };
        self.send_message(&ServerMessage::SwitchDevice(switch))
            .await
    }

    fn other_device(&self, id: HexBytes, status: &Status, is_read: bool) -> SeenDevice {
        SeenDevice::Other(OtherDevice {
            id,
            product_code: status.product_code.clone(),
            serial_number: status.serial_number.clone(),
            is_read,
            can_switch: self.can_switch,
        })
    }

    /// Notes what the collector says about devices, for the owner of the site.
    fn saw(&self, seen: Option<SeenDevice>) {
        self.app.hub.saw_device(self.collector, seen);
        self.app.hub.changed(self.site);
    }

    async fn handle(&mut self, message: Message) -> Result<(), End> {
        let Some(text) = text_of(message)? else {
            return Ok(());
        };
        match CollectorMessage::from_json(&text) {
            Ok(CollectorMessage::Hello(_)) => Err(invalid("hello was sent twice")),
            Ok(CollectorMessage::Status(status)) => self.status(status).await,
            Ok(CollectorMessage::Report(report)) => match report.delivery {
                Delivery::Stored { seq } => self.stored_report(seq, report).await,
                Delivery::Live => {
                    self.live_report(&report.samples);
                    Ok(())
                }
            },
            Err(MessageError::UnknownType(_)) => {
                debug!(site = self.site.0, "skipped a message of unknown type");
                Ok(())
            }
            Err(error) => self.broken_message(&text, &error).await,
        }
    }

    async fn broken_message(&mut self, text: &str, error: &MessageError) -> Result<(), End> {
        // The error is not logged or sent, since serde quotes the input in it, and that may be
        // the identification or the serial number of the device.
        let detail = match error {
            MessageError::Invalid(_) => "the message breaks a limit",
            _ => "the message is malformed",
        };
        if let Some(seq) = report_seq(text) {
            self.check_seq(seq)?;
            return self.refuse(seq, RejectCode::InvalidMessage, detail).await;
        }
        if is_dispensable(text) {
            warn!(
                site = self.site.0,
                detail, "skipped a status or live report"
            );
            return Ok(());
        }
        Err(invalid(detail))
    }

    async fn stored_report(&mut self, seq: u64, mut report: Report) -> Result<(), End> {
        self.check_seq(seq)?;
        let app = self.app.clone();
        let now = app.clock.now();
        let ahead = self.clock.ahead_of(now);
        match self.accepted {
            Accepted::Nothing => {
                return Err(End::Refused(
                    RejectCode::Other("device_unknown".to_owned()),
                    "samples are accepted once the device has been identified",
                ));
            }
            Accepted::Until(until) => {
                let count = report.samples.len();
                report.samples.retain(|sample| sample.ts - ahead <= until);
                let dropped = count - report.samples.len();
                if dropped > 0 {
                    info!(
                        site = self.site.0,
                        collector = self.collector.0,
                        dropped,
                        "dropped samples of a device that was not that of the site any more"
                    );
                }
            }
            Accepted::All => {}
        }
        let samples = &report.samples;
        let store = ingest::store(&app.pool, now, self.site, self.collector, ahead, samples);
        let stored = match timeout(app.limits.step_timeout, store).await {
            Ok(Ok(stored)) => stored,
            Ok(Err(StoreError::Revoked)) => {
                return Err(disconnected(Some(Disconnect::Revoked)));
            }
            Ok(Err(StoreError::Database(error))) => return Err(self.database_failed(&error)),
            Err(_) => return Err(self.database_failed(&"timeout")),
        };
        let has_new = !stored.new.is_empty();
        // Of the others, the newest one can still be found in the database.
        for reading in stored.new {
            if is_fresh(reading.ts, now) {
                self.app.hub.publish(self.site, self.clock, reading);
            }
        }
        if has_new {
            self.app.hub.changed(self.site);
        }
        match stored.refused {
            None => self.send_message(&ServerMessage::Ack(Ack { seq })).await,
            // Refusing the report by its number would make the collector delete it, although
            // probably nothing is wrong with it: a collector sends nothing that is too new or too
            // old by its own clock, which was right at `hello`, so the server's must have changed
            // since. On the next connection the clocks are compared again. If they agree then and
            // the time still is out of range, the report has to be refused by its number, or else
            // the collector would send it for ever.
            Some(refusal)
                if refusal.clock_in_doubt && self.clock.age() > app.limits.clock_check_validity =>
            {
                warn!(
                    site = self.site.0,
                    collector = self.collector.0,
                    "the time of a sample is out of range; is the clock of this server wrong?"
                );
                Err(End::Refused(
                    RejectCode::ClockSkew,
                    "the time of a sample is out of range, so the clocks may differ by now",
                ))
            }
            Some(refusal) => self.refuse(seq, refusal.code, refusal.detail).await,
        }
    }

    fn live_report(&self, samples: &[Sample]) {
        let now = self.app.clock.now();
        let ahead = self.clock.ahead_of(now);
        for sample in samples {
            if self.accepted == Accepted::All && is_fresh(sample.ts, now) {
                let reading = Reading {
                    ts: sample.ts,
                    metrics: decode(&sample.raw).metrics,
                };
                // The same time as that by which the hub knows which one is the newest.
                let taken_at = (sample.ts - ahead).min(now);
                self.app.minutes.add(self.site, taken_at, &reading.metrics);
                self.app.hub.publish(self.site, self.clock, reading);
            } else {
                debug!(site = self.site.0, "ignored a live sample");
            }
        }
    }

    async fn status(&mut self, status: Status) -> Result<(), End> {
        // Without a battery-backed clock, a collector can start in 1970, but not earlier. Times
        // long before that do not even fit into the database.
        if status.ts < Timestamp::UNIX_EPOCH {
            warn!(
                site = self.site.0,
                "skipped a status with an impossible time"
            );
            return Ok(());
        }
        let state = match &status.state {
            DeviceState::Found => "found",
            DeviceState::NotFound => "not_found",
            DeviceState::IpChanged => "ip_changed",
            DeviceState::OtherDeviceFound => "other_device_found",
            DeviceState::SeveralDevicesFound => "several_devices_found",
            DeviceState::Other(state) => state,
        };
        info!(
            site = self.site.0,
            collector = self.collector.0,
            state,
            "device state"
        );
        let pool = self.app.pool.clone();
        let since = status.ts.min(self.app.clock.now());
        let update = sqlx::query!(
            "UPDATE collectors SET device_state = $2, device_state_at = $3 WHERE id = $1",
            self.collector.0,
            state,
            since.to_sqlx()
        )
        .execute(&pool);
        self.database(update).await?;

        if is_read(&status) {
            self.remembered.clone_from(&status.device_id);
        }
        self.status = Some(status);
        self.compare_devices().await
    }

    fn check_seq(&mut self, seq: u64) -> Result<(), End> {
        if self.last_seq.checked_add(1) != Some(seq) {
            return Err(invalid("seq must grow by 1 with each stored report"));
        }
        self.last_seq = seq;
        Ok(())
    }

    /// Refuses one report for good. The connection goes on.
    async fn refuse(
        &mut self,
        seq: u64,
        code: RejectCode,
        detail: &'static str,
    ) -> Result<(), End> {
        warn!(
            site = self.site.0,
            collector = self.collector.0,
            seq,
            ?code,
            detail,
            "report refused"
        );
        self.send_reject(Some(seq), code, detail).await
    }

    /// Starts live mode or renews it. It is never stopped: without a renewal it ends by itself.
    async fn start_live(&mut self) -> Result<(), End> {
        let timing = self.app.hub.timing();
        let command = Live {
            interval_secs: timing.interval.as_secs() as u32,
            ttl_secs: timing.ttl.as_secs() as u32,
        };
        self.send_message(&ServerMessage::Live(command)).await
    }

    async fn send_reject(
        &mut self,
        seq: Option<u64>,
        code: RejectCode,
        detail: &'static str,
    ) -> Result<(), End> {
        self.send_message(&ServerMessage::Reject(Reject {
            code,
            seq,
            server_time: Some(self.app.clock.now()),
            detail: Some(detail.to_owned()),
        }))
        .await
    }

    async fn send_message(&mut self, message: &ServerMessage) -> Result<(), End> {
        let text = message.to_json().expect("the server's messages are valid");
        self.send(Message::Text(text.into())).await
    }

    async fn send(&mut self, message: Message) -> Result<(), End> {
        match timeout(self.app.limits.step_timeout, self.socket.send(message)).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(_)) | Err(_) => Err(End::Gone),
        }
    }

    /// The next message. Can be cancelled without losing one.
    async fn receive(&mut self) -> Result<Message, End> {
        self.throttle.ready().await;
        let message = self.socket.recv().await.ok_or(End::Gone)?;
        self.throttle.count();
        // An error is mostly a lost connection, and then this answer does not arrive either.
        message.map_err(|_| invalid("not a valid WebSocket message, or too large"))
    }

    async fn database<T>(
        &mut self,
        query: impl Future<Output = sqlx::Result<T>>,
    ) -> Result<T, End> {
        match timeout(self.app.limits.step_timeout, query).await {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(error)) => Err(self.database_failed(&error)),
            Err(_) => Err(self.database_failed(&"timeout")),
        }
    }

    /// The collector keeps what has not been acked and tries again on a new connection.
    fn database_failed(&self, error: &dyn std::fmt::Display) -> End {
        error!(site = self.site.0, %error, "database failure while serving a collector");
        End::Closed(close_code::ERROR, "storage failure")
    }

    async fn finish(mut self, end: End) {
        let (code, reason) = match end {
            End::Gone => return,
            End::Closed(code, reason) => (code, reason),
            End::Refused(code, detail) => {
                if self.send_reject(None, code, detail).await.is_err() {
                    return;
                }
                (close_code::POLICY, "refused")
            }
        };
        let frame = CloseFrame {
            code,
            reason: reason.into(),
        };
        if self.send(Message::Close(Some(frame))).await.is_ok() {
            // Closing a socket with unread data resets the connection, and the collector might
            // never see the last message.
            let drain = async { while let Some(Ok(_)) = self.socket.recv().await {} };
            let _ = timeout(CLOSE_TIMEOUT, drain).await;
        }
    }
}

const SHUTTING_DOWN: End = End::Closed(close_code::AWAY, "the server is shutting down");

fn disconnected(reason: Option<Disconnect>) -> End {
    let reason = match reason {
        Some(Disconnect::Revoked) => "the token has been revoked",
        Some(Disconnect::Replaced) | None => REPLACED_REASON,
    };
    End::Closed(close_code::POLICY, reason)
}

fn invalid(detail: &'static str) -> End {
    End::Refused(RejectCode::InvalidMessage, detail)
}

/// The text of a message. `None` for pings and the like, which need no further handling.
fn text_of(message: Message) -> Result<Option<String>, End> {
    match message {
        Message::Text(text) => Ok(Some(text.as_str().to_owned())),
        Message::Binary(_) => Err(invalid("binary messages are not supported")),
        Message::Ping(_) | Message::Pong(_) => Ok(None),
        Message::Close(_) => Err(End::Gone),
    }
}

/// Whether a broken message is one that may be lost.
fn is_dispensable(text: &str) -> bool {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return false;
    };
    let kind = value.get("type").and_then(|kind| kind.as_str());
    let live = value.get("live").and_then(|live| live.as_bool());
    kind == Some("status") || (kind == Some("report") && live == Some(true))
}

/// Whether the collector reads the device that it reports.
fn is_read(status: &Status) -> bool {
    matches!(status.state, DeviceState::Found | DeviceState::IpChanged)
        && status.device_id.is_some()
}

fn is_fresh(ts: Timestamp, now: Timestamp) -> bool {
    let fresh = SignedDuration::from_secs(FRESH.as_secs().cast_signed());
    now.duration_since(ts) <= fresh && !ingest::is_future(ts, now)
}

/// Slows down a collector that sends too much, by not reading its messages.
struct Throttle {
    interval: Duration,
    burst: Duration,
    /// When the messages so far would have arrived, had they come evenly at the highest rate.
    paid_until: Instant,
}

impl Throttle {
    fn new(limits: &ConnectionLimits) -> Self {
        Self {
            interval: limits.message_interval,
            burst: limits.message_interval * limits.message_burst,
            paid_until: Instant::now(),
        }
    }

    async fn ready(&self) {
        let ahead = self.paid_until.duration_since(Instant::now());
        let wait = ahead.saturating_sub(self.burst);
        // Even sleeping for no time at all takes up to a millisecond.
        if !wait.is_zero() {
            sleep(wait).await;
        }
    }

    fn count(&mut self) {
        self.paid_until = self.paid_until.max(Instant::now()) + self.interval;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn the_throttle_allows_a_burst_and_then_a_steady_rate() {
        let mut throttle = Throttle::new(&ConnectionLimits {
            message_burst: 10,
            message_interval: Duration::from_millis(100),
            ..ConnectionLimits::default()
        });
        let start = Instant::now();
        let mut receive = async |messages| {
            for _ in 0..messages {
                throttle.ready().await;
                throttle.count();
            }
        };
        receive(10).await;
        assert!(start.elapsed() < Duration::from_millis(10));
        receive(20).await;
        let elapsed = start.elapsed();
        assert!(elapsed >= Duration::from_millis(1_900), "{elapsed:?}");
        assert!(elapsed <= Duration::from_millis(2_100), "{elapsed:?}");
    }

    #[test]
    fn only_status_and_live_reports_may_be_lost() {
        assert!(is_dispensable(r#"{"type":"status","state":5}"#));
        assert!(is_dispensable(r#"{"type":"report","live":true}"#));
        assert!(!is_dispensable(r#"{"type":"report","samples":[]}"#));
        assert!(!is_dispensable("{"));
    }
}
