//! What users are told of a home with a notification, from the readings and events in the database to the browser.
//! Every case of what is decided is a unit test in `src/notifier/judge.rs`; here, stops, crashes, failures and
//! push services are real, and only the times are short.
//!
//! A busy computer can take any time for anything. So where something has to happen in time, there is as much as
//! ever needed, and that nothing happens is looked at for a short time only.

use std::{
    cell::Cell,
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};

use jiff::{SignedDuration, Timestamp, civil::Weekday, tz::TimeZone};
use nichikon_protocol::{CollectorMessage, DeviceState};
use nichikon_server::{
    Server, ServerConfig, SiteId, UserId, accounts,
    push::{PushServices, VapidKey},
};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use sqlx::{AssertSqlSafe, PgPool};
use tokio::{
    net::TcpListener,
    runtime::Runtime,
    task::spawn_blocking,
    time::{sleep, timeout},
};

use crate::{
    browser::site_path,
    common::{
        Client, Log, PATIENCE, Storage, TestServer, TestSite, Values, device_status, hello,
        minutes, recent_minute, run_server, status, with_database_url,
    },
    notifications::{PAGE, address},
    push_service::{Behaviour, Browser, Delivery, HOST, PushService, new_key},
};

/// Long enough for many looks at all homes.
const LONG: Duration = Duration::from_millis(600);
/// Longer than any test.
const NEVER: Duration = Duration::from_secs(3600);
/// Longer than any test as well, and short enough for another attempt.
const LATER: Duration = Duration::from_secs(1800);

/// Several servers, one after the other, with the same database, key and push service.
struct Setting {
    url: String,
    key: Arc<VapidKey>,
    service: PushService,
}

impl Setting {
    async fn run(
        &self,
        configure: impl FnOnce(&mut ServerConfig),
        test: impl AsyncFnOnce(&TestServer),
    ) {
        let configure = |config: &mut ServerConfig| {
            self.configure(config);
            configure(config);
        };
        run_server(self.url.clone(), configure, test).await;
    }

    /// Homes are not recorded as offline, although no collector is connected.
    fn configure(&self, config: &mut ServerConfig) {
        config.event_interval = NEVER;
        config.notifications.interval = Duration::from_millis(20);
        config.notifications.first_pause = Duration::from_millis(40);
        // As long as the two readings of `read` are apart.
        config.notifications.over_for = Duration::from_secs(60);
        config.shutdown_timeout = Duration::from_secs(2);
        config.push_key = Some(Arc::clone(&self.key));
        config.push_services = self.service.services(HOST);
    }
}

async fn with_setting(test: impl AsyncFnOnce(&Setting)) {
    with_database_url(async |url| {
        let setting = Setting {
            url,
            key: new_key(),
            service: PushService::start(HOST).await,
        };
        test(&setting).await;
    })
    .await;
}

/// The same for a test with only one server.
async fn with_teller(
    configure: impl FnOnce(&mut ServerConfig),
    test: impl AsyncFnOnce(&TestServer, &PushService),
) {
    with_setting(async |setting| {
        let test = async |server: &TestServer| test(server, &setting.service).await;
        setting.run(configure, test).await;
    })
    .await;
}

/// A browser that is registered.
struct Phone {
    name: String,
    browser: Browser,
    cookie: String,
}

/// What somebody reads.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Shown {
    title: String,
    body: String,
    tag: String,
    navigate: String,
}

impl Phone {
    /// All messages for this browser, in order.
    fn read(&self, deliveries: &[Delivery]) -> Vec<Shown> {
        let target = format!("/send/{}?", self.name);
        let own = deliveries
            .iter()
            .filter(|one| one.target.starts_with(&target));
        let shown = own.map(|delivery| {
            let text = self
                .browser
                .read(&delivery.body)
                .expect("it is for this one");
            let text: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(text["web_push"], 8030);
            let field = |name: &str| text["notification"][name].as_str().unwrap().to_owned();
            assert_eq!(field("lang"), "ja");
            Shown {
                title: field("title"),
                body: field("body"),
                tag: field("tag"),
                navigate: field("navigate"),
            }
        });
        shown.collect()
    }
}

impl TestServer {
    /// Registers a browser of a user, without the time that a login takes.
    async fn phone(&self, user: UserId, name: &str) -> Phone {
        let session = hex::encode(Sha256::digest(name));
        let cookie = self.session(user, session).await;
        self.browser(cookie, name).await
    }

    /// Registers one more browser with a login.
    async fn browser(&self, cookie: String, name: &str) -> Phone {
        let browser = Browser::new();
        let answer = self
            .register_browser(&cookie, &address(name), &browser)
            .await;
        assert_eq!(answer.status, 204);
        Phone {
            name: name.to_owned(),
            browser,
            cookie,
        }
    }

    /// A home with a device, its owner, and a place to store its readings.
    async fn home_of(&self, user: &str, name: &str, zone: &str) -> (Storage, UserId) {
        let owner = self.user(user).await;
        let site = accounts::create_site(&self.pool, user, name, zone)
            .await
            .unwrap();
        let collector = accounts::create_collector(&self.pool, site, "test").await;
        let storage = Storage {
            pool: self.pool.clone(),
            site,
            collector: collector.unwrap().0,
        };
        let device = u8::try_from(site.0).unwrap();
        assert!(storage.bind(recent_minute(-60), device).await);
        (storage, owner)
    }

    /// Somebody else who wants to know everything.
    async fn guest(&self, site: SiteId, name: &str) -> UserId {
        let user = self.user(name).await;
        self.add_viewer(site, user).await;
        sqlx::query(
            "UPDATE site_members
             SET notify_fault = true, notify_islanded = true, notify_collector_offline = true,
                 notify_device_not_found = true
             WHERE user_id = $1",
        )
        .bind(user.0)
        .execute(&self.pool)
        .await
        .unwrap();
        user
    }

    async fn sql(&self, query: &str) {
        let query = sqlx::raw_sql(AssertSqlSafe(query.to_owned()));
        query.execute(&self.pool).await.unwrap();
    }

    async fn rows(&self, what: &str) -> i64 {
        let query = format!("SELECT count(*) FROM {what}");
        let count = sqlx::query_scalar(AssertSqlSafe(query));
        count.fetch_one(&self.pool).await.unwrap()
    }

    /// Waits until there are so many rows.
    async fn wait_for_rows(&self, what: &str, count: i64) {
        let waiting = async {
            while self.rows(what).await != count {
                sleep(Duration::from_millis(10)).await;
            }
        };
        let done = timeout(PATIENCE, waiting).await;
        done.unwrap_or_else(|_| panic!("not {count} of {what}"));
    }

    /// As if the pause after a failure were over.
    async fn try_again(&self) {
        let now =
            "UPDATE push_messages SET next_attempt_at = now() WHERE next_attempt_at IS NOT NULL";
        self.sql(now).await;
    }
}

/// The two newest readings of a home. Those from before are gone, as if time had passed.
async fn read(home: &Storage, values: Values) -> Timestamp {
    read_since(home, &[(1, values)]).await
}

/// The readings of each minute up to now, and the only ones. Each value holds from so many minutes ago until the
/// next one.
async fn read_since(home: &Storage, values: &[(i64, Values)]) -> Timestamp {
    let newest = recent_minute(0);
    let from = values.iter().map(|(ago, _)| *ago).max().unwrap();
    let samples = (0..=from).rev().map(|ago| {
        let mut began = values.iter().filter(|(since, _)| *since >= ago);
        let (_, values) = began.next_back().unwrap();
        values.at(newest - minutes(ago))
    });
    let samples: Vec<_> = samples.collect();
    // A look in between sees no readings, which means nothing.
    for table in ["samples_1m", "site_latest"] {
        sqlx::query(AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE site_id = $1"
        )))
        .bind(home.site.0)
        .execute(&home.pool)
        .await
        .unwrap();
    }
    home.store(&samples).await;
    newest
}

fn faulty() -> Values {
    Values {
        fault: Some(true),
        fault_code: Some(101),
        grid_connection: Some(0),
        ..Values::default()
    }
}

fn islanded() -> Values {
    Values {
        fault: Some(false),
        grid_connection: Some(1),
        ..Values::default()
    }
}

fn well() -> Values {
    Values {
        fault: Some(false),
        grid_connection: Some(0),
        ..Values::default()
    }
}

/// Waits for so many requests to the push service, and takes them.
async fn receive(service: &PushService, count: usize) -> Vec<Delivery> {
    let deliveries = receive_some(service, count).await;
    assert_eq!(deliveries.len(), count);
    deliveries
}

/// The same if there can be more.
async fn receive_some(service: &PushService, count: usize) -> Vec<Delivery> {
    let mut deliveries = Vec::new();
    let waiting = async {
        while deliveries.len() < count {
            deliveries.append(&mut service.take());
            sleep(Duration::from_millis(5)).await;
        }
    };
    let result = timeout(PATIENCE, waiting).await;
    assert!(result.is_ok(), "only {} messages", deliveries.len());
    deliveries
}

async fn receive_nothing(service: &PushService) {
    sleep(LONG).await;
    assert_eq!(service.take().len(), 0);
}

/// 「12月27日（日） 15:20」, written apart from the code of the server.
fn moment(ts: Timestamp, zone: &str) -> String {
    let time = TimeZone::get(zone).unwrap().to_datetime(ts);
    let days = [
        (Weekday::Monday, "月"),
        (Weekday::Tuesday, "火"),
        (Weekday::Wednesday, "水"),
        (Weekday::Thursday, "木"),
        (Weekday::Friday, "金"),
        (Weekday::Saturday, "土"),
        (Weekday::Sunday, "日"),
    ];
    let day = days
        .iter()
        .find(|(day, _)| *day == time.weekday())
        .unwrap()
        .1;
    format!(
        "{}（{day}） {}",
        time.strftime("%-m月%-d日"),
        time.strftime("%-H:%M")
    )
}

const FAULT: &str = "機器に異常が発生しました（コード101）";
const FAULT_OVER: &str = "機器の異常報告がなくなりました";
const ISLANDED: &str = "自立運転に切り替わりました";
const ISLANDED_OVER: &str = "自立運転が終わりました";
const OFFLINE: &str = "コレクターと通信できなくなりました";
const OFFLINE_OVER: &str = "コレクターと通信できるようになりました";
const MISSING: &str = "蓄電システムが応答しなくなりました";
const MISSING_OVER: &str = "蓄電システムが応答するようになりました";

fn titles(shown: &[Shown]) -> Vec<&str> {
    shown.iter().map(|shown| shown.title.as_str()).collect()
}

#[tokio::test]
async fn a_fault_and_its_end_are_told_once_to_those_who_were_there_whatever_restarts() {
    let log = Log::capture();
    with_setting(async |setting| {
        let service = &setting.service;
        let mut before = None;
        setting
            .run(
                |_| {},
                async |server| {
                    let (home, alice) = server.home_of("alice", "Hidden home", "Asia/Tokyo").await;
                    let phone = server.phone(alice, "first").await;
                    // A guest wants nothing unless they have said so.
                    let bob = server.user("bob").await;
                    server.add_viewer(home.site, bob).await;
                    server.phone(bob, "bob").await;
                    read(&home, well()).await;
                    receive_nothing(service).await;

                    let newest = read(&home, faulty()).await;
                    let deliveries = receive(service, 1).await;
                    let ttl: u64 = deliveries[0].headers["ttl"]
                        .to_str()
                        .unwrap()
                        .parse()
                        .unwrap();
                    assert!((86_000..=86_400).contains(&ttl), "{ttl}");
                    let at = moment(newest - minutes(1), "Asia/Tokyo");
                    let expected = Shown {
                        title: FAULT.to_owned(),
                        body: format!("「Hidden home」：{at}の測定で確認しました。"),
                        tag: format!("site-{}-fault", home.site.0),
                        navigate: format!("{PAGE}/sites/{}/notices", home.site.0),
                    };
                    assert_eq!(phone.read(&deliveries), [expected]);
                    server
                        .wait_for_rows("push_messages WHERE next_attempt_at IS NULL", 1)
                        .await;
                    receive_nothing(service).await;
                    before = Some((home.site, home.collector, alice, phone, deliveries));
                },
            )
            .await;
        let (site, collector, alice, phone, start) = before.unwrap();
        setting
            .run(
                |_| {},
                async |server| {
                    let home = Storage {
                        pool: server.pool.clone(),
                        site,
                        collector,
                    };
                    // Whoever comes now is told neither that it goes on nor that it is over.
                    server.phone(alice, "second").await;
                    let carol = server.guest(site, "carol").await;
                    server.phone(carol, "carol").await;
                    read(&home, faulty()).await;
                    receive_nothing(service).await;
                },
            )
            .await;
        setting
            .run(
                |_| {},
                async |server| {
                    let home = Storage {
                        pool: server.pool.clone(),
                        site,
                        collector,
                    };
                    let newest = read(&home, well()).await;
                    let deliveries = receive(service, 1).await;
                    let shown = phone.read(&deliveries);
                    assert_eq!(titles(&shown), [FAULT_OVER]);
                    let at = moment(newest - minutes(1), "Asia/Tokyo");
                    assert_eq!(
                        shown[0].body,
                        format!("「Hidden home」：{at}の測定で確認しました。")
                    );
                    // It takes the place of the start, on the screen and at the push service.
                    assert_eq!(shown[0].tag, phone.read(&start)[0].tag);
                    assert_eq!(deliveries[0].headers["topic"], start[0].headers["topic"]);
                    server.wait_for_rows("push_messages", 0).await;
                    receive_nothing(service).await;
                },
            )
            .await;

        let log = log.text();
        let begun = "telling that something has begun";
        let begun: Vec<_> = log.lines().filter(|line| line.contains(begun)).collect();
        assert!(
            begun.len() == 1 && begun[0].contains("messages=1"),
            "{begun:?}"
        );
        for told in [
            "telling that something is over",
            "notification sent",
            "kind=\"fault\"",
            HOST,
        ] {
            assert!(log.contains(told), "{told}");
        }
        for hidden in ["Hidden", "made%2bup", "機器", "測定"] {
            // Only the statements of this test itself.
            assert!(!log.contains(hidden), "{hidden}");
        }
    })
    .await;
}

#[tokio::test]
async fn what_was_decided_is_sent_after_a_restart() {
    with_setting(async |setting| {
        let service = &setting.service;
        let nobody = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed: SocketAddr = nobody.local_addr().unwrap();
        drop(nobody);
        let mut phone = None;
        let unreachable = |config: &mut ServerConfig| {
            config.push_services = PushServices::made_up([(HOST, closed)], &service.authority);
        };
        setting
            .run(unreachable, async |server| {
                let (home, alice) = server.home_of("alice", "Home", "Asia/Tokyo").await;
                phone = Some(server.phone(alice, "phone").await);
                read(&home, islanded()).await;
                server
                    .wait_for_rows("push_messages WHERE attempts > 1", 1)
                    .await;
                // The home says nothing more, so nothing could be decided anew.
                server.sql("DELETE FROM site_latest").await;
            })
            .await;
        assert_eq!(service.take().len(), 0);
        setting
            .run(
                |_| {},
                async |_| {
                    let deliveries = receive(service, 1).await;
                    assert_eq!(titles(&phone.unwrap().read(&deliveries)), [ISLANDED]);
                    receive_nothing(service).await;
                },
            )
            .await;
    })
    .await;
}

/// The program is gone from one moment to the next, after the push service has got the message.
#[tokio::test]
async fn a_message_is_sent_again_after_a_crash_and_takes_the_place_of_the_first() {
    with_setting(async |setting| {
        let service = &setting.service;
        service.behave(Behaviour::Silence);
        let mut config = ServerConfig::new("127.0.0.1:0".parse().unwrap(), setting.url.clone());
        setting.configure(&mut config);
        let crashing = Runtime::new().unwrap();
        let handle = crashing.handle().clone();
        let bound = spawn_blocking(move || handle.block_on(Server::bind(config))).await;
        let running = bound.unwrap().unwrap();
        let server = TestServer {
            addr: running.local_addr().unwrap(),
            pool: running.pool(),
            hub: running.hub(),
        };
        crashing.spawn(running.run(std::future::pending()));
        let (home, alice) = server.home_of("alice", "Home", "Asia/Tokyo").await;
        let phone = server.phone(alice, "phone").await;
        read(&home, faulty()).await;
        let first = receive(service, 1).await;
        let (site, collector) = (home.site, home.collector);
        drop((home, server));
        crashing.shutdown_background();

        service.behave(Behaviour::status(201));
        setting
            .run(
                |_| {},
                async |server| {
                    let again = receive(service, 1).await;
                    assert_eq!(phone.read(&again), phone.read(&first));
                    assert_eq!(again[0].headers["topic"], first[0].headers["topic"]);
                    receive_nothing(service).await;
                    let home = Storage {
                        pool: server.pool.clone(),
                        site,
                        collector,
                    };
                    read(&home, well()).await;
                    let end = receive(service, 1).await;
                    assert_eq!(titles(&phone.read(&end)), [FAULT_OVER]);
                },
            )
            .await;
    })
    .await;
}

/// What is on its way gets some time, and what waits behind it none.
#[tokio::test]
async fn a_push_service_that_hangs_does_not_hold_up_the_stop() {
    let log = Log::capture();
    with_setting(async |setting| {
        let service = &setting.service;
        service.behave(Behaviour::Silence);
        let stopping = Cell::new(Instant::now());
        let mut phones = Vec::new();
        setting
            .run(
                |_| {},
                async |server| {
                    let (home, alice) = server.home_of("alice", "Home", "Asia/Tokyo").await;
                    for number in 0..6 {
                        phones.push(server.phone(alice, &format!("{number}")).await);
                    }
                    read(&home, faulty()).await;
                    receive(service, 4).await;
                    server.sql("DELETE FROM site_latest").await;
                    stopping.set(Instant::now());
                },
            )
            .await;
        assert!(stopping.get().elapsed() < PATIENCE / 2);
        assert!(!log.text().contains("did not finish in time"));
        service.behave(Behaviour::status(201));
        setting
            .run(
                |_| {},
                async |_| {
                    let deliveries = receive(service, 6).await;
                    for phone in &phones {
                        assert_eq!(titles(&phone.read(&deliveries)), [FAULT]);
                    }
                },
            )
            .await;
    })
    .await;
}

#[tokio::test]
async fn what_cannot_be_written_is_not_decided() {
    with_teller(
        |_| {},
        async |server, service| {
            let (first, alice) = server.home_of("alice", "First", "Asia/Tokyo").await;
            let (second, bob) = server.home_of("bob", "Second", "Asia/Tokyo").await;
            let phones = [server.phone(alice, "a").await, server.phone(bob, "b").await];
            server
                .sql(&format!(
                    "CREATE FUNCTION refuse() RETURNS trigger LANGUAGE plpgsql AS
                     $$ BEGIN RAISE EXCEPTION 'refused'; END $$;
                 CREATE TRIGGER refuse BEFORE INSERT ON push_messages
                     FOR EACH ROW WHEN (NEW.site_id = {}) EXECUTE FUNCTION refuse()",
                    first.site.0
                ))
                .await;
            read(&first, faulty()).await;
            read(&second, faulty()).await;
            // The other home is told of all the same.
            let deliveries = receive(service, 1).await;
            assert_eq!(titles(&phones[1].read(&deliveries)), [FAULT]);
            receive_nothing(service).await;
            assert_eq!(server.rows("told_events").await, 1);
            server.sql("DROP TRIGGER refuse ON push_messages").await;
            let deliveries = receive(service, 1).await;
            assert_eq!(titles(&phones[0].read(&deliveries)), [FAULT]);

            server
                .wait_for_rows("push_messages WHERE next_attempt_at IS NULL", 2)
                .await;
            server
                .sql(
                    "CREATE TRIGGER refuse BEFORE UPDATE ON push_messages
                         FOR EACH ROW WHEN (NEW.is_end) EXECUTE FUNCTION refuse()",
                )
                .await;
            read(&first, well()).await;
            receive_nothing(service).await;
            assert_eq!(server.rows("told_events").await, 2);
            server.sql("DROP TRIGGER refuse ON push_messages").await;
            let deliveries = receive(service, 1).await;
            assert_eq!(titles(&phones[0].read(&deliveries)), [FAULT_OVER]);
        },
    )
    .await;
}

/// It deletes in the other order. If both waited for each other, PostgreSQL would make one of them fail, and that
/// could be the logout.
#[tokio::test]
async fn a_logout_that_is_just_happening_comes_first() {
    with_teller(
        |_| {},
        async |server, service| {
            let (home, alice) = server.home_of("alice", "Home", "Asia/Tokyo").await;
            for name in ["first", "last"] {
                server.phone(alice, name).await;
            }
            let mut outside = server.outside().await;
            let mut run = async |query: &str| {
                let query = sqlx::raw_sql(AssertSqlSafe(query.to_owned()));
                let result = query.execute(&mut outside).await;
                result.expect("the logout does not fail");
            };
            let end = |name: &str| {
                format!(
                    "DELETE FROM sessions WHERE token_hash = (
                         SELECT session_hash FROM push_subscriptions WHERE address LIKE '%/{name}?%')"
                )
            };
            run("BEGIN").await;
            run(&end("last")).await;
            read(&home, faulty()).await;
            // After a second of waiting, PostgreSQL looks whether two wait for each other.
            sleep(Duration::from_millis(1300)).await;
            assert_eq!(server.rows("told_events").await, 0);
            run(&end("first")).await;
            run("COMMIT").await;
            server.wait_for_rows("told_events", 1).await;
            assert_eq!(server.rows("push_messages").await, 0);
            receive_nothing(service).await;
        },
    )
    .await;
}

#[tokio::test]
async fn nobody_is_told_who_may_not_or_does_not_want_to_know_any_more() {
    let configure = |config: &mut ServerConfig| config.notifications.first_pause = LATER;
    with_teller(configure, async |server, service| {
        let (home, _) = server.home_of("owner", "Home", "Asia/Tokyo").await;
        let mut phones = Vec::new();
        for name in ["stays", "logout", "left", "removed", "unwanted", "expired", "key"] {
            let user = server.guest(home.site, name).await;
            phones.push(server.phone(user, name).await);
        }
        let end_all = async || {
            let cookie = |name: &str| {
                let phone = phones.iter().find(|phone| phone.name == name);
                phone.unwrap().cookie.as_str()
            };
            assert_eq!(server.logout(cookie("logout")).await.status, 204);
            let path = site_path(home.site, "membership");
            let left = server.send("DELETE", &path, cookie("left"), None).await;
            assert_eq!(left.status, 204);
            let path = site_path(home.site, "notifications");
            let others = json!({"fault": false, "islanded": true, "collector_offline": true,
                                "device_not_found": true});
            let unwanted = server.send("PUT", &path, cookie("unwanted"), Some(others)).await;
            assert_eq!(unwanted.status, 204);
            server
                .sql(
                    "DELETE FROM site_members WHERE user_id =
                         (SELECT id FROM users WHERE username = 'removed');
                     UPDATE sessions SET last_used_at = now() - interval '91 days' WHERE user_id =
                         (SELECT id FROM users WHERE username = 'expired');
                     UPDATE push_subscriptions SET server_key = 'another'
                     WHERE address LIKE '%/key?%'",
                )
                .await;
        };

        // Between the decision and the sending. The first attempt has failed for all of them.
        service.behave(Behaviour::status(503));
        read(&home, faulty()).await;
        receive(service, 7).await;
        server.wait_for_rows("push_messages WHERE NOT may_have_arrived", 7).await;
        end_all().await;
        service.behave(Behaviour::status(201));
        server.try_again().await;
        let deliveries = receive(service, 1).await;
        assert_eq!(titles(&phones[0].read(&deliveries)), [FAULT]);
        // Nothing is left that could be sent later, when somebody wants it again.
        server.wait_for_rows("push_messages", 1).await;

        // Between the start and the end.
        server
            .sql(
                "INSERT INTO site_members (site_id, user_id, role)
                 SELECT s.id, u.id, 'viewer' FROM sites s, users u WHERE username IN ('left', 'removed');
                 UPDATE site_members SET notify_islanded = true;
                 UPDATE sessions SET last_used_at = now();
                 UPDATE push_subscriptions SET server_key =
                     (SELECT server_key FROM push_subscriptions WHERE address LIKE '%/stays?%')",
            )
            .await;
        let (again, user) = (&phones[1], server.guest(home.site, "again").await);
        let cookie = server.session(user, "ab".repeat(32)).await;
        let answer = server.register_browser(&cookie, &address("logout"), &again.browser).await;
        assert_eq!(answer.status, 204);
        read(&home, islanded()).await;
        // The end of the fault goes to one, and the new start to all.
        let deliveries = receive(service, 8).await;
        assert_eq!(titles(&phones[0].read(&deliveries)), [FAULT_OVER, ISLANDED]);
        for phone in &phones[1..] {
            assert_eq!(titles(&phone.read(&deliveries)), [ISLANDED], "{}", phone.name);
        }
    })
    .await;
}

/// For example with a full disk. Everything can be read then, so the message is found again and again.
#[tokio::test]
async fn a_message_that_cannot_be_written_down_is_not_tried_without_a_pause() {
    let log = Log::capture();
    let configure = |config: &mut ServerConfig| {
        config.notifications.interval = Duration::from_millis(200);
    };
    with_teller(configure, async |server, service| {
        let (home, alice) = server.home_of("alice", "Home", "Asia/Tokyo").await;
        let phone = server.phone(alice, "phone").await;
        server
            .sql(
                "CREATE FUNCTION refuse() RETURNS trigger LANGUAGE plpgsql AS
                     $$ BEGIN RAISE EXCEPTION 'no space left' USING ERRCODE = '53100'; END $$;
                 CREATE TRIGGER refuse BEFORE UPDATE ON push_messages
                     FOR EACH ROW EXECUTE FUNCTION refuse()",
            )
            .await;
        read(&home, faulty()).await;
        let failures = || log.text().matches("cannot prepare a notification").count();
        let start = Instant::now();
        while failures() < 3 {
            assert!(start.elapsed() < PATIENCE);
            sleep(Duration::from_millis(5)).await;
        }
        // The first one comes at once.
        assert!(
            start.elapsed() >= Duration::from_millis(400),
            "{:?}",
            start.elapsed()
        );
        assert_eq!(failures(), 3);
        assert_eq!(service.take().len(), 0);
        server.sql("DROP TRIGGER refuse ON push_messages").await;
        let deliveries = receive(service, 1).await;
        assert_eq!(titles(&phone.read(&deliveries)), [FAULT]);
    })
    .await;
}

/// Whoever waits behind others can lose the permission in that time.
#[tokio::test]
async fn the_permission_is_asked_for_after_the_turn_has_come() {
    with_teller(
        |_| {},
        async |server, service| {
            let (home, alice) = server.home_of("alice", "Home", "Asia/Tokyo").await;
            let mut phones = Vec::new();
            for number in 0..5 {
                phones.push(server.phone(alice, &format!("{number}")).await);
            }
            service.behave(Behaviour::Silence);
            read(&home, faulty()).await;
            let first = receive(service, 4).await;
            let last = phones.iter().find(|phone| phone.read(&first).is_empty());
            let last = last.expect("one waits");
            assert_eq!(server.logout(&last.cookie).await.status, 204);
            service.behave(Behaviour::status(201));
            server
                .wait_for_rows("push_messages WHERE next_attempt_at IS NULL", 4)
                .await;
            receive_nothing(service).await;
        },
    )
    .await;
}

#[tokio::test]
async fn a_start_that_was_not_sent_has_no_end() {
    let configure = |config: &mut ServerConfig| config.notifications.first_pause = LATER;
    with_teller(configure, async |server, service| {
        let (home, alice) = server.home_of("alice", "Home", "Asia/Tokyo").await;
        let phone = server.phone(alice, "phone").await;
        service.behave(Behaviour::status(503));
        read(&home, faulty()).await;
        receive(service, 1).await;
        server
            .wait_for_rows("push_messages WHERE NOT may_have_arrived", 1)
            .await;
        service.behave(Behaviour::status(201));
        read(&home, well()).await;
        server.wait_for_rows("push_messages", 0).await;
        server.wait_for_rows("told_events", 0).await;
        receive_nothing(service).await;

        // This one is on its way when the end is decided. The end waits for it.
        service.behave(Behaviour::Silence);
        read(&home, islanded()).await;
        let start = receive(service, 1).await;
        assert_eq!(titles(&phone.read(&start)), [ISLANDED]);
        read(&home, well()).await;
        server.wait_for_rows("push_messages WHERE is_end", 1).await;
        receive_nothing(service).await;
        service.behave(Behaviour::status(201));
        let end = receive(service, 1).await;
        assert_eq!(titles(&phone.read(&end)), [ISLANDED_OVER]);
        server.wait_for_rows("push_messages", 0).await;
    })
    .await;
}

/// The way out can be blocked without a word, so an attempt can take its whole time without anything being sent.
#[tokio::test]
async fn a_start_that_nobody_can_have_got_has_no_end() {
    with_setting(async |setting| {
        // Takes connections and never says a word, not even for TLS.
        let hanging = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let place = [(HOST, hanging.local_addr().unwrap())];
        let configure = |config: &mut ServerConfig| {
            config.push_services = PushServices::made_up(place, &setting.service.authority)
                .with_timeout(Duration::from_millis(100));
            config.notifications.first_pause = LATER;
        };
        setting
            .run(configure, async |server| {
                let (home, alice) = server.home_of("alice", "Home", "Asia/Tokyo").await;
                server.phone(alice, "phone").await;
                read(&home, faulty()).await;
                server
                    .wait_for_rows(
                        "push_messages WHERE attempts = 1 AND NOT may_have_arrived",
                        1,
                    )
                    .await;
                read(&home, well()).await;
                server.wait_for_rows("told_events", 0).await;
                assert_eq!(server.rows("push_messages").await, 0);
            })
            .await;
    })
    .await;
}

#[tokio::test]
async fn each_home_is_told_of_for_itself() {
    with_teller(
        |_| {},
        async |server, service| {
            let (first, alice) = server.home_of("alice", "自宅", "Asia/Tokyo").await;
            let (second, bob) = server.home_of("bob", "Ferienhaus", "Europe/Berlin").await;
            server.add_viewer(second.site, alice).await;
            server
                .sql(&format!(
                    "UPDATE site_members SET notify_islanded = true WHERE user_id = {}",
                    alice.0
                ))
                .await;
            let phones = [server.phone(alice, "a").await, server.phone(bob, "b").await];
            read(&first, faulty()).await;
            let newest = read(
                &second,
                Values {
                    fault: Some(true),
                    ..islanded()
                },
            )
            .await;
            // Alice has not asked for the faults of the second home.
            let deliveries = receive(service, 4).await;
            let mut shown = phones[0].read(&deliveries);
            shown.sort_by(|one, other| one.tag.cmp(&other.tag));
            assert_eq!(titles(&shown), [FAULT, ISLANDED]);
            assert!(shown[0].body.starts_with("「自宅」："));
            let at = moment(newest, "Europe/Berlin");
            assert_eq!(
                shown[1].body,
                format!("「Ferienhaus」：{at}の測定で確認しました。")
            );
            assert!(
                shown[1]
                    .navigate
                    .ends_with(&format!("/sites/{}/notices", second.site.0))
            );
            assert_eq!(phones[1].read(&deliveries).len(), 2);
            // Only the first one is over.
            read(&first, well()).await;
            let deliveries = receive(service, 1).await;
            assert_eq!(titles(&phones[0].read(&deliveries)), [FAULT_OVER]);
            receive_nothing(service).await;
        },
    )
    .await;
}

#[tokio::test]
async fn a_push_service_that_hangs_holds_up_only_itself() {
    const OTHER: &str = "hanging.example.com";
    with_setting(async |setting| {
        let service = &setting.service;
        // Takes connections and never says a word.
        let hanging = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let places = [
            (HOST, service.address),
            (OTHER, hanging.local_addr().unwrap()),
        ];
        let configure = |config: &mut ServerConfig| {
            // Far longer than anybody waits here for the others.
            config.push_services =
                PushServices::made_up(places, &service.authority).with_timeout(NEVER);
        };
        setting
            .run(configure, async |server| {
                let (home, alice) = server.home_of("alice", "Home", "Asia/Tokyo").await;
                for number in 0..15 {
                    let cookie = server.session(alice, format!("{number:0>64}")).await;
                    let address = address(&number.to_string()).replace(HOST, OTHER);
                    let answer = server
                        .register_browser(&cookie, &address, &Browser::new())
                        .await;
                    assert_eq!(answer.status, 204);
                }
                let phone = server.phone(alice, "phone").await;
                read(&home, faulty()).await;
                let deliveries = receive(service, 1).await;
                assert_eq!(titles(&phone.read(&deliveries)), [FAULT]);
                server
                    .wait_for_rows("push_messages WHERE attempts > 0", 5)
                    .await;
                // Later ones as well.
                read(&home, well()).await;
                let deliveries = receive(service, 1).await;
                assert_eq!(titles(&phone.read(&deliveries)), [FAULT_OVER]);

                // And collectors.
                let other = server.site().await;
                let mut client = online(server, &other, 99).await;
                client
                    .store(vec![Values::default().at(recent_minute(0))])
                    .await;
            })
            .await;
    })
    .await;
}

#[tokio::test]
async fn a_message_is_tried_again_until_it_is_given_up() {
    let log = Log::capture();
    with_teller(
        |_| {},
        async |server, service| {
            let (home, alice) = server.home_of("alice", "Home", "Asia/Tokyo").await;
            let phone = server.phone(alice, "phone").await;
            // The pause is that of the push service, if that is longer.
            let wait = vec![("retry-after", "600".to_owned())];
            service.behave(Behaviour::Answer(429, wait, String::new()));
            read(&home, faulty()).await;
            receive(service, 1).await;
            let paused =
                "push_messages WHERE next_attempt_at >= first_attempt_at + interval '10 minutes'";
            server.wait_for_rows(paused, 1).await;
            // Without one, it is tried again soon.
            service.behave(Behaviour::status(406));
            server.try_again().await;
            receive_some(service, 2).await;
            service.behave(Behaviour::status(201));
            let deliveries = receive(service, 1).await;
            assert_eq!(titles(&phone.read(&deliveries)), [FAULT]);
            server
                .wait_for_rows("push_messages WHERE next_attempt_at IS NULL", 1)
                .await;

            // Refused for good.
            let reason = json!({"reason": "BadJwtToken"}).to_string();
            service.behave(Behaviour::Answer(403, vec![], reason));
            read(&home, well()).await;
            receive(service, 1).await;
            server.wait_for_rows("push_messages", 0).await;
            receive_nothing(service).await;

            // For too long.
            service.behave(Behaviour::status(500));
            read(&home, islanded()).await;
            receive(service, 1).await;
            server
            .sql("UPDATE push_messages SET first_attempt_at = first_attempt_at - interval '1 hour'")
            .await;
            server.wait_for_rows("push_messages", 0).await;
            service.take();
            service.behave(Behaviour::status(201));
            read(&home, well()).await;
            receive_nothing(service).await;

            let log = log.text();
            for told in [
                "status=429",
                "status=406",
                "status=403",
                "BadJwtToken",
                "status=500",
            ] {
                assert!(log.contains(told), "{told}");
            }
            assert_eq!(log.matches("a notification is given up").count(), 2);
        },
    )
    .await;
}

#[tokio::test]
async fn a_message_that_is_too_old_is_given_up() {
    let log = Log::capture();
    let configure = |config: &mut ServerConfig| config.notifications.first_pause = LATER;
    with_teller(configure, async |server, service| {
        let (home, alice) = server.home_of("alice", "Home", "Asia/Tokyo").await;
        let phone = server.phone(alice, "phone").await;
        service.behave(Behaviour::status(503));
        read(&home, faulty()).await;
        receive(service, 1).await;
        server
            .wait_for_rows("push_messages WHERE NOT may_have_arrived", 1)
            .await;
        service.behave(Behaviour::status(201));
        // The push service keeps it only for what is left of the day.
        server
            .sql("UPDATE push_messages SET decided_at = now() - interval '23 hours'")
            .await;
        server.try_again().await;
        let deliveries = receive(service, 1).await;
        let ttl: u64 = deliveries[0].headers["ttl"]
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        assert!((3_000..=3_600).contains(&ttl), "{ttl}");
        assert_eq!(titles(&phone.read(&deliveries)), [FAULT]);

        server
            .wait_for_rows("push_messages WHERE next_attempt_at IS NULL", 1)
            .await;
        service.behave(Behaviour::status(503));
        read(&home, well()).await;
        receive(service, 1).await;
        server
            .wait_for_rows("push_messages WHERE NOT may_have_arrived", 1)
            .await;
        service.behave(Behaviour::status(201));
        server
            .sql("UPDATE push_messages SET decided_at = now() - interval '24 hours'")
            .await;
        server.wait_for_rows("push_messages", 0).await;
        receive_nothing(service).await;
        assert!(log.text().contains("because it is too old"));
    })
    .await;
}

#[tokio::test]
async fn a_browser_that_is_gone_is_removed() {
    with_teller(
        |_| {},
        async |server, service| {
            let (home, alice) = server.home_of("alice", "Home", "Asia/Tokyo").await;
            server.phone(alice, "phone").await;
            service.behave(Behaviour::status(410));
            read(&home, faulty()).await;
            receive(service, 1).await;
            server.wait_for_rows("push_subscriptions", 0).await;
            assert_eq!(server.rows("push_messages").await, 0);
            assert_eq!(server.rows("told_events").await, 1);
            receive_nothing(service).await;
        },
    )
    .await;
}

/// Safari on a Mac and its web app in the Dock have one login, but each its own notifications on the screen.
#[tokio::test]
async fn an_end_goes_only_to_the_browser_that_was_told_of_the_start() {
    with_teller(
        |_| {},
        async |server, service| {
            let (home, alice) = server.home_of("alice", "Home", "Asia/Tokyo").await;
            let first = server.phone(alice, "first").await;
            let second = server.browser(first.cookie.clone(), "second").await;
            read(&home, faulty()).await;
            let start = receive(service, 2).await;
            for phone in [&first, &second] {
                assert_eq!(titles(&phone.read(&start)), [FAULT], "{}", phone.name);
            }
            server
                .wait_for_rows("push_messages WHERE next_attempt_at IS NULL", 2)
                .await;
            // One gets a new address, and still has the start on its screen. Another one comes.
            let third = server.browser(first.cookie.clone(), "third").await;
            let cookie = &first.cookie;
            server
                .renew_browser(cookie, "second", "renewed", &second.browser)
                .await;
            let renewed = Phone {
                name: "renewed".to_owned(),
                ..second
            };
            read(&home, well()).await;
            let end = receive(service, 2).await;
            for phone in [&first, &renewed] {
                assert_eq!(titles(&phone.read(&end)), [FAULT_OVER], "{}", phone.name);
            }
            assert!(third.read(&end).is_empty());
            receive_nothing(service).await;
        },
    )
    .await;
}

fn ten_minutes(config: &mut ServerConfig) {
    config.notifications.over_for = Duration::from_secs(600);
}

#[tokio::test]
async fn what_comes_back_within_ten_minutes_was_never_over() {
    with_teller(ten_minutes, async |server, service| {
        let (home, alice) = server.home_of("alice", "Home", "Asia/Tokyo").await;
        let phone = server.phone(alice, "phone").await;
        read(&home, faulty()).await;
        let start = receive(service, 1).await;
        assert_eq!(titles(&phone.read(&start)), [FAULT]);
        // Over for five minutes, and back.
        read_since(&home, &[(20, faulty()), (5, well())]).await;
        receive_nothing(service).await;
        read_since(&home, &[(20, faulty()), (7, well()), (2, faulty())]).await;
        receive_nothing(service).await;
        // The time counts anew after that.
        read_since(&home, &[(30, well()), (8, faulty()), (6, well())]).await;
        receive_nothing(service).await;
        assert_eq!(server.rows("told_events").await, 1);

        // Over for fifteen minutes, and back. The first minute in which it was over is the one that counts.
        let newest = read_since(&home, &[(20, faulty()), (15, well())]).await;
        let end = phone.read(&receive(service, 1).await);
        assert_eq!(titles(&end), [FAULT_OVER]);
        let at = moment(newest - minutes(15), "Asia/Tokyo");
        assert_eq!(end[0].body, format!("「Home」：{at}の測定で確認しました。"));
        server.wait_for_rows("push_messages", 0).await;
        assert_eq!(server.rows("told_events").await, 0);
        read_since(&home, &[(20, well()), (1, faulty())]).await;
        let start = receive(service, 1).await;
        assert_eq!(titles(&phone.read(&start)), [FAULT]);
    })
    .await;
}

/// The readings about it were sent later, so it is known only now.
#[tokio::test]
async fn an_end_long_ago_has_its_real_time() {
    with_teller(ten_minutes, async |server, service| {
        let (home, alice) = server.home_of("alice", "Home", "Asia/Tokyo").await;
        server
            .sql("UPDATE devices SET bound_at = now() - interval '10 days'")
            .await;
        let phone = server.phone(alice, "phone").await;
        read(&home, islanded()).await;
        receive(service, 1).await;
        let newest = read_since(&home, &[(210, islanded()), (200, well())]).await;
        let end = phone.read(&receive(service, 1).await);
        assert_eq!(titles(&end), [ISLANDED_OVER]);
        let at = moment(newest - minutes(200), "Asia/Tokyo");
        assert_eq!(end[0].body, format!("「Home」：{at}の測定で確認しました。"));
    })
    .await;
}

#[tokio::test]
async fn an_end_that_is_held_back_survives_a_restart_and_is_told_once() {
    with_setting(async |setting| {
        let service = &setting.service;
        let mut before = None;
        setting
            .run(ten_minutes, async |server| {
                let (home, alice) = server.home_of("alice", "Home", "Asia/Tokyo").await;
                let phone = server.phone(alice, "phone").await;
                read(&home, islanded()).await;
                receive(service, 1).await;
                server
                    .wait_for_rows("push_messages WHERE next_attempt_at IS NULL", 1)
                    .await;
                read_since(&home, &[(20, islanded()), (5, well())]).await;
                receive_nothing(service).await;
                before = Some((home.site, home.collector, phone));
            })
            .await;
        let (site, collector, phone) = before.unwrap();
        for is_told in [true, false] {
            setting
                .run(ten_minutes, async |server| {
                    let home = Storage {
                        pool: server.pool.clone(),
                        site,
                        collector,
                    };
                    if is_told {
                        receive_nothing(service).await;
                        assert_eq!(server.rows("told_events").await, 1);
                        read_since(&home, &[(20, islanded()), (10, well())]).await;
                        let end = receive(service, 1).await;
                        assert_eq!(titles(&phone.read(&end)), [ISLANDED_OVER]);
                        server.wait_for_rows("push_messages", 0).await;
                    }
                    receive_nothing(service).await;
                    assert_eq!(server.rows("told_events").await, 0);
                })
                .await;
        }
    })
    .await;
}

#[tokio::test]
async fn an_end_that_is_held_back_is_told_to_nobody_if_all_have_logged_out() {
    with_teller(ten_minutes, async |server, service| {
        let (home, alice) = server.home_of("alice", "Home", "Asia/Tokyo").await;
        let phone = server.phone(alice, "phone").await;
        read(&home, faulty()).await;
        receive(service, 1).await;
        read_since(&home, &[(20, faulty()), (5, well())]).await;
        assert_eq!(server.logout(&phone.cookie).await.status, 204);
        // The same user again, who was not told of the start here.
        let again = server.phone(alice, "again").await;
        receive_nothing(service).await;
        assert_eq!(server.rows("push_messages").await, 0);
        read_since(&home, &[(20, faulty()), (10, well())]).await;
        server.wait_for_rows("told_events", 0).await;
        receive_nothing(service).await;
        read(&home, faulty()).await;
        let start = receive(service, 1).await;
        assert_eq!(titles(&again.read(&start)), [FAULT]);
    })
    .await;
}

/// What was over is not news any more, but it is not lost while nothing new has begun either.
#[tokio::test]
async fn an_end_that_could_not_be_sent_stays_until_something_new_begins() {
    let configure = |config: &mut ServerConfig| config.notifications.first_pause = LATER;
    with_teller(configure, async |server, service| {
        let (home, alice) = server.home_of("alice", "Home", "Asia/Tokyo").await;
        let phone = server.phone(alice, "phone").await;
        for is_back in [false, true] {
            read(&home, islanded()).await;
            let start = receive(service, 1).await;
            assert_eq!(titles(&phone.read(&start)), [ISLANDED]);
            server
                .wait_for_rows("push_messages WHERE next_attempt_at IS NULL", 1)
                .await;
            service.behave(Behaviour::status(503));
            read(&home, well()).await;
            receive(service, 1).await;
            server
                .wait_for_rows("push_messages WHERE is_end AND NOT may_have_arrived", 1)
                .await;
            assert_eq!(server.rows("told_events").await, 0);
            service.behave(Behaviour::status(201));
            let expected = if is_back {
                read(&home, islanded()).await;
                ISLANDED
            } else {
                server.try_again().await;
                ISLANDED_OVER
            };
            let deliveries = receive(service, 1).await;
            assert_eq!(titles(&phone.read(&deliveries)), [expected]);
            server.try_again().await;
            receive_nothing(service).await;
        }
    })
    .await;
}

/// The device of the home is another one now, so nobody will see that the old one is well.
#[tokio::test]
async fn there_is_no_end_for_a_device_that_was_replaced() {
    with_teller(
        |_| {},
        async |server, service| {
            let (home, alice) = server.home_of("alice", "Home", "Asia/Tokyo").await;
            let phone = server.phone(alice, "phone").await;
            read(&home, faulty()).await;
            receive(service, 1).await;
            server
                .wait_for_rows("push_messages WHERE next_attempt_at IS NULL", 1)
                .await;
            home.rebind(recent_minute(-2), 200).await;
            read(&home, well()).await;
            server.wait_for_rows("told_events", 0).await;
            assert_eq!(server.rows("push_messages").await, 0);
            receive_nothing(service).await;
            // It is nothing that has come back.
            read(&home, faulty()).await;
            let deliveries = receive(service, 1).await;
            assert_eq!(titles(&phone.read(&deliveries)), [FAULT]);
        },
    )
    .await;
}

// With real collectors.

/// Time for collectors to come back after a start.
const GRACE: Duration = Duration::from_millis(900);

fn quick(config: &mut ServerConfig) {
    config.event_interval = Duration::from_millis(20);
    config.event_tolerance = Duration::from_millis(100);
    config.live.lost_grace = Duration::from_millis(50);
    config.live.start_grace = GRACE;
    config.notifications.offline_for = Duration::from_millis(500);
    config.notifications.over_for = Duration::from_millis(500);
}

/// The same with so much time to come back that a collector does so in any case.
fn patient(config: &mut ServerConfig) {
    quick(config);
    config.live.start_grace = PATIENCE;
}

/// A collector that is connected and has said that its device answers.
async fn online(server: &TestServer, home: &TestSite, device: u8) -> Client {
    let mut client = server.connect_device(&home.token, device).await;
    client.store(vec![]).await;
    client
}

fn not_found_since(seconds: i64, device: u8) -> CollectorMessage {
    let mut message = device_status(DeviceState::NotFound, Some(device));
    if let CollectorMessage::Status(status) = &mut message {
        status.ts = Timestamp::now() - SignedDuration::from_secs(seconds);
    }
    message
}

async fn offline_since(pool: &PgPool) -> Timestamp {
    let since = "SELECT started_at FROM site_events WHERE kind = 'collector_offline'
                 ORDER BY id DESC LIMIT 1";
    let since: jiff_sqlx::Timestamp = sqlx::query_scalar(since).fetch_one(pool).await.unwrap();
    since.to_jiff()
}

#[tokio::test]
async fn a_collector_that_is_offline_is_told_and_so_is_that_it_is_back() {
    with_setting(async |setting| {
        let service = &setting.service;
        let mut home = None;
        let mut phone = None;
        setting
            .run(quick, async |server| {
                let (new, _) = server.home("alice", "Asia/Tokyo").await;
                phone = Some(server.phone(UserId(1), "phone").await);
                let phone = phone.as_ref().unwrap();
                drop(online(server, &new, 1).await);
                let deliveries = receive(service, 1).await;
                let shown = phone.read(&deliveries);
                assert_eq!(titles(&shown), [OFFLINE]);
                let since = offline_since(&server.pool).await;
                let begins = format!("「Home」：{}から通信できず、", moment(since, "Asia/Tokyo"));
                assert!(shown[0].body.starts_with(&begins), "{}", shown[0].body);
                let told: jiff_sqlx::Timestamp =
                    sqlx::query_scalar("SELECT told_at FROM told_events")
                        .fetch_one(&server.pool)
                        .await
                        .unwrap();
                let waited = told.to_jiff().duration_since(since);
                assert!(waited >= SignedDuration::from_millis(500), "{waited}");
                receive_nothing(service).await;
                home = Some(new);
            })
            .await;
        let (home, phone) = (home.unwrap(), phone.unwrap());
        // It comes back after a stop. What happened before is not known, but that it is back is.
        setting
            .run(patient, async |server| {
                receive_nothing(service).await;
                let _client = online(server, &home, 1).await;
                let shown = phone.read(&receive(service, 1).await);
                assert_eq!(titles(&shown), [OFFLINE_OVER]);
                receive_nothing(service).await;
            })
            .await;
    })
    .await;
}

/// If the internet of the server itself fails, every home looks as if it were offline, and nothing can be sent. When
/// it is back, so are the collectors.
#[tokio::test]
async fn it_is_not_told_that_a_collector_is_offline_while_it_is_there() {
    let configure = |config: &mut ServerConfig| {
        quick(config);
        config.notifications.over_for = NEVER;
    };
    with_teller(configure, async |server, service| {
        let (home, _) = server.home("alice", "Asia/Tokyo").await;
        let phone = server.phone(UserId(1), "phone").await;
        service.behave(Behaviour::status(503));
        drop(online(server, &home, 1).await);
        server
            .wait_for_rows("push_messages WHERE attempts > 0", 1)
            .await;
        let mut client = online(server, &home, 1).await;
        server
            .sql("UPDATE devices SET bound_at = now() - interval '1 day'")
            .await;
        // Only what was on its way when it came back.
        server
            .wait_for_rows("push_messages WHERE NOT may_have_arrived", 1)
            .await;
        sleep(LONG).await;
        service.take();
        service.behave(Behaviour::status(201));
        receive_nothing(service).await;
        assert_eq!(server.rows("told_events").await, 1);
        // The same browser gets everything else.
        client.store(vec![islanded().at(recent_minute(0))]).await;
        let shown = phone.read(&receive(service, 1).await);
        assert_eq!(titles(&shown), [ISLANDED]);
        receive_nothing(service).await;

        // It is away again, so it was never over.
        drop(client);
        let shown = phone.read(&receive(service, 1).await);
        assert_eq!(titles(&shown), [OFFLINE]);
        server
            .wait_for_rows("push_messages WHERE next_attempt_at IS NULL", 2)
            .await;
    })
    .await;
}

/// It can come back while a message waits behind others.
#[tokio::test]
async fn whether_a_collector_is_there_is_asked_after_the_turn_has_come() {
    let configure = |config: &mut ServerConfig| {
        quick(config);
        config.notifications.over_for = NEVER;
    };
    with_teller(configure, async |server, service| {
        let (home, _) = server.home("alice", "Asia/Tokyo").await;
        for number in 0..5 {
            server.phone(UserId(1), &format!("{number}")).await;
        }
        service.behave(Behaviour::Silence);
        drop(online(server, &home, 1).await);
        receive(service, 4).await;
        let _client = online(server, &home, 1).await;
        service.behave(Behaviour::status(201));
        server
            .wait_for_rows("push_messages WHERE next_attempt_at IS NULL", 4)
            .await;
        receive_nothing(service).await;
        assert_eq!(server.rows("push_messages WHERE attempts = 0").await, 1);
    })
    .await;
}

#[tokio::test]
async fn an_offline_collector_that_was_not_told_of_and_stays_is_told_of_to_nobody() {
    with_setting(async |setting| {
        let service = &setting.service;
        let mut home = None;
        service.behave(Behaviour::status(503));
        setting
            .run(quick, async |server| {
                let (new, _) = server.home("alice", "Asia/Tokyo").await;
                server.phone(UserId(1), "phone").await;
                drop(online(server, &new, 1).await);
                server
                    .wait_for_rows("push_messages WHERE attempts > 0", 1)
                    .await;
                home = Some(new);
            })
            .await;
        service.take();
        service.behave(Behaviour::status(201));
        setting
            .run(patient, async |server| {
                // Expected back after a start.
                receive_nothing(service).await;
                assert_eq!(
                    server
                        .rows("push_messages WHERE next_attempt_at <= now()")
                        .await,
                    1
                );
                let _client = online(server, &home.unwrap(), 1).await;
                server.wait_for_rows("told_events", 0).await;
                assert_eq!(server.rows("push_messages").await, 0);
                receive_nothing(service).await;
            })
            .await;
    })
    .await;
}

/// That is what it looks like for every home when the server is started again.
#[tokio::test]
async fn the_time_in_which_the_server_knew_nothing_is_not_told_as_offline() {
    with_setting(async |setting| {
        let service = &setting.service;
        let mut home = None;
        let slow = |config: &mut ServerConfig| {
            quick(config);
            config.notifications.offline_for = NEVER;
        };
        setting
            .run(slow, async |server| {
                let (new, _) = server.home("alice", "Asia/Tokyo").await;
                server.phone(UserId(1), "phone").await;
                drop(online(server, &new, 1).await);
                server
                    .wait_for_rows("site_events WHERE ended_at IS NULL", 1)
                    .await;
                home = Some(new);
            })
            .await;
        // As if it had lasted for nearly long enough, and the server had been stopped for hours then.
        let home = home.unwrap();
        let pool = PgPool::connect(&setting.url).await.unwrap();
        sqlx::raw_sql(
            "UPDATE site_events SET started_at = now() - interval '3 hours 9 minutes';
             UPDATE event_recording SET checked_at = now() - interval '3 hours'",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;
        let configure = |config: &mut ServerConfig| {
            patient(config);
            config.notifications.offline_for = Duration::from_secs(600);
        };
        setting
            .run(configure, async |server| {
                receive_nothing(service).await;
                let _client = online(server, &home, 1).await;
                server
                    .wait_for_rows("site_events WHERE ended_at IS NULL", 0)
                    .await;
                receive_nothing(service).await;
                assert_eq!(server.rows("told_events").await, 0);
            })
            .await;
    })
    .await;
}

/// A collector that comes back for a moment, and one that is back while the server is started again.
#[tokio::test]
async fn a_collector_has_to_stay_before_it_is_told_that_it_is_back() {
    with_setting(async |setting| {
        let service = &setting.service;
        let mut home = None;
        let mut phone = None;
        let slow = |config: &mut ServerConfig| {
            quick(config);
            config.notifications.over_for = NEVER;
        };
        setting
            .run(slow, async |server| {
                let (new, _) = server.home("alice", "Asia/Tokyo").await;
                phone = Some(server.phone(UserId(1), "phone").await);
                drop(online(server, &new, 1).await);
                receive(service, 1).await;
                // Back and away again, so there is a second event.
                let client = online(server, &new, 1).await;
                server
                    .wait_for_rows("site_events WHERE ended_at IS NULL", 0)
                    .await;
                drop(client);
                server
                    .wait_for_rows("site_events WHERE ended_at IS NULL", 1)
                    .await;
                receive_nothing(service).await;
                // Back, and then the server stops.
                let _client = online(server, &new, 1).await;
                server
                    .wait_for_rows("site_events WHERE ended_at IS NULL", 0)
                    .await;
                receive_nothing(service).await;
                assert_eq!(server.rows("told_events").await, 1);
                home = Some(new);
            })
            .await;
        let started = Timestamp::now();
        setting
            .run(patient, async |server| {
                let _client = online(server, &home.unwrap(), 1).await;
                let end = phone.unwrap().read(&receive(service, 1).await);
                assert_eq!(titles(&end), [OFFLINE_OVER]);
                let waited = Timestamp::now().duration_since(started);
                assert!(waited >= SignedDuration::from_millis(500), "{waited}");
                receive_nothing(service).await;
            })
            .await;
    })
    .await;
}

/// Without the database, the server accepts no collector, and does not know either which ones are away.
#[tokio::test]
async fn the_time_in_which_the_database_failed_is_not_told_as_offline() {
    let configure = |config: &mut ServerConfig| {
        quick(config);
        config.notifications.offline_for = Duration::from_secs(600);
    };
    with_teller(configure, async |server, service| {
        let (home, _) = server.home("alice", "Asia/Tokyo").await;
        server.phone(UserId(1), "phone").await;
        drop(online(server, &home, 1).await);
        server
            .wait_for_rows("site_events WHERE ended_at IS NULL", 1)
            .await;
        server
            .sql("ALTER TABLE event_recording RENAME TO elsewhere")
            .await;
        // Longer than a failure that makes no difference.
        sleep(GRACE * 3 / 2).await;
        // As if it had been hours, and the home had just been offline for long enough before. Nobody knows whether
        // it was back in between.
        server
            .sql(
                "UPDATE site_events SET started_at = now() - interval '3 hours 11 minutes';
                 UPDATE elsewhere SET checked_at = now() - interval '3 hours'",
            )
            .await;
        let works_again = Timestamp::now();
        server
            .sql("ALTER TABLE elsewhere RENAME TO event_recording")
            .await;
        // It does not come back in the time that it has for that, so it really is offline.
        receive(service, 1).await;
        let told: jiff_sqlx::Timestamp = sqlx::query_scalar("SELECT told_at FROM told_events")
            .fetch_one(&server.pool)
            .await
            .unwrap();
        let waited = told.to_jiff().duration_since(works_again);
        // The two clocks of the server are not read at quite the same moment.
        let least = SignedDuration::try_from(GRACE * 9 / 10).unwrap();
        assert!(waited >= least, "{waited}");
    })
    .await;
}

#[tokio::test]
async fn a_missing_device_is_told_and_its_end_only_if_it_answers() {
    let configure = |config: &mut ServerConfig| {
        quick(config);
        // No collector is away for as long, but the devices are missing for longer.
        config.event_tolerance = PATIENCE * 2;
        config.notifications.offline_for = PATIENCE * 2;
    };
    with_teller(configure, async |server, service| {
        let (home, _) = server.home("alice", "Asia/Tokyo").await;
        let phone = server.phone(UserId(1), "phone").await;
        // As if it had been there for longer. Nothing can be known about the time before.
        server
            .sql(
                "UPDATE sites SET created_at = now() - interval '1 hour';
                 UPDATE event_recording SET since = now() - interval '1 hour'",
            )
            .await;
        let mut client = online(server, &home, 1).await;
        client.send(&not_found_since(300, 1)).await;
        let shown = phone.read(&receive(service, 1).await);
        assert_eq!(titles(&shown), [MISSING]);
        assert!(
            shown[0].body.contains("から応答がなく、"),
            "{}",
            shown[0].body
        );

        // Another device is found. That ends what is recorded, but this one has not answered.
        client
            .send(&device_status(DeviceState::OtherDeviceFound, Some(3)))
            .await;
        server
            .wait_for_rows("site_events WHERE ended_at IS NULL", 0)
            .await;
        receive_nothing(service).await;
        client
            .send(&device_status(DeviceState::Found, Some(1)))
            .await;
        let shown = phone.read(&receive(service, 1).await);
        assert_eq!(titles(&shown), [MISSING_OVER]);

        // It is missing again, and then the home gives it up.
        server.wait_for_rows("told_events", 0).await;
        client.send(&not_found_since(300, 1)).await;
        let shown = phone.read(&receive(service, 1).await);
        assert_eq!(titles(&shown), [MISSING]);
        accounts::release_device(&server.pool, Timestamp::now(), home.site)
            .await
            .unwrap();
        server
            .wait_for_rows("site_events WHERE ended_at IS NULL", 0)
            .await;
        server.wait_for_rows("told_events", 0).await;
        client.send(&status(DeviceState::NotFound)).await;
        receive_nothing(service).await;
    })
    .await;
}

/// It is recorded as missing, but nobody has ever had it. What else there is to tell of the home is told.
#[tokio::test]
async fn a_device_that_a_home_never_had_is_not_told_as_missing() {
    let log = Log::capture();
    with_teller(quick, async |server, service| {
        let (home, _) = server.home("alice", "Asia/Tokyo").await;
        let phone = server.phone(UserId(1), "phone").await;
        let connect = async || {
            let mut client = server.connect(&home.token).await;
            client.introduce(&hello(None)).await;
            client.send(&status(DeviceState::NotFound)).await;
            client
        };
        let client = connect().await;
        server
            .wait_for_rows(
                "site_events WHERE kind = 'device_not_found' AND ended_at IS NULL",
                1,
            )
            .await;
        // Longer than it takes until a missing device is told.
        receive_nothing(service).await;
        drop(client);
        let shown = phone.read(&receive(service, 1).await);
        assert_eq!(titles(&shown), [OFFLINE]);
        let _client = connect().await;
        let shown = phone.read(&receive(service, 1).await);
        assert_eq!(titles(&shown), [OFFLINE_OVER]);
        assert!(!log.text().contains("cannot store what is told"));
    })
    .await;
}

#[tokio::test]
async fn what_a_collector_sends_later_is_not_told() {
    with_teller(
        |_| {},
        async |server, service| {
            let (home, _) = server.home("alice", "Asia/Tokyo").await;
            let phone = server.phone(UserId(1), "phone").await;
            let mut client = online(server, &home, 1).await;
            server
                .sql("UPDATE devices SET bound_at = now() - interval '1 day'")
                .await;
            // Everything of a whole hour in which there was a fault and no grid, up to a few minutes ago.
            let bad = Values {
                fault: Some(true),
                ..islanded()
            };
            let late = (-60..=-4).map(|minute| bad.at(recent_minute(minute)));
            client.store(late.collect()).await;
            receive_nothing(service).await;
            client
                .store(vec![bad.at(recent_minute(-1)), bad.at(recent_minute(0))])
                .await;
            let mut shown = phone.read(&receive(service, 2).await);
            shown.sort_by(|one, other| one.tag.cmp(&other.tag));
            assert_eq!(titles(&shown), ["機器に異常が発生しました", ISLANDED]);
        },
    )
    .await;
}

/// The last word of a home in a power cut is that it is without the grid. Then the router is off.
#[tokio::test]
async fn the_last_reading_before_the_connection_was_lost_counts() {
    with_teller(quick, async |server, service| {
        let (home, _) = server.home("alice", "Asia/Tokyo").await;
        let phone = server.phone(UserId(1), "phone").await;
        let mut client = online(server, &home, 1).await;
        server
            .sql("UPDATE devices SET bound_at = now() - interval '1 day'")
            .await;
        client.store(vec![islanded().at(recent_minute(0))]).await;
        drop(client);
        let shown = phone.read(&receive(service, 2).await);
        assert_eq!(titles(&shown), [ISLANDED, OFFLINE]);
    })
    .await;
}
