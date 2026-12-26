//! The pages for browsers. They are files that `web/` has been built into, and are part of the
//! program, so that there is nothing to install beside it and both always fit together.
//!
//! There is a single page, `index.html`. It gets the address and decides what to show, so every
//! address that is no file leads to it.

use std::{collections::HashMap, sync::Arc};

use axum::{
    Router,
    extract::State,
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use sha2::{Digest as _, Sha256};

/// The pages of `web/dist`.
#[cfg(feature = "web")]
pub const FILES: &[File] = include!(concat!(env!("OUT_DIR"), "/web_files.rs"));

/// A file and its compressed copies, where they are smaller. The list is written by `build.rs`.
pub struct File {
    /// Without a slash at the start.
    path: &'static str,
    plain: &'static [u8],
    brotli: Option<&'static [u8]>,
    gzip: Option<&'static [u8]>,
}

const PAGE: &str = "index.html";

/// How the page says which build it is. The build puts it there (`web/build/worker.ts`).
const VERSION: &str = "<meta name=\"version\" content=\"";

/// Runs beside the pages and lets them start without a connection. Browsers look for a new one whenever
/// a page is opened, so it is the way to reach those that have an old one.
const WORKER: &str = "sw.js";

/// A worker that removes itself.
static REMOVE_WORKER: File = File {
    path: WORKER,
    plain: include_bytes!("remove-worker.js"),
    brotli: None,
    gzip: None,
};

/// Vite puts a hash of the content into the names of the files in here.
const HASHED: &str = "assets/";

/// * Everything comes from this server, and nothing is written into the page itself: injected text
///   can neither run nor load anything.
/// * This also forbids `style` attributes in HTML, but not styles that are set by a script through
///   `element.style`. React and ECharts do the latter. Only the text that ECharts writes into its
///   tooltips by default has such attributes, so a chart has to build its tooltip itself.
/// * No other page may show this one in a frame, where it could make users click unknowingly.
const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; object-src 'none'; base-uri 'none'; \
     form-action 'self'; frame-ancestors 'none'";

/// For every answer, also if there is no such file.
const SECURITY_HEADERS: [(HeaderName, &str); 4] = [
    (header::CONTENT_SECURITY_POLICY, CONTENT_SECURITY_POLICY),
    (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    // Not `no-referrer`: with that, some browsers send `Origin: null`, and those that do not send
    // Sec-Fetch-Site could not log in.
    (header::REFERRER_POLICY, "same-origin"),
    (
        HeaderName::from_static("permissions-policy"),
        "camera=(), geolocation=(), microphone=(), payment=(), usb=()",
    ),
];

/// Serves the files for all paths that nothing else is responsible for. Without `has_worker`, browsers
/// lose the service worker that they have.
pub fn router(files: &'static [File], has_worker: bool) -> Router {
    let replaced = (!has_worker).then_some(&REMOVE_WORKER);
    let entries = files.iter().chain(replaced);
    let entries = entries.map(|file| (file.path, Entry::new(file)));
    let pages = Pages(Arc::new(entries.collect()));
    Router::new().fallback(serve).with_state(pages)
}

/// Which build of the pages this is. `None` if the page does not say so.
pub fn version(files: &[File]) -> Option<HeaderValue> {
    let page = files.iter().find(|file| file.path == PAGE)?;
    let (_, rest) = str::from_utf8(page.plain).ok()?.split_once(VERSION)?;
    HeaderValue::from_str(rest.split_once('"')?.0).ok()
}

#[derive(Clone)]
struct Pages(Arc<HashMap<&'static str, Entry>>);

struct Entry {
    file: &'static File,
    etag: HeaderValue,
}

impl Entry {
    fn new(file: &'static File) -> Self {
        // Weak, because the compressed copies have the same one.
        let etag = format!("W/\"{}\"", hex::encode(&Sha256::digest(file.plain)[..16]));
        Self {
            file,
            etag: HeaderValue::try_from(etag).expect("all of it is ASCII"),
        }
    }
}

impl Pages {
    fn find(&self, path: &str) -> Option<&Entry> {
        let path = path.strip_prefix('/')?;
        self.0.get(path).or_else(|| {
            // What looks like a file but is none must not become a page. A browser that still has
            // an old page would take it for a script, and could even store it for a year. No
            // address of the program has a dot in it.
            let is_file = path.starts_with(HASHED)
                || path
                    .rsplit('/')
                    .next()
                    .is_some_and(|name| name.contains('.'));
            // Programs talk there, and they should learn that something is wrong.
            let is_collector = path == "collector" || path.starts_with("collector/");
            (!is_file && !is_collector).then(|| self.0.get(PAGE))?
        })
    }
}

async fn serve(
    State(pages): State<Pages>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    let mut response = if method != Method::GET && method != Method::HEAD {
        (
            StatusCode::METHOD_NOT_ALLOWED,
            [(header::ALLOW, "GET, HEAD")],
        )
            .into_response()
    } else if let Some(entry) = pages.find(uri.path()) {
        answer(entry, &headers)
    } else {
        StatusCode::NOT_FOUND.into_response()
    };
    for (name, value) in SECURITY_HEADERS {
        let value = HeaderValue::from_static(value);
        response.headers_mut().insert(name, value);
    }
    response
}

fn answer(Entry { file, etag }: &Entry, request: &HeaderMap) -> Response {
    let cache = if file.path.starts_with(HASHED) {
        // Another content would have another name.
        "public, max-age=31536000, immutable"
    } else {
        // May be stored, but not used without asking, so that an update is seen at once.
        "no-cache"
    };
    let common = [
        (header::CACHE_CONTROL, HeaderValue::from_static(cache)),
        (header::ETAG, etag.clone()),
        (header::VARY, HeaderValue::from_static("accept-encoding")),
    ];
    if is_known(etag, request) {
        return (StatusCode::NOT_MODIFIED, common).into_response();
    }
    let content_type = [(header::CONTENT_TYPE, content_type(file.path))];
    let copies = [("br", file.brotli), ("gzip", file.gzip)];
    for (encoding, copy) in copies {
        if let Some(copy) = copy
            && accepts(request, encoding)
        {
            let encoding = [(header::CONTENT_ENCODING, encoding)];
            return (common, content_type, encoding, copy).into_response();
        }
    }
    (common, content_type, file.plain).into_response()
}

/// The parts of all headers with this name, which are lists separated by commas.
fn list(headers: &HeaderMap, name: HeaderName) -> impl Iterator<Item = &str> {
    headers
        .get_all(name)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
}

/// Whether the browser already has this content. A proxy on the way may have made a strong tag of
/// the weak one, so that is no difference.
fn is_known(etag: &HeaderValue, request: &HeaderMap) -> bool {
    let etag = etag.to_str().unwrap_or_default();
    list(request, header::IF_NONE_MATCH)
        .any(|tag| tag == "*" || tag.trim_start_matches("W/") == etag.trim_start_matches("W/"))
}

fn accepts(request: &HeaderMap, encoding: &str) -> bool {
    list(request, header::ACCEPT_ENCODING).any(|item| {
        let mut parts = item.split(';').map(str::trim);
        let is_named = parts
            .next()
            .is_some_and(|name| name.eq_ignore_ascii_case(encoding));
        // A weight of zero means "not this one".
        let is_refused = parts
            .filter_map(|part| part.strip_prefix("q="))
            .any(|weight| weight.parse().is_ok_and(|weight: f32| weight == 0.0));
        is_named && !is_refused
    })
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, extension)| extension) {
        Some("css") => "text/css; charset=utf-8",
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("json") => "application/json",
        Some("png") => "image/png",
        Some("svg") => "image/svg+xml",
        Some("txt") => "text/plain; charset=utf-8",
        Some("webmanifest") => "application/manifest+json",
        _ => UNKNOWN_TYPE,
    }
}

const UNKNOWN_TYPE: &str = "application/octet-stream";

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use http_body_util::BodyExt as _;
    use hyper::{Request, http::request::Builder, service::Service as _};
    use hyper_util::service::TowerToHyperService;

    use super::*;

    /// What `build.rs` has made of the directory `tests/web`.
    const EXAMPLE: &[File] = include!(concat!(env!("OUT_DIR"), "/web_example.rs"));

    const INDEX: &str = include_str!("../tests/web/index.html");
    const SCRIPT: &str = "/assets/app-1a2b3c.js";

    /// All that this answers with is a file.
    #[test]
    fn the_pages_have_no_routes_of_their_own() {
        for has_worker in [true, false] {
            assert!(crate::api::routes_of(&router(EXAMPLE, has_worker)).is_empty());
        }
    }

    struct Answer {
        status: u16,
        headers: HeaderMap,
        body: String,
    }

    impl Answer {
        fn header(&self, name: &str) -> Option<&str> {
            self.headers.get(name).map(|value| value.to_str().unwrap())
        }
    }

    async fn send(request: Builder) -> Answer {
        send_to(router(EXAMPLE, true), request).await
    }

    async fn send_to(router: Router, request: Builder) -> Answer {
        let service = TowerToHyperService::new(router);
        let response = service.call(request.body(Body::empty()).unwrap()).await;
        let (head, body) = response.unwrap().into_parts();
        let body = body.collect().await.unwrap().to_bytes();
        let answer = Answer {
            status: head.status.as_u16(),
            headers: head.headers,
            body: String::from_utf8(body.to_vec()).unwrap(),
        };
        // Whatever the answer is.
        let policy = answer.header("content-security-policy").unwrap();
        for part in [
            "default-src 'self';",
            "object-src 'none';",
            "base-uri 'none';",
            "form-action 'self';",
            "frame-ancestors 'none'",
        ] {
            assert!(policy.contains(part), "{part}");
        }
        assert!(!policy.contains("unsafe"));
        assert_eq!(answer.header("x-content-type-options"), Some("nosniff"));
        assert_eq!(answer.header("referrer-policy"), Some("same-origin"));
        assert!(answer.header("permissions-policy").is_some());
        answer
    }

    async fn get(path: &str) -> Answer {
        send(Request::get(path)).await
    }

    #[tokio::test]
    async fn every_address_leads_to_the_page() {
        for path in [
            "/",
            "/login",
            "/sites/1",
            "/sites/1?a=b.c",
            "/a/b/",
            "/apis",
            "/collectors",
        ] {
            let answer = get(path).await;
            assert_eq!(
                (answer.status, answer.body.as_str()),
                (200, INDEX),
                "{path}"
            );
            assert_eq!(
                answer.header("content-type"),
                Some("text/html; charset=utf-8")
            );
            assert_eq!(answer.header("cache-control"), Some("no-cache"));
        }
    }

    #[tokio::test]
    async fn files_are_served_with_their_type() {
        let script = get(SCRIPT).await;
        assert_eq!(
            (script.status, script.body.as_str()),
            (200, "console.log(\"example\");\n")
        );
        assert_eq!(
            script.header("content-type"),
            Some("text/javascript; charset=utf-8")
        );
        assert_eq!(
            script.header("cache-control"),
            Some("public, max-age=31536000, immutable")
        );
        // Its name stays the same when it changes.
        let icon = get("/icon.svg").await;
        assert_eq!(icon.header("content-type"), Some("image/svg+xml"));
        assert_eq!(icon.header("cache-control"), Some("no-cache"));
    }

    #[tokio::test]
    async fn what_is_missing_does_not_become_the_page() {
        for path in [
            "/assets/app-old.js",
            "/assets/",
            "/assets/app",
            "/favicon.ico",
            "/sites/.env",
            "/assets/app-1a2b3c.js.gz",
            "/assets/../index.html",
            "/collector",
            "/collector/v2",
        ] {
            let answer = get(path).await;
            assert_eq!((answer.status, answer.body.as_str()), (404, ""), "{path}");
            assert_eq!(answer.header("cache-control"), None);
        }
    }

    #[tokio::test]
    async fn the_best_copy_that_the_browser_accepts_is_sent() {
        for (path, accepted, encoding) in [
            ("/", "gzip, deflate, br, zstd", Some("br")),
            ("/", "gzip", Some("gzip")),
            ("/", "br;q=0, GZIP;q=0.5", Some("gzip")),
            ("/", "br;q=0.0", None),
            ("/", "identity, brotli", None),
            ("/", "", None),
            // There is no copy in brotli.
            (SCRIPT, "br, gzip", Some("gzip")),
            (SCRIPT, "br", None),
            ("/icon.svg", "br, gzip", None),
        ] {
            let answer = send(Request::get(path).header("accept-encoding", accepted)).await;
            assert_eq!(
                answer.header("content-encoding"),
                encoding,
                "{path} {accepted}"
            );
            assert_eq!(answer.header("vary"), Some("accept-encoding"));
            let name = match encoding {
                Some("br") => "compressed with brotli",
                Some(_) => "compressed with gzip",
                None => "",
            };
            assert!(answer.body.contains(name));
            assert_eq!(answer.body.contains("stands for"), encoding.is_some());
        }
    }

    #[tokio::test]
    async fn what_the_browser_has_is_not_sent_again() {
        let first = get("/").await;
        let etag = first.header("etag").unwrap();
        let strong = etag.strip_prefix("W/").unwrap();
        for known in [etag, strong, "*", &format!("\"other\", {etag}")] {
            let answer = send(Request::get("/sites/1").header("if-none-match", known)).await;
            assert_eq!((answer.status, answer.body.as_str()), (304, ""), "{known}");
            for name in ["etag", "cache-control", "vary"] {
                assert_eq!(answer.header(name), first.header(name));
            }
        }
        for other in ["\"other\"", "", etag.trim_end_matches('"')] {
            let answer = send(Request::get("/").header("if-none-match", other)).await;
            assert_eq!(answer.status, 200, "{other}");
        }
        assert_ne!(get("/icon.svg").await.header("etag"), Some(etag));
    }

    #[tokio::test]
    async fn head_says_the_same_without_the_content() {
        let answer = send(Request::head("/")).await;
        assert_eq!((answer.status, answer.body.as_str()), (200, ""));
        let length = INDEX.len().to_string();
        assert_eq!(answer.header("content-length"), Some(length.as_str()));
        assert_eq!(
            answer.header("content-type"),
            Some("text/html; charset=utf-8")
        );
    }

    #[tokio::test]
    async fn pages_can_only_be_read() {
        for path in ["/", SCRIPT, "/nothing.txt"] {
            let answer = send(Request::post(path)).await;
            assert_eq!(answer.status, 405);
            assert_eq!(answer.header("allow"), Some("GET, HEAD"));
        }
    }

    /// Its name stays the same, so no cache may answer without asking.
    #[tokio::test]
    async fn the_service_worker_can_be_replaced_by_one_that_removes_it() {
        let usual = get("/sw.js").await;
        assert_eq!((usual.status, usual.body.as_str()), (200, "// Example\n"));
        let removing = send_to(router(EXAMPLE, false), Request::get("/sw.js")).await;
        assert_eq!(removing.status, 200);
        assert!(removing.body.contains("unregister()"));
        assert_ne!(removing.header("etag"), usual.header("etag"));
        for answer in [usual, removing] {
            assert_eq!(answer.header("cache-control"), Some("no-cache"));
            assert_eq!(
                answer.header("content-type"),
                Some("text/javascript; charset=utf-8")
            );
        }
        // Nothing else is different.
        let page = send_to(router(EXAMPLE, false), Request::get("/")).await;
        assert_eq!(page.body, INDEX);
    }

    #[test]
    fn the_page_says_which_build_it_is() {
        assert_eq!(version(EXAMPLE).unwrap(), "example-1");
        assert_eq!(version(&[]), None);
        for page in ["", "<meta name=\"version\" content=\"", "<title>1</title>"] {
            let file = File {
                path: PAGE,
                plain: page.as_bytes(),
                brotli: None,
                gzip: None,
            };
            assert_eq!(version(&[file]), None, "{page}");
        }
    }

    /// As the browser writes it in `integrity`.
    #[cfg(feature = "web")]
    fn base64(bytes: &[u8]) -> String {
        const DIGITS: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut text = String::new();
        for part in bytes.chunks(3) {
            let byte = |index| u32::from(*part.get(index).unwrap_or(&0));
            let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
            for index in 0..4 {
                let digit = DIGITS[(bits >> (18 - 6 * index) & 63) as usize];
                text.push(if index <= part.len() {
                    digit.into()
                } else {
                    '='
                });
            }
        }
        text
    }

    /// The real pages, as far as the policy and this module depend on how they are built.
    #[cfg(feature = "web")]
    #[test]
    fn the_real_pages_fit_the_rules() {
        let find = |path: &str| FILES.iter().find(|file| file.path == path);
        let index = str::from_utf8(find(PAGE).unwrap().plain).unwrap();
        for file in FILES {
            assert_ne!(content_type(file.path), UNKNOWN_TYPE, "{}", file.path);
        }
        for script in index.split("<script").skip(1) {
            assert!(script.contains("src=\"/assets/"), "{script}");
        }
        assert!(!index.contains("<style") && !index.contains("style="));
        let mut links = 0;
        for link in index
            .split(['"'])
            .filter(|part| part.starts_with("/assets/"))
        {
            let file = find(&link[1..]).unwrap_or_else(|| panic!("{link}"));
            assert!(file.brotli.is_some() && file.gzip.is_some(), "{link}");
            links += 1;
        }
        assert!(links >= 2);

        // What is needed to install the program, and to start it without a connection.
        let version = version(FILES).unwrap();
        let text = |path| str::from_utf8(find(path).unwrap().plain).unwrap();
        let worker = text(WORKER);
        assert!(worker.contains(version.to_str().unwrap()));
        // Browsers refuse to store a file with another content.
        for file in FILES {
            if file.path.starts_with(HASHED) || ["icon.svg", "icon-tab.svg"].contains(&file.path) {
                let hash = base64(&Sha256::digest(file.plain));
                let entry = format!("\"/{}\":\"sha256-{hash}\"", file.path);
                assert!(worker.contains(&entry), "{entry}");
            }
        }
        let manifest: serde_json::Value =
            serde_json::from_str(text("manifest.webmanifest")).unwrap();
        let icons = manifest["icons"].as_array().unwrap();
        for icon in icons {
            assert!(
                find(&icon["src"].as_str().unwrap()[1..]).is_some(),
                "{icon}"
            );
        }
        assert!(icons.len() >= 3);
        assert!(find("apple-touch-icon.png").is_some());
    }
}
