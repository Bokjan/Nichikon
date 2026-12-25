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

use crate::{
    Decoded, GridConnection, Metric, Metrics, OperatingState, OperationMode, OutputRestraint,
    Problem, ProblemKind,
};

/// Upper limit the standard sets for energy counters, in Wh. A counter goes on from 0 after it.
const COUNTER_MAX: u32 = 999_999_999;

/// Highest power, in W and in either direction, that is believed.
///
/// The standard allows 999,999,999 W for the battery and nothing is known about the
/// vendor-specific values. This is ten times what this class of device can do, and more than a
/// house can have from the grid, so a value beyond it is a code or in an unknown format.
const POWER_MAX: u32 = 100_000;

/// Highest amount of energy in a battery, in Wh, that is believed. Far more than one for a house can
/// hold, so a value beyond it is a code or in an unknown format.
const CAPACITY_MAX: u32 = 1_000_000;

/// Instance number of the objects that are decoded. Numbers start at 1, and the known device has
/// one object of each class.
const INSTANCE: u8 = 1;

/// Decodes one sample.
///
/// Never fails: a value that is missing or unusable leaves its metric `None` and adds a
/// [`Problem`].
///
/// Of each class, only the object with instance number [`INSTANCE`] is used, and any other one is
/// reported as [`Problem::UnusedInstances`]. A sample cannot tell whether an object does not exist
/// or just did not answer. So if another one took its place, or if they were added up, the
/// counters would jump whenever one of them fails to answer, and that would look like energy.
pub fn decode(raw: &RawValues) -> Decoded {
    let mut reader = Reader {
        raw,
        problems: Vec::new(),
    };
    reader.report_unused_instances();

    use Metric as M;
    let metrics = Metrics {
        soc_percent: reader.get(M::SocPercent, BATTERY, BATTERY_SOC, percent),
        battery_power_w: reader.get(M::BatteryPowerW, BATTERY, BATTERY_POWER, |v| {
            power(exact(v)?)
        }),
        pv_power_w: reader.get(M::PvPowerW, SOLAR, SOLAR_POWER, solar_power),
        grid_power_w: reader.get(M::GridPowerW, PCS, PCS_POWER_FLOW, |v| flow(v, 0)),
        house_power_w: reader.get(M::HousePowerW, PCS, PCS_POWER_FLOW, |v| flow(v, 1)),
        pv_total_wh: reader.get(M::PvTotalWh, SOLAR, SOLAR_GENERATED, counter),
        charged_total_wh: reader.get(M::ChargedTotalWh, BATTERY, BATTERY_CHARGED_AC, counter),
        discharged_total_wh: reader.get(
            M::DischargedTotalWh,
            BATTERY,
            BATTERY_DISCHARGED_AC,
            counter,
        ),
        bought_total_wh: reader.get(M::BoughtTotalWh, PCS, PCS_GRID_ENERGY, |v| {
            grid_counter(v, 0)
        }),
        sold_total_wh: reader.get(M::SoldTotalWh, PCS, PCS_GRID_ENERGY, |v| grid_counter(v, 1)),
        operating_state: reader.get(M::OperatingState, BATTERY, BATTERY_STATE, state),
        fault: reader.fault(),
        fault_code: reader.fault_code(),
        health_percent: reader.get_optional(M::HealthPercent, BATTERY, BATTERY_HEALTH, percent),
        grid_connection: reader.get_optional(
            M::GridConnection,
            PCS,
            PCS_GRID_CONNECTION,
            grid_connection,
        ),
        charged_dc_total_wh: reader.get(M::ChargedDcTotalWh, BATTERY, BATTERY_CHARGED_DC, counter),
        discharged_dc_total_wh: reader.get(
            M::DischargedDcTotalWh,
            BATTERY,
            BATTERY_DISCHARGED_DC,
            counter,
        ),
        pcs_in_total_wh: reader.get(M::PcsInTotalWh, PCS, PCS_ENERGY_IN, counter),
        pcs_out_total_wh: reader.get(M::PcsOutTotalWh, PCS, PCS_ENERGY_OUT, counter),
        pcs_power_w: reader.get(M::PcsPowerW, PCS, PCS_POWER, |v| power(exact(v)?)),
        pv_sold_total_wh: reader.get(M::PvSoldTotalWh, SOLAR, SOLAR_SOLD, counter),
        discharge_capacity_wh: reader.get(
            M::DischargeCapacityWh,
            BATTERY,
            BATTERY_DISCHARGE_CAPACITY,
            capacity,
        ),
        chargeable_wh: reader.get(M::ChargeableWh, BATTERY, BATTERY_CHARGEABLE, capacity),
        dischargeable_wh: reader.get(M::DischargeableWh, BATTERY, BATTERY_DISCHARGEABLE, capacity),
        operation_mode: reader.get(M::OperationMode, BATTERY, BATTERY_MODE, mode),
        mode_schedule: reader.get(M::ModeSchedule, BATTERY, BATTERY_MODE_SCHEDULE, |v| {
            v.try_into()
        }),
        output_restraint: reader.get(M::OutputRestraint, SOLAR, SOLAR_RESTRAINT, restraint),
    };
    Decoded {
        metrics,
        problems: reader.problems,
    }
}

struct Reader<'a> {
    raw: &'a RawValues,
    problems: Vec<Problem>,
}

impl Reader<'_> {
    fn report_unused_instances(&mut self) {
        for class in [BATTERY, SOLAR, PCS] {
            let used = class.instance(INSTANCE);
            let objects = self.raw.range(class.instance(0)..=class.instance(0xFF));
            let count = objects.filter(|(object, _)| **object != used).count();
            if count > 0 {
                self.problems.push(Problem::UnusedInstances { used, count });
            }
        }
    }

    fn value(&self, class: ObjectClass, epc: Epc) -> Option<&HexBytes> {
        self.raw.get(&class.instance(INSTANCE))?.get(&epc)
    }

    fn get<T>(
        &mut self,
        metric: Metric,
        class: ObjectClass,
        epc: Epc,
        decode: impl FnOnce(&[u8]) -> Result<T, ProblemKind>,
    ) -> Option<T> {
        self.value(class, epc)
            .ok_or(ProblemKind::Missing)
            .and_then(|value| decode(value.as_bytes()))
            .map_err(|kind| {
                self.problems.push(Problem::Value {
                    metric,
                    class,
                    epc,
                    kind,
                });
            })
            .ok()
    }

    /// For a property that is not required, so that live readings do not have it. That it is missing is
    /// not a problem.
    fn get_optional<T>(
        &mut self,
        metric: Metric,
        class: ObjectClass,
        epc: Epc,
        decode: impl FnOnce(&[u8]) -> Result<T, ProblemKind>,
    ) -> Option<T> {
        self.value(class, epc)?;
        self.get(metric, class, epc, decode)
    }

    fn fault(&mut self) -> Option<bool> {
        let faults = [BATTERY, SOLAR, PCS]
            .map(|class| self.get(Metric::Fault, class, FAULT_STATUS, fault_status));
        if faults.contains(&Some(true)) {
            Some(true)
        } else if faults.contains(&None) {
            None
        } else {
            Some(false)
        }
    }

    /// The first code that is not 0.
    fn fault_code(&mut self) -> Option<u16> {
        let mut first = None;
        for class in [BATTERY, SOLAR, PCS] {
            let code = self.get_optional(Metric::FaultCode, class, FAULT_CODE, fault_code);
            first = first.or(code.filter(|code| *code != 0));
        }
        first
    }
}

/// The whole value as exactly `N` bytes.
fn exact<const N: usize>(value: &[u8]) -> Result<[u8; N], ProblemKind> {
    value
        .try_into()
        .map_err(|_| ProblemKind::Length(value.len()))
}

/// Number `index` in a vendor-specific list of exactly `N` 32-bit numbers.
///
/// The format is undocumented and a firmware update could change it. A different length suggests
/// that it has, and then no position in the list can be trusted.
fn word<const N: usize>(value: &[u8], index: usize) -> Result<[u8; 4], ProblemKind> {
    match value.as_chunks() {
        (words, []) if words.len() == N => Ok(words[index]),
        _ => Err(ProblemKind::Length(value.len())),
    }
}

fn power(bytes: [u8; 4]) -> Result<i32, ProblemKind> {
    match i32::from_be_bytes(bytes) {
        i32::MAX | i32::MIN => Err(ProblemKind::NoData(u32::from_be_bytes(bytes))),
        number if number.unsigned_abs() > POWER_MAX => Err(ProblemKind::OutOfRange(number.into())),
        number => Ok(number),
    }
}

fn percent(value: &[u8]) -> Result<u8, ProblemKind> {
    match exact(value)? {
        [number @ 0..=100] => Ok(number),
        [number] => Err(ProblemKind::OutOfRange(number.into())),
    }
}

/// Two bytes cannot exceed [`POWER_MAX`].
fn solar_power(value: &[u8]) -> Result<i32, ProblemKind> {
    match u16::from_be_bytes(exact(value)?) {
        code @ 0xFFFE.. => Err(ProblemKind::NoData(code.into())),
        number => Ok(number.into()),
    }
}

/// The standard defines no "no data" code for counters, only the upper limit.
fn counter(value: &[u8]) -> Result<u32, ProblemKind> {
    in_counter_range(u32::from_be_bytes(exact(value)?))
}

fn in_counter_range(number: u32) -> Result<u32, ProblemKind> {
    if number > COUNTER_MAX {
        return Err(ProblemKind::OutOfRange(number.into()));
    }
    Ok(number)
}

fn capacity(value: &[u8]) -> Result<u32, ProblemKind> {
    match u32::from_be_bytes(exact(value)?) {
        number if number > CAPACITY_MAX => Err(ProblemKind::OutOfRange(number.into())),
        number => Ok(number),
    }
}

fn flow(value: &[u8], index: usize) -> Result<i32, ProblemKind> {
    power(word::<4>(value, index)?)
}

fn grid_counter(value: &[u8], index: usize) -> Result<u32, ProblemKind> {
    match u32::from_be_bytes(word::<8>(value, index)?) {
        code @ u32::MAX => Err(ProblemKind::NoData(code)),
        number => in_counter_range(number),
    }
}

fn state(value: &[u8]) -> Result<OperatingState, ProblemKind> {
    let [code] = exact(value)?;
    Ok(code.into())
}

fn mode(value: &[u8]) -> Result<OperationMode, ProblemKind> {
    let [code] = exact(value)?;
    Ok(code.into())
}

fn restraint(value: &[u8]) -> Result<OutputRestraint, ProblemKind> {
    let [code] = exact(value)?;
    code.try_into()
}

fn grid_connection(value: &[u8]) -> Result<GridConnection, ProblemKind> {
    let [code] = exact(value)?;
    code.try_into()
}

fn fault_code(value: &[u8]) -> Result<u16, ProblemKind> {
    Ok(u16::from_be_bytes(exact(value)?))
}

fn fault_status(value: &[u8]) -> Result<bool, ProblemKind> {
    match exact(value)? {
        [0x41] => Ok(true),
        [0x42] => Ok(false),
        [code] => Err(ProblemKind::OutOfRange(code.into())),
    }
}
