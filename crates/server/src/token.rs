use std::fmt;

use jiff::{SignedDuration, Timestamp};
use sha2::{Digest, Sha256};

/// Lets people and secret scanners recognize a token.
const PREFIX: &str = "nkc_";
const RANDOM_BYTES: usize = 32;

/// The credential of a collector: the prefix `nkc_` and 256 random bits in hex.
///
/// `Debug` hides the value. It can be read only through [`expose`](Self::expose).
#[derive(Clone, PartialEq, Eq)]
pub struct Token(String);

impl Token {
    /// Creates a new token.
    pub fn generate() -> anyhow::Result<Self> {
        Ok(Self(format!("{PREFIX}{}", random_digits()?)))
    }

    /// Reads a token sent by a client. `None` if it cannot be one.
    pub fn parse(text: &str) -> Option<Self> {
        is_digits(text.strip_prefix(PREFIX)?).then(|| Self(text.to_owned()))
    }

    /// The token in clear text.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// The hash that is stored in the database.
    pub fn hash(&self) -> [u8; 32] {
        Sha256::digest(self.0.as_bytes()).into()
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(hidden)")
    }
}

/// Time without use after which a session ends.
pub(crate) const SESSION_LIFETIME: SignedDuration = SignedDuration::from_hours(90 * 24);

/// The last use of a session that is valid at this time has to be later than this.
pub(crate) fn sessions_used_after(now: Timestamp) -> Timestamp {
    now - SESSION_LIFETIME
}

/// The credential of a logged-in browser: 256 random bits in hex.
///
/// A type of its own, so that it cannot be taken for the token of a collector.
pub(crate) struct SessionToken(String);

impl SessionToken {
    /// Creates a new token.
    pub fn generate() -> anyhow::Result<Self> {
        random_digits().map(Self)
    }

    /// Reads a token sent by a client. `None` if it cannot be one.
    pub fn parse(text: &str) -> Option<Self> {
        is_digits(text).then(|| Self(text.to_owned()))
    }

    /// The token in clear text.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// The hash that is stored in the database.
    pub fn hash(&self) -> [u8; 32] {
        Sha256::digest(self.0.as_bytes()).into()
    }
}

/// The credential in a link that somebody passes on, and that works once: 256 random bits in hex.
///
/// A type of its own, so that it can be neither a session nor the token of a collector. `Debug` hides
/// the value.
pub struct LinkToken(String);

impl LinkToken {
    /// Creates a new token.
    pub fn generate() -> anyhow::Result<Self> {
        random_digits().map(Self)
    }

    /// Reads a token sent by a client. `None` if it cannot be one.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        is_digits(text).then(|| Self(text.to_owned()))
    }

    /// The token in clear text.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// The hash that is stored in the database.
    pub(crate) fn hash(&self) -> [u8; 32] {
        Sha256::digest(self.0.as_bytes()).into()
    }
}

impl fmt::Debug for LinkToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LinkToken(hidden)")
    }
}

fn random_digits() -> anyhow::Result<String> {
    let mut bytes = [0; RANDOM_BYTES];
    getrandom::fill(&mut bytes)?;
    Ok(hex::encode(bytes))
}

/// Whether the text can come from [`random_digits`].
fn is_digits(text: &str) -> bool {
    text.len() == RANDOM_BYTES * 2
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_tokens_are_read_back_and_differ() {
        let token = Token::generate().unwrap();
        assert_eq!(Token::parse(token.expose()), Some(token.clone()));
        assert_ne!(Token::generate().unwrap(), token);
        assert!(!format!("{token:?}").contains(&token.expose()[4..]));
    }

    #[test]
    fn a_link_token_is_only_what_the_server_generates() {
        let token = LinkToken::generate().unwrap();
        let text = token.expose();
        assert_eq!(LinkToken::parse(text).unwrap().hash(), token.hash());
        assert_ne!(LinkToken::generate().unwrap().expose(), text);
        assert!(!format!("{token:?}").contains(text));
        for wrong in ["", &text[1..], &format!("{text}0"), &"G".repeat(64)] {
            assert!(LinkToken::parse(wrong).is_none(), "{wrong}");
        }
    }

    #[test]
    fn other_text_is_not_a_token() {
        let token = Token::generate().unwrap();
        let text = token.expose();
        for wrong in [
            "",
            "nkc_",
            &text[4..],
            &text[..text.len() - 1],
            &format!("{text}0"),
            &text.to_uppercase(),
        ] {
            assert_eq!(Token::parse(wrong), None);
        }
    }
}
