use std::time::Duration;

/// Version of the message format, sent in [`Hello::protocol`](crate::Hello::protocol).
///
/// Goes up only for changes that an older peer cannot ignore.
pub const PROTOCOL_VERSION: u32 = 1;

/// Path of the WebSocket endpoint on the server.
pub const COLLECTOR_PATH: &str = "/collector/v1";

/// Reason in the close frame when another connection with the same token has taken the place of this
/// one. The collector recognises it, so the server has to send exactly this text.
pub const REPLACED_REASON: &str = "replaced by a newer connection";

/// Largest message either side accepts, in bytes of JSON.
///
/// Also set this as the WebSocket message limit, so that an oversized message is refused before it
/// is held in memory.
pub const MAX_MESSAGE_BYTES: usize = 1024 * 1024;

/// Most samples in one report.
///
/// Two hours of stored samples. With the values that the known device gives, a full report stays
/// well below [`MAX_MESSAGE_BYTES`], even if a collector reads every property. That is not certain
/// for other values, so a sender has to be ready to split a report that turns out to be too large.
pub const MAX_SAMPLES_PER_REPORT: usize = 120;

/// Most device objects in one sample. The known device has three.
pub const MAX_OBJECTS_PER_SAMPLE: usize = 16;

/// Largest sample, as calculated by [`raw_size`](crate::raw_size).
///
/// A sample with every property of the known device has less than 2 kB. The limit keeps a hostile
/// collector from filling the disk of the server, together with the limits on the age and the
/// spacing of samples.
pub const MAX_RAW_BYTES: usize = 32 * 1024;

/// Longest property value, in bytes. ECHONET Lite gives the length in a single byte.
pub const MAX_VALUE_BYTES: usize = 255;

/// Longest free-text field, in characters.
pub const MAX_TEXT_CHARS: usize = 256;

/// Time between stored samples. They are aligned to the full minute.
pub const NORMAL_INTERVAL: Duration = Duration::from_secs(60);

/// Time between samples in live mode, unless the server asks for something else.
///
/// The power values of the real device change at least once a second.
pub const LIVE_INTERVAL: Duration = Duration::from_secs(2);

/// Shortest time between readings that the collector accepts, whatever the server asks for.
///
/// Reading more often would hardly show anything new. The real device answers a reading within a
/// few hundredths of a second, so this leaves it idle most of the time.
pub const MIN_INTERVAL: Duration = Duration::from_secs(1);

/// How long a live command lasts. The collector never honours a longer one, so that it always
/// falls back to the normal interval within this time if the server disappears.
pub const LIVE_TTL: Duration = Duration::from_secs(60);

/// How often the server renews live mode while someone is watching.
pub const LIVE_RENEWAL: Duration = Duration::from_secs(30);

/// How long the server waits after the last viewer has left before it stops live mode.
pub const LIVE_GRACE: Duration = Duration::from_secs(15);

/// Longest pause of a collector between two attempts to reach a server that does not answer.
///
/// It bounds how long a collector stays away after the server has come back, so the server can tell
/// one that is still pausing from one that is gone. The pauses are random within their upper half,
/// so even a thousand collectors make only about 30 attempts a second, each of which is a handshake
/// and a look at the token.
pub const MAX_RECONNECT_PAUSE: Duration = Duration::from_secs(45);

/// Oldest sample the collector keeps for resending and the server accepts.
pub const MAX_BACKFILL: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Largest clock difference at `hello` that the server accepts.
///
/// One storage interval: beyond it, samples would be filed under the wrong minute.
pub const MAX_CLOCK_SKEW: Duration = Duration::from_secs(60);
