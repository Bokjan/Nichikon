use nichikon_protocol::{
    Epc, ObjectClass, RawValues,
    properties::{
        BATTERY, BATTERY_CHARGED_AC, BATTERY_CHARGED_DC, BATTERY_DISCHARGED_AC,
        BATTERY_DISCHARGED_DC, BATTERY_POWER, BATTERY_SOC, BATTERY_STATE, FAULT_STATUS, PCS,
        PCS_ENERGY_IN, PCS_ENERGY_OUT, PCS_GRID_ENERGY, PCS_POWER, PCS_POWER_FLOW, SOLAR,
        SOLAR_GENERATED, SOLAR_POWER, SOLAR_SOLD,
    },
};

use crate::{Decoded, Metric, Metrics, OperatingState, Problem, ProblemKind};

/// Upper limit the standard sets for energy counters and battery power, in Wh and W. A counter
/// goes on from 0 after it.
const STANDARD_MAX: u32 = 999_999_999;

/// Decodes one sample.
///
/// Never fails: a value that is missing or unusable leaves its metric `None` and adds a
/// [`Problem`].
///
/// Objects are found by class, whatever their instance number. If a class has several instances,
/// the lowest number is used and [`Problem::SeveralInstances`] is reported. They are not added up,
/// because a sum of counters would jump whenever one of them fails to answer. For the same reason,
/// a value missing from the first instance is not taken from another one.
pub fn decode(raw: &RawValues) -> Decoded {
    let mut reader = Reader {
        raw,
        problems: Vec::new(),
    };
    reader.report_several_instances();

    use Metric as M;
    let metrics = Metrics {
        soc_percent: reader.get(M::SocPercent, BATTERY, BATTERY_SOC, percent),
        battery_power_w: reader.get(M::BatteryPowerW, BATTERY, BATTERY_POWER, battery_power),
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
        charged_dc_unverified_total_wh: reader.get(
            M::ChargedDcUnverifiedTotalWh,
            BATTERY,
            BATTERY_CHARGED_DC,
            counter,
        ),
        discharged_dc_unverified_total_wh: reader.get(
            M::DischargedDcUnverifiedTotalWh,
            BATTERY,
            BATTERY_DISCHARGED_DC,
            counter,
        ),
        pcs_in_unverified_total_wh: reader.get(
            M::PcsInUnverifiedTotalWh,
            PCS,
            PCS_ENERGY_IN,
            counter,
        ),
        pcs_out_total_wh: reader.get(M::PcsOutTotalWh, PCS, PCS_ENERGY_OUT, counter),
        pcs_power_w: reader.get(M::PcsPowerW, PCS, PCS_POWER, |v| signed(exact(v)?)),
        pv_sold_total_wh: reader.get(M::PvSoldTotalWh, SOLAR, SOLAR_SOLD, counter),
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
    fn report_several_instances(&mut self) {
        for class in [BATTERY, SOLAR, PCS] {
            let mut objects = self.raw.range(class.instance(0)..=class.instance(0xFF));
            if let Some((used, _)) = objects.next() {
                let count = 1 + objects.count();
                if count > 1 {
                    self.problems
                        .push(Problem::SeveralInstances { used: *used, count });
                }
            }
        }
    }

    fn get<T>(
        &mut self,
        metric: Metric,
        class: ObjectClass,
        epc: Epc,
        decode: impl FnOnce(&[u8]) -> Result<T, ProblemKind>,
    ) -> Option<T> {
        self.raw
            .range(class.instance(0)..=class.instance(0xFF))
            .next()
            .and_then(|(_, values)| values.get(&epc))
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

fn signed(bytes: [u8; 4]) -> Result<i32, ProblemKind> {
    match i32::from_be_bytes(bytes) {
        i32::MAX | i32::MIN => Err(ProblemKind::NoData(u32::from_be_bytes(bytes))),
        number => Ok(number),
    }
}

fn percent(value: &[u8]) -> Result<u8, ProblemKind> {
    match exact(value)? {
        [number @ 0..=100] => Ok(number),
        [number] => Err(ProblemKind::OutOfRange(number.into())),
    }
}

fn battery_power(value: &[u8]) -> Result<i32, ProblemKind> {
    let number = signed(exact(value)?)?;
    if number.unsigned_abs() > STANDARD_MAX {
        return Err(ProblemKind::OutOfRange(number.into()));
    }
    Ok(number)
}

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
    if number > STANDARD_MAX {
        return Err(ProblemKind::OutOfRange(number.into()));
    }
    Ok(number)
}

fn flow(value: &[u8], index: usize) -> Result<i32, ProblemKind> {
    signed(word::<4>(value, index)?)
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

fn fault_status(value: &[u8]) -> Result<bool, ProblemKind> {
    match exact(value)? {
        [0x41] => Ok(true),
        [0x42] => Ok(false),
        [code] => Err(ProblemKind::OutOfRange(code.into())),
    }
}
