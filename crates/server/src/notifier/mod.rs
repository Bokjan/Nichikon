//! Tells users when something begins in a home that they should know of, and when that is over: a fault, a time
//! without the grid, a collector that is offline, and a device that does not answer.
//!
//! * `judge` decides what is told. It knows neither the database nor the clock.
//! * [`Teller`] asks it every few seconds about all homes, and writes down what was decided together with a
//!   message for each browser that is to get it, in one transaction.
//! * [`Courier`] sends these messages. So neither a restart nor a crash forgets one.
//! * `texts` is what users read.
//!
//! # When something is over
//!
//! An end is told only once it has been over for ten minutes without a break, and says since when. What comes back
//! before that was never over for anybody. So what a phone shows is not contradicted a moment later, and
//! something that comes and goes is told once.
//!
//! # Who gets what
//!
//! The start goes to everybody who has a browser registered and wants this kind at the moment in which it is
//! told, and the end to those who were told of the start. Whoever comes in between gets neither. Directly before
//! each attempt, the database is asked whether the user is still logged in there, still sees the home and still
//! wants it.
//!
//! # Once, or at least once
//!
//! What was decided is never decided again. A message can be sent again if nobody knows what became of the last
//! attempt: after a crash, or if the push service did not answer. It has the same tag, so it takes the place of
//! the first one on the screen.

mod courier;
mod judge;
mod teller;
mod texts;

pub(crate) use courier::Courier;
pub(crate) use teller::Teller;

use crate::SiteId;

/// What can be told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Fault,
    Islanded,
    CollectorOffline,
    DeviceNotFound,
}

impl Kind {
    const ALL: [Self; 4] = [
        Self::Fault,
        Self::Islanded,
        Self::CollectorOffline,
        Self::DeviceNotFound,
    ];

    fn column(self) -> &'static str {
        match self {
            Self::Fault => "fault",
            Self::Islanded => "islanded",
            Self::CollectorOffline => "collector_offline",
            Self::DeviceNotFound => "device_not_found",
        }
    }

    fn from_column(column: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.column() == column)
    }

    /// Whether it is about the device, so that it means nothing any more for a home that has another one.
    fn is_of_device(self) -> bool {
        self != Self::CollectorOffline
    }

    /// The same for start and end, and different for each home. So on the screen and at the push service, the end
    /// takes the place of the start.
    fn tag(self, site: SiteId) -> String {
        format!("site-{}-{}", site.0, self.column())
    }
}
