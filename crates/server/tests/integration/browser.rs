//! Plays the part of the browser.

use std::time::Duration;

use http_body_util::BodyExt as _;
use hyper::{HeaderMap, Request, body::Incoming, client::conn::http1, http::request::Builder};
use hyper_util::rt::TokioIo;
use jiff::{SignedDuration, Timestamp};
use nichikon_server::{
    LinkToken, SiteId, UserId,
    accounts::{create_collector, create_site, create_user},
    resets,
};
use serde_json::{Value, json};
use tokio::{net::TcpStream, task::JoinHandle, time::timeout};

use crate::common::{Answer, PATIENCE, TestServer, TestSite};

pub const PASSWORD: &str = "Made-up-password";
pub const LOGIN: &str = "/api/v1/auth/login";
pub const LOGOUT: &str = "/api/v1/auth/logout";
pub const ACCOUNT: &str = "/api/v1/account";
pub const SITES: &str = "/api/v1/sites";
pub const CHANGE: &str = "/api/v1/account/password";

pub fn get(path: &str) -> Builder {
    Request::get(path)
}

pub fn post(path: &str) -> Builder {
    Request::post(path)
}

pub fn login_request(username: &str, password: &str) -> Request<String> {
    post(LOGIN)
        .header("content-type", "application/json")
        .body(json!({"username": username, "password": password}).to_string())
        .unwrap()
}

/// Changes the password of whoever has the cookie, which may be empty.
pub fn change_request(cookie: &str, present: &str, new: &str) -> Request<String> {
    post(CHANGE)
        .header("content-type", "application/json")
        .header("cookie", cookie)
        .body(json!({"current_password": present, "new_password": new}).to_string())
        .unwrap()
}

/// A request with a cookie, which may be empty, and possibly with JSON.
pub fn request(method: &str, path: &str, cookie: &str, body: Option<Value>) -> Request<String> {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("cookie", cookie);
    if body.is_some() {
        request = request.header("content-type", "application/json");
    }
    let body = body.map(|body| body.to_string()).unwrap_or_default();
    request.body(body).unwrap()
}

/// Asserts what is told about a user who is logged in. The password was set at about `time`.
pub fn assert_account(
    account: &Value,
    username: &str,
    is_admin: bool,
    with_link: bool,
    time: Timestamp,
) {
    let set_at = &account["password_set_at"];
    // Exactly this, so that nothing is added without a thought.
    let expected = json!({"username": username, "is_admin": is_admin, "password_set_at": set_at,
                          "password_set_with_link": with_link});
    assert_eq!(account, &expected);
    let set_at: Timestamp = set_at.as_str().unwrap().parse().unwrap();
    assert!(set_at.duration_since(time).abs() < SignedDuration::from_mins(5));
}

impl TestServer {
    /// Issues a link for a new password, as the command does.
    pub async fn issue_reset(
        &self,
        user: UserId,
        time: Timestamp,
    ) -> Result<(LinkToken, Timestamp), resets::IssueError> {
        let mut connection = self.pool.acquire().await.unwrap();
        resets::issue(&mut connection, user, None, time).await
    }

    pub async fn send(
        &self,
        method: &str,
        path: &str,
        cookie: &str,
        body: Option<Value>,
    ) -> Answer {
        self.request(request(method, path, cookie, body)).await
    }

    pub async fn user(&self, name: &str) -> UserId {
        create_user(&self.pool, name, PASSWORD, false)
            .await
            .unwrap()
    }

    pub async fn login(&self, username: &str, password: &str) -> Answer {
        self.request(login_request(username, password)).await
    }

    /// Logs in and returns what the browser sends as `Cookie` from then on.
    pub async fn cookie(&self, username: &str) -> String {
        let answer = self.login(username, PASSWORD).await;
        assert_eq!(answer.status, 200);
        answer.cookie().0
    }

    /// A session without a login.
    pub async fn session(&self, user: UserId, value: String) -> String {
        sqlx::query(
            "INSERT INTO sessions (token_hash, user_id, created_at, last_used_at)
             VALUES (sha256(convert_to($1, 'UTF8')), $2, now(), now())",
        )
        .bind(&value)
        .bind(user.0)
        .execute(&self.pool)
        .await
        .unwrap();
        format!("__Host-nichikon_session={value}")
    }

    pub async fn get(&self, path: &str, cookie: &str) -> Answer {
        let request = get(path).header("cookie", cookie).body(String::new());
        self.request(request.unwrap()).await
    }

    pub async fn logout(&self, cookie: &str) -> Answer {
        let request = post(LOGOUT).header("cookie", cookie).body(String::new());
        self.request(request.unwrap()).await
    }
}

impl Answer {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(|value| value.to_str().unwrap())
    }

    /// The only cookie that is set, and its attributes.
    pub fn cookie(&self) -> (String, String) {
        assert_eq!(self.headers.get_all("set-cookie").iter().count(), 1);
        let text = self.header("set-cookie").unwrap();
        let (cookie, attributes) = text.split_once("; ").unwrap();
        (cookie.to_owned(), attributes.to_owned())
    }

    pub fn assert_error(&self, status: u16, code: &str) {
        assert_eq!((self.status, &self.body), (status, &json!({"code": code})));
        assert_eq!(self.header("content-type"), Some("application/json"));
        self.assert_common_headers();
    }

    pub fn assert_common_headers(&self) {
        assert_eq!(self.header("cache-control"), Some("no-store"));
        assert_eq!(self.header("x-content-type-options"), Some("nosniff"));
        let cors = |name: &hyper::header::HeaderName| name.as_str().starts_with("access-control");
        assert!(!self.headers.keys().any(cors));
    }
}

impl TestServer {
    /// Creates a user with a site and a collector. Returns also the cookie of the user, who is
    /// logged in.
    pub async fn home(&self, user: &str, timezone: &str) -> (TestSite, String) {
        self.user(user).await;
        let site = create_site(&self.pool, user, "Home", timezone)
            .await
            .unwrap();
        let (collector, token) = create_collector(&self.pool, site, "test").await.unwrap();
        let home = TestSite {
            site,
            collector,
            token,
        };
        (home, self.cookie(user).await)
    }

    pub async fn add_viewer(&self, site: SiteId, user: UserId) {
        sqlx::query("INSERT INTO site_members (site_id, user_id, role) VALUES ($1, $2, 'viewer')")
            .bind(site.0)
            .bind(user.0)
            .execute(&self.pool)
            .await
            .unwrap();
    }

    /// Opens the stream of a site.
    pub async fn watch(&self, site: SiteId, cookie: &str) -> Events {
        let stream = TcpStream::connect(self.addr).await.unwrap();
        let (mut sender, connection) = http1::handshake(TokioIo::new(stream)).await.unwrap();
        let connection = tokio::spawn(async move {
            let _ = connection.await;
        });
        let request = get(&site_path(site, "live"))
            .header("host", self.addr.to_string())
            .header("cookie", cookie)
            // As all browsers do. The events have to come as they are anyway.
            .header("accept-encoding", "gzip, br")
            .body(String::new());
        let response = sender.send_request(request.unwrap());
        let response = timeout(PATIENCE, response)
            .await
            .expect("an answer")
            .unwrap();
        assert_eq!(response.status(), 200);
        let (head, body) = response.into_parts();
        Events {
            headers: head.headers,
            body,
            text: String::new(),
            connection,
        }
    }
}

/// The path of something about a site.
pub fn site_path(site: SiteId, what: &str) -> String {
    format!("{SITES}/{}/{what}", site.0)
}

/// A stream of events. The connection is closed when this is dropped.
pub struct Events {
    pub headers: HeaderMap,
    body: Incoming,
    /// What has arrived and has not been looked at.
    text: String,
    connection: JoinHandle<()>,
}

impl Drop for Events {
    fn drop(&mut self) {
        self.connection.abort();
    }
}

impl Events {
    /// The next event as it was sent, or `None` at the end of the stream.
    pub async fn next_text(&mut self) -> Option<String> {
        loop {
            if let Some((event, rest)) = self.text.split_once("\n\n") {
                let event = event.to_owned();
                self.text = rest.to_owned();
                return Some(event);
            }
            let frame = timeout(PATIENCE, self.body.frame()).await;
            let frame = frame.expect("an event or the end")?.unwrap();
            self.text += str::from_utf8(frame.data_ref().unwrap()).unwrap();
        }
    }

    /// Name and data of the next event.
    pub async fn next(&mut self) -> Option<(String, Value)> {
        let text = self.next_text().await?;
        let field = |name: &str| {
            let mut lines = text.lines();
            lines.find_map(|line| line.strip_prefix(name)?.strip_prefix(": "))
        };
        let data = serde_json::from_str(field("data").unwrap()).unwrap();
        Some((field("event").unwrap().to_owned(), data))
    }

    /// The data of the next event, which has to have this name.
    pub async fn expect(&mut self, name: &str) -> Value {
        let (event, data) = self.next().await.expect("the stream goes on");
        assert_eq!(event, name, "{data}");
        data
    }

    /// The next event with this name. Others are skipped.
    pub async fn wait_for(&mut self, name: &str) -> Value {
        loop {
            let (event, data) = self.next().await.expect("the stream goes on");
            if event == name {
                return data;
            }
        }
    }

    /// Checks that nothing arrives for some time.
    pub async fn expect_nothing(&mut self, time: Duration) {
        if let Ok(event) = timeout(time, self.next()).await {
            panic!("got {event:?}");
        }
    }

    /// Waits for the end of the stream.
    pub async fn end(&mut self) {
        let end = async {
            while self.next_text().await.is_some() {}
            (&mut self.connection).await.unwrap();
        };
        // For all of it, since pings can go on for ever.
        let end = timeout(PATIENCE, end).await;
        end.expect("the server ends the stream and closes the connection");
    }
}
