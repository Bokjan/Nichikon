//! The weather at a home, for the picture on the page of the present.
//!
//! If the owner has entered the postal code, it is that of a weather service, [`Forecasts`]. There is no job for
//! this: the service is asked only when somebody looks at a home. Otherwise it is guessed, [`Guesses`].
//!
//! # What must not get out
//!
//! * The [`PostalCode`] never leaves the server, except to the owner. The weather service gets the middle of a
//!   [`Cell`], and nothing about the home, the user or this project.
//! * A cell tells roughly where a home is. So neither is ever logged, and viewers get whole degrees only.

mod cache;
mod forecast;
mod guess;
mod place;
mod service;

pub(crate) use forecast::Forecasts;
pub(crate) use guess::Guesses;
pub(crate) use place::{Cell, PostalCode};
pub use service::WeatherService;

use serde::Serialize;
use utoipa::ToSchema;

/// What the sky is like. What is not known is `None`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Sky {
    /// How much of it is covered by clouds, in percent.
    pub cloud_cover: Option<u8>,
    pub precipitation: Option<Precipitation>,
    /// Also `None` if nothing falls.
    pub intensity: Option<Intensity>,
}

/// What falls from the sky. `none`: it is known that nothing does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Precipitation {
    None,
    Rain,
    Snow,
}

/// How strongly it rains or snows, by the words of the Japan Meteorological Agency. `light` is less than 3 mm
/// of rain or 1 cm of snow in an hour, and `heavy` at least 20 mm or 3 cm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Intensity {
    Light,
    Moderate,
    Heavy,
}
