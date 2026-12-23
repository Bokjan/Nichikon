use std::fmt;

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
