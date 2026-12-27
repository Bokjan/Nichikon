//! The API for browsers, below `/api`. What it offers is described by [`openapi`].
//!
//! # Adding an endpoint
//!
//! A handler with `#[utoipa::path]` is added to [`endpoints`], which both serves and describes it.
//! Taking a [`CurrentUser`](session::CurrentUser) as an argument is what makes it refuse requests without a login.
//! If it names a site, it takes a [`SiteAccess`](access::SiteAccess) instead, which also refuses
//! users who may not see that site, or an [`OwnerAccess`](access::OwnerAccess), which also refuses those who do not own it. What is only for
//! administrators takes an [`AdminAccess`](access::AdminAccess). A body is read as [`Json`](axum::Json), which refuses every other content type. Handlers without
//! a body do not look at it.
//!
//! # What holds for all requests
//!
//! [`common_rules`] wraps every handler, and also the answers for unknown paths:
//!
//! * Other web sites cannot send requests that change something, see [`origin`].
//! * Every error is an [`ErrorBody`](error::ErrorBody), also if axum itself refuses the request.
//! * It says which pages the server has, so that one that has been open for long learns of an update.
//! * Nothing may be cached, and no answer takes longer to begin than
//!   [`step_timeout`](crate::ConnectionLimits::step_timeout).

mod access;
mod account;
mod admin;
mod attempts;
mod current;
mod energy;
mod error;
mod estimate;
mod events;
mod extent;
mod invitations;
mod live;
mod members;
mod notifications;
mod origin;
mod passwords;
mod period;
mod periods;
mod power;
mod reset;
mod session;
mod settings;
mod sites;
mod streams;
mod summary;
mod tier;
mod weather;

use axum::{
    Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{HeaderName, HeaderValue, header},
    middleware::{Next, from_fn_with_state},
    response::{IntoResponse as _, Response},
};
use tokio::time::timeout;
use tower_http::compression::{
    CompressionLayer, DefaultPredicate, Predicate as _, predicate::SizeAbove,
};
use tracing::error;
use utoipa::{
    Modify, OpenApi,
    openapi::security::{ApiKey, ApiKeyValue, SecurityScheme},
};
use utoipa_axum::{router::OpenApiRouter, routes};

pub(crate) use attempts::Attempts;
pub(crate) use current::{
    Combined, ConnectionState, DeviceState, Row as CollectorRow, collector, describe,
};
pub(crate) use passwords::Passwords;
pub(crate) use session::{
    Cookies, delete_expired as delete_expired_sessions, used_after as sessions_used_after,
};
pub(crate) use streams::Streams;
pub(crate) use tier::TOLERANCE;

use crate::server::AppState;
use error::ErrorCode;
use session::RenewedCookie;

/// Largest body of a request. The longest user name and password, or two passwords, fit even if JSON
/// writes each byte as `\u0000`.
const MAX_BODY_BYTES: usize = 16 * 1024;

/// Which build of the pages the server has. Read in `web/src/pwa/version.ts`.
const PAGE_VERSION: HeaderName = HeaderName::from_static("nichikon-page-version");

/// Shorter answers fit into one packet anyway.
const MIN_COMPRESSED_BYTES: u64 = 1024;

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Nichikon",
        description = "Data of home battery systems. Every error has a body with a code, also those that are not listed for an endpoint.",
        // Of the API, not of the program: a release alone must not change the document.
        version = "1",
        license(name = "MIT")
    ),
    // Only a parameter has it, and those are not looked through.
    components(schemas(energy::EnergyUnit)),
    security(("session" = [])),
    modifiers(&SessionCookie)
)]
struct Description;

struct SessionCookie;

impl Modify for SessionCookie {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let cookie = ApiKeyValue::with_description(
            session::COOKIE,
            "Set by the login. Browsers send it by themselves, and scripts cannot read it.",
        );
        openapi
            .components
            .get_or_insert_default()
            .add_security_scheme("session", SecurityScheme::ApiKey(ApiKey::Cookie(cookie)));
    }
}

fn endpoints() -> OpenApiRouter<AppState> {
    let v1 = OpenApiRouter::default()
        .routes(routes!(account::login))
        .routes(routes!(account::logout))
        .routes(routes!(account::get_account))
        .routes(routes!(account::change_password))
        .routes(routes!(account::end_other_sessions))
        .routes(routes!(
            notifications::get_subscription,
            notifications::put_subscription,
            notifications::delete_subscription
        ))
        .routes(routes!(notifications::test_subscription))
        .routes(routes!(reset::lookup_reset))
        .routes(routes!(reset::complete_reset))
        .routes(routes!(sites::list_sites, sites::create_site))
        .routes(routes!(sites::rename_site))
        .routes(routes!(settings::get_settings))
        .routes(routes!(
            weather::get_postal_code,
            weather::put_postal_code,
            weather::delete_postal_code
        ))
        .routes(routes!(weather::get_weather))
        .routes(routes!(settings::issue_credential))
        .routes(routes!(settings::revoke_credential))
        .routes(routes!(settings::register_device))
        .routes(routes!(settings::release_device))
        .routes(routes!(members::list_members))
        .routes(routes!(members::remove_member))
        .routes(routes!(members::leave_site))
        .routes(routes!(
            invitations::list_site_invitations,
            invitations::invite_to_site
        ))
        .routes(routes!(invitations::withdraw_site_invitation))
        .routes(routes!(invitations::lookup_invitation))
        .routes(routes!(invitations::accept_invitation))
        .routes(routes!(admin::list_users))
        .routes(routes!(admin::issue_reset))
        .routes(routes!(admin::list_invitations, admin::invite_to_server))
        .routes(routes!(admin::withdraw_invitation))
        .routes(routes!(current::get_current))
        .routes(routes!(live::get_live))
        .routes(routes!(extent::get_extent))
        .routes(routes!(events::get_unread))
        .routes(routes!(events::put_seen))
        .routes(routes!(
            notifications::get_site_notifications,
            notifications::put_site_notifications
        ))
        .merge(long_answers());
    OpenApiRouter::default().nest("/v1", v1)
}

/// Those whose answers can be long, more than 2 MB, and are compressed for that reason.
///
/// From the length of a compressed answer, an attacker can guess what is in it (BREACH), if it
/// contains both a secret and something from the request, and if the attacker can make the browser
/// send many requests. Here none of it is true: the answers are numbers and times, and the cookie
/// does not come with requests from other sites. The answers that name users and homes are short,
/// so they are left out all the same. The stream has to stay out in any case: a compressor would
/// hold its events back.
fn long_answers() -> OpenApiRouter<AppState> {
    let worthwhile = DefaultPredicate::new().and(SizeAbove::new(MIN_COMPRESSED_BYTES));
    OpenApiRouter::default()
        .routes(routes!(power::get_power))
        .routes(routes!(energy::get_energy))
        .routes(routes!(summary::get_summary))
        .routes(routes!(periods::get_periods))
        .routes(routes!(events::get_events))
        .layer(CompressionLayer::new().compress_when(worthwhile))
}

/// Everything below `/api`. To be added as a service, because [`Router::nest`] would leave `/api/` to
/// the outer router.
pub(crate) fn router(app: &AppState) -> Router {
    let (router, _) = endpoints().split_for_parts();
    router
        .fallback(async || ErrorCode::NotFound)
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .layer(from_fn_with_state(app.clone(), common_rules))
        .with_state(app.clone())
}

/// The OpenAPI document of the API, as in `crates/server/openapi.json`.
pub fn openapi() -> anyhow::Result<String> {
    let document = OpenApiRouter::with_openapi(Description::openapi())
        .nest("/api", endpoints())
        .into_openapi();
    Ok(document.to_pretty_json()? + "\n")
}

async fn common_rules(State(app): State<AppState>, mut request: Request, next: Next) -> Response {
    let renewed = RenewedCookie::default();
    request.extensions_mut().insert(renewed.clone());
    let answer = async {
        if !origin::is_allowed(request.method(), request.headers()) {
            return ErrorCode::ForbiddenOrigin.into_response();
        }
        // Includes reading the body, which a client could otherwise send for ever.
        match timeout(app.limits.step_timeout, next.run(request)).await {
            Ok(response) => error::with_code(response),
            Err(_) => {
                error!("a request took too long");
                ErrorCode::Unavailable.into_response()
            }
        }
    };
    let mut response = answer.await;
    add_headers(&mut response, renewed.take());
    if let Some(version) = &app.page_version {
        response.headers_mut().insert(PAGE_VERSION, version.clone());
    }
    response
}

fn add_headers(response: &mut Response, renewed: Option<HeaderValue>) {
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    // A handler that sets the cookie itself has replaced or ended the session.
    if let Some(cookie) = renewed
        && !headers.contains_key(header::SET_COOKIE)
    {
        headers.insert(header::SET_COOKIE, cookie);
    }
}

/// The paths of a router with their methods, and nothing for what is no single handler. axum shows them only
/// when it is printed for debugging. If that looks different one day, the tests fail and not the program.
#[cfg(test)]
pub(crate) fn routes_of(router: &Router) -> std::collections::BTreeMap<String, Vec<String>> {
    let text = format!("{router:?}");
    let (handlers, paths) = text.split_once("node: Node { paths: {").unwrap();
    if paths.starts_with('}') {
        return Default::default();
    }
    // Parameters are in braces as well, but every path ends with a quotation mark.
    let (paths, _) = paths.split_once("\"}").unwrap();
    let methods_of = |id: &str| {
        let (_, handler) = handlers.split_once(&format!("{id}: MethodRouter("))?;
        let (_, methods) = handler.split_once("allow_header: ")?;
        let methods = methods.strip_prefix("Bytes(b\"")?.split_once('"')?.0;
        // axum answers HEAD wherever it answers GET.
        let methods = methods.split(',').filter(|method| *method != "HEAD");
        let mut methods: Vec<_> = methods.map(str::to_owned).collect();
        methods.sort();
        Some(methods)
    };
    let paths = paths.split("\", ").map(|entry| {
        let (id, path) = entry.split_once(": \"").unwrap();
        (path.to_owned(), methods_of(id).unwrap_or_default())
    });
    paths.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LoginLimits, accounts};

    /// The table of permissions in `tests/integration/permissions.rs` goes by the document.
    #[tokio::test]
    async fn every_route_is_in_the_description() {
        let app = AppState::without_database(LoginLimits::default());
        let routes = routes_of(&router(&app));
        let document: serde_json::Value = serde_json::from_str(&openapi().unwrap()).unwrap();
        let paths = document["paths"].as_object().unwrap().iter();
        let described = paths.map(|(path, methods)| {
            let mut methods: Vec<_> = methods.as_object().unwrap().keys().collect();
            methods.sort();
            let methods = methods.iter().map(|method| method.to_uppercase());
            (path["/api".len()..].to_owned(), methods.collect())
        });
        assert_eq!(routes, described.collect());
    }

    #[test]
    fn the_committed_description_is_up_to_date() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/openapi.json");
        let committed = std::fs::read_to_string(path).unwrap_or_default();
        assert!(
            committed == openapi().unwrap(),
            "crates/server/openapi.json is out of date. Update it with:\n\
             cargo run -p nichikon-server -- openapi > crates/server/openapi.json"
        );
    }

    #[test]
    fn the_description_has_the_rule_for_new_passwords() {
        let document: serde_json::Value = serde_json::from_str(&openapi().unwrap()).unwrap();
        for name in ["PasswordChange", "PasswordReset", "Acceptance"] {
            let path = format!("/components/schemas/{name}/properties/new_password");
            let field = document.pointer(&path).unwrap();
            assert_eq!(field["minLength"], accounts::MIN_PASSWORD_CHARS, "{name}");
            assert_eq!(field["maxLength"], accounts::MAX_PASSWORD_BYTES, "{name}");
        }
    }

    #[test]
    fn the_description_has_the_longest_name() {
        let document: serde_json::Value = serde_json::from_str(&openapi().unwrap()).unwrap();
        for name in ["NewSite", "SiteName", "NewCredential"] {
            let path = format!("/components/schemas/{name}/properties/name/maxLength");
            assert_eq!(document.pointer(&path).unwrap(), accounts::MAX_NAME_CHARS);
        }
        let note = "/components/schemas/NewInvitation/properties/note/maxLength";
        assert_eq!(document.pointer(note).unwrap(), accounts::MAX_NAME_CHARS);
    }

    #[test]
    fn every_type_that_is_mentioned_is_described() {
        let document: serde_json::Value = serde_json::from_str(&openapi().unwrap()).unwrap();
        let mut open = vec![&document];
        let mut count = 0;
        while let Some(value) = open.pop() {
            if let Some(reference) = value.get("$ref").and_then(|reference| reference.as_str()) {
                let target = reference.strip_prefix('#').unwrap();
                assert!(document.pointer(target).is_some(), "{reference}");
                count += 1;
            }
            open.extend(value.as_array().into_iter().flatten());
            open.extend(
                value
                    .as_object()
                    .into_iter()
                    .flat_map(|object| object.values()),
            );
        }
        assert!(count > 0);
    }

    #[test]
    fn a_cookie_of_the_handler_wins_over_the_renewed_one() {
        let cookies = |own: Option<&'static str>| {
            let mut response = Response::default();
            if let Some(own) = own {
                let own = HeaderValue::from_static(own);
                response.headers_mut().insert(header::SET_COOKIE, own);
            }
            add_headers(&mut response, Some(HeaderValue::from_static("renewed")));
            let cookies = response.headers().get_all(header::SET_COOKIE);
            cookies.iter().cloned().collect::<Vec<_>>()
        };
        assert_eq!(cookies(None), ["renewed"]);
        assert_eq!(cookies(Some("own")), ["own"]);
    }
}
