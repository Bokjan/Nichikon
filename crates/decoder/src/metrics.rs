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
    /// Cumulative energy charged into the battery in Wh, converted to the AC side. About 5 % more
    /// than [`battery_power_w`](Self::battery_power_w) adds up to.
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
    /// Number of the fault, as the device gives it: the first one that is not 0 of the battery, the
    /// solar panels and the PCS. What the numbers mean is not public. `None` if there is none, and
    /// in live readings, which do not ask for it.
    pub fault_code: Option<u16>,
    /// State of health of the battery in percent, 0 to 100, as the device calculates it. `None` in live
    /// readings, which do not ask for it.
    pub health_percent: Option<u8>,
    /// Whether the PCS is connected to the grid. `None` in live readings, which do not ask for it.
    pub grid_connection: Option<GridConnection>,

    /// Cumulative energy the PCS converted from AC to DC in Wh.
    pub pcs_in_total_wh: Option<u32>,
    /// Cumulative energy the PCS converted from DC to AC in Wh. Includes what the house used, so
    /// it is not the energy sold.
    pub pcs_out_total_wh: Option<u32>,

    /// Energy in Wh that a full battery can discharge, on the AC side. Recorded to see how
    /// the battery ages.
    pub discharge_capacity_wh: Option<u32>,
    /// Energy in Wh that can still be charged, on the AC side.
    pub chargeable_wh: Option<u32>,
    /// Energy in Wh that can still be discharged, on the AC side.
    pub dischargeable_wh: Option<u32>,
    /// The mode selected for the battery.
    pub operation_mode: Option<OperationMode>,
    /// What automatic operation does and when.
    pub mode_schedule: Option<ModeSchedule>,
    /// Whether and why the output of the solar panels is restrained.
    pub output_restraint: Option<OutputRestraint>,

    // The rest is recorded to check the metrics above against, not to calculate with.
    /// Cumulative charged energy in Wh on the DC side.
    pub charged_dc_total_wh: Option<u32>,
    /// Cumulative discharged energy in Wh on the DC side.
    pub discharged_dc_total_wh: Option<u32>,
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

/// Mode selected for the battery (vendor-specific property 0xF0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OperationMode {
    /// Sells as much solar power as possible.
    Selling,
    /// Uses as much solar power as possible in the house.
    Green,
    /// Charges because somebody asked for it, and then returns to automatic operation.
    ManualCharging,
    /// A mode whose code is not known, such as the AI mode.
    Other(u8),
}

impl From<u8> for OperationMode {
    fn from(code: u8) -> Self {
        match code {
            0x01 => Self::Selling,
            0x02 => Self::Green,
            0x03 => Self::ManualCharging,
            other => Self::Other(other),
        }
    }
}

impl OperationMode {
    /// The code the device uses, for storing the mode. `From<u8>` is the way back.
    pub const fn code(self) -> u8 {
        match self {
            Self::Selling => 0x01,
            Self::Green => 0x02,
            Self::ManualCharging => 0x03,
            Self::Other(code) => code,
        }
    }
}

/// The mode of automatic operation and its times (vendor-specific property 0xF8).
///
/// While the battery is charged manually, this is still the mode it returns to afterwards.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ModeSchedule {
    /// The mode that the times belong to.
    pub mode: OperationMode,
    /// When charging starts.
    pub charge_start: TimeOfDay,
    /// When charging stops.
    pub charge_stop: TimeOfDay,
    /// When discharging starts.
    pub discharge_start: TimeOfDay,
    /// When discharging stops. Can be earlier than the start, and is on the next day then.
    pub discharge_stop: TimeOfDay,
}

impl ModeSchedule {
    /// The value the device uses, for storing the schedule. `TryFrom<&[u8]>` is the way back.
    pub const fn to_bytes(self) -> [u8; 9] {
        [
            self.mode.code(),
            self.charge_start.hour,
            self.charge_start.minute,
            self.charge_stop.hour,
            self.charge_stop.minute,
            self.discharge_start.hour,
            self.discharge_start.minute,
            self.discharge_stop.hour,
            self.discharge_stop.minute,
        ]
    }
}

impl TryFrom<&[u8]> for ModeSchedule {
    type Error = ProblemKind;

    fn try_from(value: &[u8]) -> Result<Self, ProblemKind> {
        let [mode, a, b, c, d, e, f, g, h] = value
            .try_into()
            .map_err(|_| ProblemKind::Length(value.len()))?;
        Ok(Self {
            mode: OperationMode::from(mode),
            charge_start: TimeOfDay::new(a, b)?,
            charge_stop: TimeOfDay::new(c, d)?,
            discharge_start: TimeOfDay::new(e, f)?,
            discharge_stop: TimeOfDay::new(g, h)?,
        })
    }
}

/// A time on the clock of the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TimeOfDay {
    hour: u8,
    minute: u8,
}

impl TimeOfDay {
    /// Refuses an hour over 23 and a minute over 59.
    pub const fn new(hour: u8, minute: u8) -> Result<Self, ProblemKind> {
        if hour > 23 {
            Err(ProblemKind::OutOfRange(hour as i64))
        } else if minute > 59 {
            Err(ProblemKind::OutOfRange(minute as i64))
        } else {
            Ok(Self { hour, minute })
        }
    }

    /// The hour, 0 to 23.
    pub const fn hour(self) -> u8 {
        self.hour
    }

    /// The minute, 0 to 59.
    pub const fn minute(self) -> u8 {
        self.minute
    }
}

/// Whether and why the output of the solar panels is restrained (property 0xD1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OutputRestraint {
    /// Restrained by output control, which the grid operator asks for.
    OutputControl,
    /// Restrained for another reason, such as the voltage of the grid.
    OtherReason,
    /// Restrained, but the device does not know why.
    UnknownReason,
    /// Not restrained.
    NotRestrained,
}

impl TryFrom<u8> for OutputRestraint {
    type Error = ProblemKind;

    fn try_from(code: u8) -> Result<Self, ProblemKind> {
        match code {
            0x41 => Ok(Self::OutputControl),
            0x42 => Ok(Self::OtherReason),
            0x43 => Ok(Self::UnknownReason),
            0x44 => Ok(Self::NotRestrained),
            // The device does not know whether the output is restrained.
            0x45 => Err(ProblemKind::NoData(code.into())),
            _ => Err(ProblemKind::OutOfRange(code.into())),
        }
    }
}

impl OutputRestraint {
    /// The code the device uses, for storing the state. `TryFrom<u8>` is the way back.
    pub const fn code(self) -> u8 {
        match self {
            Self::OutputControl => 0x41,
            Self::OtherReason => 0x42,
            Self::UnknownReason => 0x43,
            Self::NotRestrained => 0x44,
        }
    }

    /// Whether the output is restrained, for whatever reason.
    pub const fn is_restrained(self) -> bool {
        !matches!(self, Self::NotRestrained)
    }
}

/// Whether the PCS is connected to the grid (property 0xD0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GridConnection {
    /// Connected, and energy may flow into the grid.
    ReverseFlow,
    /// Not connected: the home is supplied without the grid. The device does not say why.
    Independent,
    /// Connected, but no energy may flow into the grid.
    NoReverseFlow,
}

impl TryFrom<u8> for GridConnection {
    type Error = ProblemKind;

    fn try_from(code: u8) -> Result<Self, ProblemKind> {
        match code {
            0x00 => Ok(Self::ReverseFlow),
            0x01 => Ok(Self::Independent),
            0x02 => Ok(Self::NoReverseFlow),
            // The device does not know whether it is connected.
            0x03 => Err(ProblemKind::NoData(code.into())),
            _ => Err(ProblemKind::OutOfRange(code.into())),
        }
    }
}

impl GridConnection {
    /// The code the device uses, for storing the state. `TryFrom<u8>` is the way back.
    pub const fn code(self) -> u8 {
        match self {
            Self::ReverseFlow => 0x00,
            Self::Independent => 0x01,
            Self::NoReverseFlow => 0x02,
        }
    }

    /// Whether the home is supplied without the grid.
    pub const fn is_islanded(self) -> bool {
        matches!(self, Self::Independent)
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
    FaultCode,
    HealthPercent,
    GridConnection,
    ChargedDcTotalWh,
    DischargedDcTotalWh,
    PcsInTotalWh,
    PcsOutTotalWh,
    PcsPowerW,
    PvSoldTotalWh,
    DischargeCapacityWh,
    ChargeableWh,
    DischargeableWh,
    OperationMode,
    ModeSchedule,
    OutputRestraint,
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
            Self::FaultCode => "fault_code",
            Self::HealthPercent => "health_percent",
            Self::GridConnection => "grid_connection",
            Self::ChargedDcTotalWh => "charged_dc_total_wh",
            Self::DischargedDcTotalWh => "discharged_dc_total_wh",
            Self::PcsInTotalWh => "pcs_in_total_wh",
            Self::PcsOutTotalWh => "pcs_out_total_wh",
            Self::PcsPowerW => "pcs_power_w",
            Self::PvSoldTotalWh => "pv_sold_total_wh",
            Self::DischargeCapacityWh => "discharge_capacity_wh",
            Self::ChargeableWh => "chargeable_wh",
            Self::DischargeableWh => "dischargeable_wh",
            Self::OperationMode => "operation_mode",
            Self::ModeSchedule => "mode_schedule",
            Self::OutputRestraint => "output_restraint",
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
    /// The sample has other objects of a class than the one that is decoded.
    #[error("{count} object(s) of class {} ignored, only {used} is used", used.class())]
    UnusedInstances {
        /// The object that is decoded, whether or not the sample has it.
        used: ObjectCode,
        /// Number of objects that were ignored.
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
