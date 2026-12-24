//! Golden JSON for every message, and what happens to messages that are not quite right.

use std::{collections::BTreeMap, time::Duration};

use nichikon_protocol::*;
use serde_json::{Value, json};

/// The example in docs/collector.md, "Connection to the server".
const DESIGN_EXAMPLE: &str = r#"{
  "type": "report",
  "seq": 1024,
  "live": false,
  "samples": [{
    "ts": "2026-12-22T15:14:00Z",
    "raw": {
      "027D01": {"E4": "22", "D3": "FFFFFF14"},
      "027901": {"E0": "0000"},
      "02A501": {"F5": "FFFFFFE10000010B000000007FFFFFFF"}
    }
  }]
}"#;

fn hex(text: &str) -> HexBytes {
    text.parse().unwrap()
}

fn sample(raw: &[(&str, &[(&str, &str)])]) -> Sample {
    Sample {
        ts: "2026-12-22T15:14:00Z".parse().unwrap(),
        raw: raw
            .iter()
            .map(|(object, values)| {
                let values = values
                    .iter()
                    .map(|(epc, value)| (epc.parse().unwrap(), hex(value)))
                    .collect();
                (object.parse().unwrap(), values)
            })
            .collect(),
    }
}

#[track_caller]
fn collector_golden(message: CollectorMessage, expected: Value) {
    let text = message.to_json().unwrap();
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), expected);
    assert_eq!(CollectorMessage::from_json(&text).unwrap(), message);
}

#[track_caller]
fn server_golden(message: ServerMessage, expected: Value) {
    let text = message.to_json().unwrap();
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), expected);
    assert_eq!(ServerMessage::from_json(&text).unwrap(), message);
}

#[test]
fn design_example() {
    let message = CollectorMessage::Report(Report {
        delivery: Delivery::Stored { seq: 1024 },
        samples: vec![sample(&[
            ("027D01", &[("E4", "22"), ("D3", "FFFFFF14")]),
            ("027901", &[("E0", "0000")]),
            ("02A501", &[("F5", "FFFFFFE10000010B000000007FFFFFFF")]),
        ])],
    });
    assert_eq!(
        CollectorMessage::from_json(DESIGN_EXAMPLE).unwrap(),
        message
    );
    collector_golden(message, serde_json::from_str(DESIGN_EXAMPLE).unwrap());
}

#[test]
fn hello() {
    let bare = Hello {
        protocol: PROTOCOL_VERSION,
        version: "0.1.0".into(),
        time: "2026-12-22T15:14:03.5Z".parse().unwrap(),
        device_id: None,
        product_code: None,
        serial_number: None,
        can_switch_device: false,
    };
    collector_golden(
        CollectorMessage::Hello(bare.clone()),
        json!({"type": "hello", "protocol": 1, "version": "0.1.0", "time": "2026-12-22T15:14:03.5Z"}),
    );
    collector_golden(
        CollectorMessage::Hello(Hello {
            device_id: Some(hex("FE00006C00112233445566778899AABBCC")),
            product_code: Some("ESS-T6XG1".into()),
            serial_number: SerialNumber::new(b"SIMULATED001"),
            can_switch_device: true,
            ..bare
        }),
        json!({
            "type": "hello", "protocol": 1, "version": "0.1.0", "time": "2026-12-22T15:14:03.5Z",
            "device_id": "FE00006C00112233445566778899AABBCC", "product_code": "ESS-T6XG1",
            "serial_number": "SIMULATED001", "can_switch_device": true,
        }),
    );
}

#[test]
fn switch_device() {
    server_golden(
        ServerMessage::SwitchDevice(SwitchDevice {
            from: hex("FE00006C00112233445566778899AABBCC"),
            to: Some(hex("FE00006C00112233445566778899AABBDD")),
        }),
        json!({
            "type": "switch_device", "from": "FE00006C00112233445566778899AABBCC",
            "to": "FE00006C00112233445566778899AABBDD",
        }),
    );
    server_golden(
        ServerMessage::SwitchDevice(SwitchDevice {
            from: hex("FE00006C00112233445566778899AABBCC"),
            to: None,
        }),
        json!({"type": "switch_device", "from": "FE00006C00112233445566778899AABBCC"}),
    );
}

#[test]
fn live_report_has_no_seq() {
    collector_golden(
        CollectorMessage::Report(Report {
            delivery: Delivery::Live,
            samples: vec![sample(&[("027D01", &[("E4", "22")])])],
        }),
        json!({
            "type": "report", "live": true,
            "samples": [{"ts": "2026-12-22T15:14:00Z", "raw": {"027D01": {"E4": "22"}}}],
        }),
    );
}

#[test]
fn seq_and_live_flag_on_input() {
    let read = |head: &str| {
        CollectorMessage::from_json(&format!(r#"{{"type":"report",{head}"samples":[]}}"#)).map(
            |message| match message {
                CollectorMessage::Report(report) => report.delivery,
                other => panic!("{other:?}"),
            },
        )
    };
    assert_eq!(read(r#""seq":7,"#).unwrap(), Delivery::Stored { seq: 7 });
    assert_eq!(read(r#""seq":7,"live":true,"#).unwrap(), Delivery::Live);
    assert!(matches!(
        read(r#""live":false,"#),
        Err(MessageError::Malformed(_))
    ));
    assert!(matches!(
        read(r#""seq":0,"#),
        Err(MessageError::Invalid(ValidationError::ZeroSeq))
    ));
}

#[test]
fn status() {
    let status = |state| Status {
        ts: "2026-12-22T15:14:00Z".parse().unwrap(),
        state,
        device_id: None,
        product_code: None,
        serial_number: None,
        ip: None,
        detail: None,
    };
    for (state, text) in [
        (DeviceState::Found, "found"),
        (DeviceState::NotFound, "not_found"),
        (DeviceState::IpChanged, "ip_changed"),
        (DeviceState::OtherDeviceFound, "other_device_found"),
        (DeviceState::SeveralDevicesFound, "several_devices_found"),
        (DeviceState::Other("overheated".into()), "overheated"),
    ] {
        collector_golden(
            CollectorMessage::Status(status(state)),
            json!({"type": "status", "ts": "2026-12-22T15:14:00Z", "state": text}),
        );
    }
    collector_golden(
        CollectorMessage::Status(Status {
            device_id: Some(hex("FE00006C00")),
            product_code: Some("ESS-T6XG1".into()),
            serial_number: SerialNumber::new(b"SIMULATED001"),
            ip: Some("192.0.2.10".parse().unwrap()),
            detail: Some("moved".into()),
            ..status(DeviceState::IpChanged)
        }),
        json!({
            "type": "status", "ts": "2026-12-22T15:14:00Z", "state": "ip_changed",
            "device_id": "FE00006C00", "product_code": "ESS-T6XG1",
            "serial_number": "SIMULATED001", "ip": "192.0.2.10", "detail": "moved",
        }),
    );
}

#[test]
fn ack() {
    server_golden(
        ServerMessage::Ack(Ack { seq: 1024 }),
        json!({"type": "ack", "seq": 1024}),
    );
}

#[test]
fn live() {
    server_golden(
        ServerMessage::Live(Live {
            interval_secs: 2,
            ttl_secs: 60,
        }),
        json!({"type": "live", "interval_secs": 2, "ttl_secs": 60}),
    );
}

#[test]
fn live_wishes_are_limited() {
    let effective = |interval_secs, ttl_secs| {
        Live {
            interval_secs,
            ttl_secs,
        }
        .effective()
    };
    assert_eq!(effective(1, 60), (LIVE_INTERVAL, LIVE_TTL));
    assert_eq!(effective(5, 60), (Duration::from_secs(5), LIVE_TTL));
    assert_eq!(effective(0, 20), (MIN_INTERVAL, Duration::from_secs(20)));
    assert_eq!(effective(u32::MAX, u32::MAX), (NORMAL_INTERVAL, LIVE_TTL));
}

#[test]
fn reject() {
    for (code, text) in [
        (RejectCode::ClockSkew, "clock_skew"),
        (RejectCode::UnsupportedProtocol, "unsupported_protocol"),
        (RejectCode::InvalidMessage, "invalid_message"),
        (RejectCode::SampleTooOld, "sample_too_old"),
        (RejectCode::DeviceMismatch, "device_mismatch"),
        (RejectCode::Other("maintenance".into()), "maintenance"),
    ] {
        server_golden(
            ServerMessage::Reject(Reject {
                code,
                seq: None,
                server_time: None,
                detail: None,
            }),
            json!({"type": "reject", "code": text}),
        );
    }
    server_golden(
        ServerMessage::Reject(Reject {
            code: RejectCode::ClockSkew,
            seq: Some(3),
            server_time: Some("2026-12-22T15:14:00Z".parse().unwrap()),
            detail: Some("sample is 2 h ahead".into()),
        }),
        json!({
            "type": "reject", "code": "clock_skew", "seq": 3,
            "server_time": "2026-12-22T15:14:00Z", "detail": "sample is 2 h ahead",
        }),
    );
}

#[test]
fn unknown_fields_are_ignored() {
    let text = r#"{"type":"report","seq":1,"live":false,"new":{"a":[1]},
        "samples":[{"ts":"2026-12-22T15:14:00Z","new":1,"raw":{"027D01":{"E4":"22"}}}]}"#;
    assert!(CollectorMessage::from_json(text).is_ok());
    assert_eq!(
        ServerMessage::from_json(r#"{"new":null,"type":"ack","seq":5}"#).unwrap(),
        ServerMessage::Ack(Ack { seq: 5 })
    );
    assert_eq!(
        ServerMessage::from_json(r#"{"type":"live","interval_secs":1,"new":1,"ttl_secs":60}"#)
            .unwrap(),
        ServerMessage::Live(Live {
            interval_secs: 1,
            ttl_secs: 60,
        })
    );
}

#[test]
fn unknown_types_can_be_told_apart() {
    let unknown = |result: Result<_, MessageError>| match result {
        Err(MessageError::UnknownType(name)) => name,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        unknown(ServerMessage::from_json(r#"{"type":"restart","x":1}"#).map(|_| ())),
        "restart"
    );
    // A message sent in the wrong direction is unknown to the receiver.
    assert_eq!(
        unknown(CollectorMessage::from_json(r#"{"type":"ack","seq":1}"#).map(|_| ())),
        "ack"
    );
    let long = format!(r#"{{"type":"{}"}}"#, "x".repeat(10_000));
    assert_eq!(
        unknown(CollectorMessage::from_json(&long).map(|_| ())).len(),
        MAX_TEXT_CHARS
    );
}

#[test]
fn malformed_messages() {
    for text in [
        "",
        "null",
        "[]",
        "{}",
        r#"{"type":1}"#,
        r#"{"type":"hello"}"#,
        r#"{"type":"report","seq":-1,"samples":[]}"#,
        r#"{"type":"report","seq":1}"#,
        r#"{"type":"report","seq":1,"samples":[{"ts":"yesterday","raw":{}}]}"#,
        r#"{"type":"report","seq":1,"samples":[]"#,
    ] {
        let result = CollectorMessage::from_json(text);
        assert!(
            matches!(result, Err(MessageError::Malformed(_))),
            "{text}: {result:?}"
        );
    }
}

#[test]
fn bad_raw_values_are_refused() {
    let read = |raw: &str| {
        CollectorMessage::from_json(&format!(
            r#"{{"type":"report","seq":1,"samples":[{{"ts":"2026-12-22T15:14:00Z","raw":{raw}}}]}}"#
        ))
    };
    assert!(read(r#"{"027D01":{"E4":"22"}}"#).is_ok());
    for raw in [
        r#"{"027D":{"E4":"22"}}"#,
        r#"{"027D0101":{"E4":"22"}}"#,
        r#"{"027D0G":{"E4":"22"}}"#,
        r#"{"027D01":{"E":"22"}}"#,
        r#"{"027D01":{"7F":"22"}}"#,
        r#"{"027D01":{"E4":""}}"#,
        r#"{"027D01":{"E4":"2"}}"#,
        r#"{"027D01":{"E4":"0x22"}}"#,
        r#"{"027D01":{"E4":" 22"}}"#,
        r#"{"027D01":{"E4":34}}"#,
    ] {
        assert!(
            matches!(read(raw), Err(MessageError::Malformed(_))),
            "{raw}"
        );
    }
    let longest = "AB".repeat(MAX_VALUE_BYTES);
    assert!(read(&format!(r#"{{"027D01":{{"E4":"{longest}"}}}}"#)).is_ok());
    assert!(read(&format!(r#"{{"027D01":{{"E4":"{longest}AB"}}}}"#)).is_err());
}

#[test]
fn hex_is_written_in_upper_case() {
    let text = r#"{"type":"report","seq":1,"samples":[
        {"ts":"2026-12-22T15:14:00Z","raw":{"02a501":{"f5":"ffffffe1"}}}]}"#;
    let written = CollectorMessage::from_json(text)
        .unwrap()
        .to_json()
        .unwrap();
    assert!(written.contains(r#"{"02A501":{"F5":"FFFFFFE1"}}"#));
}

#[test]
fn multi_byte_text_is_not_hex() {
    // Six and two bytes long, so that the length check alone does not catch them.
    assert_eq!(
        "\u{3042}\u{3042}".parse::<ObjectCode>(),
        Err(HexError::NotHex)
    );
    assert_eq!("\u{e9}".parse::<Epc>(), Err(HexError::NotHex));
}

#[test]
fn limits_apply_in_both_directions() {
    let report = |samples| {
        CollectorMessage::Report(Report {
            delivery: Delivery::Stored { seq: 1 },
            samples,
        })
    };
    let check = |message: CollectorMessage, expected: ValidationError| {
        assert!(matches!(message.to_json(), Err(MessageError::Invalid(e)) if e == expected));
        let text = serde_json::to_string(&message).unwrap();
        let result = CollectorMessage::from_json(&text);
        assert!(matches!(result, Err(MessageError::Invalid(e)) if e == expected));
    };

    let one = sample(&[("027D01", &[("E4", "22")])]);
    let full = report(vec![one.clone(); MAX_SAMPLES_PER_REPORT]);
    assert!(full.to_json().is_ok());
    check(
        report(vec![one; MAX_SAMPLES_PER_REPORT + 1]),
        ValidationError::TooManySamples(MAX_SAMPLES_PER_REPORT + 1),
    );

    let objects = (0..=MAX_OBJECTS_PER_SAMPLE as u8)
        .map(|n| (properties::BATTERY.instance(n), BTreeMap::new()))
        .collect();
    check(
        report(vec![Sample {
            ts: "2026-12-22T15:14:00Z".parse().unwrap(),
            raw: objects,
        }]),
        ValidationError::TooManyObjects(MAX_OBJECTS_PER_SAMPLE + 1),
    );

    for version in [
        "x".repeat(MAX_TEXT_CHARS + 1),
        "1.0\nforged log line".to_owned(),
    ] {
        check(
            CollectorMessage::Hello(Hello {
                protocol: 1,
                version,
                time: "2026-12-22T15:14:00Z".parse().unwrap(),
                device_id: None,
                product_code: None,
                serial_number: None,
                can_switch_device: false,
            }),
            ValidationError::Text("version"),
        );
    }
}

#[test]
fn a_serial_number_is_taken_only_if_it_is_one() {
    let longest = "9".repeat(MAX_TEXT_CHARS);
    for (value, expected) in [
        (&b"MADE-UP-1234"[..], Some("MADE-UP-1234")),
        (b" MADE UP \0\0", Some("MADE UP")),
        (longest.as_bytes(), Some(longest.as_str())),
        (b"", None),
        (b" \0 ", None),
        (b"------------", None),
        (b"---- ----", None),
        (b"*", None),
        (b"-1", Some("-1")),
        (b"a-", Some("a-")),
        (b"MADE\0UP", None),
        (b"MADE\nUP", None),
        ("ナンバー".as_bytes(), None),
        (&[0xFF; 12], None),
        (&[b'9'; MAX_TEXT_CHARS + 1], None),
    ] {
        let number = SerialNumber::new(value);
        assert_eq!(number.as_ref().map(SerialNumber::expose), expected);
        let Ok(text) = str::from_utf8(value) else {
            continue;
        };
        // In a message, an unusable one does no harm.
        let hello = json!({
            "type": "hello", "protocol": 1, "version": "1", "time": "2026-12-22T15:14:00Z",
            "serial_number": text,
        });
        let Ok(CollectorMessage::Hello(hello)) = CollectorMessage::from_json(&hello.to_string())
        else {
            panic!("refused {text:?}");
        };
        assert_eq!(hello.serial_number, number);
    }
}

#[test]
fn a_serial_number_is_not_printed() {
    let status = CollectorMessage::Status(Status {
        ts: "2026-12-22T15:14:00Z".parse().unwrap(),
        state: DeviceState::Found,
        device_id: None,
        product_code: None,
        serial_number: SerialNumber::new(b"SIMULATED001"),
        ip: None,
        detail: None,
    });
    let text = format!("{status:?}");
    assert!(text.contains("SerialNumber(..)"), "{text}");
    assert!(!text.contains("SIMULATED"), "{text}");
}

#[test]
fn the_size_of_a_sample_is_about_that_of_its_json() {
    for (objects, values, bytes) in [(1, 1, 1), (3, 47, 4), (16, 13, 64), (1, 63, 255)] {
        let value = HexBytes::new(vec![1; bytes]).unwrap();
        let values = (0x80..0x80 + values).map(|epc| (Epc::new(epc).unwrap(), value.clone()));
        let values: BTreeMap<_, _> = values.collect();
        let raw: RawValues = (1..=objects)
            .map(|number| (properties::SOLAR.instance(number), values.clone()))
            .collect();
        let json = serde_json::to_string(&raw).unwrap().len();
        assert!(raw_size(&raw).abs_diff(json) < 20, "{json}");
    }
}

#[test]
fn oversized_messages_are_refused() {
    let text = " ".repeat(MAX_MESSAGE_BYTES + 1);
    assert!(matches!(
        CollectorMessage::from_json(&text),
        Err(MessageError::TooLarge(_))
    ));
}

#[test]
fn a_report_with_every_property_fits() {
    // About what one object of the real device returns when everything is read.
    let values: Vec<_> = (0x80..=0xB4)
        .map(|epc| (Epc::new(epc).unwrap(), HexBytes::new([0xFF; 20]).unwrap()))
        .collect();
    let raw = (1..=3)
        .map(|n| {
            (
                properties::BATTERY.instance(n),
                values.iter().cloned().collect(),
            )
        })
        .collect();
    let sample = Sample {
        ts: "2026-12-22T15:14:00Z".parse().unwrap(),
        raw,
    };
    let report = CollectorMessage::Report(Report {
        delivery: Delivery::Stored { seq: 1 },
        samples: vec![sample; MAX_SAMPLES_PER_REPORT],
    });
    assert!(report.to_json().is_ok());
}

#[test]
fn seq_of_a_broken_report() {
    let broken = r#"{"type":"report","seq":9,"samples":[{"ts":"?","raw":{}}]}"#;
    assert!(CollectorMessage::from_json(broken).is_err());
    assert_eq!(report_seq(broken), Some(9));
    assert_eq!(report_seq(r#"{"type":"report","live":true,"seq":9}"#), None);
    assert_eq!(report_seq(r#"{"type":"hello","seq":9}"#), None);
    assert_eq!(report_seq("{"), None);
}

#[test]
fn required_properties_by_class() {
    let codes = |class| {
        properties::required_for(class)
            .map(Epc::get)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        codes(properties::BATTERY),
        [
            0x88, 0xCF, 0xD3, 0xE4, 0xA8, 0xA9, 0xD6, 0xD8, 0xA3, 0xA4, 0xA5, 0xF0, 0xF8
        ]
    );
    assert_eq!(codes(properties::SOLAR), [0x88, 0xE0, 0xE1, 0xE3, 0xD1]);
    assert_eq!(codes(properties::PCS), [0x88, 0xE0, 0xE3, 0xE7, 0xF5, 0xF6]);
    let mut unique = REQUIRED_PROPERTIES.to_vec();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), REQUIRED_PROPERTIES.len());
}
