use std::{convert::Infallible, future::Future, time::Duration};

use axum::extract::ws::{CloseFrame, Message, WebSocket, close_code};
use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx as _;
use nichikon_decoder::decode;
use nichikon_protocol::{
    Ack, CollectorMessage, Delivery, DeviceState, Hello, HexBytes, Live, MAX_CLOCK_SKEW,
    MessageError, NORMAL_INTERVAL, PROTOCOL_VERSION, REPLACED_REASON, Reject, RejectCode, Report,
    Sample, SerialNumber, ServerMessage, Status, SwitchDevice, report_seq,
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
        device_bound: false,
        remembered: None,
        other: None,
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
    /// Whether the site has a device and nothing says that the collector reads a different one.
    device_bound: bool,
    /// The device that the collector reads or, if it is missing, waits for.
    remembered: Option<HexBytes>,
    /// The device that it has found instead of that one.
    other: Option<HexBytes>,
    /// Whether it can be told to change to another device.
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
        let pool = self.app.pool.clone();
        self.device_bound = match &hello.device_id {
            // What it remembers may be gone, so this does not bind anything. If the device is there, a
            // status says so.
            Some(id) => {
                let (code, number) = (hello.product_code.as_deref(), &hello.serial_number);
                let confirming = device::confirm(&pool, self.site, id, code, number.as_ref());
                self.database(confirming).await?
            }
            None => {
                let present = self.database(device::of_site(&pool, self.site)).await?;
                present.is_some()
            }
        };
        self.remembered.clone_from(&hello.device_id);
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

    async fn bind(
        &mut self,
        id: &HexBytes,
        product_code: Option<&str>,
        serial_number: Option<&SerialNumber>,
    ) -> Result<(), End> {
        let pool = self.app.pool.clone();
        let now = self.app.clock.now();
        self.device_bound = self
            .database(device::bind(
                &pool,
                now,
                self.site,
                id,
                product_code,
                serial_number,
            ))
            .await?;
        if self.device_bound {
            Ok(())
        } else {
            Err(End::Refused(
                RejectCode::DeviceMismatch,
                "this site has a different device, or the device belongs to a different site",
            ))
        }
    }

    /// Finds out whether the collector reads the device of the site, and tells it to change if it has
    /// found that one while it waits for another.
    ///
    /// That is the case after the owner has replaced the device. It is told each time that it reports
    /// the device, so nothing is lost if a message is, or if it was not connected at that moment. This
    /// also goes for a second collector.
    async fn compare_devices(&mut self) -> Result<(), End> {
        let pool = self.app.pool.clone();
        let present = self.database(device::of_site(&pool, self.site)).await?;
        let is_present = |id: &HexBytes| present.as_deref() == Some(id.as_bytes());
        let is_right = self
            .remembered
            .as_ref()
            .map_or(present.is_some(), is_present);
        let switch = match (&self.remembered, &self.other) {
            (Some(from), Some(to)) if self.can_switch && !is_right && is_present(to) => {
                Some(SwitchDevice {
                    from: from.clone(),
                    to: to.clone(),
                })
            }
            _ => None,
        };
        // What it still has of the old device belongs to the site as well, and is told apart by its
        // time.
        self.device_bound = is_right || switch.is_some();
        let Some(switch) = switch else {
            return Ok(());
        };
        info!(
            site = self.site.0,
            collector = self.collector.0,
            "telling the collector that its device was replaced"
        );
        self.send_message(&ServerMessage::SwitchDevice(switch))
            .await
    }

    /// Notes what the collector says about devices, for the owner of the site.
    fn saw(&self, status: &Status, is_read: bool) {
        let seen = match &status.device_id {
            Some(_) if is_read && self.device_bound => Some(SeenDevice::Registered),
            Some(id) => Some(SeenDevice::Other(OtherDevice {
                id: id.clone(),
                product_code: status.product_code.clone(),
                serial_number: status.serial_number.clone(),
                is_read,
                can_switch: self.can_switch,
            })),
            None => None,
        };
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

    async fn stored_report(&mut self, seq: u64, report: Report) -> Result<(), End> {
        self.check_seq(seq)?;
        if !self.device_bound {
            return Err(End::Refused(
                RejectCode::Other("device_unknown".to_owned()),
                "samples are accepted once the device has been identified",
            ));
        }
        let app = self.app.clone();
        let now = app.clock.now();
        let ahead = self.clock.ahead_of(now);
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
            if self.device_bound && is_fresh(sample.ts, now) {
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

        self.other = None;
        match (&status.state, &status.device_id) {
            (DeviceState::Found | DeviceState::IpChanged, Some(id)) => {
                self.remembered = Some(id.clone());
                let (code, number) = (&status.product_code, &status.serial_number);
                let bound = self.bind(id, code.as_deref(), number.as_ref()).await;
                // Not if the database could not tell.
                if matches!(bound, Ok(()) | Err(End::Refused(..))) {
                    self.saw(&status, true);
                }
                bound
            }
            (DeviceState::OtherDeviceFound, Some(id)) => {
                self.other = Some(id.clone());
                self.saw(&status, false);
                self.compare_devices().await
            }
            // In the other states the number is that of a device which is not there.
            _ => {
                self.app.hub.saw_device(self.collector, None);
                self.app.hub.changed(self.site);
                Ok(())
            }
        }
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
