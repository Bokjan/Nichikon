use std::{net::IpAddr, time::Duration};

use jiff::Timestamp;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de, de::DeserializeOwned};

use crate::{
    HexBytes, LIVE_TTL, MAX_MESSAGE_BYTES, MAX_OBJECTS_PER_SAMPLE, MAX_SAMPLES_PER_REPORT,
    MAX_TEXT_CHARS, MIN_INTERVAL, NORMAL_INTERVAL, RawValues, SerialNumber,
};

/// A message from the collector to the server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CollectorMessage {
    /// First message on a connection.
    Hello(Hello),
    /// Measured samples.
    Report(Report),
    /// State of the device as the collector sees it.
    Status(Status),
}

/// A message from the server to the collector.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    /// Reports have been stored.
    Ack(Ack),
    /// Start or renew live mode.
    Live(Live),
    /// Something the collector sent was refused.
    Reject(Reject),
    /// Read another device from now on. Only for collectors that say in `hello` that they can.
    SwitchDevice(SwitchDevice),
}

/// First message on a connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    /// [`PROTOCOL_VERSION`](crate::PROTOCOL_VERSION) of the collector.
    pub protocol: u32,
    /// Version of the collector program.
    pub version: String,
    /// The collector's clock, for the server to compare with its own.
    pub time: Timestamp,
    /// Identification number of the device (property 0x83), if it has been found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<HexBytes>,
    /// Product code of the device (property 0x8C) without padding, if it is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product_code: Option<String>,
    /// Serial number of the device, if it has told one.
    #[serde(
        default,
        deserialize_with = "SerialNumber::deserialize_usable",
        skip_serializing_if = "Option::is_none"
    )]
    pub serial_number: Option<SerialNumber>,
    /// Whether the collector knows [`ServerMessage::SwitchDevice`]. Older ones do not say.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_switch_device: bool,
}

/// One or more samples.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// Whether the samples are to be stored. In JSON, the fields `live` and `seq`.
    pub delivery: Delivery,
    /// The samples, oldest first; at most
    /// [`MAX_SAMPLES_PER_REPORT`](crate::MAX_SAMPLES_PER_REPORT).
    pub samples: Vec<Sample>,
}

/// What happens to the samples of a report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    /// Stored, then acked.
    Stored {
        /// Position among the stored reports of this connection, from 1.
        seq: u64,
    },
    /// Shown to viewers and counted for its minute, but never stored itself, acked or sent again.
    Live,
}

/// The raw values read from the device at one moment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sample {
    /// When the values were read, in UTC.
    ///
    /// For a stored sample this is the full minute the reading was scheduled for, not the moment
    /// the answer arrived. Otherwise a restart within a minute would store that minute twice,
    /// since duplicates are found by comparing this value.
    pub ts: Timestamp,
    /// The values, uninterpreted. Properties that could not be read are left out.
    pub raw: RawValues,
}

/// State of the device. Sent after `hello` and whenever the state changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// When the collector noticed the state.
    pub ts: Timestamp,
    /// The state.
    pub state: DeviceState,
    /// Identification number of the device this is about. For
    /// [`DeviceState::OtherDeviceFound`], that of the other device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<HexBytes>,
    /// Product code of the same device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product_code: Option<String>,
    /// Serial number of the same device, if it has told one.
    #[serde(
        default,
        deserialize_with = "SerialNumber::deserialize_usable",
        skip_serializing_if = "Option::is_none"
    )]
    pub serial_number: Option<SerialNumber>,
    /// Current address of the same device in the home network.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip: Option<IpAddr>,
    /// Further explanation for people.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// State of the device as the collector sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceState {
    /// The device answers.
    Found,
    /// The device does not answer at any address.
    NotFound,
    /// The device answers again, at a different address.
    IpChanged,
    /// The expected device is missing, but a different one answers. Also if the expected one may not be
    /// used, see [`SwitchDevice`].
    OtherDeviceFound,
    /// No device is expected yet, and several answer. The collector uses none of them.
    SeveralDevicesFound,
    /// A state added by a newer collector.
    #[serde(untagged)]
    Other(String),
}

/// Confirms that reports have been stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ack {
    /// Every stored report of this connection up to this number is done with.
    pub seq: u64,
}

/// Starts live mode, or renews it: the new values replace the old ones. It ends by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Live {
    /// Seconds between readings. See [`Live::effective`].
    pub interval_secs: u32,
    /// Seconds until the collector stops by itself. See [`Live::effective`].
    pub ttl_secs: u32,
}

impl Live {
    /// The interval and the time to live that the collector has to apply.
    ///
    /// The server's wishes are kept within [`MIN_INTERVAL`] to [`NORMAL_INTERVAL`] and up to
    /// [`LIVE_TTL`], so that a faulty server cannot overload the device.
    pub fn effective(self) -> (Duration, Duration) {
        (
            Duration::from_secs(self.interval_secs.into()).clamp(MIN_INTERVAL, NORMAL_INTERVAL),
            Duration::from_secs(self.ttl_secs.into()).min(LIVE_TTL),
        )
    }
}

/// Tells the collector which device to use instead of the one that it remembers.
///
/// With `to`, it forgets the old one, remembers the new one instead, and searches for it at once.
///
/// Without `to`, the old one is not that of the site (any more), and it is not known which one is. The
/// collector stops reading it and searches as if it were missing: whatever else it finds is reported as
/// [`DeviceState::OtherDeviceFound`]. If there is nothing else, that is the old device itself. It still
/// remembers the old one, but not that it was told, so the server says it again on the next connection.
/// The same device as `from` and `to` ends this.
///
/// This only changes what the collector remembers; nothing is written to a device. The message has no
/// answer: the collector sends a [`Status`] as soon as it has found something.
///
/// It can arrive late or twice. A collector that does not remember the device in `from` (any more)
/// ignores it, so it can never lose the new one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwitchDevice {
    /// Identification number of the device that the collector remembers.
    pub from: HexBytes,
    /// Identification number of the device to read, as the collector has reported it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<HexBytes>,
}

/// Tells the collector that something was refused, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reject {
    /// The reason.
    pub code: RejectCode,
    /// With a number: some or all samples of that report were refused for good, and the collector
    /// must drop the report. The connection goes on, and later acks may cover this number.
    ///
    /// Without: the connection as a whole was refused. The server closes it, and the collector
    /// keeps its samples and tries again later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    /// The server's clock, so that the collector can log the difference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_time: Option<Timestamp>,
    /// Further explanation for the log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Why something was refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RejectCode {
    /// The clocks differ by more than [`MAX_CLOCK_SKEW`](crate::MAX_CLOCK_SKEW), as seen at
    /// `hello`, or later by a sample that is from the future or older than
    /// [`MAX_BACKFILL`](crate::MAX_BACKFILL).
    ///
    /// Always without `seq`: either clock may be the wrong one, so this ends the connection and the
    /// collector keeps its samples. Right after `hello`, when the clocks were just found to agree,
    /// it is the sample that is wrong. Its report is then refused with [`Self::InvalidMessage`] or
    /// [`Self::SampleTooOld`].
    ClockSkew,
    /// The server does not speak the collector's protocol version.
    UnsupportedProtocol,
    /// The message could not be read or broke a limit, or a sample is from the future although the
    /// clocks agree.
    InvalidMessage,
    /// A sample is older than [`MAX_BACKFILL`](crate::MAX_BACKFILL).
    SampleTooOld,
    /// The device belongs to a different site.
    DeviceMismatch,
    /// A reason added by a newer server.
    #[serde(untagged)]
    Other(String),
}

/// Why a message could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum MessageError {
    /// The message is larger than [`MAX_MESSAGE_BYTES`].
    #[error("message of {0} bytes is over the limit of {MAX_MESSAGE_BYTES}")]
    TooLarge(usize),
    /// A type this version does not know, probably from a newer peer. Log it and carry on.
    #[error("unknown message type {0:?}")]
    UnknownType(String),
    /// Not JSON, or not the fields the type requires.
    #[error("malformed message: {0}")]
    Malformed(#[from] serde_json::Error),
    /// Well-formed, but over one of the limits.
    #[error("invalid message: {0}")]
    Invalid(#[from] ValidationError),
}

/// Which limit a message breaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ValidationError {
    /// Over [`MAX_SAMPLES_PER_REPORT`](crate::MAX_SAMPLES_PER_REPORT).
    #[error("{0} samples in one report, at most {MAX_SAMPLES_PER_REPORT} allowed")]
    TooManySamples(usize),
    /// Over [`MAX_OBJECTS_PER_SAMPLE`](crate::MAX_OBJECTS_PER_SAMPLE).
    #[error("{0} objects in one sample, at most {MAX_OBJECTS_PER_SAMPLE} allowed")]
    TooManyObjects(usize),
    /// Sequence numbers start at 1, so that an ack of 0 can mean "nothing yet".
    #[error("seq must not be 0")]
    ZeroSeq,
    /// Longer than [`MAX_TEXT_CHARS`](crate::MAX_TEXT_CHARS), or with control characters, which
    /// could forge log lines.
    #[error("field {0} is too long or has control characters")]
    Text(&'static str),
}

impl CollectorMessage {
    const TYPES: &[&str] = &["hello", "report", "status"];

    /// Reads a message and checks it against the limits.
    pub fn from_json(text: &str) -> Result<Self, MessageError> {
        let message: Self = parse(text, Self::TYPES)?;
        message.validate()?;
        Ok(message)
    }

    /// Writes the message, after checking it against the limits the receiver will apply.
    pub fn to_json(&self) -> Result<String, MessageError> {
        self.validate()?;
        write(self)
    }

    fn validate(&self) -> Result<(), ValidationError> {
        match self {
            Self::Hello(hello) => {
                check_text("version", Some(&hello.version))?;
                check_text("product_code", hello.product_code.as_deref())
            }
            Self::Report(report) => report.validate(),
            Self::Status(status) => {
                if let DeviceState::Other(state) = &status.state {
                    check_text("state", Some(state))?;
                }
                check_text("product_code", status.product_code.as_deref())?;
                check_text("detail", status.detail.as_deref())
            }
        }
    }
}

impl ServerMessage {
    const TYPES: &[&str] = &["ack", "live", "reject", "switch_device"];

    /// Reads a message and checks it against the limits.
    pub fn from_json(text: &str) -> Result<Self, MessageError> {
        let message: Self = parse(text, Self::TYPES)?;
        message.validate()?;
        Ok(message)
    }

    /// Writes the message, after checking it against the limits the receiver will apply.
    pub fn to_json(&self) -> Result<String, MessageError> {
        self.validate()?;
        write(self)
    }

    fn validate(&self) -> Result<(), ValidationError> {
        match self {
            Self::Ack(_) | Self::Live(_) | Self::SwitchDevice(_) => Ok(()),
            Self::Reject(reject) => {
                if let RejectCode::Other(code) = &reject.code {
                    check_text("code", Some(code))?;
                }
                check_text("detail", reject.detail.as_deref())
            }
        }
    }
}

impl Report {
    fn validate(&self) -> Result<(), ValidationError> {
        if self.delivery == (Delivery::Stored { seq: 0 }) {
            return Err(ValidationError::ZeroSeq);
        }
        if self.samples.len() > MAX_SAMPLES_PER_REPORT {
            return Err(ValidationError::TooManySamples(self.samples.len()));
        }
        match self
            .samples
            .iter()
            .map(|sample| sample.raw.len())
            .find(|objects| *objects > MAX_OBJECTS_PER_SAMPLE)
        {
            Some(objects) => Err(ValidationError::TooManyObjects(objects)),
            None => Ok(()),
        }
    }
}

impl Serialize for Report {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Wire<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            seq: Option<u64>,
            live: bool,
            samples: &'a [Sample],
        }

        let (seq, live) = match self.delivery {
            Delivery::Stored { seq } => (Some(seq), false),
            Delivery::Live => (None, true),
        };
        Wire {
            seq,
            live,
            samples: &self.samples,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Report {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Wire {
            seq: Option<u64>,
            #[serde(default)]
            live: bool,
            samples: Vec<Sample>,
        }

        let wire = Wire::deserialize(deserializer)?;
        let delivery = match (wire.live, wire.seq) {
            (true, _) => Delivery::Live,
            (false, Some(seq)) => Delivery::Stored { seq },
            (false, None) => return Err(de::Error::missing_field("seq")),
        };
        Ok(Self {
            delivery,
            samples: wire.samples,
        })
    }
}

/// Finds the `seq` of a stored report that [`CollectorMessage::from_json`] refused.
///
/// The server needs it to answer with a [`Reject`] that names the report. Without that, the
/// collector would send the same broken report again on every connection.
pub fn report_seq(text: &str) -> Option<u64> {
    #[derive(Deserialize)]
    struct Head {
        r#type: String,
        #[serde(default)]
        live: bool,
        seq: u64,
    }

    let head: Head = serde_json::from_str(text).ok()?;
    (head.r#type == "report" && !head.live).then_some(head.seq)
}

fn parse<T: DeserializeOwned>(text: &str, types: &[&str]) -> Result<T, MessageError> {
    #[derive(Deserialize)]
    struct Head {
        r#type: String,
    }

    if text.len() > MAX_MESSAGE_BYTES {
        return Err(MessageError::TooLarge(text.len()));
    }
    serde_json::from_str(text).map_err(|error| match serde_json::from_str(text) {
        Ok(Head { r#type }) if !types.contains(&r#type.as_str()) => {
            MessageError::UnknownType(r#type.chars().take(MAX_TEXT_CHARS).collect())
        }
        _ => MessageError::Malformed(error),
    })
}

fn write<T: Serialize>(message: &T) -> Result<String, MessageError> {
    let text = serde_json::to_string(message)?;
    if text.len() > MAX_MESSAGE_BYTES {
        return Err(MessageError::TooLarge(text.len()));
    }
    Ok(text)
}

fn check_text(field: &'static str, text: Option<&str>) -> Result<(), ValidationError> {
    match text {
        Some(text) if text.chars().count() > MAX_TEXT_CHARS || text.contains(char::is_control) => {
            Err(ValidationError::Text(field))
        }
        _ => Ok(()),
    }
}
