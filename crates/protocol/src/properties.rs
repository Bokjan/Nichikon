//! The properties that both sides have to know by name.

use crate::{Epc, ObjectClass};

/// Storage battery.
pub const BATTERY: ObjectClass = ObjectClass::new(0x02, 0x7D);
/// Household solar power generation.
pub const SOLAR: ObjectClass = ObjectClass::new(0x02, 0x79);
/// Multiple input power conditioner (PCS).
pub const PCS: ObjectClass = ObjectClass::new(0x02, 0xA5);

/// Fault status; the same in every class.
pub const FAULT_STATUS: Epc = Epc::literal(0x88);
/// Fault code, 0 if there is no fault; the same in every class. Not required, so only the readings of
/// every full minute have it.
pub const FAULT_CODE: Epc = Epc::literal(0x89);

/// Identification number; the same in every class.
pub const UNIQUE_ID: Epc = Epc::literal(0x83);
/// Serial number; the same in every class.
pub const SERIAL_NUMBER: Epc = Epc::literal(0x8D);
/// What tells one device from all others. It is reported once, as part of the identity of the
/// device, and does not belong in the time series.
pub const IDENTIFYING: [Epc; 2] = [UNIQUE_ID, SERIAL_NUMBER];
/// Maps of the properties that a device announces, accepts and gives; the same in every class.
pub const PROPERTY_MAPS: [Epc; 3] = [Epc::literal(0x9D), Epc::literal(0x9E), Epc::literal(0x9F)];

/// Battery: current operating state.
pub const BATTERY_STATE: Epc = Epc::literal(0xCF);
/// Battery: charging (positive) or discharging (negative) power in W.
pub const BATTERY_POWER: Epc = Epc::literal(0xD3);
/// Battery: state of charge in percent.
pub const BATTERY_SOC: Epc = Epc::literal(0xE4);
/// Battery: cumulative charged energy in Wh, on the AC side.
pub const BATTERY_CHARGED_AC: Epc = Epc::literal(0xA8);
/// Battery: cumulative discharged energy in Wh, on the AC side.
pub const BATTERY_DISCHARGED_AC: Epc = Epc::literal(0xA9);
/// Battery: cumulative discharged energy in Wh, on the DC side. For comparison only.
pub const BATTERY_DISCHARGED_DC: Epc = Epc::literal(0xD6);
/// Battery: cumulative charged energy in Wh, on the DC side. For comparison only.
pub const BATTERY_CHARGED_DC: Epc = Epc::literal(0xD8);
/// Battery: energy in Wh that a full battery can discharge, on the AC side.
pub const BATTERY_DISCHARGE_CAPACITY: Epc = Epc::literal(0xA3);
/// Battery: energy in Wh that can still be charged, on the AC side.
pub const BATTERY_CHARGEABLE: Epc = Epc::literal(0xA4);
/// Battery: energy in Wh that can still be discharged, on the AC side.
pub const BATTERY_DISCHARGEABLE: Epc = Epc::literal(0xA5);
/// Battery: state of health in percent. Not required, like [`FAULT_CODE`].
pub const BATTERY_HEALTH: Epc = Epc::literal(0xE5);
/// Battery, vendor specific: operation mode.
pub const BATTERY_MODE: Epc = Epc::literal(0xF0);
/// Battery, vendor specific: mode of automatic operation, and when it charges and discharges.
pub const BATTERY_MODE_SCHEDULE: Epc = Epc::literal(0xF8);

/// Solar: generated power in W.
pub const SOLAR_POWER: Epc = Epc::literal(0xE0);
/// Solar: cumulative generated energy in Wh.
pub const SOLAR_GENERATED: Epc = Epc::literal(0xE1);
/// Solar: cumulative sold energy in Wh. For comparison only.
pub const SOLAR_SOLD: Epc = Epc::literal(0xE3);
/// Solar: whether and why the output is restrained.
pub const SOLAR_RESTRAINT: Epc = Epc::literal(0xD1);

/// PCS: cumulative energy converted from AC to DC in Wh.
pub const PCS_ENERGY_IN: Epc = Epc::literal(0xE0);
/// PCS: cumulative energy converted from DC to AC in Wh.
pub const PCS_ENERGY_OUT: Epc = Epc::literal(0xE3);
/// PCS: power in W, positive from AC to DC. For comparison only.
pub const PCS_POWER: Epc = Epc::literal(0xE7);
/// PCS: whether it is connected to the grid. Not required, like [`FAULT_CODE`].
pub const PCS_GRID_CONNECTION: Epc = Epc::literal(0xD0);
/// PCS, vendor specific: grid power and house consumption in W.
pub const PCS_POWER_FLOW: Epc = Epc::literal(0xF5);
/// PCS, vendor specific: cumulative bought and sold energy in Wh.
pub const PCS_GRID_ENERGY: Epc = Epc::literal(0xF6);

/// What the server needs in every reading: for the present state, for the energy, and to compare
/// with. Grouped by object class. The collector reads these first and tries hard to get them. Once a
/// minute, it then adds whatever else the device gives. The server uses some of that as well, such as
/// [`FAULT_CODE`], but can do without.
///
/// The collector reads these from each instance of the class that the device lists, and leaves out
/// what the device does not answer.
///
/// The real device answers one request for all properties of an object, up to 52, in full. That
/// is known for one model and firmware only, so the collector still splits a request that is not
/// answered in full.
pub const REQUIRED_PROPERTIES: &[(ObjectClass, Epc)] = &[
    (BATTERY, FAULT_STATUS),
    (BATTERY, BATTERY_STATE),
    (BATTERY, BATTERY_POWER),
    (BATTERY, BATTERY_SOC),
    (BATTERY, BATTERY_CHARGED_AC),
    (BATTERY, BATTERY_DISCHARGED_AC),
    (BATTERY, BATTERY_DISCHARGED_DC),
    (BATTERY, BATTERY_CHARGED_DC),
    (BATTERY, BATTERY_DISCHARGE_CAPACITY),
    (BATTERY, BATTERY_CHARGEABLE),
    (BATTERY, BATTERY_DISCHARGEABLE),
    (BATTERY, BATTERY_MODE),
    (BATTERY, BATTERY_MODE_SCHEDULE),
    (SOLAR, FAULT_STATUS),
    (SOLAR, SOLAR_POWER),
    (SOLAR, SOLAR_GENERATED),
    (SOLAR, SOLAR_SOLD),
    (SOLAR, SOLAR_RESTRAINT),
    (PCS, FAULT_STATUS),
    (PCS, PCS_ENERGY_IN),
    (PCS, PCS_ENERGY_OUT),
    (PCS, PCS_POWER),
    (PCS, PCS_POWER_FLOW),
    (PCS, PCS_GRID_ENERGY),
];

/// Whether the collector may put a property into a sample.
pub fn is_reportable(epc: Epc) -> bool {
    !IDENTIFYING.contains(&epc) && !PROPERTY_MAPS.contains(&epc)
}

/// The required properties of one class, in the order of [`REQUIRED_PROPERTIES`].
pub fn required_for(class: ObjectClass) -> impl Iterator<Item = Epc> {
    REQUIRED_PROPERTIES
        .iter()
        .filter(move |(c, _)| *c == class)
        .map(|(_, epc)| *epc)
}
