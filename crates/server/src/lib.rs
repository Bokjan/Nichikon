//! The Nichikon server: receives readings from collectors, stores and summarizes them, and passes
//! them on to viewers.
//!
//! * [`Server`] ties everything together and runs it.
//! * [`collector`] is the WebSocket endpoint that collectors connect to.
//! * [`ingest`] stores samples and marks what has to be summarized again.
//! * [`rollup`] calculates the 15-minute, hourly and daily summaries.
//! * `energy` reads the energy of hours, days and longer times from these, and what is known about it.
//! * [`backfill`] stores a long past at once, for the made-up history of development.
//! * [`partitions`] creates monthly partitions and drops expired ones.
//! * [`health`] finds out whether a running server works.
//! * [`hub`] keeps the live state in memory: the newest readings, and which collectors are connected.
//! * `presence` tells how the collectors of a home are, for the screens, the events and the notifications.
//! * `events` records when a home was offline or its device missing, which later readings would hide.
//! * [`minutes`] calculates average and extremes of the power within each minute.
//! * [`accounts`] manages users, sites and collector tokens.
//! * [`invitations`] manages the links with which others get to see a home, or get an account.
//! * [`resets`] manages the links with which users set a new password.
//! * `outgoing` is the only way out, for notifications and the weather.
//! * [`push`] sends notifications to browsers.
//! * `subscriptions` keeps where they are sent.
//! * `notifier` decides what is told about a home, and has it sent.
//! * `weather` finds out what the weather at a home is.
//! * `api` is what browsers talk to: login, sessions and the data for the screens.
//! * `web` serves the pages themselves, if the program has been built with the feature `web`.
//!
//! # Queries
//!
//! SQL is checked when compiling, against the descriptions in `.sqlx`. After changing a query or
//! a migration, start `scripts/dev-db.sh` and run `scripts/sqlx-prepare.sh`.

pub mod accounts;
mod api;
pub mod backfill;
mod client;
pub mod collector;
mod config;
pub mod db;
mod energy;
mod events;
pub mod health;
pub mod hub;
pub mod ingest;
pub mod invitations;
pub mod minutes;
mod notifier;
mod outgoing;
pub mod partitions;
mod presence;
pub mod push;
pub mod resets;
pub mod rollup;
mod server;
mod subscriptions;
mod token;
mod weather;
#[cfg(any(feature = "web", test))]
mod web;

pub use api::openapi;
pub use client::Network;
pub use config::{
    Clock, ConnectionLimits, LiveTiming, LoginLimits, NotificationTiming, Retention, ServerConfig,
    WeatherTiming,
};
pub use server::Server;
pub use token::{LinkToken, Token};
pub use weather::WeatherService;

/// So much time without readings is not worth mentioning. It is enough for those that are lost when a
/// collector is started again or the network fails for a moment. What is older says nothing about the
/// present.
pub(crate) const TOLERANCE: jiff::SignedDuration = jiff::SignedDuration::from_mins(3);

/// Identifies a site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SiteId(pub i64);

/// Identifies a user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UserId(pub i64);

/// Identifies a collector, which is the same as one token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CollectorId(pub i64);

/// Metrics decoded from one sample.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    /// When the values were read.
    pub ts: jiff::Timestamp,
    /// The values.
    pub metrics: nichikon_decoder::Metrics,
}
