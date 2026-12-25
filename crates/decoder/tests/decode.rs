//! Decoding of values read from a real device, and of everything that can be wrong with them.

use std::collections::BTreeSet;

use nichikon_decoder::*;
use nichikon_protocol::{CollectorMessage, REQUIRED_PROPERTIES, RawValues, properties};

/// Read from an ESS-T6XG1 at night, with the battery discharging. Identification numbers are
/// left out.
const DUMP: &[(&str, &str, &str)] = &[
    ("027D01", "88", "42"),
    ("027D01", "CF", "43"),
    ("027D01", "D3", "FFFFFF18"),
    ("027D01", "E4", "22"),
    ("027D01", "A8", "00004CE3"),
    ("027D01", "A9", "000040BB"),
    ("027D01", "D6", "00004423"),
    ("027D01", "D8", "0000490A"),
    ("027D01", "A3", "000032EA"),
    ("027D01", "A4", "000025CC"),
    ("027D01", "A5", "000010CD"),
    ("027D01", "F0", "02"),
    ("027D01", "F8", GREEN_F8),
    ("027901", "88", "42"),
    ("027901", "E0", "0000"),
    ("027901", "E1", "0000387B"),
    ("027901", "E3", "00000004"),
    ("027901", "D1", "44"),
    ("02A501", "88", "42"),
    ("02A501", "E0", "000026AC"),
    ("02A501", "E3", "000050A2"),
    ("02A501", "E7", "FFFFFF1C"),
    ("02A501", "F5", PCS_F5),
    ("02A501", "F6", PCS_F6),
];

const PCS_F5: &str = "FFFFFFE000000104000000007FFFFFFF";
const PCS_F6: &str = "0005466200000004FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF";

const GREEN_F8: &str = "020100010101020032";
/// Read after the mode was changed to selling.
const SELLING_F8: &str = "010100053B06000032";

/// F5 of the battery object, read about a second before that of the PCS.
const BATTERY_F5: &str = "FFFFFFDF00000109000000007FFFFFFF";

fn set(raw: &mut RawValues, object: &str, epc: &str, value: &str) {
    raw.entry(object.parse().unwrap())
        .or_default()
        .insert(epc.parse().unwrap(), value.parse().unwrap());
}

fn dump() -> RawValues {
    let mut raw = RawValues::new();
    for (object, epc, value) in DUMP {
        set(&mut raw, object, epc, value);
    }
    raw
}

fn dump_metrics() -> Metrics {
    Metrics {
        soc_percent: Some(34),
        battery_power_w: Some(-232),
        pv_power_w: Some(0),
        grid_power_w: Some(-32),
        house_power_w: Some(260),
        pv_total_wh: Some(14_459),
        charged_total_wh: Some(19_683),
        discharged_total_wh: Some(16_571),
        bought_total_wh: Some(345_698),
        sold_total_wh: Some(4),
        operating_state: Some(OperatingState::Discharging),
        fault: Some(false),
        fault_code: None,
        health_percent: None,
        grid_connection: None,
        charged_dc_total_wh: Some(18_698),
        discharged_dc_total_wh: Some(17_443),
        pcs_in_total_wh: Some(9_900),
        pcs_out_total_wh: Some(20_642),
        pcs_power_w: Some(-228),
        pv_sold_total_wh: Some(4),
        discharge_capacity_wh: Some(13_034),
        chargeable_wh: Some(9_676),
        dischargeable_wh: Some(4_301),
        operation_mode: Some(OperationMode::Green),
        mode_schedule: Some(ModeSchedule {
            mode: OperationMode::Green,
            charge_start: time(1, 0),
            charge_stop: time(1, 1),
            discharge_start: time(1, 2),
            discharge_stop: time(0, 50),
        }),
        output_restraint: Some(OutputRestraint::NotRestrained),
    }
}

fn time(hour: u8, minute: u8) -> TimeOfDay {
    TimeOfDay::new(hour, minute).unwrap()
}

/// Decodes the dump with one value replaced, and returns the metrics and the problem kinds.
fn with(object: &str, epc: &str, value: &str) -> (Metrics, Vec<ProblemKind>) {
    let mut raw = dump();
    set(&mut raw, object, epc, value);
    let decoded = decode(&raw);
    let kinds = decoded
        .problems
        .iter()
        .map(|problem| match problem {
            Problem::Value { kind, .. } => *kind,
            other => panic!("{other:?}"),
        })
        .collect();
    (decoded.metrics, kinds)
}

#[test]
fn real_dump() {
    let decoded = decode(&dump());
    assert_eq!(decoded.metrics, dump_metrics());
    assert_eq!(decoded.problems, []);
}

#[test]
fn power_flow_read_with_the_battery() {
    let (metrics, problems) = with("02A501", "F5", BATTERY_F5);
    assert_eq!(metrics.grid_power_w, Some(-33));
    assert_eq!(metrics.house_power_w, Some(265));
    assert_eq!(problems, []);
    // Solar, battery and grid add up to what the house uses.
    assert_eq!(
        metrics.pv_power_w.unwrap() - metrics.battery_power_w.unwrap() + 33,
        265
    );
}

#[test]
fn design_example() {
    let text = r#"{"type":"report","seq":1024,"live":false,"samples":[{
        "ts":"2026-12-22T15:14:00Z","raw":{
        "027D01":{"E4":"22","D3":"FFFFFF14"},"027901":{"E0":"0000"},
        "02A501":{"F5":"FFFFFFE10000010B000000007FFFFFFF"}}}]}"#;
    let CollectorMessage::Report(report) = CollectorMessage::from_json(text).unwrap() else {
        panic!("not a report");
    };
    let metrics = decode(&report.samples[0].raw).metrics;
    assert_eq!(
        metrics,
        Metrics {
            soc_percent: Some(34),
            battery_power_w: Some(-236),
            pv_power_w: Some(0),
            grid_power_w: Some(-31),
            house_power_w: Some(267),
            ..Metrics::default()
        }
    );
}

#[test]
fn an_empty_sample_asks_for_exactly_the_required_properties() {
    let decoded = decode(&RawValues::new());
    assert_eq!(decoded.metrics, Metrics::default());
    let asked: BTreeSet<_> = decoded
        .problems
        .iter()
        .map(|problem| match problem {
            Problem::Value {
                class,
                epc,
                kind: ProblemKind::Missing,
                ..
            } => (*class, *epc),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(asked, REQUIRED_PROPERTIES.iter().copied().collect());
}

#[test]
fn a_missing_value_affects_only_its_metrics() {
    for (object, epc, _) in DUMP {
        let mut expected = dump_metrics();
        match (*object, *epc) {
            (_, "88") => expected.fault = None,
            ("027D01", "CF") => expected.operating_state = None,
            ("027D01", "D3") => expected.battery_power_w = None,
            ("027D01", "E4") => expected.soc_percent = None,
            ("027D01", "A8") => expected.charged_total_wh = None,
            ("027D01", "A9") => expected.discharged_total_wh = None,
            ("027D01", "D6") => expected.discharged_dc_total_wh = None,
            ("027D01", "D8") => expected.charged_dc_total_wh = None,
            ("027D01", "A3") => expected.discharge_capacity_wh = None,
            ("027D01", "A4") => expected.chargeable_wh = None,
            ("027D01", "A5") => expected.dischargeable_wh = None,
            ("027D01", "F0") => expected.operation_mode = None,
            ("027D01", "F8") => expected.mode_schedule = None,
            ("027901", "D1") => expected.output_restraint = None,
            ("027901", "E0") => expected.pv_power_w = None,
            ("027901", "E1") => expected.pv_total_wh = None,
            ("027901", "E3") => expected.pv_sold_total_wh = None,
            ("02A501", "E0") => expected.pcs_in_total_wh = None,
            ("02A501", "E3") => expected.pcs_out_total_wh = None,
            ("02A501", "E7") => expected.pcs_power_w = None,
            ("02A501", "F5") => (expected.grid_power_w, expected.house_power_w) = (None, None),
            ("02A501", "F6") => (expected.bought_total_wh, expected.sold_total_wh) = (None, None),
            other => panic!("{other:?}"),
        }
        assert_eq!(without(object, epc), expected, "{object} {epc}");
    }
}

/// The metrics of the dump without one property.
fn without(object: &str, epc: &str) -> Metrics {
    let mut raw = dump();
    raw.get_mut(&object.parse().unwrap())
        .unwrap()
        .remove(&epc.parse().unwrap());
    decode(&raw).metrics
}

#[test]
fn no_data_codes() {
    for (object, epc, values) in [
        ("027D01", "D3", ["7FFFFFFF", "80000000"]),
        ("02A501", "E7", ["7FFFFFFF", "80000000"]),
        ("027901", "E0", ["FFFF", "FFFE"]),
    ] {
        for value in values {
            let (metrics, problems) = with(object, epc, value);
            let code = u32::from_str_radix(value, 16).unwrap();
            assert_eq!(problems, [ProblemKind::NoData(code)], "{object} {epc}");
            assert_eq!(metrics, without(object, epc), "{object} {epc}");
        }
    }
}

#[test]
fn counters_have_a_limit_but_no_code_for_no_data() {
    for (object, epc) in [
        ("027D01", "A8"),
        ("027D01", "A9"),
        ("027D01", "D6"),
        ("027D01", "D8"),
        ("027901", "E1"),
        ("027901", "E3"),
        ("02A501", "E0"),
        ("02A501", "E3"),
    ] {
        assert_eq!(with(object, epc, "3B9AC9FF").1, [], "{object} {epc}");
        for value in ["3B9ACA00", "FFFFFFFE", "FFFFFFFF"] {
            let (metrics, problems) = with(object, epc, value);
            let number = i64::from_str_radix(value, 16).unwrap();
            assert_eq!(problems, [ProblemKind::OutOfRange(number)]);
            assert_eq!(metrics, without(object, epc), "{object} {epc}");
        }
    }
}

#[test]
fn capacities_have_a_lower_limit_than_counters() {
    for epc in ["A3", "A4", "A5"] {
        let (metrics, problems) = with("027D01", epc, "000F4240");
        assert_eq!(problems, [], "{epc}");
        let capacities = [
            metrics.discharge_capacity_wh,
            metrics.chargeable_wh,
            metrics.dischargeable_wh,
        ];
        assert!(capacities.contains(&Some(1_000_000)), "{epc}");
        assert_eq!(with("027D01", epc, "00000000").1, [], "{epc}");
        for value in ["000F4241", "3B9AC9FF", "FFFFFFFF"] {
            let (metrics, problems) = with("027D01", epc, value);
            let number = i64::from_str_radix(value, 16).unwrap();
            assert_eq!(problems, [ProblemKind::OutOfRange(number)], "{epc}");
            assert_eq!(metrics, without("027D01", epc), "{epc}");
        }
    }
}

#[test]
fn one_unusable_number_in_a_list_affects_one_metric() {
    let power = |first: &str, second: &str| {
        let (metrics, problems) = with("02A501", "F5", &format!("{first}{second}000000007FFFFFFF"));
        ((metrics.grid_power_w, metrics.house_power_w), problems)
    };
    for code in ["7FFFFFFF", "80000000"] {
        let problem = vec![ProblemKind::NoData(u32::from_str_radix(code, 16).unwrap())];
        assert_eq!(
            power(code, "00000104"),
            ((None, Some(260)), problem.clone())
        );
        assert_eq!(power("FFFFFFE0", code), ((Some(-32), None), problem));
    }

    let energy = |first: &str, second: &str| {
        let rest = "F".repeat(48);
        let (metrics, problems) = with("02A501", "F6", &format!("{first}{second}{rest}"));
        ((metrics.bought_total_wh, metrics.sold_total_wh), problems)
    };
    for (value, problem) in [
        ("FFFFFFFF", ProblemKind::NoData(u32::MAX)),
        ("FFFFFFFE", ProblemKind::OutOfRange(0xFFFF_FFFE)),
        ("3B9ACA00", ProblemKind::OutOfRange(1_000_000_000)),
    ] {
        assert_eq!(energy(value, "00000004"), ((None, Some(4)), vec![problem]));
        assert_eq!(
            energy("00054662", value),
            ((Some(345_698), None), vec![problem])
        );
    }
}

#[test]
fn values_next_to_the_limits() {
    let first = |object, epc, value| with(object, epc, value).1.first().copied();

    assert_eq!(with("027D01", "E4", "64").0.soc_percent, Some(100));
    assert_eq!(
        first("027D01", "E4", "65"),
        Some(ProblemKind::OutOfRange(101))
    );

    assert_eq!(with("027901", "E0", "FFFD").0.pv_power_w, Some(65_533));
}

/// 7FFFFFFE is next to the code for "no data", but not a power that a house can have.
#[test]
fn power_has_a_limit_in_both_directions() {
    let list = |first: &str, second: &str| format!("{first}{second}000000007FFFFFFF");
    let read = |value: &str| {
        [
            with("027D01", "D3", value),
            with("02A501", "E7", value),
            with("02A501", "F5", &list(value, "00000104")),
            with("02A501", "F5", &list("FFFFFFE0", value)),
        ]
    };
    let powers = |results: [(Metrics, Vec<ProblemKind>); 4]| {
        let [(battery, a), (pcs, b), (grid, c), (house, d)] = results;
        let powers = [
            battery.battery_power_w,
            pcs.pcs_power_w,
            grid.grid_power_w,
            house.house_power_w,
        ];
        (powers, [a, b, c, d])
    };
    for (value, power) in [
        ("00000000", 0),
        ("000186A0", 100_000),
        ("FFFE7960", -100_000),
    ] {
        let expected = ([Some(power); 4], [const { Vec::new() }; 4]);
        assert_eq!(powers(read(value)), expected, "{value}");
    }
    for (value, power) in [
        ("000186A1", 100_001),
        ("FFFE795F", -100_001),
        ("7FFFFFFE", 2_147_483_646),
        ("80000001", -2_147_483_647),
    ] {
        let problems = [(); 4].map(|()| vec![ProblemKind::OutOfRange(power)]);
        assert_eq!(powers(read(value)), ([None; 4], problems), "{value}");
    }
}

#[test]
fn wrong_lengths() {
    for (object, epc, value) in DUMP {
        let bytes = value.len() / 2;
        let long = format!("{value}00");
        let lengths = (1..bytes)
            .map(|shorter| &value[..shorter * 2])
            .chain([long.as_str()]);
        // The lists carry two metrics each.
        let count = if matches!(*epc, "F5" | "F6") { 2 } else { 1 };
        for wrong in lengths {
            let (metrics, problems) = with(object, epc, wrong);
            let expected = vec![ProblemKind::Length(wrong.len() / 2); count];
            assert_eq!(problems, expected, "{object} {epc} {wrong}");
            assert_eq!(metrics, without(object, epc), "{object} {epc} {wrong}");
        }
    }
}

#[test]
fn any_fault_counts() {
    for object in ["027D01", "027901", "02A501"] {
        let (metrics, problems) = with(object, "88", "41");
        assert_eq!(metrics.fault, Some(true), "{object}");
        assert_eq!(problems, []);

        let (metrics, problems) = with(object, "88", "00");
        assert_eq!(metrics.fault, None, "{object}");
        assert_eq!(problems, [ProblemKind::OutOfRange(0)]);
    }
    // A known fault is not hidden by an object that does not answer.
    let mut raw = dump();
    set(&mut raw, "02A501", "88", "41");
    raw.remove(&"027901".parse().unwrap());
    assert_eq!(decode(&raw).metrics.fault, Some(true));
}

#[test]
fn operating_states_keep_their_code() {
    for code in 0..=0xFF {
        assert_eq!(OperatingState::from(code).code(), code);
    }
    let state = |value| with("027D01", "CF", value).0.operating_state;
    assert_eq!(state("44"), Some(OperatingState::Standby));
    assert_eq!(state("40"), Some(OperatingState::Other(0x40)));
    assert_eq!(state("47"), Some(OperatingState::Other(0x47)));
}

#[test]
fn operation_modes_keep_their_code() {
    for code in 0..=0xFF {
        assert_eq!(OperationMode::from(code).code(), code);
    }
    for (value, mode) in [
        ("01", OperationMode::Selling),
        ("02", OperationMode::Green),
        ("03", OperationMode::ManualCharging),
        ("00", OperationMode::Other(0)),
        ("04", OperationMode::Other(4)),
    ] {
        let (metrics, problems) = with("027D01", "F0", value);
        assert_eq!(metrics.operation_mode, Some(mode), "{value}");
        assert_eq!(problems, [], "{value}");
    }
}

#[test]
fn schedules_keep_their_bytes() {
    let selling = ModeSchedule {
        mode: OperationMode::Selling,
        charge_start: time(1, 0),
        charge_stop: time(5, 59),
        discharge_start: time(6, 0),
        discharge_stop: time(0, 50),
    };
    let (metrics, problems) = with("027D01", "F8", SELLING_F8);
    assert_eq!(metrics.mode_schedule, Some(selling));
    assert_eq!(problems, []);
    assert_eq!(
        (selling.charge_stop.hour(), selling.charge_stop.minute()),
        (5, 59)
    );

    // An unknown mode, and the first and the last time of a day.
    for bytes in [
        selling.to_bytes(),
        [9, 0, 0, 23, 59, 23, 59, 0, 0],
        [2, 1, 2, 3, 4, 5, 6, 7, 8],
    ] {
        let (metrics, problems) = with("027D01", "F8", &hex(&bytes));
        assert_eq!(metrics.mode_schedule.unwrap().to_bytes(), bytes);
        assert_eq!(problems, []);
    }
}

#[test]
fn a_schedule_with_an_impossible_time_is_refused() {
    for position in 1..9 {
        let limit = if position % 2 == 1 { 24 } else { 60 };
        for wrong in [limit, 0xFF] {
            let mut bytes = [2, 1, 0, 1, 1, 1, 2, 0, 50];
            bytes[position] = wrong;
            let (metrics, problems) = with("027D01", "F8", &hex(&bytes));
            assert_eq!(problems, [ProblemKind::OutOfRange(wrong.into())]);
            assert_eq!(metrics, without("027D01", "F8"), "{position} {wrong}");
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02X}")).collect()
}

#[test]
fn restraint_is_known_only_with_a_code_of_the_standard() {
    for (value, restraint, is_restrained) in [
        ("41", OutputRestraint::OutputControl, true),
        ("42", OutputRestraint::OtherReason, true),
        ("43", OutputRestraint::UnknownReason, true),
        ("44", OutputRestraint::NotRestrained, false),
    ] {
        let (metrics, problems) = with("027901", "D1", value);
        assert_eq!(metrics.output_restraint, Some(restraint), "{value}");
        assert_eq!(problems, [], "{value}");
        assert_eq!(restraint.is_restrained(), is_restrained, "{value}");
        assert_eq!(OutputRestraint::try_from(restraint.code()), Ok(restraint));
    }
    for (value, problem) in [
        ("45", ProblemKind::NoData(0x45)),
        ("00", ProblemKind::OutOfRange(0)),
        ("40", ProblemKind::OutOfRange(0x40)),
        ("46", ProblemKind::OutOfRange(0x46)),
        ("FF", ProblemKind::OutOfRange(0xFF)),
    ] {
        let (metrics, problems) = with("027901", "D1", value);
        assert_eq!(problems, [problem], "{value}");
        assert_eq!(metrics, without("027901", "D1"), "{value}");
    }
}

#[test]
fn the_fault_code_is_the_first_one_that_is_not_zero() {
    let decode_with = |codes: [Option<&str>; 3]| {
        let mut raw = dump();
        for (object, code) in ["027D01", "027901", "02A501"].iter().zip(codes) {
            if let Some(code) = code {
                set(&mut raw, object, "89", code);
            }
        }
        decode(&raw)
    };
    for (codes, expected) in [
        ([Some("0001"), Some("0002"), Some("0003")], Some(1)),
        ([Some("0000"), Some("0002"), Some("0003")], Some(2)),
        ([Some("0000"), Some("0000"), Some("FFFF")], Some(0xFFFF)),
        ([None, None, Some("0102")], Some(0x0102)),
        ([Some("0000"), Some("0000"), Some("0000")], None),
        // Live readings do not have it, which is not worth a message.
        ([None, None, None], None),
    ] {
        let decoded = decode_with(codes);
        assert_eq!(decoded.metrics.fault_code, expected, "{codes:?}");
        // Whether there is a fault is told by another property.
        assert_eq!(decoded.metrics.fault, Some(false));
        assert_eq!(decoded.problems, [], "{codes:?}");
    }
    let decoded = decode_with([Some("01"), Some("0002"), None]);
    assert_eq!(decoded.metrics.fault_code, Some(2));
    let problem = Problem::Value {
        metric: Metric::FaultCode,
        class: properties::BATTERY,
        epc: properties::FAULT_CODE,
        kind: ProblemKind::Length(1),
    };
    assert_eq!(decoded.problems, [problem]);
}

/// Neither is in live readings, which is not worth a message.
#[test]
fn health_and_grid_connection_are_optional() {
    let metrics = decode(&dump()).metrics;
    assert_eq!(
        (metrics.health_percent, metrics.grid_connection),
        (None, None)
    );

    for (value, percent) in [("00", 0), ("63", 99), ("64", 100)] {
        let (metrics, problems) = with("027D01", "E5", value);
        assert_eq!(metrics.health_percent, Some(percent), "{value}");
        assert_eq!(problems, [], "{value}");
    }
    for (value, connection, is_islanded) in [
        ("00", GridConnection::ReverseFlow, false),
        ("01", GridConnection::Independent, true),
        ("02", GridConnection::NoReverseFlow, false),
    ] {
        let (metrics, problems) = with("02A501", "D0", value);
        assert_eq!(metrics.grid_connection, Some(connection), "{value}");
        assert_eq!(problems, [], "{value}");
        assert_eq!(connection.is_islanded(), is_islanded, "{value}");
        assert_eq!(GridConnection::try_from(connection.code()), Ok(connection));
    }
    for (object, epc, value, problem) in [
        ("027D01", "E5", "65", ProblemKind::OutOfRange(101)),
        ("027D01", "E5", "FF", ProblemKind::OutOfRange(255)),
        ("027D01", "E5", "0064", ProblemKind::Length(2)),
        ("02A501", "D0", "03", ProblemKind::NoData(3)),
        ("02A501", "D0", "04", ProblemKind::OutOfRange(4)),
        ("02A501", "D0", "FF", ProblemKind::OutOfRange(255)),
        ("02A501", "D0", "0001", ProblemKind::Length(2)),
        // Those of other objects have a similar meaning, but only one source counts.
        ("027901", "D0", "01", ProblemKind::Missing),
        ("027D01", "DB", "01", ProblemKind::Missing),
    ] {
        let (metrics, problems) = with(object, epc, value);
        assert_eq!(metrics, dump_metrics(), "{object} {epc} {value}");
        let expected = match problem {
            ProblemKind::Missing => vec![],
            problem => vec![problem],
        };
        assert_eq!(problems, expected, "{object} {epc} {value}");
    }
}

#[test]
fn only_the_first_instance_is_used() {
    let mut raw = dump();
    set(&mut raw, "027D02", "E4", "50");
    set(&mut raw, "027D02", "D3", "00000064");
    let decoded = decode(&raw);
    assert_eq!(decoded.metrics, dump_metrics());
    let unused = Problem::UnusedInstances {
        used: properties::BATTERY.instance(1),
        count: 1,
    };
    assert_eq!(decoded.problems, [unused]);
    assert_eq!(
        unused.to_string(),
        "1 object(s) of class 027D ignored, only 027D01 is used"
    );

    // A gap in the first one is not filled from the second.
    raw.get_mut(&"027D01".parse().unwrap())
        .unwrap()
        .remove(&properties::BATTERY_SOC);
    assert_eq!(decode(&raw).metrics.soc_percent, None);

    // Nor does the second one take its place when it does not answer at all.
    raw.remove(&"027D01".parse().unwrap());
    let decoded = decode(&raw);
    let mut without_battery = dump();
    without_battery.remove(&"027D01".parse().unwrap());
    assert_eq!(decoded.metrics, decode(&without_battery).metrics);
    assert_eq!(decoded.problems[0], unused);
}

#[test]
fn other_objects_are_ignored() {
    let mut raw = dump();
    set(&mut raw, "0EF001", "88", "41");
    set(&mut raw, "027E01", "E4", "10");
    let decoded = decode(&raw);
    assert_eq!(decoded.metrics, dump_metrics());
    assert_eq!(decoded.problems, []);
}

#[test]
fn problems_are_readable() {
    let mut raw = dump();
    set(&mut raw, "027901", "E0", "FFFF");
    assert_eq!(
        decode(&raw).problems[0].to_string(),
        "pv_power_w (0279 E0): no data (code FFFF)"
    );
}
