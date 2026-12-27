//! Sending to a push service. Needs no database, but the push service is one that other tests need too.

use std::{
    process::{Command, Output},
    time::{Duration, Instant},
};

use futures_util::future::join_all;
use nichikon_server::{
    Clock,
    push::{Cause, Message, Outcome, PushServices, Sender, VapidKey},
};
use tokio::net::TcpListener;

use crate::push_service::{Behaviour, Browser, HOST, PushService, new_key};

const ADDRESS: &str = "https://push.example.com/send/abc?token=d%2be";
const PAGE: &str = "https://battery.example.com";

fn sender(services: &PushServices) -> Sender {
    Sender::new(new_key(), services.clone(), Clock::default())
}

fn message(text: &str) -> Message {
    Message::new(
        text.to_owned(),
        "1 fault".to_owned(),
        Duration::from_secs(60),
    )
    .unwrap()
}

/// Long enough for an answer that comes at once, and short enough to wait for one that does not.
const SHORT: Duration = Duration::from_secs(1);

/// Sends one message to a push service that behaves like this.
async fn send_to(service: &PushService, behaviour: Behaviour) -> Outcome {
    let services = service.services(HOST);
    send_with(service, services, behaviour).await
}

/// The same, but gives up soon.
async fn send_shortly(service: &PushService, behaviour: Behaviour) -> Outcome {
    let services = service.services(HOST).with_timeout(SHORT);
    send_with(service, services, behaviour).await
}

async fn send_with(service: &PushService, services: PushServices, behaviour: Behaviour) -> Outcome {
    service.behave(behaviour);
    let browser = Browser::new().subscription(&services, ADDRESS);
    sender(&services).send(&browser, PAGE, &message("x")).await
}

#[tokio::test]
async fn a_browser_can_read_what_was_sent_to_it() {
    let service = PushService::start(HOST).await;
    let services = service.services(HOST);
    let sender = sender(&services);
    let browser = Browser::new();
    let to = browser.subscription(&services, ADDRESS);
    let long = "あ".repeat(600);
    for text in ["{\"title\":\"太陽光\"}", &long] {
        assert_eq!(
            sender.send(&to, PAGE, &message(text)).await,
            Outcome::Accepted
        );
    }

    let [first, second] = service.take().try_into().ok().unwrap();
    assert_eq!(browser.read(&first.body).unwrap(), "{\"title\":\"太陽光\"}");
    assert_eq!(browser.read(&second.body).unwrap(), long);
    assert_eq!(Browser::new().read(&first.body), None);
    assert_eq!(first.body.len(), second.body.len());

    assert_eq!(first.method, "POST");
    assert_eq!(first.target, "/send/abc?token=d%2be");
    let header = |name| first.headers[name].to_str().unwrap();
    assert_eq!(header("host"), HOST);
    assert_eq!(header("content-encoding"), "aes128gcm");
    assert_eq!(header("content-length"), first.body.len().to_string());
    assert_eq!(header("ttl"), "60");
    assert_eq!(header("urgency"), "high");
    assert_eq!(header("topic").len(), 32);
    assert!(header("authorization").starts_with("vapid t="));
    assert!(!first.headers.contains_key("transfer-encoding"));
    // Edge refuses those of the older drafts.
    assert!(!first.headers.contains_key("crypto-key"));
    for name in ["authorization", "topic"] {
        assert_eq!(first.headers[name], second.headers[name], "{name}");
    }
}

#[tokio::test]
async fn an_answer_says_what_to_do_next() {
    let service = PushService::start(HOST).await;
    for status in [200, 201, 202, 204] {
        let outcome = send_to(&service, Behaviour::status(status)).await;
        assert_eq!(outcome, Outcome::Accepted, "{status}");
    }
    for status in [404, 410] {
        let outcome = send_to(&service, Behaviour::status(status)).await;
        assert_eq!(outcome, Outcome::Gone, "{status}");
    }
    for status in [406, 429, 500, 503] {
        let outcome = send_to(&service, Behaviour::status(status)).await;
        let expected = Outcome::Later {
            status,
            after: None,
            reason: None,
        };
        assert_eq!(outcome, expected, "{status}");
    }
    for status in [301, 307, 400, 401, 403, 413] {
        let elsewhere = vec![("location", format!("https://{HOST}/other"))];
        let answer = Behaviour::Answer(status, elsewhere, String::new());
        let expected = Outcome::Refused {
            status,
            reason: None,
        };
        assert_eq!(send_to(&service, answer).await, expected, "{status}");
    }
    // One request each, so no redirect was followed.
    assert_eq!(service.take().len(), 16);
}

#[tokio::test]
async fn a_pause_and_a_harmless_reason_are_passed_on() {
    let service = PushService::start(HOST).await;
    let busy = Behaviour::Answer(
        429,
        vec![("retry-after", "120".to_owned())],
        r#"{"reason":"TooManyRequests"}"#.to_owned(),
    );
    let Outcome::Later { after, reason, .. } = send_to(&service, busy).await else {
        panic!("it is busy");
    };
    assert_eq!(after, Some(Duration::from_secs(120)));
    assert_eq!(reason.unwrap().to_string(), "TooManyRequests");

    let reason_of = async |headers, body: &str| {
        let answer = Behaviour::Answer(403, headers, body.to_owned());
        let outcome = send_to(&service, answer).await;
        assert!(!format!("{outcome:?}").contains("abc"), "{outcome:?}");
        match outcome {
            Outcome::Refused { reason, .. } => reason.map(|reason| reason.to_string()),
            other => panic!("{other:?}"),
        }
    };
    let edge = vec![(
        "x-wns-error-description",
        "Wrong token /send/abc".to_owned(),
    )];
    let long = format!(r#"{{"reason":"Long","more":"{}"}}"#, "x".repeat(5000));
    for (headers, body, expected) in [
        (vec![], r#"{"reason":"BadJwtToken"}"#, Some("BadJwtToken")),
        (edge, "", Some("Wrong token")),
        (vec![], r#"{"reason":"abc123"}"#, None),
        (vec![], r#"{"error":"/send/abc"}"#, None),
        (vec![], "<html>/send/abc", None),
        (vec![], &long, None),
    ] {
        assert_eq!(reason_of(headers, body).await.as_deref(), expected);
    }
}

#[tokio::test]
async fn a_service_that_does_not_answer_is_given_up() {
    let service = PushService::start(HOST).await;
    let unreachable = Outcome::Unreachable;
    let start = Instant::now();
    let outcome = send_shortly(&service, Behaviour::Silence).await;
    assert_eq!(outcome, unreachable(Cause::Timeout));
    // The status is known, only the rest is missing.
    let outcome = send_shortly(&service, Behaviour::HeadOnly(410)).await;
    assert_eq!(outcome, Outcome::Gone);
    let outcome = send_shortly(&service, Behaviour::HeadOnly(403)).await;
    let refused = Outcome::Refused {
        status: 403,
        reason: None,
    };
    assert_eq!(outcome, refused);
    assert!(start.elapsed() < Duration::from_secs(8));

    let endless = [b"HTTP/1.1 201 Created\r\nx: ".to_vec(), vec![b'a'; 100_000]].concat();
    for raw in [b"".to_vec(), b"220 smtp.example.com\r\n".to_vec(), endless] {
        let outcome = send_to(&service, Behaviour::Raw(raw)).await;
        assert_eq!(outcome, unreachable(Cause::Answer));
    }

    // Nothing there, and something that does not speak TLS.
    let free = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = free.local_addr().unwrap();
    let services = PushServices::made_up([(HOST, address)], &service.authority);
    let services = services.with_timeout(SHORT);
    let to = Browser::new().subscription(&services, ADDRESS);
    let outcome = sender(&services).send(&to, PAGE, &message("x")).await;
    assert_eq!(outcome, unreachable(Cause::Timeout));
    drop(free);
    let outcome = sender(&services).send(&to, PAGE, &message("x")).await;
    assert_eq!(outcome, unreachable(Cause::Connection));
}

#[tokio::test]
async fn the_certificate_of_a_push_service_is_checked() {
    let service = PushService::start(HOST).await;
    let other = PushService::start("other.example.com").await;
    let services = |service: &PushService, authority| {
        PushServices::made_up([(HOST, service.address)], authority)
    };
    for (services, expected) in [
        (services(&service, &service.authority), Outcome::Accepted),
        // Signed by somebody else, and for another name.
        (
            services(&service, &other.authority),
            Outcome::Unreachable(Cause::Tls),
        ),
        (
            services(&other, &other.authority),
            Outcome::Unreachable(Cause::Tls),
        ),
    ] {
        let to = Browser::new().subscription(&services, ADDRESS);
        let outcome = sender(&services).send(&to, PAGE, &message("x")).await;
        assert_eq!(outcome, expected);
    }
    assert_eq!((service.take().len(), other.take().len()), (1, 0));
}

/// So one that hangs does not hold up the others.
#[tokio::test]
async fn each_push_service_gets_four_messages_at_the_same_time() {
    const OTHER: &str = "other.example.com";
    let service = PushService::start_as(&[HOST, OTHER]).await;
    service.behave(Behaviour::Silence);
    let services = service.services_as(&[HOST, OTHER]);
    let sender = sender(&services);
    let browser = Browser::new();
    let to =
        [HOST, OTHER].map(|host| browser.subscription(&services, &format!("https://{host}/a")));
    let text = message("x");
    let first = join_all((0..10).map(|_| sender.send(&to[0], PAGE, &text)));
    let second = join_all((0..3).map(|_| sender.send(&to[1], PAGE, &text)));
    let release = async {
        while service.most_at_once() < 7 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        // Time for one more, if there was one.
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(service.most_at_once(), 7);
        service.behave(Behaviour::status(201));
    };
    let release = tokio::time::timeout(Duration::from_secs(8), release);
    let (first, second, released) = tokio::join!(first, second, release);
    released.expect("the second push service does not wait for the first");
    assert_eq!([first, second].concat(), vec![Outcome::Accepted; 13]);
    assert_eq!(service.take().len(), 13);
}

/// Runs the program without any setting but these.
fn run(arguments: &[&str], variables: &[(&str, &str)]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_nichikon-server"))
        .args(arguments)
        .env_clear()
        .envs(variables.iter().copied())
        .output()
        .unwrap()
}

#[test]
fn the_program_makes_a_key_and_does_not_start_with_a_wrong_one() {
    let made = run(&["vapid-key"], &[]);
    assert!(made.status.success() && made.stderr.is_empty());
    let key = String::from_utf8(made.stdout).unwrap();
    let line = key.strip_suffix('\n').unwrap();
    VapidKey::parse(line).unwrap();

    // Nothing listens on this port, so a start with a good key fails at the database.
    let database = ("DATABASE_URL", "postgres://nobody@127.0.0.1:1/none");
    let wrong = &line[4..];
    let refused = run(&[], &[database, ("VAPID_PRIVATE_KEY", wrong)]);
    assert_eq!(refused.status.code(), Some(1));
    let output = [refused.stdout, refused.stderr].concat();
    let output = String::from_utf8(output).unwrap();
    assert!(output.contains("VAPID_PRIVATE_KEY is wrong"), "{output}");
    assert!(!output.contains(&wrong[..8]), "{output}");

    for good in ["", line] {
        let started = run(&[], &[database, ("VAPID_PRIVATE_KEY", good)]);
        let output = String::from_utf8(started.stderr).unwrap();
        assert!(
            output.contains("cannot connect to the database"),
            "{output}"
        );
    }
}
