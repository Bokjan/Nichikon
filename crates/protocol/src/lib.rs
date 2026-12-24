//! Messages exchanged between the collector and the server, and the constants both sides share.
//!
//! The collector opens a WebSocket to [`COLLECTOR_PATH`] and sends [`CollectorMessage`]s; the
//! server answers with [`ServerMessage`]s. Each message is one JSON object in one text frame, and
//! its `type` field says which message it is.
//!
//! # Connection
//!
//! The first message on a connection is [`Hello`]. If the server cannot work with the collector it
//! sends a [`Reject`] without `seq` and closes the connection. There is no positive answer to
//! `hello`; the collector may send reports right after it, because nothing is lost until a report
//! is acked.
//!
//! # Sequence numbers
//!
//! `seq` numbers the stored reports of **one connection**: it starts at 1 on every new connection
//! and grows by 1 with each stored report. It is therefore never persisted, and a restarted
//! collector cannot collide with its earlier self.
//!
//! * The server handles reports in the order received, and sends [`Ack`] after the samples are
//!   committed. An ack covers every report up to and including its `seq`.
//! * The collector keeps the samples of a report until it is acked or refused by a [`Reject`] that
//!   names its `seq`. When the connection is lost, it sends whatever is left again on the next
//!   connection, under new numbers. It never sends a report twice on one connection.
//! * A sample can arrive twice if the connection was lost between commit and ack. The server
//!   removes duplicates by site and [`Sample::ts`], not by `seq`.
//!
//! # Live reports
//!
//! The server keeps live mode on for as long as a collector is connected, unless it is set to be
//! content with one reading a minute. Without a server, live mode runs out by itself.
//!
//! A live report ([`Delivery::Live`]) has no `seq`. The server shows it to viewers and counts it for
//! the average and the extremes of its minute. As such it is never stored, acked, buffered or sent
//! again. The reading taken on the full minute is sent twice while live mode is on: at once as a
//! live report, and as a stored one when everything else has been read.
//!
//! # Which device a site has
//!
//! The server takes samples once it knows that the collector reads the device of the site. The device in
//! `hello` is what the collector remembers. It may be gone, so that only confirms a device that the
//! site has already. The first one of a site is taken from a [`Status`], which says that it has been
//! found. Every other one is only taken when the owner of the site says so.
//!
//! With a [`SwitchDevice`] the server tells the collector to change to the device of the site, or not to
//! use the one that it reads. Whether that is necessary is seen from each [`Status`] alone, so a lost
//! message does no harm.
//!
//! # Compatibility
//!
//! Unknown fields are ignored. An unknown message type gives [`MessageError::UnknownType`], which
//! the receiver should log and skip without closing the connection. New fields must be optional.
//! Changes that do not fit these rules need a new [`PROTOCOL_VERSION`] and a new path.

mod limits;
mod message;
pub mod properties;
mod raw;
mod serial_number;

pub use limits::*;
pub use message::{
    Ack, CollectorMessage, Delivery, DeviceState, Hello, Live, MessageError, Reject, RejectCode,
    Report, Sample, ServerMessage, Status, SwitchDevice, ValidationError, report_seq,
};
pub use properties::REQUIRED_PROPERTIES;
pub use raw::{Epc, HexBytes, HexError, ObjectClass, ObjectCode, RawValues, raw_size};
pub use serial_number::SerialNumber;
