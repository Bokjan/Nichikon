use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use jiff::{SignedDuration, Timestamp};
use nichikon_protocol::{
    Ack, CollectorMessage, DeviceState, Epc, Hello, HexBytes, MAX_MESSAGE_BYTES, RawValues,
    RejectCode, Sample, SerialNumber, ServerMessage,
    properties::{BATTERY, SOLAR},
};
use nichikon_server::accounts::release_device;
use sqlx::Connection as _;
use tokio::time::{Instant, sleep, timeout};
use tokio_tungstenite::tungstenite::Message;

use crate::common::{
    Client, Log, PATIENCE, Values, count, device_status, hello, hello_at, live_report,
    recent_minute, stored_report, with_server,
};

#[tokio::test]
async fn hello_is_checked() {
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            let CollectorMessage::Hello(valid) = hello(Some(1)) else {
                unreachable!()
            };
            let newer = CollectorMessage::Hello(Hello {
                protocol: 2,
                ..valid
            });
            let hour = SignedDuration::from_hours(1);
            let cases = [
                (newer.to_json(), RejectCode::UnsupportedProtocol),
                (
                    hello_at(Timestamp::now() + hour, Some(1)).to_json(),
                    RejectCode::ClockSkew,
                ),
                (
                    hello_at(Timestamp::now() - hour, Some(1)).to_json(),
                    RejectCode::ClockSkew,
                ),
                (
                    stored_report(1, vec![]).to_json(),
                    RejectCode::InvalidMessage,
                ),
                (Ok("{".to_owned()), RejectCode::InvalidMessage),
                (
                    Ok(r#"{"type":"hello"}"#.to_owned()),
                    RejectCode::InvalidMessage,
                ),
            ];
            for (text, code) in cases {
                let mut client = server.connect(&site.token).await;
                client.send_text(text.unwrap()).await;
                let reject = client.refused().await;
                assert_eq!(reject.code, code);
                assert!(reject.server_time.is_some());
            }
            assert_eq!(count(&server.pool, "devices", site.site).await, 0);
        },
    )
    .await;
}

#[tokio::test]
async fn silence_ends_a_connection() {
    let configure = |config: &mut nichikon_server::ServerConfig| {
        config.limits.hello_timeout = Duration::from_millis(300);
        config.limits.ping_interval = Duration::from_millis(100);
        config.limits.idle_timeout = Duration::from_millis(500);
    };
    with_server(configure, async |server| {
        let site = server.site().await;
        let mut silent = server.connect(&site.token).await;
        assert_eq!(silent.closed().await.1, "no hello in time");

        // This client answers pings only while it is reading.
        let mut client = server.connect_device(&site.token, 1).await;
        assert_eq!(client.receive_within(Duration::from_secs(1)).await, None);
        client.store(vec![]).await;
        sleep(Duration::from_secs(1)).await;
        assert_eq!(client.closed().await.1, "no sign of life");
    })
    .await;
}

/// The time for `hello` is for the message, not for what the server does with it.
#[tokio::test]
async fn a_slow_database_is_not_a_late_hello() {
    let hello_timeout = Duration::from_millis(500);
    with_server(
        |config| config.limits.hello_timeout = hello_timeout,
        async |server| {
            let site = server.site().await;
            let mut outside = server.outside().await;
            let mut blocker = outside.begin().await.unwrap();
            sqlx::query("SELECT FROM collectors FOR UPDATE")
                .execute(&mut *blocker)
                .await
                .unwrap();
            let mut client = server.connect_device(&site.token, 1).await;
            sleep(hello_timeout * 2).await;
            blocker.rollback().await.unwrap();
            client.store(vec![]).await;
        },
    )
    .await;
}

/// The answers fill the buffers of the system, and then the server cannot send any more. On Linux
/// these are some megabytes, so the server gets a thread of its own to be quick enough.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_collector_that_reads_no_answers_is_dropped() {
    let configure = |config: &mut nichikon_server::ServerConfig| {
        config.limits.step_timeout = Duration::from_secs(1);
        config.limits.message_interval = Duration::ZERO;
    };
    with_server(configure, async |server| {
        let site = server.site().await;
        let mut client = server.connect_device(&site.token, 1).await;
        client.store(vec![]).await;
        assert!(server.hub.is_online(site.site));

        let end = Instant::now() + 3 * PATIENCE;
        let mut seq = 1;
        while server.hub.is_online(site.site) {
            assert!(Instant::now() < end, "still connected after {seq} reports");
            seq += 1;
            // Refused without using the database, and with a long answer.
            let broken = format!(r#"{{"type":"report","seq":{seq},"samples":5}}"#);
            // Once the server has stopped reading, sending gets stuck as well.
            let sending = client.socket.send(Message::text(broken));
            let _ = timeout(Duration::from_millis(100), sending).await;
        }
        let mut client = server.connect_device(&site.token, 1).await;
        client.store(vec![]).await;
    })
    .await;
}

#[tokio::test]
async fn a_site_accepts_only_its_own_device() {
    with_server(
        |_| {},
        async |server| {
            let a = server.site().await;
            let b = server.site().await;
            server.connect_device(&a.token, 1).await.store(vec![]).await;

            let mut other_device = server.connect_device(&a.token, 2).await;
            assert_eq!(
                other_device.refused().await.code,
                RejectCode::DeviceMismatch
            );
            let mut other_site = server.connect_device(&b.token, 1).await;
            assert_eq!(other_site.refused().await.code, RejectCode::DeviceMismatch);

            let mut client = server.connect(&a.token).await;
            client.send(&hello(None)).await;
            client
                .send(&device_status(DeviceState::Found, Some(2)))
                .await;
            assert_eq!(client.refused().await.code, RejectCode::DeviceMismatch);
        },
    )
    .await;
}

#[tokio::test]
async fn a_replaced_device_can_be_released() {
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            assert!(
                release_device(&server.pool, Timestamp::now(), site.site)
                    .await
                    .is_err()
            );
            let mut old = server.connect_device(&site.token, 1).await;
            old.store(vec![Values::default().at(recent_minute(-2))])
                .await;
            let mut new = server.connect_device(&site.token, 2).await;
            assert_eq!(new.refused().await.code, RejectCode::DeviceMismatch);

            release_device(&server.pool, Timestamp::now(), site.site)
                .await
                .unwrap();
            // The next one can be that of a neighbour, so its owner has to decide.
            let mut new = server.connect_device(&site.token, 2).await;
            assert_eq!(new.refused().await.code, RejectCode::DeviceMismatch);
            server.assign(site.site, 2).await;
            let mut new = server.connect_device(&site.token, 2).await;
            new.store(vec![Values::default().at(recent_minute(-1))])
                .await;
            assert_eq!(count(&server.pool, "samples_1m", site.site).await, 2);
            let mut old = server.connect_device(&site.token, 1).await;
            assert_eq!(old.refused().await.code, RejectCode::DeviceMismatch);
        },
    )
    .await;
}

/// A collector remembers its device in a file. That one may have been replaced or have moved, and must
/// not come back only because the collector was started again.
#[tokio::test]
async fn hello_only_confirms_the_device_of_the_site() {
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            let unknown = RejectCode::Other("device_unknown".to_owned());
            let has_device = async || {
                let query = "SELECT count(*) FROM devices WHERE released_at IS NULL";
                let query = sqlx::query_scalar::<_, i64>(query);
                query.fetch_one(&server.pool).await.unwrap() == 1
            };
            let connect = async |device| {
                let mut client = server.connect(&site.token).await;
                client.send(&hello(Some(device))).await;
                client
            };
            let mut client = connect(1).await;
            client
                .send(&device_status(DeviceState::NotFound, Some(1)))
                .await;
            client.report(vec![]).await;
            assert_eq!(client.refused().await.code, unknown);
            assert!(!has_device().await);
            // Once it has been found, hello is enough, also while it does not answer. The new address is
            // told instead of "found" if it has changed as well.
            let mut client = connect(1).await;
            client
                .send(&device_status(DeviceState::IpChanged, Some(1)))
                .await;
            client.store(vec![]).await;
            connect(1).await.store(vec![]).await;
            assert!(has_device().await);

            // With a different device than the site has, nothing is taken either.
            let mut client = connect(2).await;
            client.report(vec![]).await;
            assert_eq!(client.refused().await.code, unknown);
            // After a release, not even finding it is enough.
            release_device(&server.pool, Timestamp::now(), site.site)
                .await
                .unwrap();
            for state in [DeviceState::Found, DeviceState::IpChanged] {
                let mut client = connect(1).await;
                client.send(&device_status(state, Some(1))).await;
                assert_eq!(client.refused().await.code, RejectCode::DeviceMismatch);
            }
            assert!(!has_device().await);
        },
    )
    .await;
}

#[tokio::test]
async fn the_serial_number_is_kept_with_the_device_and_never_logged() {
    with_server(
        |_| {},
        async |server| {
            let log = Log::capture();
            let site = server.site().await;
            let numbers = async || -> Vec<Option<String>> {
                let query = "SELECT serial_number FROM devices WHERE site_id = $1 ORDER BY id";
                let query = sqlx::query_scalar(query).bind(site.site.0);
                query.fetch_all(&server.pool).await.unwrap()
            };
            let with_number = |mut message: CollectorMessage, number: &str| {
                let number = SerialNumber::new(number.as_bytes());
                match &mut message {
                    CollectorMessage::Hello(hello) => hello.serial_number = number,
                    CollectorMessage::Status(status) => status.serial_number = number,
                    CollectorMessage::Report(_) => unreachable!(),
                }
                message
            };
            let some = |number: &str| Some(number.to_owned());

            // With the first message about the device.
            let mut client = server.connect(&site.token).await;
            let message = with_number(hello(Some(1)), "MADE-UP-0001");
            client.introduce(&message).await;
            client.store(vec![]).await;
            assert_eq!(numbers().await, [some("MADE-UP-0001")]);
            // A message without one does not remove it, one with another one replaces it.
            let mut client = server.connect_device(&site.token, 1).await;
            client
                .send(&device_status(DeviceState::Found, Some(1)))
                .await;
            client.store(vec![]).await;
            assert_eq!(numbers().await, [some("MADE-UP-0001")]);
            let message = with_number(device_status(DeviceState::Found, Some(1)), "MADE-UP-0002");
            client.send(&message).await;
            client
                .store(vec![Values::default().at(recent_minute(-1))])
                .await;
            assert_eq!(numbers().await, [some("MADE-UP-0002")]);

            // It stays in the history when a device that gave readings is replaced.
            server.assign(site.site, 2).await;
            let mut client = server.connect(&site.token).await;
            client.send(&hello(None)).await;
            let message = with_number(device_status(DeviceState::Found, Some(2)), "MADE-UP-0003");
            client.send(&message).await;
            client.store(vec![]).await;
            let expected = [some("MADE-UP-0002"), some("MADE-UP-0003")];
            assert_eq!(numbers().await, expected);

            // Nothing about the messages is logged that contains it, whatever is wrong with them.
            let mut client = server.connect(&site.token).await;
            let message = with_number(hello(Some(9)), "MADE-UP-0009");
            client.introduce(&message).await;
            assert_eq!(client.refused().await.code, RejectCode::DeviceMismatch);
            let broken = message
                .to_json()
                .unwrap()
                .replace("\"protocol\":1", "\"protocol\":[]");
            let mut client = server.connect(&site.token).await;
            client.send_text(broken).await;
            assert_eq!(client.refused().await.code, RejectCode::InvalidMessage);
            let log = log.text();
            assert!(log.contains("UPDATE devices"), "{log}");
            assert!(!log.contains("MADE-UP"), "{log}");
            assert_eq!(numbers().await, expected);
        },
    )
    .await;
}

#[tokio::test]
async fn hello_without_a_device() {
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            let samples = || vec![Values::default().at(recent_minute(-1))];
            let connect = async || {
                let mut client: Client = server.connect(&site.token).await;
                client.send(&hello(None)).await;
                client
            };

            let mut client = connect().await;
            client
                .send(&device_status(DeviceState::NotFound, None))
                .await;
            client
                .send(&device_status(DeviceState::OtherDeviceFound, Some(9)))
                .await;
            client.report(samples()).await;
            let code = RejectCode::Other("device_unknown".to_owned());
            assert_eq!(client.refused().await.code, code);

            let mut client = connect().await;
            client
                .send(&device_status(DeviceState::Found, Some(1)))
                .await;
            client.store(samples()).await;

            // From now on the samples can only be from the known device.
            let mut client = connect().await;
            client
                .send(&device_status(DeviceState::NotFound, None))
                .await;
            client
                .store(vec![Values::default().at(recent_minute(-2))])
                .await;
            assert_eq!(count(&server.pool, "samples_1m", site.site).await, 2);
            let state: String =
                sqlx::query_scalar("SELECT device_state FROM collectors WHERE id = $1")
                    .bind(site.collector.0)
                    .fetch_one(&server.pool)
                    .await
                    .unwrap();
            assert_eq!(state, "not_found");
        },
    )
    .await;
}

#[tokio::test]
async fn a_malformed_report_is_refused_by_its_number() {
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            let mut client = server.connect_device(&site.token, 1).await;
            client
                .store(vec![Values::default().at(recent_minute(-3))])
                .await;
            client
                .send_text(r#"{"type":"report","seq":2,"samples":[{"ts":"yesterday","raw":{}}]}"#)
                .await;
            let reject = client.receive_reject().await;
            assert_eq!(
                (reject.code, reject.seq),
                (RejectCode::InvalidMessage, Some(2))
            );

            // None of these is worth ending the connection for.
            client
                .send_text(r#"{"type":"report","live":true,"samples":5}"#)
                .await;
            client.send_text(r#"{"type":"status","state":5}"#).await;
            let ts = "-009000-01-01T00:00:00Z";
            client
                .send_text(format!(
                    r#"{{"type":"status","ts":"{ts}","state":"found"}}"#
                ))
                .await;
            client
                .send_text(r#"{"type":"greeting","from":"the future"}"#)
                .await;
            client
                .send(&stored_report(
                    3,
                    vec![Values::default().at(recent_minute(-2))],
                ))
                .await;
            assert_eq!(client.receive().await, ServerMessage::Ack(Ack { seq: 3 }));
            assert_eq!(count(&server.pool, "samples_1m", site.site).await, 2);
        },
    )
    .await;
}

#[tokio::test]
async fn violations_end_the_connection() {
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            let skipped = stored_report(2, vec![]).to_json().unwrap();
            let no_number = r#"{"type":"report","samples":[]}"#.to_owned();
            let second_hello = hello(Some(1)).to_json().unwrap();
            for text in [skipped, no_number, second_hello] {
                let mut client = server.connect_device(&site.token, 1).await;
                client.send_text(text).await;
                assert_eq!(client.refused().await.code, RejectCode::InvalidMessage);
            }

            let mut client = server.connect_device(&site.token, 1).await;
            client.store(vec![]).await;
            client.send(&stored_report(1, vec![])).await;
            assert_eq!(client.refused().await.code, RejectCode::InvalidMessage);

            let mut client = server.connect_device(&site.token, 1).await;
            client.socket.send(Message::binary(vec![1])).await.unwrap();
            assert_eq!(client.refused().await.code, RejectCode::InvalidMessage);

            // A message of an unknown type is skipped, so only its size can be wrong with this one.
            let unknown = |bytes: usize| {
                let (start, end) = (r#"{"type":"later","padding":""#, r#""}"#);
                let padding = "x".repeat(bytes - start.len() - end.len());
                format!("{start}{padding}{end}")
            };
            let mut client = server.connect_device(&site.token, 1).await;
            client.send_text(unknown(MAX_MESSAGE_BYTES)).await;
            client.store(vec![]).await;
            // The server does not wait for the rest of a message that is too large, so it may close
            // the connection while it is still being sent. The reason can get lost then.
            let too_large = unknown(MAX_MESSAGE_BYTES + 1);
            let _ = client.socket.send(Message::text(too_large)).await;
            let end = async { while let Some(Ok(_)) = client.socket.next().await {} };
            timeout(PATIENCE, end).await.expect("the connection ends");
        },
    )
    .await;
}

#[tokio::test]
async fn bad_samples_are_refused_and_good_ones_kept() {
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            let mut client = server.connect_device(&site.token, 1).await;
            let good = Values::default();
            let day = 24 * 60;
            let cases = [
                (recent_minute(-7 * day - 1), RejectCode::SampleTooOld),
                (recent_minute(3), RejectCode::InvalidMessage),
                (
                    recent_minute(-5) + SignedDuration::from_secs(1),
                    RejectCode::InvalidMessage,
                ),
            ];
            for (index, (ts, code)) in cases.into_iter().enumerate() {
                let fine = recent_minute(-10 - index as i64);
                let seq = client.report(vec![good.at(fine), good.at(ts)]).await;
                let reject = client.receive_reject().await;
                assert_eq!((reject.code, reject.seq), (code, Some(seq)));
                assert_eq!(
                    count(&server.pool, "samples_1m", site.site).await,
                    index as i64 + 1
                );
            }
            client
                .store(vec![good.at(recent_minute(-7 * day + 5))])
                .await;
        },
    )
    .await;
}

/// The clock of the server has changed, in either direction, and nothing is wrong with the samples.
#[tokio::test]
async fn a_time_out_of_range_ends_a_connection_whose_clocks_agreed() {
    with_server(
        |config| config.limits.clock_check_validity = Duration::ZERO,
        async |server| {
            let good = Values::default();
            for (device, wrong) in [(1, 3), (2, -8 * 24 * 60)] {
                let site = server.site().await;
                let mut client = server.connect_device(&site.token, device).await;
                // The reason must be the clock, whatever else is wrong.
                let misaligned = |minute| {
                    let ts = recent_minute(minute) + SignedDuration::from_secs(1);
                    good.at(ts)
                };
                let samples = vec![
                    misaligned(-3),
                    good.at(recent_minute(-1)),
                    good.at(recent_minute(wrong)),
                    misaligned(-2),
                ];
                client.report(samples).await;
                let reject = client.refused().await;
                assert_eq!(reject.code, RejectCode::ClockSkew);
                assert!(reject.server_time.is_some());
                assert_eq!(count(&server.pool, "samples_1m", site.site).await, 1);

                // The collector sends everything again, and what was stored does no harm.
                let mut client = server.connect_device(&site.token, device).await;
                let samples = [-1, 0].map(|minute| good.at(recent_minute(minute)));
                client.store(samples.into()).await;
                assert_eq!(count(&server.pool, "samples_1m", site.site).await, 2);
            }
        },
    )
    .await;
}

#[tokio::test]
async fn a_sample_has_a_limited_size() {
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            let mut client = server.connect_device(&site.token, 1).await;
            // Each value needs 518 bytes of JSON, and the limit is 32 KiB.
            let sample = |minute, values: u8| Sample {
                ts: recent_minute(minute),
                raw: [
                    (BATTERY, values.min(60)),
                    (SOLAR, values.saturating_sub(60)),
                ]
                .map(|(class, values)| {
                    let value = HexBytes::new([1; 255]).unwrap();
                    let values =
                        (0x80..0x80 + values).map(|epc| (Epc::new(epc).unwrap(), value.clone()));
                    (class.instance(1), values.collect())
                })
                .into_iter()
                .collect::<RawValues>(),
            };
            client.store(vec![sample(-3, 63)]).await;
            let seq = client.report(vec![sample(-2, 64), sample(-1, 1)]).await;
            let reject = client.receive_reject().await;
            let expected = (RejectCode::InvalidMessage, Some(seq));
            assert_eq!((reject.code, reject.seq), expected);
            assert_eq!(count(&server.pool, "samples_1m", site.site).await, 2);
        },
    )
    .await;
}

#[tokio::test]
async fn a_live_report_is_neither_stored_nor_acked() {
    with_server(
        |_| {},
        async |server| {
            let site = server.site().await;
            let mut client = server.connect_device(&site.token, 1).await;
            client
                .send(&live_report(vec![Values::default().at(Timestamp::now())]))
                .await;
            // The first answer is the one to the stored report.
            client.store(vec![]).await;
            assert_eq!(count(&server.pool, "samples_1m", site.site).await, 0);
            assert_eq!(count(&server.pool, "samples_raw", site.site).await, 0);
        },
    )
    .await;
}
