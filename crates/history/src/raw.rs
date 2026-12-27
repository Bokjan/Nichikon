//! The values as a collector sends them, for the readings that go through the server like real ones.

use nichikon_decoder::Metrics;
use nichikon_protocol::{
    Epc, HexBytes, ObjectClass, RawValues,
    properties::{
        BATTERY, BATTERY_CHARGEABLE, BATTERY_CHARGED_AC, BATTERY_CHARGED_DC,
        BATTERY_DISCHARGE_CAPACITY, BATTERY_DISCHARGEABLE, BATTERY_DISCHARGED_AC,
        BATTERY_DISCHARGED_DC, BATTERY_HEALTH, BATTERY_MODE, BATTERY_MODE_SCHEDULE, BATTERY_POWER,
        BATTERY_SOC, BATTERY_STATE, FAULT_CODE, FAULT_STATUS, PCS, PCS_ENERGY_IN, PCS_ENERGY_OUT,
        PCS_GRID_CONNECTION, PCS_GRID_ENERGY, PCS_POWER, PCS_POWER_FLOW, SOLAR, SOLAR_GENERATED,
        SOLAR_POWER, SOLAR_RESTRAINT, SOLAR_SOLD,
    },
};

/// The way back from [`nichikon_decoder::decode`]. A fault is one of the battery.
pub fn encode(metrics: &Metrics) -> RawValues {
    // Every field by name, so that the compiler tells if a new one is left out.
    let Metrics {
        soc_percent,
        battery_power_w,
        pv_power_w,
        grid_power_w,
        house_power_w,
        pv_total_wh,
        charged_total_wh,
        discharged_total_wh,
        bought_total_wh,
        sold_total_wh,
        operating_state,
        fault,
        fault_code,
        health_percent,
        grid_connection,
        pcs_in_total_wh,
        pcs_out_total_wh,
        discharge_capacity_wh,
        chargeable_wh,
        dischargeable_wh,
        operation_mode,
        mode_schedule,
        output_restraint,
        charged_dc_total_wh,
        discharged_dc_total_wh,
        pcs_power_w,
        pv_sold_total_wh,
    } = *metrics;
    let mut raw = RawValues::new();
    let mut set = |class: ObjectClass, epc: Epc, value: Option<Vec<u8>>| {
        if let Some(value) = value {
            let value = HexBytes::new(value).expect("a short value");
            raw.entry(class.instance(1)).or_default().insert(epc, value);
        }
    };
    let word = |value: Option<u32>| value.map(|value| value.to_be_bytes().to_vec());
    let power = |value: Option<i32>| word(value.map(i32::cast_unsigned));
    let status = |fault: bool| vec![if fault { 0x41 } else { 0x42 }];

    set(BATTERY, FAULT_STATUS, fault.map(status));
    set(SOLAR, FAULT_STATUS, fault.map(|_| status(false)));
    set(PCS, FAULT_STATUS, fault.map(|_| status(false)));
    let code = fault_code.unwrap_or(0);
    set(BATTERY, FAULT_CODE, Some(code.to_be_bytes().to_vec()));
    set(
        BATTERY,
        BATTERY_STATE,
        operating_state.map(|state| vec![state.code()]),
    );
    set(BATTERY, BATTERY_POWER, power(battery_power_w));
    set(
        BATTERY,
        BATTERY_SOC,
        soc_percent.map(|percent| vec![percent]),
    );
    set(BATTERY, BATTERY_CHARGED_AC, word(charged_total_wh));
    set(BATTERY, BATTERY_DISCHARGED_AC, word(discharged_total_wh));
    set(BATTERY, BATTERY_CHARGED_DC, word(charged_dc_total_wh));
    set(BATTERY, BATTERY_DISCHARGED_DC, word(discharged_dc_total_wh));
    set(
        BATTERY,
        BATTERY_DISCHARGE_CAPACITY,
        word(discharge_capacity_wh),
    );
    set(BATTERY, BATTERY_CHARGEABLE, word(chargeable_wh));
    set(BATTERY, BATTERY_DISCHARGEABLE, word(dischargeable_wh));
    set(
        BATTERY,
        BATTERY_HEALTH,
        health_percent.map(|percent| vec![percent]),
    );
    set(
        BATTERY,
        BATTERY_MODE,
        operation_mode.map(|mode| vec![mode.code()]),
    );
    let schedule = mode_schedule.map(|schedule| schedule.to_bytes().to_vec());
    set(BATTERY, BATTERY_MODE_SCHEDULE, schedule);
    let solar = pv_power_w.map(|watts| (watts as u16).to_be_bytes().to_vec());
    set(SOLAR, SOLAR_POWER, solar);
    set(SOLAR, SOLAR_GENERATED, word(pv_total_wh));
    set(SOLAR, SOLAR_SOLD, word(pv_sold_total_wh));
    set(
        SOLAR,
        SOLAR_RESTRAINT,
        output_restraint.map(|state| vec![state.code()]),
    );
    set(PCS, PCS_ENERGY_IN, word(pcs_in_total_wh));
    set(PCS, PCS_ENERGY_OUT, word(pcs_out_total_wh));
    set(PCS, PCS_POWER, power(pcs_power_w));
    let connection = grid_connection.map(|connection| vec![connection.code()]);
    set(PCS, PCS_GRID_CONNECTION, connection);
    // The codes for "no data" stand for what is not known.
    let flow = [grid_power_w, house_power_w, Some(0), None];
    let flow = flow.map(|watts| watts.unwrap_or(i32::MAX).to_be_bytes());
    set(PCS, PCS_POWER_FLOW, Some(flow.as_flattened().to_vec()));
    let mut energy = [u32::MAX; 8];
    energy[0] = bought_total_wh.unwrap_or(u32::MAX);
    energy[1] = sold_total_wh.unwrap_or(u32::MAX);
    let energy = energy.map(u32::to_be_bytes);
    set(PCS, PCS_GRID_ENERGY, Some(energy.as_flattened().to_vec()));
    raw
}

#[cfg(test)]
mod tests {
    use jiff::{Timestamp, civil::Date, tz::TimeZone};
    use nichikon_decoder::decode;

    use super::*;
    use crate::home::{Event, Home};

    #[test]
    fn the_server_reads_what_is_meant() {
        let whole = i64::MIN..i64::MAX;
        for events in [
            vec![],
            vec![(whole.clone(), Event::Fault(258))],
            vec![(whole, Event::Islanded)],
        ] {
            let mut home = Home::new(1, TimeZone::UTC, events);
            let day = home.day(Date::constant(2026, 5, 2), Timestamp::MAX);
            assert!(day.readings.len() > 1_000);
            for (reading, _) in day.readings {
                let decoded = decode(&encode(&reading.metrics));
                assert_eq!(decoded.metrics, reading.metrics);
                assert_eq!(decoded.problems, []);
            }
        }
    }
}
