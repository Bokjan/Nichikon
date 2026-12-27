//! Says who sends a message: RFC 8292 (VAPID).

use std::{
    collections::HashMap,
    fmt,
    sync::{Mutex, PoisonError},
};

use anyhow::anyhow;
use axum::http::HeaderValue;
use base64::{
    Engine as _,
    prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD},
};
use jiff::{SignedDuration, Timestamp};
use ring::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair as _},
};
use serde_json::json;

/// For how long a token is valid. A push service accepts at most a day; the rest is for clocks that differ.
const VALIDITY: SignedDuration = SignedDuration::from_hours(20);

/// How much of that has to be left for a token to be used again. So there is a new one after 12 hours. Apple
/// refuses those that are renewed more often than once an hour.
const LEFT: SignedDuration = SignedDuration::from_hours(8);

/// Tokens kept at the same time. Far more than there are push services, but the hosts below a domain are chosen
/// by browsers.
const MAX_TOKENS: usize = 100;

/// Whom a push service can write to if something is wrong with the messages (`sub`). RFC 8292 and Apple want a
/// URL with `https:` or `mailto:`.
///
/// It is this program and not whoever runs the server. What a push service would complain about is how messages
/// are made and sent, which is the same everywhere. The server knows no address of its operator, its own name is
/// nothing that a push service has to learn, and the one that a page gives could be anything. It would also need
/// a token for each name, and Apple refuses those that are renewed too often.
const CONTACT: &str = env!("CARGO_PKG_REPOSITORY");

/// The key of this server. A browser subscribes for its public half and then accepts messages only from the
/// server that has the other one.
///
/// `Debug` hides it.
pub struct VapidKey(EcdsaKeyPair);

impl VapidKey {
    /// Makes a new key and returns it in the form that [`parse`](Self::parse) reads: PKCS#8 in Base64, on one
    /// line.
    pub fn generate() -> anyhow::Result<String> {
        let random = SystemRandom::new();
        let key = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &random);
        let key = key.map_err(|_| anyhow!("cannot make a key"))?;
        Ok(BASE64_STANDARD.encode(key))
    }

    /// Reads a key. The error does not say what is wrong, since it could give away a part of the key.
    pub fn parse(text: &str) -> anyhow::Result<Self> {
        let wrong = || anyhow!("this is not a P-256 key as PKCS#8 in Base64");
        let key = BASE64_STANDARD.decode(text).map_err(|_| wrong())?;
        let random = SystemRandom::new();
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &key, &random);
        key.map(Self).map_err(|_| wrong())
    }

    /// The public half, as a browser takes it for `applicationServerKey` and as it goes into every request.
    pub fn public(&self) -> String {
        BASE64_URL_SAFE_NO_PAD.encode(self.0.public_key())
    }

    /// The value of `Authorization` for a push service.
    fn sign(&self, audience: &str, expires: Timestamp) -> anyhow::Result<HeaderValue> {
        let claims = json!({ "aud": audience, "exp": expires.as_second(), "sub": CONTACT });
        let head = BASE64_URL_SAFE_NO_PAD.encode(r#"{"typ":"JWT","alg":"ES256"}"#);
        let claims = BASE64_URL_SAFE_NO_PAD.encode(claims.to_string());
        let signed = format!("{head}.{claims}");
        let signature = self.0.sign(&SystemRandom::new(), signed.as_bytes());
        let signature = signature.map_err(|_| anyhow!("cannot sign"))?;
        let signature = BASE64_URL_SAFE_NO_PAD.encode(signature);
        let value = format!("vapid t={signed}.{signature}, k={}", self.public());
        let mut value = HeaderValue::from_str(&value)?;
        value.set_sensitive(true);
        Ok(value)
    }
}

impl fmt::Debug for VapidKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("VapidKey(hidden)")
    }
}

/// Signed values of `Authorization`, by push service.
#[derive(Default)]
pub(super) struct Tokens(Mutex<HashMap<String, Token>>);

struct Token {
    value: HeaderValue,
    expires: Timestamp,
}

impl Tokens {
    /// The one that is kept, or a new one.
    pub fn get(
        &self,
        key: &VapidKey,
        audience: String,
        now: Timestamp,
    ) -> anyhow::Result<HeaderValue> {
        let mut tokens = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(token) = tokens.get(&audience) {
            let left = token.expires.duration_since(now);
            // More than the validity if the clock has been put back a lot. The push service would refuse it.
            if left > LEFT && left <= VALIDITY + SignedDuration::from_hours(1) {
                return Ok(token.value.clone());
            }
        }
        let expires = now.checked_add(VALIDITY)?;
        let value = key.sign(&audience, expires)?;
        if tokens.len() >= MAX_TOKENS && !tokens.contains_key(&audience) {
            let oldest = tokens.iter().min_by_key(|(_, token)| token.expires);
            if let Some(oldest) = oldest.map(|(name, _)| name.clone()) {
                tokens.remove(&oldest);
            }
        }
        let token = Token {
            value: value.clone(),
            expires,
        };
        tokens.insert(audience, token);
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey};
    use serde_json::Value;

    const SERVICE: &str = "https://push.example.com";

    fn key() -> VapidKey {
        VapidKey::parse(&VapidKey::generate().unwrap()).unwrap()
    }

    fn get(tokens: &Tokens, key: &VapidKey, service: &str, now: &str) -> String {
        let now = now.parse().unwrap();
        let value = tokens.get(key, service.to_owned(), now);
        let value = value.unwrap();
        assert!(value.is_sensitive());
        value.to_str().unwrap().to_owned()
    }

    #[test]
    fn a_token_says_for_whom_it_is_and_is_signed() {
        let key = key();
        let value = get(&Tokens::default(), &key, SERVICE, "2026-12-01T00:00:00Z");
        let (token, public) = value
            .strip_prefix("vapid t=")
            .and_then(|value| value.split_once(", k="))
            .unwrap();
        assert_eq!(public, key.public());
        let (signed, signature) = token.rsplit_once('.').unwrap();
        let decode = |text: &str| BASE64_URL_SAFE_NO_PAD.decode(text).unwrap();
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, decode(public))
            .verify(signed.as_bytes(), &decode(signature))
            .unwrap();
        let (head, claims) = signed.split_once('.').unwrap();
        let json = |text: &str| serde_json::from_slice::<Value>(&decode(text)).unwrap();
        assert_eq!(json(head), json!({ "typ": "JWT", "alg": "ES256" }));
        let expires: Timestamp = "2026-12-01T20:00:00Z".parse().unwrap();
        assert_eq!(
            json(claims),
            json!({ "aud": SERVICE, "exp": expires.as_second(), "sub": CONTACT })
        );
        // What Apple accepts. The package has it, so it could be changed there without a thought of this.
        let contact = url::Url::parse(CONTACT).unwrap();
        assert!(contact.scheme() == "https" && contact.has_host());
    }

    #[test]
    fn a_token_is_used_for_twelve_hours() {
        let (tokens, key) = (Tokens::default(), key());
        let get = |service, now| get(&tokens, &key, service, now);
        let first = get(SERVICE, "2026-12-01T00:00:00Z");
        assert_eq!(get(SERVICE, "2026-12-01T11:59:59Z"), first);
        // The clock is corrected by a few seconds.
        assert_eq!(get(SERVICE, "2026-11-30T23:59:50Z"), first);
        assert_ne!(
            get("https://other.example.com", "2026-12-01T00:00:00Z"),
            first
        );
        let second = get(SERVICE, "2026-12-01T12:00:00Z");
        assert_ne!(second, first);
        // The clock was a day ahead.
        assert_ne!(get(SERVICE, "2026-11-30T12:00:00Z"), second);
    }

    #[test]
    fn only_so_many_tokens_are_kept() {
        let (tokens, key) = (Tokens::default(), key());
        let first = get(&tokens, &key, SERVICE, "2026-12-01T00:00:00Z");
        for number in 0..MAX_TOKENS {
            let service = format!("https://{number}.example.com");
            get(&tokens, &key, &service, "2026-12-01T00:00:01Z");
        }
        assert_eq!(tokens.0.lock().unwrap().len(), MAX_TOKENS);
        assert_ne!(get(&tokens, &key, SERVICE, "2026-12-01T00:00:02Z"), first);
    }

    #[test]
    fn a_key_is_read_back_and_hidden() {
        let text = VapidKey::generate().unwrap();
        assert!(!text.contains(char::is_whitespace));
        let key = VapidKey::parse(&text).unwrap();
        assert_eq!(
            BASE64_URL_SAFE_NO_PAD.decode(key.public()).unwrap().len(),
            65
        );
        assert_eq!(VapidKey::parse(&text).unwrap().public(), key.public());
        assert_ne!(VapidKey::generate().unwrap(), text);
        assert_eq!(format!("{key:?}"), "VapidKey(hidden)");
    }

    #[test]
    fn a_wrong_key_is_refused_without_showing_it() {
        let text = VapidKey::generate().unwrap();
        // The public half of another key.
        let mut mixed = BASE64_STANDARD.decode(&text).unwrap();
        let other = BASE64_STANDARD
            .decode(VapidKey::generate().unwrap())
            .unwrap();
        let half = mixed.len() - 64;
        mixed[half..].copy_from_slice(&other[half..]);
        for wrong in [
            "",
            "secret",
            "sec ret",
            &text[4..],
            &text[..text.len() - 4],
            &format!("{text}\n"),
            &BASE64_STANDARD.encode(mixed),
            // Only the number, as other programs give it.
            "yfWPiYE+n46HLnH0KqZOF1fJJU3MYrct3AELtAQ+oRw=",
        ] {
            let error = VapidKey::parse(wrong).unwrap_err();
            let error = format!("{error:#} {error:?}");
            assert!(error.contains("not a P-256 key"), "{error}");
            assert!(wrong.is_empty() || !error.contains(wrong));
        }
    }
}
