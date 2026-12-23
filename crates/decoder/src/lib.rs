//! Turns the raw ECHONET Lite values sent by a collector into metrics, and cumulative readings
//! into amounts of energy.
//!
//! Only the server uses this crate, so that a decoding rule can be corrected in one place.

mod decode;
mod energy;
mod metrics;

pub use decode::decode;
pub use energy::{
    EnergyDelta, EnergyFlows, MAX_PLAUSIBLE_POWER_W, PLAUSIBLE_ALLOWANCE_WH, energy_delta,
};
pub use metrics::{Decoded, Metric, Metrics, OperatingState, Problem, ProblemKind};
