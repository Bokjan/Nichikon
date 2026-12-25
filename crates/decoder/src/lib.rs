//! Turns the raw ECHONET Lite values sent by a collector into metrics, and cumulative readings
//! into amounts of energy.
//!
//! Only the server uses this crate, so that a decoding rule can be corrected in one place.

mod decode;
mod energy;
mod metrics;

pub use decode::decode;
pub use energy::{
    EnergyDelta, MAX_PLAUSIBLE_POWER_W, OUTLIER_WINDOW, PLAUSIBLE_ALLOWANCE_WH, energy_delta,
    is_outlier,
};
pub use metrics::{
    Decoded, GridConnection, Metric, Metrics, ModeSchedule, OperatingState, OperationMode,
    OutputRestraint, Problem, ProblemKind, TimeOfDay,
};
