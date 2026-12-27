//! Sends notifications to browsers with Web Push. Knows nothing about homes and users: who is told what is
//! decided elsewhere.
//!
//! A browser subscribes at the push service of its maker and hands the [`Address`] and its
//! [`BrowserKeys`] to this server. The [`Sender`] encrypts a [`Message`] for these keys, signs the request
//! with the [`VapidKey`] and posts it to the address. The [`Outcome`] says what to do next.
//!
//! * RFC 8030: the request and its answers.
//! * RFC 8291 and 8188: the encryption. The push service cannot read the text.
//! * RFC 8292 (VAPID): the signature. Only who has the key for which a browser has subscribed can send to it.
//!
//! # What must not get out
//!
//! Whoever knows an address can bother the push service with it, so it is as secret as the keys and the text.
//! None of them is in an error or an [`Outcome`], and their types show nothing with `Debug` or do not
//! implement it. What may be logged is [`Address::host`] and an [`Outcome`].
//!
//! # Where the server connects to
//!
//! The address comes from a browser, so anybody with an account can choose it. [`PushServices`] is the only
//! way to make one, and accepts only those that are known. Tests have others, on the same computer. The
//! connection itself is that of `outgoing`.

mod address;
mod encryption;
mod notification;
mod sender;
mod vapid;

pub use address::{Address, AddressError, PushServices};
pub use encryption::BrowserKeys;
pub use notification::Notification;
pub use sender::{MAX_TEXT_BYTES, Message, Outcome, Reason, Sender, Subscription, Turn};
pub use vapid::VapidKey;

pub use crate::outgoing::Cause;
