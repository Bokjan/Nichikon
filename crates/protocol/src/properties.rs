//! The properties the server needs, shared so that the collector reads exactly those.

use crate::{Epc, ObjectClass};

/// Storage battery.
pub const BATTERY: ObjectClass = ObjectClass::new(0x02, 0x7D);
/// Household solar power generation.
pub const SOLAR: ObjectClass = ObjectClass::new(0x02, 0x79);
/// Multiple input power conditioner (PCS).
pub const PCS: ObjectClass = ObjectClass::new(0x02, 0xA5);

/// Fault status; the same in every class.
pub const FAULT_STATUS: Epc = Epc::literal(0x88);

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
/// Battery: cumulative discharged energy in Wh, probably on the DC side. For comparison only.
pub const BATTERY_DISCHARGED_DC: Epc = Epc::literal(0xD6);
/// Battery: cumulative charged energy in Wh, probably on the DC side. For comparison only.
pub const BATTERY_CHARGED_DC: Epc = Epc::literal(0xD8);

/// Solar: generated power in W.
pub const SOLAR_POWER: Epc = Epc::literal(0xE0);
/// Solar: cumulative generated energy in Wh.
pub const SOLAR_GENERATED: Epc = Epc::literal(0xE1);
/// Solar: cumulative sold energy in Wh. For comparison only.
pub const SOLAR_SOLD: Epc = Epc::literal(0xE3);

/// PCS: cumulative energy converted from AC to DC in Wh. For comparison only, and suspect: see
/// docs/protocol.md, section 7.5.
pub const PCS_ENERGY_IN: Epc = Epc::literal(0xE0);
/// PCS: cumulative energy converted from DC to AC in Wh. For comparison only.
pub const PCS_ENERGY_OUT: Epc = Epc::literal(0xE3);
/// PCS: power in W, positive from AC to DC. For comparison only.
pub const PCS_POWER: Epc = Epc::literal(0xE7);
/// PCS, vendor specific: grid power and house consumption in W.
pub const PCS_POWER_FLOW: Epc = Epc::literal(0xF5);
/// PCS, vendor specific: cumulative bought and sold energy in Wh.
pub const PCS_GRID_ENERGY: Epc = Epc::literal(0xF6);

/// Everything the collector has to read for one sample, grouped by object class.
///
/// The collector reads these from each instance of the class that the device lists, and leaves out
/// what the device does not answer.
///
/// On the real device, only requests for up to 8 battery properties and up to 4 PCS properties
/// are confirmed to be answered in full. The PCS has more than that here, so the collector must
/// be ready to split a request.
pub const REQUIRED_PROPERTIES: &[(ObjectClass, Epc)] = &[
    (BATTERY, FAULT_STATUS),
    (BATTERY, BATTERY_STATE),
    (BATTERY, BATTERY_POWER),
    (BATTERY, BATTERY_SOC),
    (BATTERY, BATTERY_CHARGED_AC),
    (BATTERY, BATTERY_DISCHARGED_AC),
    (BATTERY, BATTERY_DISCHARGED_DC),
    (BATTERY, BATTERY_CHARGED_DC),
    (SOLAR, FAULT_STATUS),
    (SOLAR, SOLAR_POWER),
    (SOLAR, SOLAR_GENERATED),
    (SOLAR, SOLAR_SOLD),
    (PCS, FAULT_STATUS),
    (PCS, PCS_ENERGY_IN),
    (PCS, PCS_ENERGY_OUT),
    (PCS, PCS_POWER),
    (PCS, PCS_POWER_FLOW),
    (PCS, PCS_GRID_ENERGY),
];

/// The required properties of one class, in the order of [`REQUIRED_PROPERTIES`].
pub fn required_for(class: ObjectClass) -> impl Iterator<Item = Epc> {
    REQUIRED_PROPERTIES
        .iter()
        .filter(move |(c, _)| *c == class)
        .map(|(_, epc)| *epc)
}
