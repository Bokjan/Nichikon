//! Encrypts a text for one browser: RFC 8291, with the content coding `aes128gcm` of RFC 8188.

use base64::{Engine as _, prelude::BASE64_URL_SAFE_NO_PAD};
use ring::{
    aead::{AES_128_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey},
    agreement::{ECDH_P256, EphemeralPrivateKey, UnparsedPublicKey, agree_ephemeral},
    error::Unspecified,
    hkdf::{HKDF_SHA256, KeyType, Salt},
    hmac,
    rand::{SecureRandom as _, SystemRandom},
};

/// Length of a point of the curve P-256, uncompressed.
const POINT_LEN: usize = 65;
const SECRET_LEN: usize = 16;
const SALT_LEN: usize = 16;

/// Stated in every message. Anything longer than the only record would do.
const RECORD_SIZE: u32 = 4096;

/// What the encryption adds: salt, record size, length of the key and the key, then the mark for the end of
/// the text and the tag.
pub(super) const OVERHEAD: usize = SALT_LEN + 4 + 1 + POINT_LEN + 1 + 16;

/// The keys that a browser has made for its subscription.
///
/// Does not implement `Debug`, because one of them is a secret between the browser and this server.
#[derive(Clone, PartialEq, Eq)]
pub struct BrowserKeys {
    public: [u8; POINT_LEN],
    secret: [u8; SECRET_LEN],
}

impl BrowserKeys {
    /// Reads `p256dh` and `auth` of a subscription, as `PushSubscription.toJSON()` gives them. `None` if
    /// nothing could be encrypted with them.
    pub fn parse(p256dh: &str, auth: &str) -> Option<Self> {
        let keys = Self {
            public: decode(p256dh)?,
            secret: decode(auth)?,
        };
        // Whether this is a point of the curve shows only when it is used. Better now than with the first
        // message.
        let private = EphemeralPrivateKey::generate(&ECDH_P256, &SystemRandom::new()).ok()?;
        agree_ephemeral(private, &keys.peer(), |_| ()).ok()?;
        Some(keys)
    }

    /// Reads what [`expose`](Self::expose) has given.
    pub fn restore(public: &[u8], secret: &[u8]) -> Option<Self> {
        Some(Self {
            public: public.try_into().ok()?,
            secret: secret.try_into().ok()?,
        })
    }

    /// The public key and the secret, to store them.
    pub fn expose(&self) -> (&[u8], &[u8]) {
        (&self.public, &self.secret)
    }

    fn peer(&self) -> UnparsedPublicKey<&[u8]> {
        UnparsedPublicKey::new(&ECDH_P256, &self.public)
    }

    /// A name for a subject that only this server can connect with it, and that is different for each
    /// subscription. It has 32 characters, the most that a `Topic` may have.
    pub(super) fn topic(&self, subject: &str) -> String {
        let key = hmac::Key::new(hmac::HMAC_SHA256, &self.secret);
        let hash = hmac::sign(&key, format!("topic\0{subject}").as_bytes());
        BASE64_URL_SAFE_NO_PAD.encode(&hash.as_ref()[..24])
    }
}

fn decode<const LEN: usize>(text: &str) -> Option<[u8; LEN]> {
    // Refused before decoding, however long it is.
    if text.len() != (LEN * 4).div_ceil(3) {
        return None;
    }
    BASE64_URL_SAFE_NO_PAD.decode(text).ok()?.try_into().ok()
}

/// Encrypts a text that is padded with zeros to `length` bytes, so that its own length does not show.
pub(super) fn encrypt(
    text: &[u8],
    length: usize,
    keys: &BrowserKeys,
) -> Result<Vec<u8>, Unspecified> {
    let random = SystemRandom::new();
    let mut salt = [0; SALT_LEN];
    random.fill(&mut salt)?;
    let private = EphemeralPrivateKey::generate(&ECDH_P256, &random)?;
    encrypt_with(text, length, keys, private, &salt)
}

fn encrypt_with(
    text: &[u8],
    length: usize,
    keys: &BrowserKeys,
    private: EphemeralPrivateKey,
    salt: &[u8; SALT_LEN],
) -> Result<Vec<u8>, Unspecified> {
    let public = private.compute_public_key()?;
    let public = public.as_ref();
    let (key, nonce) = agree_ephemeral(private, &keys.peer(), |shared| {
        content_key(shared, keys, public, salt)
    })??;

    let mut message = Vec::with_capacity(length + OVERHEAD);
    message.extend_from_slice(salt);
    message.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    message.push(POINT_LEN as u8);
    message.extend_from_slice(public);
    let mut record = text.to_vec();
    // The end of the text in the last record.
    record.push(2);
    record.resize(length.max(text.len()) + 1, 0);
    key.seal_in_place_append_tag(nonce, Aad::empty(), &mut record)?;
    message.append(&mut record);
    Ok(message)
}

/// Key and nonce, from the secret that both sides share (RFC 8291, section 3.4).
fn content_key(
    shared: &[u8],
    keys: &BrowserKeys,
    sender: &[u8],
    salt: &[u8; SALT_LEN],
) -> Result<(LessSafeKey, Nonce), Unspecified> {
    let mut input = [0; 32];
    Salt::new(HKDF_SHA256, &keys.secret)
        .extract(shared)
        .expand(&[b"WebPush: info\0", &keys.public, sender], HKDF_SHA256)?
        .fill(&mut input)?;
    let secret = Salt::new(HKDF_SHA256, salt).extract(&input);
    let key = secret.expand(&[b"Content-Encoding: aes128gcm\0"], &AES_128_GCM)?;
    let mut nonce = [0; NONCE_LEN];
    secret
        .expand(&[b"Content-Encoding: nonce\0"], NonceLen)?
        .fill(&mut nonce)?;
    Ok((
        LessSafeKey::new(UnboundKey::from(key)),
        Nonce::assume_unique_for_key(nonce),
    ))
}

struct NonceLen;

impl KeyType for NonceLen {
    fn len(&self) -> usize {
        NONCE_LEN
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The example of RFC 8291, section 5 and appendix A.
    const TEXT: &[u8] = b"When I grow up, I want to be a watermelon";
    const SENDER_PRIVATE: &str = "yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw";
    const BROWSER_PUBLIC: &str =
        "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
    const SECRET: &str = "BTBZMqHH6r4Tts7J_aSIgg";
    const SALT: &str = "DGv6ra1nlYgDCS1FRnbzlw";
    const MESSAGE: &str = "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27ml\
         mlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPT\
         pK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN";

    fn browser() -> BrowserKeys {
        BrowserKeys::parse(BROWSER_PUBLIC, SECRET).expect("valid keys")
    }

    /// `ring` makes every private key from random bytes. With these, it makes a given one.
    #[expect(deprecated, reason = "there is no other way to give a key to ring")]
    fn private_key(text: &str) -> EphemeralPrivateKey {
        let bytes: [u8; 32] = decode(text).unwrap();
        let random = ring::test::rand::FixedSliceRandom { bytes: &bytes };
        EphemeralPrivateKey::generate(&ECDH_P256, &random).unwrap()
    }

    #[test]
    fn the_example_of_the_rfc_gives_the_same_message() {
        let salt = decode(SALT).unwrap();
        let private = private_key(SENDER_PRIVATE);
        let message = encrypt_with(TEXT, TEXT.len(), &browser(), private, &salt).unwrap();
        assert_eq!(message.len(), TEXT.len() + OVERHEAD);
        assert_eq!(BASE64_URL_SAFE_NO_PAD.encode(message), MESSAGE);
    }

    #[test]
    fn every_message_has_the_same_length_and_another_key() {
        let encrypt = |text: &[u8]| encrypt(text, 100, &browser()).unwrap();
        let messages = [
            encrypt(b""),
            encrypt(b"a"),
            encrypt(b"a"),
            encrypt(&[b'a'; 100]),
        ];
        for message in &messages {
            assert_eq!(message.len(), 100 + OVERHEAD);
        }
        assert_ne!(messages[1][..16], messages[2][..16], "the salt");
        assert_ne!(messages[1][21..86], messages[2][21..86], "the key");
    }

    #[test]
    fn keys_that_cannot_be_used_are_refused() {
        let accepts = |public: &str, secret: &str| BrowserKeys::parse(public, secret).is_some();
        assert!(accepts(BROWSER_PUBLIC, SECRET));
        // Not on the curve: the last digit of the point is another one.
        let wrong_point = BROWSER_PUBLIC.replace("Aiw4", "Aiw0");
        let compressed = &BROWSER_PUBLIC[..44];
        let zeros = "A".repeat(87);
        let padded = format!("{BROWSER_PUBLIC}=");
        for public in ["", &wrong_point, compressed, &zeros, &padded] {
            assert!(!accepts(public, SECRET), "{public}");
        }
        for secret in [
            "",
            &SECRET[1..],
            &format!("{SECRET}A"),
            "BTBZMqHH6r4Tts7J/aSIgg",
        ] {
            assert!(!accepts(BROWSER_PUBLIC, secret), "{secret}");
        }
    }

    #[test]
    fn a_topic_differs_by_subject_and_subscription() {
        let first = browser();
        let mut second = browser();
        second.secret[0] ^= 1;
        let topic = first.topic("1 fault");
        assert_eq!(topic.len(), 32);
        assert!(
            topic
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        );
        assert_eq!(topic, first.topic("1 fault"));
        assert_ne!(topic, first.topic("2 fault"));
        assert_ne!(topic, second.topic("1 fault"));
    }
}
