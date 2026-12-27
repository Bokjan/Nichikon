//! Which browser gets notifications, a test of that, and of what in a home a user wants to be notified.
//!
//! The address and the keys of a browser come in here and never go out again, neither in an answer nor in the
//! log. To say which one is meant, a browser gives the hash of its address, in the body and not in the path, since a
//! proxy may log that.

use std::time::Duration;

use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode, header},
};
use hex::FromHex as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use tokio::time::timeout;
use tracing::{info, warn};
use url::{Host, Url};
use utoipa::ToSchema;

use super::{
    access::{self, SiteAccess},
    attempts::Name,
    error::{ApiError, ErrorBody, ErrorCode},
    session::CurrentUser,
    sites::NOBODY,
};
use crate::{
    push::{AddressError, BrowserKeys, Message, Notification, Outcome, Sender, Subscription},
    server::AppState,
    subscriptions::{self, AddressHash, Registered, Registration, Wishes},
};

/// A name of a host has at most 253 characters.
const MAX_ORIGIN_BYTES: usize = 300;

/// How long a test waits for others to the same push service. With the 10 seconds for sending, it stays below
/// the limit for an answer.
const TURN_PATIENCE: Duration = Duration::from_secs(3);

/// After this, a test would only confuse.
const TEST_TTL: Duration = Duration::from_secs(10 * 60);

/// Where users see and change all of this.
const PAGE: &str = "/account/notifications";

/// Which browsers get notifications with this login.
#[derive(Serialize, ToSchema)]
pub struct PushState {
    /// What the browser needs to subscribe (`applicationServerKey`, base64url). `null` if this server sends no
    /// notifications.
    server_key: Option<String>,
    /// SHA-256 of each registered address, exactly as the browser has sent it, in lower case hex. Usually at most
    /// one, but Safari on a Mac and its web app in the Dock can have the same login. A browser that does not find its
    /// own here has to register: it never has, or not since the last login, or for another key.
    address_hashes: Vec<String>,
}

/// Which browser of this login is meant.
#[derive(Deserialize, ToSchema)]
pub struct RegisteredAddress {
    /// SHA-256 of its address, as in `address_hashes`.
    address_hash: String,
}

/// What the browser has got from its push service.
// Without `Debug`, because all but the last can be used by others.
#[derive(Deserialize, ToSchema)]
pub struct NewSubscription {
    /// `endpoint`.
    #[schema(max_length = 2048)]
    address: String,
    /// `keys.p256dh`, base64url without padding.
    p256dh: String,
    /// `keys.auth`, base64url without padding.
    auth: String,
    /// `location.origin` of the page. The same as `Origin` of the request. A notification leads there.
    #[schema(max_length = 300)]
    origin: String,
    /// SHA-256 of the address that this browser had before, if it has just given that up. It is removed, and what was
    /// told there counts as told to the new one.
    replaces: Option<String>,
}

/// How sending went.
///
/// `accepted`: the push service has it. That does not mean that it arrives. `ended`: the push service does not
/// know this browser any more, which has been removed and has to subscribe anew. `busy`: too much is being
/// sent at the moment. `refused`: the push service does not take it, for a reason that is in the log.
/// `unreachable`: no answer.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TestResult {
    Accepted,
    Ended,
    Busy,
    Refused,
    Unreachable,
}

/// What became of a test.
#[derive(Serialize, ToSchema)]
pub struct TestAnswer {
    result: TestResult,
}

/// Of what in a home the user wants to be notified, on all of their devices that are registered.
#[derive(Serialize, Deserialize, ToSchema)]
pub struct SiteNotifications {
    /// The device reports a fault.
    fault: bool,
    /// The house is supplied without the grid.
    islanded: bool,
    /// No collector is connected.
    collector_offline: bool,
    /// The device does not answer the collector.
    device_not_found: bool,
}

fn sender(app: &AppState) -> Result<&Sender, ErrorCode> {
    app.push.as_deref().ok_or(ErrorCode::NotificationsNotSetUp)
}

/// Which browsers of this login get notifications
///
/// Also says whether this server sends any.
#[utoipa::path(
    get,
    path = "/account/push-subscription",
    responses(
        (status = 200, description = "What there is", body = PushState),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn get_subscription(
    State(app): State<AppState>,
    user: CurrentUser,
) -> Result<Json<PushState>, ApiError> {
    let Some(sender) = app.push.as_deref() else {
        return Ok(Json(PushState {
            server_key: None,
            address_hashes: Vec::new(),
        }));
    };
    let now = app.clock.now();
    let own = subscriptions::of_session(&app.pool, sender, &user.session, now).await?;
    Ok(Json(PushState {
        server_key: Some(sender.public_key().to_owned()),
        address_hashes: own
            .iter()
            .map(|own| hex::encode(&own.address_hash))
            .collect(),
    }))
}

fn parse_hash(text: &str) -> Result<AddressHash, ErrorCode> {
    AddressHash::from_hex(text).map_err(|_| ErrorCode::InvalidRequest)
}

/// Send notifications to this browser
///
/// For as long as the user is logged in here. Can be repeated, and changes nothing then. Others with the same login
/// stay registered. If another login has the same address, it gets none any more. A user can have 20 browsers; with
/// more, the oldest is removed.
#[utoipa::path(
    put,
    path = "/account/push-subscription",
    request_body = NewSubscription,
    responses(
        (status = 204, description = "Registered"),
        (status = 400, description = "`invalid_request`, `no_push_service` if the browser gives an address that says so, or `unknown_push_service`", body = ErrorBody),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`forbidden_origin`, also if `Origin` is missing or is not the `https` address of the page", body = ErrorBody),
        (status = 409, description = "`notifications_not_set_up`", body = ErrorBody),
        (status = 413, description = "`request_too_large`", body = ErrorBody),
        (status = 415, description = "`unsupported_media_type`", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn put_subscription(
    State(app): State<AppState>,
    user: CurrentUser,
    headers: HeaderMap,
    Json(new): Json<NewSubscription>,
) -> Result<StatusCode, ApiError> {
    let sender = sender(&app)?;
    let sent = headers.get(header::ORIGIN).map(|origin| origin.as_bytes());
    if sent != Some(new.origin.as_bytes()) || !is_page_origin(&new.origin, app.cookies.insecure) {
        return Err(ErrorCode::ForbiddenOrigin.into());
    }
    let address = sender.address(&new.address).map_err(|error| match error {
        AddressError::Invalid => ErrorCode::InvalidRequest,
        AddressError::NoService => ErrorCode::NoPushService,
        AddressError::Unknown(host) => {
            // Maybe a new one that is missing in the list.
            if app.refused_push_services.has_room() {
                warn!(host, "a browser has a push service that is not known");
            }
            ErrorCode::UnknownPushService
        }
    })?;
    let keys = BrowserKeys::parse(&new.p256dh, &new.auth).ok_or(ErrorCode::InvalidRequest)?;
    let replaces = new.replaces.as_deref().map(parse_hash).transpose()?;
    let registration = Registration {
        to: Subscription { address, keys },
        address_hash: Sha256::digest(&new.address).into(),
        replaces,
        origin: new.origin,
    };
    let (pool, now) = (app.pool.clone(), app.clock.now());
    let sender = app.push.clone();
    access::change(&app, async move {
        let sender = sender.ok_or(ErrorCode::NotificationsNotSetUp)?;
        let session = &user.session;
        let registered =
            subscriptions::register(&pool, &sender, user.id, session, &registration, now).await?;
        match registered {
            Registered::Before => {}
            Registered::Now => {
                let host = registration.to.address.host();
                info!(
                    user = user.id.0,
                    host, "notifications turned on in a browser"
                );
            }
            Registered::NoSession => return Err(ErrorCode::Unauthenticated.into()),
        }
        Ok(((), NOBODY))
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Send no more notifications to this browser
///
/// Also succeeds if it gets none. Others with the same login still get theirs.
#[utoipa::path(
    delete,
    path = "/account/push-subscription",
    request_body = RegisteredAddress,
    responses(
        (status = 204, description = "Removed"),
        (status = 400, description = "`invalid_request`", body = ErrorBody),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`forbidden_origin`", body = ErrorBody),
        (status = 409, description = "`notifications_not_set_up`", body = ErrorBody),
        (status = 413, description = "`request_too_large`", body = ErrorBody),
        (status = 415, description = "`unsupported_media_type`", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn delete_subscription(
    State(app): State<AppState>,
    user: CurrentUser,
    Json(which): Json<RegisteredAddress>,
) -> Result<StatusCode, ApiError> {
    sender(&app)?;
    let address = parse_hash(&which.address_hash)?;
    let pool = app.pool.clone();
    access::change(&app, async move {
        if subscriptions::remove(&pool, &user.session, &address).await? {
            info!(user = user.id.0, "notifications turned off in a browser");
        }
        Ok(((), NOBODY))
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Send a notification to this browser as a test
///
/// Needs no home. A user can do this 10 times in 15 minutes.
#[utoipa::path(
    post,
    path = "/account/push-subscription/test",
    request_body = RegisteredAddress,
    responses(
        (status = 200, description = "How it went", body = TestAnswer),
        (status = 400, description = "`invalid_request`", body = ErrorBody),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`forbidden_origin`", body = ErrorBody),
        (status = 409, description = "`not_subscribed` if this browser is not registered, or `notifications_not_set_up`", body = ErrorBody),
        (status = 413, description = "`request_too_large`", body = ErrorBody),
        (status = 415, description = "`unsupported_media_type`", body = ErrorBody),
        (status = 429, description = "`too_many_tests`", body = ErrorBody, headers(
            ("Retry-After" = u32, description = "Seconds until the next test is possible")
        )),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn test_subscription(
    State(app): State<AppState>,
    user: CurrentUser,
    Json(which): Json<RegisteredAddress>,
) -> Result<Json<TestAnswer>, ApiError> {
    let sender = sender(&app)?;
    let address = parse_hash(&which.address_hash)?;
    let now = app.clock.now();
    let own = subscriptions::find(&app.pool, sender, &user.session, &address, now).await?;
    let own = own.ok_or(ErrorCode::NotSubscribed)?;
    let counted = app.push_tests.begin(Name::of(user.id));
    counted.map_err(|too_many| ApiError::later(ErrorCode::TooManyTests, too_many))?;

    let notification = Notification {
        title: "テスト通知",
        body: "この端末で通知を受け取れます。",
        navigate: &format!("{}{PAGE}", own.origin),
        tag: "test",
    };
    let message = Message::new(notification.to_text(), "test".to_owned(), TEST_TTL)?;
    let result = match timeout(TURN_PATIENCE, sender.turn(&own.to.address)).await {
        Ok(turn) => {
            let outcome = sender.send_now(turn, &own.to, &message).await;
            log_failure(own.to.address.host(), &outcome);
            match outcome {
                Outcome::Accepted => TestResult::Accepted,
                Outcome::Gone => {
                    subscriptions::remove_gone(&app.pool, own.id, &own.to.address).await?;
                    TestResult::Ended
                }
                Outcome::Later { .. } => TestResult::Busy,
                Outcome::Refused { .. } => TestResult::Refused,
                Outcome::Unreachable(_) => TestResult::Unreachable,
            }
        }
        Err(_) => TestResult::Busy,
    };
    Ok(Json(TestAnswer { result }))
}

/// Says why a push service has not taken a notification.
fn log_failure(host: &str, outcome: &Outcome) {
    match outcome {
        Outcome::Accepted | Outcome::Gone => {}
        Outcome::Later { status, reason, .. } | Outcome::Refused { status, reason } => {
            let reason = reason.as_ref().map(ToString::to_string);
            let reason = reason.unwrap_or_default();
            warn!(
                host,
                status, reason, "a push service has not taken a notification"
            );
        }
        Outcome::Unreachable(cause) => {
            warn!(host, %cause, "a push service cannot be reached");
        }
    }
}

/// Of what in a home the user wants to be notified
///
/// On all devices of the user. Nobody else learns of it.
#[utoipa::path(
    get,
    path = "/sites/{id}/notifications",
    params(("id" = i64, Path, description = "Number of the site")),
    responses(
        (status = 200, description = "The choice of this user", body = SiteNotifications),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if the user may not see the site", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn get_site_notifications(
    State(app): State<AppState>,
    access: SiteAccess,
) -> Result<Json<SiteNotifications>, ApiError> {
    let wishes = subscriptions::wishes(&app.pool, access.site, access.user.id).await?;
    let wishes = wishes.ok_or(ErrorCode::NotFound)?;
    Ok(Json(SiteNotifications {
        fault: wishes.fault,
        islanded: wishes.islanded,
        collector_offline: wishes.collector_offline,
        device_not_found: wishes.device_not_found,
    }))
}

/// Choose of what in a home to be notified
///
/// Only for the user who asks. Whoever adds a home has everything on, and whoever is invited has nothing on.
#[utoipa::path(
    put,
    path = "/sites/{id}/notifications",
    params(("id" = i64, Path, description = "Number of the site")),
    request_body = SiteNotifications,
    responses(
        (status = 204, description = "Changed"),
        (status = 400, description = "`invalid_request`", body = ErrorBody),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 403, description = "`forbidden_origin`", body = ErrorBody),
        (status = 404, description = "`not_found`, also if the user may not see the site", body = ErrorBody),
        (status = 413, description = "`request_too_large`", body = ErrorBody),
        (status = 415, description = "`unsupported_media_type`", body = ErrorBody),
        (status = 500, description = "`internal`", body = ErrorBody),
        (status = 503, description = "`unavailable`", body = ErrorBody),
    )
)]
pub async fn put_site_notifications(
    State(app): State<AppState>,
    access: SiteAccess,
    Json(new): Json<SiteNotifications>,
) -> Result<StatusCode, ApiError> {
    let pool = app.pool.clone();
    let wishes = Wishes {
        fault: new.fault,
        islanded: new.islanded,
        collector_offline: new.collector_offline,
        device_not_found: new.device_not_found,
    };
    access::change(&app, async move {
        if !subscriptions::set_wishes(&pool, access.site, access.user.id, wishes).await? {
            // The role has ended in the meantime.
            return Err(ErrorCode::NotFound.into());
        }
        Ok(((), NOBODY))
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Whether a page can have this origin, written as browsers do. Push needs `https`, or the own computer during
/// development.
fn is_page_origin(origin: &str, insecure: bool) -> bool {
    if origin.len() > MAX_ORIGIN_BYTES {
        return false;
    }
    let Ok(url) = Url::parse(origin) else {
        return false;
    };
    let is_this_computer = match url.host() {
        Some(Host::Domain(host)) => host == "localhost",
        Some(Host::Ipv4(address)) => address.is_loopback(),
        _ => false,
    };
    let has_scheme = match url.scheme() {
        "https" => true,
        "http" => insecure && is_this_computer,
        _ => false,
    };
    has_scheme && url.origin().ascii_serialization() == origin
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_has_a_plain_https_origin() {
        let long = format!("https://{}example.com", "a.".repeat(150));
        for (origin, usually, insecure) in [
            ("https://battery.example.com", true, true),
            ("https://battery.example.com:8443", true, true),
            ("https://192.0.2.1", true, true),
            ("http://localhost:5173", false, true),
            ("http://127.0.0.1:5173", false, true),
            ("http://battery.example.com", false, false),
            ("http://localhost.example.com", false, false),
            ("http://192.0.2.1", false, false),
            ("https://battery.example.com/", false, false),
            ("https://battery.example.com/path", false, false),
            ("https://battery.example.com:443", false, false),
            ("https://Battery.example.com", false, false),
            ("https://user@battery.example.com", false, false),
            ("https://battery.example.com?a", false, false),
            ("https://battery.example.com\n", false, false),
            ("battery.example.com", false, false),
            ("javascript:alert(1)", false, false),
            ("file:///", false, false),
            ("null", false, false),
            ("", false, false),
            (&long, false, false),
        ] {
            assert_eq!(is_page_origin(origin, false), usually, "{origin:?}");
            assert_eq!(is_page_origin(origin, true), insecure, "{origin:?}");
        }
    }
}
