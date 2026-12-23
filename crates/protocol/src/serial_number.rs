use std::fmt;

use serde::{Deserialize, Deserializer, Serialize};

use crate::MAX_TEXT_CHARS;

/// Serial number of a device (property 0x8D), as printed on it and shown in the vendor's app.
///
/// `Debug` hides it, and there is no `Display`, so that it does not end up in logs by accident. It
/// can be read only through [`expose`](Self::expose).
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct SerialNumber(String);

impl SerialNumber {
    /// Takes the number from the value of the property. `None` if it has no letter or digit: the
    /// device sends only hyphens for a part without a number of its own.
    pub fn new(value: &[u8]) -> Option<Self> {
        let text = str::from_utf8(value).ok()?.trim_matches(['\0', ' ']);
        let is_printable = text.bytes().all(|byte| matches!(byte, b' '..=b'~'));
        let is_number = text.bytes().any(|byte| byte.is_ascii_alphanumeric());
        (is_printable && is_number && text.len() <= MAX_TEXT_CHARS).then(|| Self(text.to_owned()))
    }

    /// The number itself.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// For an optional field. A text that is no serial number counts as none, since it is not worth
    /// refusing a message for.
    pub(crate) fn deserialize_usable<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Self>, D::Error> {
        let text = Option::<String>::deserialize(deserializer)?;
        Ok(text.and_then(|text| Self::new(text.as_bytes())))
    }
}

impl fmt::Debug for SerialNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SerialNumber(..)")
    }
}
