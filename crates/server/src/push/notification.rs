//! The form in which a browser gets what it is to show: a declarative message of the Push API.
//!
//! A browser that knows this form shows it by itself. Others hand it to the service worker of the pages.

use serde::Serialize;
use serde_json::json;

/// What is shown, in Japanese.
#[derive(Clone, Copy, Serialize)]
pub struct Notification<'a> {
    /// The first line.
    pub title: &'a str,
    /// The rest.
    pub body: &'a str,
    /// The page that a press leads to, as a whole address.
    pub navigate: &'a str,
    /// A later one with the same tag takes the place of this one on the screen.
    pub tag: &'a str,
}

impl Notification<'_> {
    /// The text for a [`Message`](super::Message).
    pub fn to_text(self) -> String {
        let mut notification = json!(self);
        notification["lang"] = json!("ja");
        // The number says that it is this form. It is that of RFC 8030.
        json!({ "web_push": 8030, "notification": notification }).to_string()
    }
}
