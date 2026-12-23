use std::fmt;

use nichikon_protocol::{Epc, ObjectClass, ObjectCode};

/// The metrics of one sample. A metric is `None` if its value was missing or unusable.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Metrics {
    /// State of charge of the battery in percent, 0 to 100.
    pub soc_percent: Option<u8>,
    /// Battery power in W; positive when charging, negative when discharging.
    pub battery_power_w: Option<i32>,
    /// Generated solar power in W.
    pub pv_power_w: Option<i32>,
    /// Power exchanged with the grid in W; negative when buying, positive when selling.
    pub grid_power_w: Option<i32>,
    /// Power used by the house in W.
    pub house_power_w: Option<i32>,
    /// Cumulative generated solar energy in Wh.
    pub pv_total_wh: Option<u32>,
    /// Cumulative energy charged into the battery in Wh, on the AC side.
    pub charged_total_wh: Option<u32>,
    /// Cumulative energy discharged from the battery in Wh, on the AC side.
    pub discharged_total_wh: Option<u32>,
    /// Cumulative energy bought from the grid in Wh.
    pub bought_total_wh: Option<u32>,
    /// Cumulative energy sold to the grid in Wh.
    pub sold_total_wh: Option<u32>,
    /// What the battery is doing.
    pub operating_state: Option<OperatingState>,
    /// `true` if any of the three objects reports a fault, `false` if all of them report none.
    /// `None` if no fault is known but an object did not say.
    pub fault: Option<bool>,

    // The rest is recorded to check the metrics above against, not to calculate with.
    /// Cumulative charged energy in Wh from the counter that is probably on the DC side. Using it
    /// in the house balance would be about 5 % off.
    pub charged_dc_unverified_total_wh: Option<u32>,
    /// Cumulative discharged energy in Wh from the counter that is probably on the DC side; see
    /// [`charged_dc_unverified_total_wh`](Self::charged_dc_unverified_total_wh).
    pub discharged_dc_unverified_total_wh: Option<u32>,
    /// Cumulative energy the PCS converted from AC to DC in Wh.
    ///
    /// **Do not use this in calculations yet.** The one value seen, 9900, equals the rated power
    /// of the device, so it may not be a counter at all.
    pub pcs_in_unverified_total_wh: Option<u32>,
    /// Cumulative energy the PCS converted from DC to AC in Wh. Includes what the house used, so
    /// it is not the energy sold.
    pub pcs_out_total_wh: Option<u32>,
    /// Power of the PCS in W; positive from AC to DC, negative from DC to AC.
    pub pcs_power_w: Option<i32>,
    /// Cumulative sold energy in Wh as counted by the solar object. Should follow
    /// [`sold_total_wh`](Self::sold_total_wh).
    pub pv_sold_total_wh: Option<u32>,
}

/// What the battery is doing (property 0xCF).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OperatingState {
    /// Charging at full speed.
    RapidCharging,
    /// Charging.
    Charging,
    /// Discharging.
    Discharging,
    /// Neither charging nor discharging.
    Standby,
    /// Test operation.
    Test,
    /// Automatic operation.
    Automatic,
    /// Restarting.
    Restart,
    /// Measuring its effective capacity.
    CapacityRecalculation,
    /// A state the standard calls "other", or a code it does not define.
    Other(u8),
}

impl From<u8> for OperatingState {
    fn from(code: u8) -> Self {
        match code {
            0x41 => Self::RapidCharging,
            0x42 => Self::Charging,
            0x43 => Self::Discharging,
            0x44 => Self::Standby,
            0x45 => Self::Test,
            0x46 => Self::Automatic,
            0x48 => Self::Restart,
            0x49 => Self::CapacityRecalculation,
            other => Self::Other(other),
        }
    }
}

impl OperatingState {
    /// The code the device uses, for storing the state. `From<u8>` is the way back.
    pub const fn code(self) -> u8 {
        match self {
            Self::RapidCharging => 0x41,
            Self::Charging => 0x42,
            Self::Discharging => 0x43,
            Self::Standby => 0x44,
            Self::Test => 0x45,
            Self::Automatic => 0x46,
            Self::Restart => 0x48,
            Self::CapacityRecalculation => 0x49,
            Self::Other(code) => code,
        }
    }
}

/// Result of decoding one sample.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Decoded {
    /// What could be decoded.
    pub metrics: Metrics,
    /// Why the rest could not, and anything else that looks wrong.
    pub problems: Vec<Problem>,
}

/// Names one field of [`Metrics`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[expect(missing_docs, reason = "each variant is the field of the same name")]
pub enum Metric {
    SocPercent,
    BatteryPowerW,
    PvPowerW,
    GridPowerW,
    HousePowerW,
    PvTotalWh,
    ChargedTotalWh,
    DischargedTotalWh,
    BoughtTotalWh,
    SoldTotalWh,
    OperatingState,
    Fault,
    ChargedDcUnverifiedTotalWh,
    DischargedDcUnverifiedTotalWh,
    PcsInUnverifiedTotalWh,
    PcsOutTotalWh,
    PcsPowerW,
    PvSoldTotalWh,
}

impl Metric {
    /// Name of the field in [`Metrics`].
    pub const fn name(self) -> &'static str {
        match self {
            Self::SocPercent => "soc_percent",
            Self::BatteryPowerW => "battery_power_w",
            Self::PvPowerW => "pv_power_w",
            Self::GridPowerW => "grid_power_w",
            Self::HousePowerW => "house_power_w",
            Self::PvTotalWh => "pv_total_wh",
            Self::ChargedTotalWh => "charged_total_wh",
            Self::DischargedTotalWh => "discharged_total_wh",
            Self::BoughtTotalWh => "bought_total_wh",
            Self::SoldTotalWh => "sold_total_wh",
            Self::OperatingState => "operating_state",
            Self::Fault => "fault",
            Self::ChargedDcUnverifiedTotalWh => "charged_dc_unverified_total_wh",
            Self::DischargedDcUnverifiedTotalWh => "discharged_dc_unverified_total_wh",
            Self::PcsInUnverifiedTotalWh => "pcs_in_unverified_total_wh",
            Self::PcsOutTotalWh => "pcs_out_total_wh",
            Self::PcsPowerW => "pcs_power_w",
            Self::PvSoldTotalWh => "pv_sold_total_wh",
        }
    }
}

impl fmt::Display for Metric {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Something in a sample that could not be used as expected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum Problem {
    /// A metric has no value.
    #[error("{metric} ({class} {epc}): {kind}")]
    Value {
        /// The metric concerned.
        metric: Metric,
        /// Class of the object it comes from.
        class: ObjectClass,
        /// Property it comes from.
        epc: Epc,
        /// What is wrong.
        kind: ProblemKind,
    },
    /// The sample has several objects of one class. Only `used` was decoded.
    #[error("{count} objects of class {}, only {used} is used", used.class())]
    SeveralInstances {
        /// The object that was decoded.
        used: ObjectCode,
        /// Number of objects of this class.
        count: usize,
    },
}

/// What is wrong with a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum ProblemKind {
    /// The sample does not have the object or the property.
    #[error("missing")]
    Missing,
    /// The value has the wrong number of bytes.
    #[error("unexpected length of {0} bytes")]
    Length(usize),
    /// The device sent the code for overflow, underflow or no data.
    #[error("no data (code {0:X})")]
    NoData(u32),
    /// The value is outside the range allowed for this property.
    #[error("{0} is out of range")]
    OutOfRange(i64),
}
