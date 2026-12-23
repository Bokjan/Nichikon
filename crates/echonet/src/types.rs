use std::fmt;
use std::str::FromStr;

/// A string that is not the expected number of hexadecimal digits.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid hexadecimal identifier")]
pub struct ParseError;

/// ECHONET object code: class group, class and instance.
///
/// Displayed and parsed as six hexadecimal digits, for example `027D01`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Eoj([u8; 3]);

impl Eoj {
    /// The general node profile object, `0EF001`.
    pub const NODE: Self = Self::new(0x0EF0, 0x01);
    /// The controller object that this client identifies itself as, `05FF01`.
    pub const CONTROLLER: Self = Self::new(0x05FF, 0x01);

    /// Combines a class such as `0x027D` with an instance number.
    pub const fn new(class: u16, instance: u8) -> Self {
        let [group, class] = class.to_be_bytes();
        Self([group, class, instance])
    }

    /// Builds an object code from its three bytes on the wire.
    pub const fn from_bytes(bytes: [u8; 3]) -> Self {
        Self(bytes)
    }

    /// The three bytes on the wire.
    pub const fn bytes(self) -> [u8; 3] {
        self.0
    }

    /// Class group and class, for example `0x027D` for a storage battery.
    pub const fn class(self) -> u16 {
        u16::from_be_bytes([self.0[0], self.0[1]])
    }

    /// Instance number within the class.
    pub const fn instance(self) -> u8 {
        self.0[2]
    }
}

impl fmt::Display for Eoj {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04X}{:02X}", self.class(), self.instance())
    }
}

impl fmt::Debug for Eoj {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Eoj({self})")
    }
}

impl FromStr for Eoj {
    type Err = ParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut bytes = [0; 3];
        hex::decode_to_slice(s, &mut bytes).map_err(|_| ParseError)?;
        Ok(Self(bytes))
    }
}

/// ECHONET property code. Displayed and parsed as two hexadecimal digits.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Epc(pub u8);

impl Epc {
    /// Identification number, unique per device.
    pub const UNIQUE_ID: Self = Self(0x83);
    /// Manufacturer code.
    pub const MANUFACTURER: Self = Self(0x8A);
    /// Map of the properties that can be read.
    pub const GET_MAP: Self = Self(0x9F);
    /// Instance list of the node profile object.
    pub const INSTANCE_LIST: Self = Self(0xD6);
}

impl fmt::Display for Epc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02X}", self.0)
    }
}

impl fmt::Debug for Epc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Epc({self})")
    }
}

impl FromStr for Epc {
    type Err = ParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut byte = [0; 1];
        hex::decode_to_slice(s, &mut byte).map_err(|_| ParseError)?;
        Ok(Self(byte[0]))
    }
}

/// ECHONET Lite service code. Any value can be represented, because received frames may carry any.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Esv(pub u8);

impl Esv {
    /// Read request.
    pub const GET: Self = Self(0x62);
    /// Complete answer to a read request.
    pub const GET_RES: Self = Self(0x72);
    /// Answer to a read request in which at least one property was refused.
    pub const GET_SNA: Self = Self(0x52);

    pub(crate) fn is_get_answer(self) -> bool {
        self == Self::GET_RES || self == Self::GET_SNA
    }

    /// The combined write-and-read services carry two property lists instead of one.
    pub(crate) fn has_two_lists(self) -> bool {
        matches!(self.0, 0x5E | 0x6E | 0x7E)
    }
}

impl fmt::Debug for Esv {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Esv({:02X})", self.0)
    }
}

/// Identification number of a device (EPC `83`), the only stable way to recognise it.
///
/// `Display` prints the full value in lowercase hexadecimal, for storage. `Debug` shortens it, so
/// that the identity of a household's device does not end up in logs by accident.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct UniqueId(Vec<u8>);

impl UniqueId {
    /// Wraps the raw property value.
    pub fn new(bytes: impl Into<Vec<u8>>) -> Self {
        Self(bytes.into())
    }

    /// The raw property value.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Display for UniqueId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex::encode(&self.0))
    }
}

impl fmt::Debug for UniqueId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The leading bytes are a format marker and the manufacturer code, not the identity.
        let head = &self.0[..self.0.len().min(4)];
        write!(
            f,
            "UniqueId({}.., {} bytes)",
            hex::encode(head),
            self.0.len()
        )
    }
}

impl FromStr for UniqueId {
    type Err = ParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match hex::decode(s) {
            Ok(bytes) if !bytes.is_empty() => Ok(Self(bytes)),
            _ => Err(ParseError),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_round_trip_as_text() {
        let eoj: Eoj = "027D01".parse().unwrap();
        assert_eq!(eoj, Eoj::new(0x027D, 1));
        assert_eq!((eoj.class(), eoj.instance()), (0x027D, 1));
        assert_eq!(eoj.to_string(), "027D01");
        assert_eq!("e4".parse::<Epc>().unwrap().to_string(), "E4");
        assert!("027D".parse::<Eoj>().is_err());
        assert!("027D0G".parse::<Eoj>().is_err());
        assert!("".parse::<UniqueId>().is_err());
    }

    #[test]
    fn unique_id_is_shortened_in_debug_only() {
        let id: UniqueId = "fe00006c0102030405060708090a0b0c0d".parse().unwrap();
        assert_eq!(id.to_string(), "fe00006c0102030405060708090a0b0c0d");
        assert_eq!(format!("{id:?}"), "UniqueId(fe00006c.., 17 bytes)");
    }
}
