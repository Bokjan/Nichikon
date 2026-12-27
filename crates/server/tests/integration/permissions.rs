//! Who may do what: every endpoint of the API for every kind of user, as `docs/security.md` has it.
//!
//! [`TABLE`] is the rule. An endpoint that is missing there fails a test, and one that is missing in
//! `openapi.json` fails one in `src/api/mod.rs`.

use std::collections::{BTreeMap, BTreeSet};

use base64::{Engine as _, prelude::BASE64_URL_SAFE_NO_PAD};
use hyper::Request;
use jiff::{Timestamp, ToSpan as _, civil::Date};
use nichikon_protocol::{CollectorMessage, DeviceState, SerialNumber};
use nichikon_server::{
    ServerConfig, SiteId, UserId,
    accounts::{create_collector, create_site, create_user},
    invitations::{self, Scope},
};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tokio::sync::Mutex;

use crate::{
    browser::{PASSWORD, SITES, change_request, request, site_path},
    common::{
        Answer, Connection, Log, Storage, TestServer, TestSite, Values, device_id, device_status,
        hello, minutes,
    },
    push_service::{Browser, HOST, new_key, with_push_service},
};

const API: &str = "/api/v1";
/// A part of every address at the push service.
const SECRET_ADDRESS: &str = "made-up-address";
const DOCUMENT: &str = include_str!("../../openapi.json");

/// What everybody gets: the status of a success, or the code of an error. For short:
///
/// * `login`: 401 `unauthenticated`
/// * `hidden`: 404 `not_found`, as if the home did not exist
/// * `-`: does not depend on a home, so there is no difference to the column before
///
/// `nobody` stands for no session, one that has expired, and one that has ended. `elsewhere` owns another home,
/// and `stranger` sees another one.
const TABLE: &str = "
                                                 nobody  stranger   elsewhere  viewer          owner               admin   admin+viewer
POST    /auth/login                              200     200        -          -               -                   200     -
POST    /auth/logout                             204     204        -          -               -                   204     -
GET     /account                                 login   200        -          -               -                   200     -
POST    /account/password                        login   200        -          -               -                   200     -
DELETE  /account/sessions                        login   200        -          -               -                   200     -
GET     /account/push-subscription               login   200        -          -               -                   200     -
PUT     /account/push-subscription               login   204        -          -               -                   204     -
DELETE  /account/push-subscription               login   204        -          -               -                   204     -
POST    /account/push-subscription/test          login   200        -          -               -                   200     -
POST    /password-resets/lookup                  200     200        -          -               -                   200     -
POST    /password-resets/complete                200     200        -          -               -                   200     -
POST    /invitations/lookup                      200     200        -          -               -                   200     -
POST    /invitations/accept                      login   200        200        already_member  already_member      200     already_member
POST    /invitations/accept (new)                200     200        -          -               -                   200     -

GET     /sites                                   login   200        -          -               -                   200     -
POST    /sites                                   login   201        -          -               -                   201     -
GET     /sites/{id}/current                      login   hidden     hidden     200             200                 hidden  200
GET     /sites/{id}/live                         login   hidden     hidden     200             200                 hidden  200
GET     /sites/{id}/power                        login   hidden     hidden     200             200                 hidden  200
GET     /sites/{id}/energy                       login   hidden     hidden     200             200                 hidden  200
GET     /sites/{id}/summary                      login   hidden     hidden     200             200                 hidden  200
GET     /sites/{id}/periods                      login   hidden     hidden     200             200                 hidden  200
GET     /sites/{id}/extent                       login   hidden     hidden     200             200                 hidden  200
GET     /sites/{id}/events                       login   hidden     hidden     200             200                 hidden  200
GET     /sites/{id}/events/unread                login   hidden     hidden     200             200                 hidden  200
PUT     /sites/{id}/events/seen                  login   hidden     hidden     204             204                 hidden  204
GET     /sites/{id}/weather                      login   hidden     hidden     200             200                 hidden  200
GET     /sites/{id}/notifications                login   hidden     hidden     200             200                 hidden  200
PUT     /sites/{id}/notifications                login   hidden     hidden     204             204                 hidden  204
DELETE  /sites/{id}/membership                   login   hidden     hidden     204             owner_cannot_leave  hidden  204
PATCH   /sites/{id}                              login   hidden     hidden     not_owner       200                 hidden  not_owner
GET     /sites/{id}/settings                     login   hidden     hidden     not_owner       200                 hidden  not_owner
POST    /sites/{id}/collectors                   login   hidden     hidden     not_owner       201                 hidden  not_owner
DELETE  /sites/{id}/collectors/{collector_id}    login   hidden     hidden     not_owner       204                 hidden  not_owner
POST    /sites/{id}/devices                      login   hidden     hidden     not_owner       204                 hidden  not_owner
DELETE  /sites/{id}/devices/{device_id}          login   hidden     hidden     not_owner       204                 hidden  not_owner
GET     /sites/{id}/postal-code                  login   hidden     hidden     not_owner       200                 hidden  not_owner
PUT     /sites/{id}/postal-code                  login   hidden     hidden     not_owner       204                 hidden  not_owner
DELETE  /sites/{id}/postal-code                  login   hidden     hidden     not_owner       204                 hidden  not_owner
GET     /sites/{id}/members                      login   hidden     hidden     not_owner       200                 hidden  not_owner
DELETE  /sites/{id}/members/{user_id}            login   hidden     hidden     not_owner       204                 hidden  not_owner
GET     /sites/{id}/invitations                  login   hidden     hidden     not_owner       200                 hidden  not_owner
POST    /sites/{id}/invitations                  login   hidden     hidden     not_owner       201                 hidden  not_owner
DELETE  /sites/{id}/invitations/{invitation_id}  login   hidden     hidden     not_owner       204                 hidden  not_owner

GET     /admin/users                             login   not_admin  -          -               -                   200     -
POST    /admin/users/{id}/password-reset         login   not_admin  -          -               -                   201     -
GET     /admin/invitations                       login   not_admin  -          -               -                   200     -
POST    /admin/invitations                       login   not_admin  -          -               -                   201     -
DELETE  /admin/invitations/{invitation_id}       login   not_admin  -          -               -                   204     -
";

/// The columns of the table.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    Nobody,
    Stranger,
    Elsewhere,
    Viewer,
    Owner,
    Admin,
    AdminViewer,
}

/// A line of the table.
struct Row {
    method: &'static str,
    /// Below `/api/v1`, as in the document.
    path: &'static str,
    /// Another way to use the same endpoint.
    is_new: bool,
    cells: Vec<&'static str>,
}

impl Row {
    fn expected(&self, role: Role) -> &'static str {
        self.cells[role as usize]
    }

    fn is_of_home(&self) -> bool {
        self.path.starts_with("/sites/{id}")
    }
}

/// Status and code of an error. `None` for a success.
fn refusal(cell: &'static str) -> Option<(u16, &'static str)> {
    Some(match cell {
        "login" => (401, "unauthenticated"),
        "hidden" => (404, "not_found"),
        "not_owner" | "not_admin" => (403, cell),
        "already_member" | "owner_cannot_leave" => (409, cell),
        _ => return None,
    })
}

fn table() -> Vec<Row> {
    let lines = TABLE.trim().lines().skip(1).filter(|line| !line.is_empty());
    lines
        .map(|line| {
            let mut words: Vec<_> = line.split_whitespace().collect();
            let is_new = words[2] == "(new)";
            if is_new {
                words.remove(2);
            }
            let mut cells = Vec::new();
            for cell in &words[2..] {
                cells.push(if *cell == "-" {
                    cells[cells.len() - 1]
                } else {
                    *cell
                });
            }
            assert_eq!(cells.len(), 7, "{line}");
            Row {
                method: words[0],
                path: words[1],
                is_new,
                cells,
            }
        })
        .collect()
}

/// The endpoints of the document: method, path, and what it says about them.
fn documented() -> Vec<(String, String, Value)> {
    let document: Value = serde_json::from_str(DOCUMENT).unwrap();
    let mut endpoints = Vec::new();
    for (path, methods) in document["paths"].as_object().unwrap() {
        let path = path.strip_prefix(API).expect("everything is below it");
        for (method, details) in methods.as_object().unwrap() {
            endpoints.push((method.to_uppercase(), path.to_owned(), details.clone()));
        }
    }
    endpoints
}

#[test]
fn every_endpoint_of_the_document_is_in_the_table() {
    let table = table();
    let in_table: BTreeSet<_> = table
        .iter()
        .map(|row| (row.method.to_owned(), row.path.to_owned()))
        .collect();
    let endpoints = documented();
    let in_document: BTreeSet<_> = endpoints
        .iter()
        .map(|(method, path, _)| (method.clone(), path.clone()))
        .collect();
    assert_eq!(in_table, in_document);
    for (method, path, details) in &endpoints {
        let is_this = |row: &&Row| row.method == method && row.path == path;
        let rows: Vec<_> = table.iter().filter(is_this).collect();
        for cell in rows.iter().flat_map(|row| &row.cells) {
            let (status, code) = match refusal(cell) {
                Some((status, code)) => (status.to_string(), code),
                None => ((*cell).to_owned(), ""),
            };
            let description = details["responses"][&status]["description"].as_str();
            let description = description.unwrap_or_else(|| panic!("{method} {path}: {status}"));
            assert!(description.contains(code), "{method} {path}: {code}");
        }
        // An empty requirement among them stands for no login.
        let is_open = details["security"]
            .as_array()
            .is_some_and(|ways| ways.contains(&json!({})));
        let lets_in = rows.iter().any(|row| row.expected(Role::Nobody) != "login");
        assert_eq!(is_open, lets_in, "{method} {path}");
    }
}

/// Every field that somebody with whom a home is shared can get. Those inside of another one follow after its
/// name. Whoever adds one decides here that it is meant for viewers: how many others there are, for example,
/// is not.
const FIELDS_OF_VIEWERS: &str = "
POST /auth/login
    is_admin password_set_at password_set_with_link username
GET /account
    is_admin password_set_at password_set_with_link username
POST /account/password
    withdrawn_invitations withdrawn_resets
    account: is_admin password_set_at password_set_with_link username
DELETE /account/sessions
    ended
GET /account/push-subscription
    address_hashes server_key
POST /account/push-subscription/test
    result
POST /password-resets/lookup
    username
POST /password-resets/complete
    withdrawn_invitations withdrawn_resets
    account: is_admin password_set_at password_set_with_link username
POST /invitations/lookup
    already_member expires_at invited_by site_name
POST /invitations/accept
    site_id
    account: is_admin password_set_at password_set_with_link username
GET /sites
    sites: id name role shared_by timezone
POST /sites
    id name role shared_by timezone
GET /sites/{id}/current
    grid health_percent
    collector: connection device last_seen_at
    estimate: kind minutes
    reading: age_s battery_power_w chargeable_wh discharge_capacity_wh dischargeable_wh fault
    reading: grid_power_w house_power_w operating_state operation_mode output_restrained pv_power_w
    reading: soc_percent ts
    reading.schedule: charge_start charge_stop discharge_start discharge_stop
    site: id name role shared_by timezone
GET /sites/{id}/live
    data event
    data: age_s battery_power_w chargeable_wh discharge_capacity_wh dischargeable_wh fault grid_power_w
    data: house_power_w operating_state operation_mode output_restrained pv_power_w soc_percent ts
    data: grid health_percent
    data.collector: connection device last_seen_at
    data.estimate: kind minutes
    data.schedule: charge_start charge_stop discharge_start discharge_stop
GET /sites/{id}/power
    battery_power_w dischargeable_wh end grid_power_w house_power_max_w house_power_w pv_power_max_w
    pv_power_w soc_percent start step_s
GET /sites/{id}/energy
    items: bought_wh charged_wh device_replaced discharge_capacity_wh discharged_wh end energy_until
    items: fault_code faulty gap_from has_data house_wh implausible pv_wh resets restrained samples
    items: health_last islanded soc_last sold_wh start
GET /sites/{id}/summary
    efficiency_percent empty_minutes energy_counted_later expected_samples is_partial no_efficiency
    soc_max soc_min
    energy: bought_wh charged_wh device_replaced discharge_capacity_wh discharged_wh end energy_until
    energy: fault_code faulty gap_from has_data house_wh implausible pv_wh resets restrained samples
    energy: health_last islanded soc_last sold_wh start
    house_power_max: at power_w step_s
    pv_power_max: at power_w step_s
GET /sites/{id}/periods
    truncated
    periods: code end kind mode start
GET /sites/{id}/extent
    first_day last_day
GET /sites/{id}/events
    older_before recorded_since truncated
    events: code end ending is_new kind start step_s
    seen: events_at readings_at
GET /sites/{id}/events/unread
    has_new
GET /sites/{id}/weather
    cloud_cover_percent intensity precipitation source
    position: latitude longitude
GET /sites/{id}/notifications
    collector_offline device_not_found fault islanded
";

/// The endpoints of [`FIELDS_OF_VIEWERS`], with their fields.
fn fields_of_viewers() -> BTreeMap<String, BTreeSet<String>> {
    let mut endpoints = BTreeMap::new();
    let mut fields = &mut BTreeSet::new();
    for line in FIELDS_OF_VIEWERS.trim().lines() {
        if let Some(names) = line.strip_prefix("    ") {
            let (outer, names) = names.split_once(": ").unwrap_or(("", names));
            let names = names.split(' ').map(|name| format!("{outer}.{name}"));
            fields.extend(names.map(|name| name.trim_start_matches('.').to_owned()));
        } else {
            fields = endpoints.entry(line.to_owned()).or_default();
        }
    }
    endpoints
}

/// Adds the fields that a schema of the document describes, `name` being where it is used.
fn add_described(document: &Value, schema: &Value, name: &str, fields: &mut BTreeSet<String>) {
    let path = schema["$ref"].as_str().map(|path| &path[1..]);
    let schema = path.map_or(schema, |path| document.pointer(path).unwrap());
    let before = fields.len();
    for kind in ["oneOf", "allOf", "anyOf"] {
        for one in schema[kind].as_array().into_iter().flatten() {
            add_described(document, one, name, fields);
        }
    }
    if schema["items"].is_object() {
        add_described(document, &schema["items"], name, fields);
    }
    for (inner, schema) in schema["properties"].as_object().into_iter().flatten() {
        let inner = format!("{name}.{inner}");
        add_described(document, schema, inner.trim_start_matches('.'), fields);
    }
    if fields.len() == before && !name.is_empty() && schema["type"] != "null" {
        fields.insert(name.to_owned());
    }
}

/// Adds the fields of an answer.
fn add_fields(value: &Value, name: &str, fields: &mut BTreeSet<String>) {
    match value {
        Value::Object(inner) => {
            for (inner, value) in inner {
                let inner = format!("{name}.{inner}");
                add_fields(value, inner.trim_start_matches('.'), fields);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| add_fields(item, name, fields)),
        _ if name.is_empty() => {}
        _ => {
            fields.insert(name.to_owned());
        }
    }
}

/// Also those that are `null` in the other tests, or that depend on what has happened in a home.
#[test]
fn viewers_get_no_other_fields_according_to_the_document() {
    let document: Value = serde_json::from_str(DOCUMENT).unwrap();
    let mut described = BTreeMap::new();
    for row in table().iter().filter(|row| !row.is_new) {
        let method = row.method.to_lowercase();
        let details = &document["paths"][format!("{API}{}", row.path)][method];
        // Whoever has been invited is a viewer from then on.
        if refusal(row.expected(Role::Viewer)).is_some() && row.path != "/invitations/accept" {
            continue;
        }
        for (status, answer) in details["responses"].as_object().unwrap() {
            for content in answer["content"].as_object().into_iter().flatten() {
                if status.starts_with('2') {
                    let fields = described
                        .entry(format!("{} {}", row.method, row.path))
                        .or_insert_with(BTreeSet::new);
                    add_described(&document, &content.1["schema"], "", fields);
                }
            }
        }
    }
    assert_eq!(described, fields_of_viewers());
}

/// So the document is right about them.
fn assert_fields_are_known(row: &Row, answer: &Value) {
    let endpoint = format!("{} {}", row.method, row.path);
    let known = fields_of_viewers().remove(&endpoint).unwrap_or_default();
    let mut fields = BTreeSet::new();
    add_fields(answer, "", &mut fields);
    for field in fields {
        // Something that has fields can be `null`.
        let inside = format!("{field}.");
        let is_known = known.contains(&field) || known.iter().any(|name| name.starts_with(&inside));
        assert!(is_known, "{endpoint} shows {field}");
    }
}

/// Everybody of the example in 4.2 of the design. A and C have homes, B and D belong to their families.
const PEOPLE: [&str; 9] = [
    "nobody", "expired", "ended", "alice", "bob", "carol", "dave", "admin", "erin",
];

/// Readings by which the homes can be told apart, all from yesterday.
struct Home {
    of: TestSite,
    owner: &'static str,
    owner_id: UserId,
    viewers: [&'static str; 2],
    pv_power: u16,
    pv_wh: u32,
    fault_code: u16,
    first_day: Date,
}

/// How somebody is called. Occurs in no other word, so it is found wherever it is shown.
fn name_of(person: &str) -> String {
    format!("{person}-4711")
}

struct World<'a> {
    server: &'a TestServer,
    /// Thousands of requests are sent, and a connection for each of them would use up the ports of the computer.
    connection: Mutex<Connection>,
    users: BTreeMap<&'static str, UserId>,
    /// Nobody but the target of what is done to users.
    guest: UserId,
    homes: [Home; 2],
    /// For which browsers subscribe.
    server_key: String,
    /// `from` and `to` for a day with readings.
    day: String,
}

/// In Tokyo and in Sapporo.
const POSTAL_CODES: [&str; 2] = ["1000001", "0600001"];

/// The device of a home is this one, and its collector has found the one that has 2 more.
const DEVICES: [u8; 2] = [1, 2];

fn serial(device: u8) -> String {
    format!("MADE-UP-{device:04}")
}

impl<'a> World<'a> {
    async fn new(server: &'a TestServer, server_key: String) -> Self {
        let mut users = BTreeMap::new();
        for name in &PEOPLE[3..] {
            let is_admin = ["admin", "erin"].contains(name);
            let user = create_user(&server.pool, &name_of(name), PASSWORD, is_admin).await;
            users.insert(*name, user.unwrap());
        }
        let guest = server.user("guest").await;
        let today = Timestamp::now().in_tz("Asia/Tokyo").unwrap();
        let today = today.date();
        let yesterday = today.yesterday().unwrap();
        let day = format!("from={yesterday}&to={today}");
        let homes = [
            Self::home(server, &users, 0, yesterday).await,
            Self::home(server, &users, 1, yesterday).await,
        ];
        let world = Self {
            server,
            connection: Mutex::new(server.open().await),
            users,
            guest,
            homes,
            server_key,
            day,
        };
        world.restore().await;
        world
    }

    async fn home(
        server: &TestServer,
        users: &BTreeMap<&'static str, UserId>,
        index: usize,
        yesterday: Date,
    ) -> Home {
        let owner = ["alice", "carol"][index];
        let name = ["Home-A", "Home-C"][index];
        let site = create_site(&server.pool, &name_of(owner), name, "Asia/Tokyo").await;
        let site = site.unwrap();
        let collector = create_collector(&server.pool, site, ["Box-A", "Box-C"][index]).await;
        let (collector, token) = collector.unwrap();
        let of = TestSite {
            site,
            collector,
            token,
        };
        let first_day = yesterday - i64::try_from(index).unwrap().days();
        let home = Home {
            of,
            owner,
            owner_id: users[owner],
            viewers: [["bob", "erin"], ["alice", "dave"]][index],
            pv_power: [1111, 2222][index],
            pv_wh: [100, 700][index],
            fault_code: [0x0A0A, 0x0C0C][index],
            first_day,
        };

        let storage = Storage::of(server, &home.of);
        let noon = |day: Date| {
            let noon = day.at(12, 0, 0, 0).in_tz("Asia/Tokyo").unwrap();
            noon.timestamp()
        };
        let values = |wh| Values {
            pv_power: home.pv_power,
            fault: Some(true),
            fault_code: Some(home.fault_code),
            ..Values::counters(wh)
        };
        let mut samples = vec![
            values(1000).at(noon(yesterday)),
            values(1000 + home.pv_wh).at(noon(yesterday) + minutes(1)),
        ];
        if first_day != yesterday {
            samples.insert(0, values(1000).at(noon(first_day)));
        }
        for sample in samples {
            storage.store(&[sample]).await;
        }
        storage.roll_up().await;

        let device = DEVICES[index];
        let CollectorMessage::Hello(mut hello) = hello(Some(device)) else {
            unreachable!()
        };
        hello.serial_number = SerialNumber::new(serial(device).as_bytes());
        hello.product_code = Some(format!("MODEL-{device}"));
        hello.can_switch_device = true;
        let CollectorMessage::Status(mut found) =
            device_status(DeviceState::OtherDeviceFound, Some(device + 2))
        else {
            unreachable!()
        };
        found.serial_number = SerialNumber::new(serial(device + 2).as_bytes());
        found.product_code = Some(format!("MODEL-{}", device + 2));
        let mut client = server.connect(&home.of.token).await;
        client.introduce(&CollectorMessage::Hello(hello)).await;
        client.store(vec![]).await;
        client.send(&CollectorMessage::Status(found)).await;
        client.store(vec![]).await;
        drop(client);
        server.wait_until_offline(site).await;
        home
    }

    async fn request(&self, mut request: Request<String>) -> Answer {
        // This one is refused without it.
        if request.method() == "PUT" && request.uri().path().ends_with("/push-subscription") {
            let page = self.page().parse().unwrap();
            request.headers_mut().entry("origin").or_insert(page);
        }
        let mut connection = self.connection.lock().await;
        if !connection.is_open().await {
            *connection = self.server.open().await;
        }
        Answer::of(connection.request_bytes(request).await)
    }

    async fn send(&self, method: &str, path: &str, cookie: &str, body: Option<Value>) -> Answer {
        self.request(request(method, path, cookie, body)).await
    }

    async fn get(&self, path: &str, cookie: &str) -> Answer {
        self.send("GET", path, cookie, None).await
    }

    /// Everybody has the role from before, whatever has been left or joined, and there is room for new
    /// invitations.
    async fn restore(&self) {
        sqlx::query("DELETE FROM invitations")
            .execute(&self.server.pool)
            .await
            .unwrap();
        for home in &self.homes {
            let site = home.of.site;
            sqlx::query("DELETE FROM site_members WHERE site_id = $1 AND role = 'viewer'")
                .bind(site.0)
                .execute(&self.server.pool)
                .await
                .unwrap();
            for name in home.viewers {
                self.server.add_viewer(site, self.users[name]).await;
            }
        }
        // The first home has something that is new to all of its members, the other one has not.
        for (home, time) in self.homes.iter().zip(["epoch", "now"]) {
            sqlx::query(
                "UPDATE site_members SET readings_seen_at = $2::text::timestamptz WHERE site_id = $1",
            )
            .bind(home.of.site.0)
            .bind(time)
            .execute(&self.server.pool)
            .await
            .unwrap();
        }
        // The homes are far from each other.
        for (home, code) in self.homes.iter().zip(POSTAL_CODES) {
            sqlx::query("UPDATE sites SET postal_code = $2 WHERE id = $1")
                .bind(home.of.site.0)
                .bind(code)
                .execute(&self.server.pool)
                .await
                .unwrap();
        }
        // Everybody wants something else of each home.
        for (home, wants) in self.homes.iter().zip([true, false]) {
            sqlx::query("UPDATE site_members SET notify_fault = $2 WHERE site_id = $1")
                .bind(home.of.site.0)
                .bind(wants)
                .execute(&self.server.pool)
                .await
                .unwrap();
        }
    }

    fn role(&self, person: &str, home: &Home) -> Role {
        let is_viewer = home.viewers.contains(&person);
        match person {
            "nobody" | "expired" | "ended" => Role::Nobody,
            "admin" | "erin" if is_viewer => Role::AdminViewer,
            "admin" | "erin" => Role::Admin,
            _ if person == home.owner => Role::Owner,
            _ if is_viewer => Role::Viewer,
            "alice" | "carol" => Role::Elsewhere,
            _ => Role::Stranger,
        }
    }

    /// What the browser of somebody sends, with a session of its own.
    async fn cookie(&self, person: &str) -> String {
        if person == "nobody" {
            return String::new();
        }
        // Those that are over had all rights in a home.
        let user = self.users.get(person).unwrap_or(&self.users["alice"]);
        let token = nichikon_server::LinkToken::generate().unwrap();
        let cookie = self.server.session(*user, token.expose().to_owned()).await;
        self.subscribe(token.expose()).await;
        let end = match person {
            "expired" => {
                "UPDATE sessions SET last_used_at = now() - interval '91 days'
                 WHERE token_hash = sha256(convert_to($1, 'UTF8'))"
            }
            "ended" => "DELETE FROM sessions WHERE token_hash = sha256(convert_to($1, 'UTF8'))",
            _ => return cookie,
        };
        let done = sqlx::query(end).bind(token.expose());
        let done = done.execute(&self.server.pool).await.unwrap();
        assert_eq!(done.rows_affected(), 1);
        cookie
    }

    /// Has the browser with this session get notifications.
    async fn subscribe(&self, session: &str) {
        let (key, secret) = Browser::new().keys();
        let decode = |text: &str| BASE64_URL_SAFE_NO_PAD.decode(text).unwrap();
        sqlx::query(
            "INSERT INTO push_subscriptions (session_hash, address, address_hash, browser_key, browser_secret,
                                             origin, server_key, registered_at)
             VALUES (sha256(convert_to($1, 'UTF8')), $2, sha256(''), $3, $4, $5, $6, now())",
        )
        .bind(session)
        .bind(format!("https://{HOST}/{SECRET_ADDRESS}/{session}"))
        .bind(decode(&key))
        .bind(decode(&secret))
        .bind(self.page())
        .bind(&self.server_key)
        .execute(&self.server.pool)
        .await
        .unwrap();
    }

    /// The origin of the pages.
    fn page(&self) -> String {
        format!("https://{}", self.server.addr)
    }

    async fn invite(&self, scope: Scope, issuer: UserId, note: &str) -> (i64, String) {
        let mut tx = self.server.pool.begin().await.unwrap();
        let now = Timestamp::now();
        let issued = invitations::issue(&mut tx, scope, issuer, Some(note), now).await;
        let issued = issued.unwrap();
        tx.commit().await.unwrap();
        (issued.id, issued.token.expose().to_owned())
    }

    async fn number(&self, query: &'static str, site: SiteId) -> i64 {
        let number = sqlx::query_scalar(query).bind(site.0);
        number.fetch_one(&self.server.pool).await.unwrap()
    }

    /// Something in a home, or on the server, that a path can name: made anew, since the last one may be gone.
    async fn part(&self, name: &str, home: Option<&Home>) -> i64 {
        let Some(home) = home else {
            return match name {
                "id" => self.guest.0,
                "invitation_id" => self.invite(Scope::Server, self.users["admin"], "x").await.0,
                _ => panic!("{name}"),
            };
        };
        let site = home.of.site;
        match name {
            "collector_id" => {
                // Only so many may be valid.
                sqlx::query("UPDATE collectors SET revoked_at = now() WHERE name = 'spare'")
                    .execute(&self.server.pool)
                    .await
                    .unwrap();
                let collector = create_collector(&self.server.pool, site, "spare").await;
                collector.unwrap().0.0
            }
            "device_id" => {
                let query = "SELECT id FROM devices WHERE site_id = $1 AND released_at IS NULL";
                self.number(query, site).await
            }
            "user_id" => {
                sqlx::query("DELETE FROM site_members WHERE user_id = $1")
                    .bind(self.guest.0)
                    .execute(&self.server.pool)
                    .await
                    .unwrap();
                self.server.add_viewer(site, self.guest).await;
                self.guest.0
            }
            "invitation_id" => self.invite(Scope::Site(site), home.owner_id, "x").await.0,
            _ => panic!("{name}"),
        }
    }

    /// A request that would do what the endpoint is for, if `person` were allowed to.
    async fn fill(&self, row: &Row, home: &Home, person: &str) -> (String, Option<Value>) {
        let mut path = format!("{API}{}", row.path);
        let of_home = row.is_of_home().then_some(home);
        if row.is_of_home() {
            path = path.replacen("{id}", &home.of.site.0.to_string(), 1);
        }
        while let Some(start) = path.find('{') {
            let end = path.find('}').unwrap();
            let part = self.part(&path[start + 1..end], of_home).await;
            path.replace_range(start..=end, &part.to_string());
        }
        let what = row.path.rsplit('/').next().unwrap();
        match (row.method, what) {
            ("GET", "power" | "summary" | "periods") => path += &format!("?{}", self.day),
            ("GET", "energy") => path += &format!("?{}&unit=hour", self.day),
            _ => {}
        }
        let is_known = self.users.contains_key(person);
        let person = if is_known { person } else { "alice" };
        let link = async || {
            let scope = Scope::Site(home.of.site);
            self.invite(scope, home.owner_id, "x").await.1
        };
        let body = match (row.method, row.path) {
            // As the browser of everybody has it, see `subscribe`.
            ("DELETE", "/account/push-subscription") | (_, "/account/push-subscription/test") => {
                Some(json!({"address_hash": hex::encode(Sha256::digest(""))}))
            }
            ("GET" | "DELETE", _) => None,
            (_, "/auth/logout" | "/admin/users/{id}/password-reset") => None,
            (_, "/auth/login") => Some(json!({"username": "guest", "password": PASSWORD})),
            (_, "/account/password") => {
                Some(json!({"current_password": PASSWORD, "new_password": PASSWORD}))
            }
            (_, "/password-resets/lookup" | "/password-resets/complete") => {
                let link = self.server.issue_reset(self.guest, Timestamp::now()).await;
                let mut body = json!({"token": link.unwrap().0.expose()});
                if what == "complete" {
                    body["new_password"] = json!(PASSWORD);
                }
                Some(body)
            }
            (_, "/invitations/lookup") => Some(json!({"token": link().await})),
            (_, "/invitations/accept") if row.is_new => {
                let count = self
                    .number("SELECT count(*) + $1 FROM users", SiteId(0))
                    .await;
                let name = format!("new-{count}");
                Some(json!({"token": link().await, "username": name, "new_password": PASSWORD}))
            }
            (_, "/invitations/accept") => {
                let name = name_of(person);
                Some(json!({"token": link().await, "username": name, "new_password": null}))
            }
            (_, "/account/push-subscription") => {
                let (key, secret) = Browser::new().keys();
                let address = format!("https://{HOST}/{SECRET_ADDRESS}/{key}");
                Some(
                    json!({"address": address, "p256dh": key, "auth": secret, "origin": self.page()}),
                )
            }
            (_, "/sites/{id}/notifications") => Some(
                json!({"fault": true, "islanded": false, "collector_offline": true,
                            "device_not_found": false}),
            ),
            (_, "/sites") => {
                let count = self
                    .number("SELECT count(*) + $1 FROM sites", SiteId(0))
                    .await;
                Some(json!({"name": format!("New {count}"), "timezone": "Asia/Tokyo"}))
            }
            (_, "/sites/{id}") => Some(json!({"name": "Renamed"})),
            (_, "/sites/{id}/events/seen") => {
                let now = Timestamp::now();
                Some(json!({"events_at": now, "readings_at": now}))
            }
            (_, "/sites/{id}/postal-code") => Some(json!({"postal_code": "4600001"})),
            (_, "/sites/{id}/collectors") => Some(json!({"name": "Another"})),
            (_, "/sites/{id}/devices") => {
                let cookie = self.cookie(home.owner).await;
                let settings = site_path(home.of.site, "settings");
                let settings = self.get(&settings, &cookie).await.body;
                let key = &settings["other_device"]["key"];
                assert!(key.is_string(), "{settings}");
                Some(json!({"key": key, "replaces": settings["device"]["id"]}))
            }
            (_, "/sites/{id}/invitations" | "/admin/invitations") => {
                Some(json!({"note": "For a friend"}))
            }
            _ => panic!("{} {} needs a body or none", row.method, row.path),
        };
        (path, body)
    }

    /// Everything that the database knows, by table. Two are the same if nothing has changed.
    async fn contents(&self) -> BTreeMap<String, String> {
        // Collectors write down now and then that they are there.
        let query = "
            SELECT relname::text, md5(query_to_xml(format(
                'SELECT to_jsonb(t) - ''last_seen_at'' AS line FROM %I t ORDER BY 1', relname
            ), true, false, '')::text)
            FROM pg_class
            WHERE relnamespace = 'public'::regnamespace AND relkind IN ('r', 'p')
              AND NOT relispartition";
        let tables: Vec<(String, String)> = sqlx::query_as(query)
            .fetch_all(&self.server.pool)
            .await
            .unwrap();
        assert!(tables.len() > 10);
        tables.into_iter().collect()
    }

    /// Asks for everybody in whose cell there is a refusal, each with a request that would work otherwise, and
    /// checks that nothing has changed.
    async fn assert_refused(&self, row: &Row, home: &Home, people: &[(&str, Role, String)]) {
        let mut requests = Vec::new();
        for (person, role, cookie) in people {
            let Some(refusal) = refusal(row.expected(*role)) else {
                continue;
            };
            let (path, body) = self.fill(row, home, person).await;
            requests.push((person, refusal, path, cookie, body));
        }
        let before = self.contents().await;
        for (person, (status, code), path, cookie, body) in requests {
            let of = home.owner;
            let title = format!("{person} at the home of {of}: {} {path}", row.method);
            let answer = self.send(row.method, &path, cookie, body.clone()).await;
            assert_eq!(
                (answer.status, &answer.body["code"]),
                (status, &json!(code)),
                "{title}"
            );
            answer.assert_error(status, code);
            assert_eq!(answer.header("set-cookie"), None, "{title}");
            // Nor is it told what a number is of, or that it is none.
            if let Some((start, _)) = row.path.rsplit_once('{')
                && start != "/sites/"
            {
                let at = row.path[..start.len()].matches('/').count() + API.matches('/').count();
                let mut parts: Vec<_> = path.split('/').collect();
                parts[at] = "x";
                let path = parts.join("/");
                let answer = self.send(row.method, &path, cookie, body.clone()).await;
                assert_eq!(answer.status, status, "{title}, with x");
                answer.assert_error(status, code);
            }
            // Whether the rest of the request makes sense is not told either. An invitation has to be read
            // before it is known who has to be logged in.
            if row.path.starts_with("/invitations") || status == 409 {
                continue;
            }
            let (path, _) = path.split_once('?').unwrap_or((&path, ""));
            let mut broken = request(row.method, &format!("{path}?from=nonsense"), cookie, None);
            if body.is_some() {
                let json = "application/json".parse().unwrap();
                broken.headers_mut().insert("content-type", json);
                *broken.body_mut() = "nonsense".to_owned();
            }
            let answer = self.request(broken).await;
            assert_eq!(
                (answer.status, &answer.body["code"]),
                (status, &json!(code)),
                "{title}"
            );
        }
        let after = self.contents().await;
        assert_eq!(
            before, after,
            "{} {} has changed something",
            row.method, row.path
        );
    }
}

async fn with_world(test: impl AsyncFnOnce(World<'_>)) {
    let key = new_key();
    let public = key.public();
    let set_up = |config: &mut ServerConfig| config.push_key = Some(key);
    with_push_service(set_up, async |server, _| {
        test(World::new(server, public).await).await;
    })
    .await;
}

#[tokio::test]
async fn everybody_gets_what_the_table_says() {
    with_world(async |world| {
        for (home, is_first) in world.homes.iter().zip([true, false]) {
            for row in table().iter().filter(|row| is_first || row.is_of_home()) {
                world.restore().await;
                let mut people = Vec::new();
                for person in PEOPLE {
                    people.push((person, world.role(person, home), world.cookie(person).await));
                }
                world.assert_refused(row, home, &people).await;
                for (person, role, cookie) in &people {
                    let expected = row.expected(*role);
                    if refusal(expected).is_some() {
                        continue;
                    }
                    world.restore().await;
                    let is_viewer = matches!(role, Role::Viewer | Role::AdminViewer);
                    if row.path.ends_with("/live") {
                        let mut events = world.server.watch(home.of.site, cookie).await;
                        for name in ["state", "reading"] {
                            let event = json!({"event": name, "data": events.expect(name).await});
                            if is_viewer {
                                assert_fields_are_known(row, &event);
                            }
                        }
                        continue;
                    }
                    let (path, body) = world.fill(row, home, person).await;
                    let answer = world.send(row.method, &path, cookie, body).await;
                    let title = format!("{person}: {} {path}: {:?}", row.method, answer.body);
                    assert_eq!(answer.status.to_string(), expected, "{title}");
                    answer.assert_common_headers();
                    if is_viewer && !row.path.starts_with("/admin") {
                        assert_fields_are_known(row, &answer.body);
                    }
                }
            }
        }
    })
    .await;
}

/// What stands for the readings of a home in an answer about them.
fn sign_of(what: &str, body: &Value) -> Value {
    let list = |value: &Value| value.as_array().unwrap().clone();
    match what {
        "current" => body["reading"]["pv_power_w"].clone(),
        "live" => body["pv_power_w"].clone(),
        "power" => {
            let values = list(&body["pv_power_w"]);
            let values: BTreeSet<_> = values.iter().filter_map(Value::as_i64).collect();
            json!(values)
        }
        "energy" => {
            let items = list(&body["items"]);
            let sum: i64 = items.iter().filter_map(|item| item["pv_wh"].as_i64()).sum();
            json!(sum)
        }
        "summary" => body["energy"]["pv_wh"].clone(),
        "periods" => {
            let periods = list(&body["periods"]);
            let codes = periods.iter().filter_map(|period| period["code"].as_i64());
            json!(codes.collect::<BTreeSet<_>>())
        }
        "extent" => body["first_day"].clone(),
        "events" => {
            let codes = list(&body["events"]);
            let codes = codes.iter().filter_map(|event| event["code"].as_i64());
            json!(codes.collect::<BTreeSet<_>>())
        }
        "unread" => body["has_new"].clone(),
        "weather" => body["position"].clone(),
        "notifications" => body["fault"].clone(),
        _ => panic!("{what} has readings"),
    }
}

#[tokio::test]
async fn readings_are_those_of_the_home_that_was_asked_for() {
    with_world(async |world| {
        let [alices, carols] = &world.homes;
        let first_day = |home: &Home| home.first_day.to_string();
        // What is asked for, and what says so in the home of alice and in that of carol.
        let signs = [
            ("current", json!(1111), json!(2222)),
            ("live", json!(1111), json!(2222)),
            ("power", json!([1111]), json!([2222])),
            ("energy", json!(100), json!(700)),
            ("summary", json!(100), json!(700)),
            ("periods", json!([0x0A0A]), json!([0x0C0C])),
            ("extent", json!(first_day(alices)), json!(first_day(carols))),
            ("events", json!([0x0A0A]), json!([0x0C0C])),
            ("unread", json!(true), json!(false)),
            (
                "weather",
                json!({"latitude": 36, "longitude": 140}),
                json!({"latitude": 43, "longitude": 141}),
            ),
            ("notifications", json!(true), json!(false)),
        ];
        let rows = table();
        let shown = rows.iter().filter(|row| {
            row.is_of_home() && row.method == "GET" && row.expected(Role::Viewer) == "200"
        });
        let shown: Vec<_> = shown.collect();
        assert_eq!(shown.len(), signs.len());
        for row in shown {
            let what = row.path.rsplit('/').next().unwrap();
            let (_, at_alice, at_carol) = signs.iter().find(|(name, ..)| *name == what).unwrap();
            for (person, home, expected) in [
                ("alice", alices, at_alice),
                ("bob", alices, at_alice),
                ("erin", alices, at_alice),
                ("carol", carols, at_carol),
                ("dave", carols, at_carol),
                // Sees both, and gets the one that was asked for.
                ("alice", carols, at_carol),
            ] {
                let cookie = world.cookie(person).await;
                let body = if what == "live" {
                    let mut events = world.server.watch(home.of.site, &cookie).await;
                    events.wait_for("reading").await
                } else {
                    let (path, _) = world.fill(row, home, person).await;
                    world.get(&path, &cookie).await.body
                };
                let title = format!("{what} of {} for {person}: {body}", home.owner);
                assert_eq!(&sign_of(what, &body), expected, "{title}");
            }
        }
    })
    .await;
}

/// Where each of these can be read, by whom. The letter is the home that was asked about. Whatever is not
/// here is nowhere: tokens, hashes, what identifies a device to the collectors.
const SEEN: &str = "
serial A        alice: /sites/{id}/settings A
serial C        carol: /sites/{id}/settings C
other serial A  alice: /sites/{id}/settings A
other serial C  carol: /sites/{id}/settings C
model A         alice: /sites/{id}/settings A
model C         carol: /sites/{id}/settings C
postal code A   alice: /sites/{id}/postal-code A
postal code C   carol: /sites/{id}/postal-code C
collector A     alice: /sites/{id}/settings A
collector C     carol: /sites/{id}/settings C
note A          alice: /sites/{id}/invitations A
note C          carol: /sites/{id}/invitations C
note server     admin: /admin/invitations
note server     erin: /admin/invitations
name A          alice: /sites, /sites/{id}/current A, /sites/{id}/settings A
name A          bob: /sites, /sites/{id}/current A
name A          erin: /sites, /sites/{id}/current A
name C          carol: /sites, /sites/{id}/current C, /sites/{id}/settings C
name C          alice: /sites, /sites/{id}/current C
name C          dave: /sites, /sites/{id}/current C
alice           alice: /account, /sites/{id}/invitations A
alice           bob: /sites, /sites/{id}/current A
alice           erin: /sites, /sites/{id}/current A, /admin/users
alice           carol: /sites/{id}/members C
alice           admin: /admin/users
bob             bob: /account
bob             alice: /sites/{id}/members A
bob             admin: /admin/users
bob             erin: /admin/users
carol           carol: /account, /sites/{id}/invitations C
carol           alice: /sites, /sites/{id}/current C
carol           dave: /sites, /sites/{id}/current C
carol           admin: /admin/users
carol           erin: /admin/users
dave            dave: /account
dave            carol: /sites/{id}/members C
dave            admin: /admin/users
dave            erin: /admin/users
erin            erin: /account, /admin/users
erin            alice: /sites/{id}/members A
erin            admin: /admin/users
admin           admin: /account, /admin/users, /admin/invitations
admin           erin: /admin/users, /admin/invitations
";

#[tokio::test]
async fn answers_contain_only_what_the_reader_may_know() {
    let log = Log::capture();
    with_world(async |world| {
        let [alices, carols] = &world.homes;
        let mut secrets = Vec::new();
        let mut marks: Vec<(String, String)> = Vec::new();
        for (letter, code) in ["A", "C"].iter().zip(POSTAL_CODES) {
            marks.push((format!("postal code {letter}"), code.to_owned()));
        }
        for (letter, home, device) in [("A", alices, 1), ("C", carols, 2)] {
            let scope = Scope::Site(home.of.site);
            let note = format!("Note-{letter}");
            secrets.push(world.invite(scope, home.owner_id, &note).await.1);
            secrets.push(home.of.token.expose().to_owned());
            for device in [device, device + 2] {
                let id = device_id(device);
                secrets.push(id.to_string());
            }
            for (what, text) in [
                ("serial", serial(device)),
                ("other serial", serial(device + 2)),
                ("model", format!("MODEL-{device}")),
                ("collector", format!("Box-{letter}")),
                ("note", note),
                ("name", format!("Home-{letter}")),
            ] {
                marks.push((format!("{what} {letter}"), text));
            }
        }
        secrets.push(
            world
                .invite(Scope::Server, world.users["admin"], "Note-S")
                .await
                .1,
        );
        marks.push(("note server".to_owned(), "Note-S".to_owned()));
        let link = world
            .server
            .issue_reset(world.guest, Timestamp::now())
            .await;
        secrets.push(link.unwrap().0.expose().to_owned());
        for name in world.users.keys() {
            marks.push(((*name).to_owned(), name_of(name)));
        }
        let hashes = sqlx::query_scalar::<_, String>("SELECT password_hash FROM users");
        secrets.extend(hashes.fetch_all(&world.server.pool).await.unwrap());

        secrets.push(SECRET_ADDRESS.to_owned());

        let mut seen = BTreeSet::new();
        let mut everything = String::new();
        let rows = table();
        for person in ["alice", "bob", "carol", "dave", "admin", "erin"] {
            let cookie = world.cookie(person).await;
            secrets.push(cookie.split_once('=').unwrap().1.to_owned());
            for (home, letter) in [(alices, " A"), (carols, " C")] {
                let role = world.role(person, home);
                for row in rows.iter().filter(|row| row.method == "GET") {
                    if refusal(row.expected(role)).is_some() {
                        continue;
                    }
                    let text = if row.path.ends_with("/live") {
                        let mut events = world.server.watch(home.of.site, &cookie).await;
                        let state = events.next_text().await.unwrap();
                        state + &events.wait_for("reading").await.to_string()
                    } else {
                        let (path, _) = world.fill(row, home, person).await;
                        world.get(&path, &cookie).await.body.to_string()
                    };
                    let letter = if row.is_of_home() { letter } else { "" };
                    for (name, _) in marks.iter().filter(|(_, mark)| text.contains(mark)) {
                        seen.insert(format!("{name} | {person}: {}{letter}", row.path));
                    }
                    everything += &text;
                }
            }
        }

        let mut expected = BTreeSet::new();
        for line in SEEN.trim().lines() {
            let (start, paths) = line.split_once(": ").unwrap();
            let (name, person) = start.rsplit_once(' ').unwrap();
            for path in paths.split(", ") {
                expected.insert(format!("{} | {person}: {path}", name.trim_end()));
            }
        }
        let more: Vec<_> = seen.difference(&expected).collect();
        let less: Vec<_> = expected.difference(&seen).collect();
        assert!(
            more.is_empty() && less.is_empty(),
            "too much: {more:#?}\nmissing: {less:#?}"
        );

        let log = log.text();
        assert!(!log.is_empty());
        // Serial numbers are for the screen of the owner, and not for whoever reads the log.
        assert!(!log.contains("MADE-UP"));
        // Nor is where they live.
        assert!(POSTAL_CODES.iter().all(|code| !log.contains(code)));
        for text in [everything, log] {
            let text = text.to_lowercase();
            for secret in &secrets {
                assert!(!text.contains(&secret.to_lowercase()), "a secret is shown");
            }
        }
    })
    .await;
}

/// Other ways to write a number, and numbers of nothing.
fn wrong_numbers(number: &str) -> Vec<String> {
    let mut wrong: Vec<_> = ["+", "%2B", "0", "%20", "-"]
        .map(|start| format!("{start}{number}"))
        .to_vec();
    let nothing = ["0", "x", "1.0", "%FF", "999999", "99999999999999999999"];
    wrong.extend(nothing.map(str::to_owned));
    wrong
}

#[tokio::test]
async fn numbers_of_others_look_like_those_of_nothing() {
    with_world(async |world| {
        let ask = async |method: &str, path: &str, cookie: &str, body: Option<Value>| {
            let mut answer = world.send(method, path, cookie, body).await;
            answer.headers.remove("date");
            answer
        };
        let [alices, carols] = &world.homes;
        let (dave, admin) = (world.cookie("dave").await, world.cookie("admin").await);
        // Of a home that exists, asked by somebody who does not see it.
        let hidden = ask("GET", &site_path(alices.of.site, "current"), &dave, None).await;
        hidden.assert_error(404, "not_found");
        let assert_hidden = async |method: &str, path: &str, cookie: &str, body| {
            let answer = ask(method, path, cookie, body).await;
            let got = (answer.status, &answer.body, &answer.headers);
            let expected = (hidden.status, &hidden.body, &hidden.headers);
            assert_eq!(got, expected, "{method} {path}");
        };

        for (home, other) in [(alices, carols), (carols, alices)] {
            let owner = world.cookie(home.owner).await;
            for row in table().iter().filter(|row| row.path.contains('{')) {
                let cookie = if row.is_of_home() { &owner } else { &admin };
                world.restore().await;
                let (path, body) = world.fill(row, home, home.owner).await;
                let before = world.contents().await;
                let path = path.strip_prefix(API).unwrap();
                let (path, query) = path.split_once('?').unwrap_or((path, ""));
                let own: Vec<_> = path.split('/').collect();
                let path_with = |at: usize, number: &str| {
                    let mut parts = own.clone();
                    parts[at] = number;
                    format!("{API}{}?{query}", parts.join("/"))
                };
                let names = row.path.split('/').enumerate();
                let names: Vec<_> = names.filter(|(_, name)| name.starts_with('{')).collect();
                for (at, _) in &names {
                    for wrong in wrong_numbers(own[*at]) {
                        assert_hidden(row.method, &path_with(*at, &wrong), cookie, body.clone())
                            .await;
                    }
                }
                assert_eq!(world.contents().await, before, "{} {path}", row.method);

                // What exists, but in another place: in the other home, on the server, and in no home.
                let (at, name) = *names.last().unwrap();
                let mut foreign = Vec::new();
                if row.is_of_home() && names.len() == 2 {
                    let name = name.trim_matches(['{', '}']);
                    foreign.push(world.part(name, Some(other)).await);
                    match name {
                        "invitation_id" => foreign.push(world.part(name, None).await),
                        "user_id" => foreign.push(world.users["admin"].0),
                        _ => {}
                    }
                } else if name == "{invitation_id}" {
                    foreign.push(world.part("invitation_id", Some(home)).await);
                }
                let before = world.contents().await;
                for number in foreign {
                    let path = path_with(at, &number.to_string());
                    assert_hidden(row.method, &path, cookie, body.clone()).await;
                }
                assert_eq!(world.contents().await, before, "{} {path}", row.method);
            }

            // The device of another home is not one to replace, nor is the one that its collector has found.
            let path = site_path(home.of.site, "devices");
            let settings = async |home: &Home| {
                let cookie = world.cookie(home.owner).await;
                let path = site_path(home.of.site, "settings");
                world.get(&path, &cookie).await.body
            };
            let (own, others) = (settings(home).await, settings(other).await);
            let before = world.contents().await;
            for (key, replaces) in [(&own, &others), (&others, &own), (&others, &others)] {
                let (key, replaces) = (&key["other_device"]["key"], &replaces["device"]["id"]);
                assert!(key.is_string() && replaces.is_i64());
                let body = json!({"key": key, "replaces": replaces});
                let answer = world.send("POST", &path, &owner, Some(body)).await;
                answer.assert_error(409, "device_changed");
            }
            assert_eq!(world.contents().await, before);
        }
    })
    .await;
}

#[tokio::test]
async fn other_web_sites_can_change_nothing() {
    with_world(async |world| {
        let home = &world.homes[0];
        let rows = table();
        let mut changing = 0;
        for (method, path, details) in documented() {
            if method == "GET" {
                continue;
            }
            changing += 1;
            for row in rows
                .iter()
                .filter(|row| row.method == method && row.path == path)
            {
                world.restore().await;
                // Somebody who may do it. The invitation is for somebody who does not see the home yet.
                let person = match path.as_str() {
                    "/sites/{id}/membership" => "bob",
                    "/invitations/accept" => "carol",
                    _ if path.starts_with("/admin") => "admin",
                    _ => "alice",
                };
                let (path, body) = world.fill(row, home, person).await;
                let cookie = world.cookie(person).await;
                let before = world.contents().await;
                let with = |name: &'static str, value: &str| {
                    let mut request = request(&method, &path, &cookie, body.clone());
                    request.headers_mut().insert(name, value.parse().unwrap());
                    request
                };
                for (name, value) in [
                    ("sec-fetch-site", "cross-site"),
                    ("sec-fetch-site", "same-site"),
                    ("origin", "https://other.example"),
                    ("origin", "null"),
                ] {
                    let answer = world.request(with(name, value)).await;
                    assert_eq!(answer.status, 403, "{method} {path}: {name}: {value}");
                    answer.assert_error(403, "forbidden_origin");
                    assert_eq!(answer.header("set-cookie"), None);
                }
                assert_eq!(details["requestBody"].is_object(), body.is_some());
                if body.is_some() {
                    // What a form of another site can send without asking.
                    let answer = world.request(with("content-type", "text/plain")).await;
                    assert_eq!(answer.status, 415, "{method} {path}");
                    answer.assert_error(415, "unsupported_media_type");
                }
                assert_eq!(world.contents().await, before, "{method} {path}");
                // It was only for that.
                let answer = world.request(with("sec-fetch-site", "same-origin")).await;
                assert!((200..300).contains(&answer.status), "{method} {path}");
            }
        }
        assert!(changing > 15);
    })
    .await;
}

#[tokio::test]
async fn whatever_ends_the_access_ends_it_everywhere() {
    with_world(async |world| {
        let server = world.server;
        let [alices, carols] = &world.homes;
        // Who, at which home, with which session, and what they are afterwards.
        let mut ended = Vec::new();
        let mut kept = Vec::new();

        // The owner ends the sharing.
        let (alice, bob) = (world.cookie("alice").await, world.cookie("bob").await);
        let mut events = server.watch(alices.of.site, &bob).await;
        let path = site_path(alices.of.site, &format!("members/{}", world.users["bob"].0));
        assert_eq!(world.send("DELETE", &path, &alice, None).await.status, 204);
        events.end().await;
        ended.push(("bob, removed", alices, Role::Stranger, bob));

        // A viewer leaves. An administrator has no more rights than others in a home.
        for (name, home, role) in [
            ("dave", carols, Role::Stranger),
            ("erin", alices, Role::Admin),
        ] {
            let cookie = world.cookie(name).await;
            let mut events = server.watch(home.of.site, &cookie).await;
            let path = site_path(home.of.site, "membership");
            assert_eq!(world.send("DELETE", &path, &cookie, None).await.status, 204);
            events.end().await;
            ended.push((name, home, role, cookie));
        }

        // The rest ends sessions. Those of the owners are used, who can do most.
        let cookie = world.cookie("alice").await;
        let mut events = server.watch(alices.of.site, &cookie).await;
        assert_eq!(server.logout(&cookie).await.status, 204);
        events.end().await;
        ended.push(("alice, logged out", alices, Role::Nobody, cookie));

        let mut events = server.watch(alices.of.site, &alice).await;
        let own = world.cookie("alice").await;
        let mut own_events = server.watch(alices.of.site, &own).await;
        let path = format!("{API}/account/sessions");
        assert_eq!(world.send("DELETE", &path, &own, None).await.status, 200);
        events.end().await;
        own_events.expect("state").await;
        ended.push(("alice, logged out elsewhere", alices, Role::Nobody, alice));

        let other = world.cookie("alice").await;
        let mut others_events = server.watch(alices.of.site, &other).await;
        let answer = world
            .request(change_request(&own, PASSWORD, PASSWORD))
            .await;
        assert_eq!(answer.status, 200);
        others_events.end().await;
        own_events.end().await;
        ended.push(("alice, new password", alices, Role::Nobody, other));
        ended.push(("alice, new password here", alices, Role::Nobody, own));
        kept.push(answer.cookie().0);

        let cookie = world.cookie("carol").await;
        let mut events = server.watch(carols.of.site, &cookie).await;
        let link = server
            .issue_reset(world.users["carol"], Timestamp::now())
            .await;
        let body = json!({"token": link.unwrap().0.expose(), "new_password": PASSWORD});
        let path = format!("{API}/password-resets/complete");
        let answer = world.send("POST", &path, "", Some(body)).await;
        assert_eq!(answer.status, 200);
        events.end().await;
        ended.push(("carol, reset", carols, Role::Nobody, cookie));
        kept.push(answer.cookie().0);

        // There is no command for this, but each request looks it up.
        let cookie = world.cookie("admin").await;
        let users = format!("{API}/admin/users");
        assert_eq!(world.get(&users, &cookie).await.status, 200);
        sqlx::query("UPDATE users SET is_admin = false WHERE username = $1")
            .bind(name_of("admin"))
            .execute(&server.pool)
            .await
            .unwrap();
        ended.push(("admin, not any more", alices, Role::Stranger, cookie));

        for home in &world.homes {
            let here = ended
                .iter()
                .filter(|(_, at, ..)| at.of.site == home.of.site);
            let people: Vec<_> = here
                .map(|(who, _, role, cookie)| (*who, *role, cookie.clone()))
                .collect();
            for row in &table() {
                world.assert_refused(row, home, &people).await;
            }
        }
        for cookie in kept {
            assert_eq!(world.get(SITES, &cookie).await.status, 200);
        }
    })
    .await;
}

/// What the server answers beside the API.
#[tokio::test]
async fn beside_the_api_there_are_only_collectors_and_pages() {
    with_world(async |world| {
        let server = world.server;
        let [alices, carols] = &world.homes;
        let alice = world.cookie("alice").await;

        // Collectors have a token, and it is good for nothing else.
        let token = format!("Bearer {}", alices.of.token.expose());
        drop(server.try_connect(&token).await.expect("it is let in"));
        let settings = site_path(carols.of.site, "settings");
        let carol = world.cookie("carol").await;
        let path = site_path(
            carols.of.site,
            &format!("collectors/{}", carols.of.collector.0),
        );
        assert_eq!(world.send("DELETE", &path, &carol, None).await.status, 204);
        let session = alice.split_once('=').unwrap().1;
        for wrong in [
            "",
            "Bearer ",
            "Bearer nck_0",
            &format!("Bearer {session}"),
            &format!("Bearer {}", carols.of.token.expose()),
        ] {
            let refused = server.try_connect(wrong).await.err();
            assert_eq!(refused.map(|status| status.as_u16()), Some(401), "{wrong}");
        }
        let collector = "/collector/v1";
        let (head, _) = server
            .request_bytes(request("GET", collector, &alice, None))
            .await;
        assert!(head.status.is_client_error(), "{}", head.status);
        for path in [&settings, &site_path(alices.of.site, "current"), SITES] {
            let mut with_token = request("GET", path, "", None);
            let token = token.parse().unwrap();
            with_token.headers_mut().insert("authorization", token);
            let answer = world.request(with_token).await;
            answer.assert_error(401, "unauthenticated");
        }

        // Pages are the same for everybody, and all that they show comes from the API.
        for path in [
            "/",
            "/login",
            "/admin",
            "/sites/1/settings",
            "/health",
            "/metrics",
        ] {
            let mut answers = Vec::new();
            for cookie in ["", &alice] {
                let (head, body) = server
                    .request_bytes(request("GET", path, cookie, None))
                    .await;
                let expected = if cfg!(feature = "web") { 200 } else { 404 };
                assert_eq!(head.status, expected, "{path}");
                assert!(!head.headers.contains_key("set-cookie"));
                answers.push(body);
            }
            assert_eq!(answers[0], answers[1], "{path}");
        }

        // No other method, and no other path.
        let documented = documented();
        let paths: BTreeSet<_> = documented.iter().map(|(_, path, _)| path).collect();
        for path in paths {
            let known = |method: &str| {
                documented
                    .iter()
                    .any(|(name, of, _)| name == method && of == path)
            };
            let filled = path.replace("{id}", &alices.of.site.0.to_string());
            let filled = filled
                .split('/')
                .map(|part| if part.starts_with('{') { "1" } else { part });
            let filled = format!("{API}{}", filled.collect::<Vec<_>>().join("/"));
            for method in ["GET", "POST", "PUT", "PATCH", "DELETE"] {
                if !known(method) {
                    let answer = world.send(method, &filled, &alice, None).await;
                    assert_eq!(answer.status, 405, "{method} {filled}");
                    answer.assert_error(405, "method_not_allowed");
                }
            }
        }
        for path in [
            "",
            "/",
            "/openapi.json",
            "/health",
            "/admin",
            "/users",
            "/sites/",
        ] {
            for cookie in ["", &alice] {
                let answer = world.get(&format!("{API}{path}"), cookie).await;
                answer.assert_error(404, "not_found");
            }
        }
    })
    .await;
}
