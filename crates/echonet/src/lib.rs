//! Read-only ECHONET Lite client: frames, property maps, multi-property Get and device discovery.
//!
//! By project policy this crate cannot write to a device. [`GetRequest`] is the only type that can
//! be turned into bytes, and [`Frame`], which represents any received message, has no encoder.

mod client;
mod discovery;
mod frame;
mod net;
mod property_map;
mod types;

pub use client::{Client, ClientConfig, Error, GetReply};
pub use discovery::{DiscoverOptions, Discovery, Node, Outcome};
pub use frame::{Frame, FrameError, GetRequest, Property, RequestError};
pub use net::{arp_neighbours, local_ip_towards, subnet_hosts, sweep_candidates};
pub use property_map::{PropertyMapError, decode_property_map};
pub use types::{Eoj, Epc, Esv, ParseError, UniqueId};

use std::net::Ipv4Addr;

/// UDP port assigned to ECHONET Lite.
pub const PORT: u16 = 3610;
/// Multicast group that every ECHONET Lite node listens on.
pub const MULTICAST_ADDR: Ipv4Addr = Ipv4Addr::new(224, 0, 23, 0);
