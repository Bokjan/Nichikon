use std::{collections::BTreeMap, fmt, str::FromStr};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use crate::MAX_VALUE_BYTES;

/// The raw values of one sample: object, then property, then value.
pub type RawValues = BTreeMap<ObjectCode, BTreeMap<Epc, HexBytes>>;

/// Length of the values as JSON, give or take a few bytes. For [`MAX_RAW_BYTES`](crate::MAX_RAW_BYTES).
pub fn raw_size(raw: &RawValues) -> usize {
    raw.values()
        .map(|values| {
            let values = values.values();
            12 + values
                .map(|value| 8 + 2 * value.as_bytes().len())
                .sum::<usize>()
        })
        .sum()
}

/// Why a hex string or a byte value was refused.
///
/// The text is not repeated here, because it comes from an untrusted peer and ends up in logs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HexError {
    /// The string has the wrong number of digits.
    #[error("expected {expected} hex digits, got {actual} bytes of text")]
    Digits {
        /// Digits required.
        expected: usize,
        /// Length of the text received.
        actual: usize,
    },
    /// The string has an odd length or contains something other than hex digits.
    #[error("not a valid hex string")]
    NotHex,
    /// The value is empty or longer than [`MAX_VALUE_BYTES`].
    #[error("a value must have 1 to {MAX_VALUE_BYTES} bytes, got {0}")]
    ValueLength(usize),
    /// ECHONET Lite property codes start at 0x80.
    #[error("property code {0:02X} is below 80")]
    EpcRange(u8),
}

fn parse_fixed<const N: usize>(text: &str) -> Result<[u8; N], HexError> {
    if text.len() != N * 2 {
        return Err(HexError::Digits {
            expected: N * 2,
            actual: text.len(),
        });
    }
    let mut bytes = [0; N];
    hex::decode_to_slice(text, &mut bytes).map_err(|_| HexError::NotHex)?;
    Ok(bytes)
}

/// Class of an ECHONET Lite object: the first two bytes of its code.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectClass([u8; 2]);

impl ObjectClass {
    /// Builds a class from its group code and its class code.
    pub const fn new(group: u8, class: u8) -> Self {
        Self([group, class])
    }

    /// The object of this class with the given instance number.
    pub const fn instance(self, instance: u8) -> ObjectCode {
        ObjectCode([self.0[0], self.0[1], instance])
    }

    /// Group code and class code.
    pub const fn to_bytes(self) -> [u8; 2] {
        self.0
    }
}

impl fmt::Display for ObjectClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02X}{:02X}", self.0[0], self.0[1])
    }
}

/// Code of an ECHONET Lite object: class and instance number, six hex digits in JSON.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectCode([u8; 3]);

impl ObjectCode {
    /// Builds a code from its three bytes.
    pub const fn from_bytes(bytes: [u8; 3]) -> Self {
        Self(bytes)
    }

    /// The three bytes of the code.
    pub const fn to_bytes(self) -> [u8; 3] {
        self.0
    }

    /// The class, without the instance number.
    pub const fn class(self) -> ObjectClass {
        ObjectClass([self.0[0], self.0[1]])
    }

    /// The instance number.
    pub const fn instance(self) -> u8 {
        self.0[2]
    }
}

impl fmt::Display for ObjectCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{:02X}", self.class(), self.instance())
    }
}

impl FromStr for ObjectCode {
    type Err = HexError;

    fn from_str(text: &str) -> Result<Self, HexError> {
        parse_fixed(text).map(Self)
    }
}

/// ECHONET Lite property code (0x80 to 0xFF), two hex digits in JSON.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Epc(u8);

impl Epc {
    /// Checks and wraps a property code.
    pub const fn new(code: u8) -> Result<Self, HexError> {
        if code < 0x80 {
            Err(HexError::EpcRange(code))
        } else {
            Ok(Self(code))
        }
    }

    /// For constants in this crate, where a wrong code fails the build.
    pub(crate) const fn literal(code: u8) -> Self {
        assert!(code >= 0x80);
        Self(code)
    }

    /// The code as a number.
    pub const fn get(self) -> u8 {
        self.0
    }
}

impl fmt::Display for Epc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02X}", self.0)
    }
}

impl FromStr for Epc {
    type Err = HexError;

    fn from_str(text: &str) -> Result<Self, HexError> {
        let [code] = parse_fixed(text)?;
        Self::new(code)
    }
}

/// Bytes read from the device, 1 to [`MAX_VALUE_BYTES`] of them, as a hex string in JSON.
///
/// An empty value is refused: the device sends one for a property it cannot read, and such a
/// property is left out of the sample instead.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HexBytes(Vec<u8>);

impl HexBytes {
    /// Checks and wraps the bytes.
    pub fn new(bytes: impl Into<Vec<u8>>) -> Result<Self, HexError> {
        let bytes = bytes.into();
        if bytes.is_empty() || bytes.len() > MAX_VALUE_BYTES {
            return Err(HexError::ValueLength(bytes.len()));
        }
        Ok(Self(bytes))
    }

    /// The bytes.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl AsRef<[u8]> for HexBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Display for HexBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02X}"))
    }
}

impl FromStr for HexBytes {
    type Err = HexError;

    fn from_str(text: &str) -> Result<Self, HexError> {
        // Checked first so that an oversized string is not decoded.
        if text.len() > MAX_VALUE_BYTES * 2 {
            return Err(HexError::ValueLength(text.len() / 2));
        }
        Self::new(hex::decode(text).map_err(|_| HexError::NotHex)?)
    }
}

macro_rules! as_hex_text {
    ($($name:ident),*) => {$(
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!(stringify!($name), "({})"), self)
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_str(self)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                String::deserialize(deserializer)?.parse().map_err(de::Error::custom)
            }
        }
    )*};
}

as_hex_text!(ObjectCode, Epc, HexBytes);

impl fmt::Debug for ObjectClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ObjectClass({self})")
    }
}
