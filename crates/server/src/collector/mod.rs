//! The WebSocket endpoint for collectors.
//!
//! The message format and its rules are defined in `nichikon_protocol`. Where they leave a choice,
//! the server does the following.
//!
//! # Tokens and connections
//!
//! * A request without a valid token gets status 401 and no WebSocket.
//! * One token can have one connection. A new one replaces the old one as soon as the token has
//!   been checked. The old one is closed with code 1008.
//! * Revoking a token closes its connection with code 1008. The server hears of it through
//!   PostgreSQL, so it works from any process.
//! * No answer to `hello` means that it was accepted, as the protocol says.
//!
//! # The device
//!
//! A site has one device. The first `status` with the state `found` or `ip_changed` binds its device to
//! the site, unless that has had one before or the device belongs to another site. All others are
//! registered by the owner of the site. A collector that reads something else than the device of the site
//! is told so with `switch_device`. One that does not know this message is refused with
//! `device_mismatch`.
//!
//! Reports do not say from which device they are, so that follows from `hello` and `status`:
//!
//! * `status` is always accepted.
//! * From the device of the site, all samples are accepted, also if the collector names none and the site
//!   has one. After a restart, it may have samples to send while the device cannot be found.
//! * From one that the site had before, only those from before its release are stored. The others are acked
//!   and dropped. This ends when the collector has found the device of the site.
//! * From any other, a stored report ends the connection with the reason `device_unknown`. It is not
//!   refused by its number, because the collector would then drop the samples. They are welcome if the
//!   device is registered. Live reports are ignored.
//!
//! # Broken messages
//!
//! * `seq` has to grow by exactly 1. Anything else ends the connection, because an ack would
//!   otherwise cover a report that never arrived.
//! * A stored report that cannot be read is refused by its number, if that can be found.
//! * A broken `status` or live report is skipped, since nothing is lost with it.
//! * Everything else that cannot be read ends the connection.
//! * If a report has good and bad samples, the good ones are stored before the report is refused.
//!
//! # Clocks
//!
//! The clocks are compared at `hello`, and a difference of more than a minute ends the connection
//! with `clock_skew`. Later on, a sample from the future or one that is too old does the same,
//! because the server's own clock may have changed. The collector keeps the samples in both cases.
//! Shortly after `hello`, the clocks are known to agree and the sample itself is wrong, so its
//! report is refused by its number, with `invalid_message` or `sample_too_old`. The code
//! `clock_skew` never comes with a number.
//!
//! # Limits
//!
//! Messages that come too fast are not refused but read more slowly, so a collector with a long
//! backlog is only held back. See [`ConnectionLimits`](crate::ConnectionLimits).

mod connection;
pub mod device;

use axum::{
    extract::{State, WebSocketUpgrade, ws::rejection::WebSocketUpgradeRejection},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use nichikon_protocol::MAX_MESSAGE_BYTES;
use tracing::{error, warn};

use crate::{
    Token,
    accounts::{self, TokenOwner},
    client::Client,
    hub::Refusal,
    server::AppState,
};

/// Handles a request to [`COLLECTOR_PATH`](nichikon_protocol::COLLECTOR_PATH).
pub(crate) async fn upgrade(
    State(app): State<AppState>,
    client: Client,
    headers: HeaderMap,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    let log = &app.refused_collectors;
    let address = client.address;
    let Some(token) = bearer_token(&headers) else {
        if log.has_room() {
            warn!(%address, "collector refused: no usable token");
        }
        return unauthorized();
    };
    let (collector, site) = match accounts::authenticate(&app.pool, &token).await {
        Ok(TokenOwner::Collector(collector, site)) => (collector, site),
        Ok(TokenOwner::Revoked(site)) => {
            if log.has_room() {
                warn!(site = site.0, %address, "collector refused: revoked token");
            }
            let now = app.clock.now();
            app.hub.refused(site, Refusal::TokenRevoked, now);
            return unauthorized();
        }
        Ok(TokenOwner::Unknown) => {
            if log.has_room() {
                warn!(%address, "collector refused: unknown token");
            }
            return unauthorized();
        }
        Err(error) => {
            error!(%error, "cannot check the token of a collector");
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    };
    let upgrade = match upgrade {
        Ok(upgrade) => upgrade,
        Err(rejection) => return rejection.into_response(),
    };
    // Keeps the server from ending before the connection has been closed properly.
    let running = app.tasks.token();
    upgrade
        .max_message_size(MAX_MESSAGE_BYTES)
        .max_frame_size(MAX_MESSAGE_BYTES)
        .on_upgrade(move |socket| async move {
            connection::run(socket, app, collector, site).await;
            drop(running);
        })
}

fn bearer_token(headers: &HeaderMap) -> Option<Token> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then(|| Token::parse(token.trim()))
        .flatten()
}

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, "Bearer")],
    )
        .into_response()
}
