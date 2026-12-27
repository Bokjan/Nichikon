//! Which addresses a message may go to.

use std::{fmt, net::SocketAddr, time::Duration};

use axum::http::Uri;
use url::{Host, Position, Url};

use crate::outgoing::{Outside, Place};

/// Services that are one host.
const HOSTS: [&str; 3] = [
    // Chrome, and most browsers that are made from it.
    "fcm.googleapis.com",
    // Chrome Beta, Brave and others.
    "jmt17.google.com",
    // Firefox.
    "updates.push.services.mozilla.com",
];

/// Services with many hosts, all of them below one of these.
const DOMAINS: [&str; 2] = [
    // Safari, and everything on an iPhone or iPad.
    ".push.apple.com",
    // Edge.
    ".notify.windows.com",
];

/// What Edge on Android has given instead of an address when it had no push service.
const REMOVED: &str = "permanently-removed.invalid";

/// Those of today have a few hundred characters.
const MAX_LENGTH: usize = 2048;

/// Where one browser gets its messages. Whoever knows it can send something there, so `Debug` shows only the
/// host.
///
/// It has been parsed once, by [`PushServices::address`]. What was checked then is what is connected to.
#[derive(Clone, PartialEq, Eq)]
pub struct Address {
    url: Url,
    host: String,
    /// The name under which the service is known, for all of its hosts.
    service: String,
    /// Path and query, for the request.
    target: Uri,
}

impl Address {
    /// The whole address, in one spelling for all that mean the same.
    pub fn expose(&self) -> &str {
        self.url.as_str()
    }

    /// The push service. Not secret.
    pub fn host(&self) -> &str {
        &self.host
    }

    pub(super) fn service(&self) -> &str {
        &self.service
    }

    /// Scheme and host of the push service.
    pub(super) fn origin(&self) -> String {
        format!("https://{}", self.host)
    }

    pub(super) fn target(&self) -> Uri {
        self.target.clone()
    }
}

impl fmt::Debug for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Address({}, hidden)", self.host)
    }
}

/// Why an address is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddressError {
    /// It is no address of a push service at all.
    Invalid,
    /// The browser says that it has no push service.
    NoService,
    /// This host is none of the known push services. It may be a new one.
    Unknown(String),
}

impl fmt::Display for AddressError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid => f.write_str("this is not the address of a push service"),
            Self::NoService => f.write_str("the browser has no push service"),
            Self::Unknown(host) => write!(f, "{host} is not a known push service"),
        }
    }
}

impl std::error::Error for AddressError {}

/// The push services that messages may go to.
///
/// By default, there are none.
#[derive(Clone, Default)]
pub struct PushServices {
    pub(super) outside: Outside,
}

impl PushServices {
    /// Those of the browsers. Only for the program itself, never for a test.
    pub fn public() -> Self {
        Self {
            outside: Outside::internet(),
        }
    }

    /// Made-up ones for tests, by their names, with the authority that has signed their certificates (DER).
    /// Their addresses follow the same rules, also about the port.
    ///
    /// # Panics
    ///
    /// If one is not on this computer.
    pub fn made_up<'a>(
        services: impl IntoIterator<Item = (&'a str, SocketAddr)>,
        authority: &[u8],
    ) -> Self {
        Self {
            outside: Outside::this_computer(services, authority),
        }
    }

    /// Changes the time that one message may take.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.outside.timeout = timeout;
        self
    }

    /// Reads the address that a browser has given. One from the database has to be read in this way too,
    /// since the list may have become shorter.
    pub fn address(&self, text: &str) -> Result<Address, AddressError> {
        // The parser accepts what browsers accept: it skips line breaks and tabs, takes a backslash for a
        // slash and converts names in other scripts. A push service needs none of that.
        let is_plain = text.bytes().all(|b| b.is_ascii_graphic() && b != b'\\');
        if text.len() > MAX_LENGTH || !is_plain {
            return Err(AddressError::Invalid);
        }
        let url = Url::parse(text).map_err(|_| AddressError::Invalid)?;
        // The parser writes some characters with three. This is what is stored.
        if url.as_str().len() > MAX_LENGTH {
            return Err(AddressError::Invalid);
        }
        let Some(Host::Domain(host)) = url.host() else {
            return Err(AddressError::Invalid);
        };
        // The port is `None` if it is 443, however it is written.
        if url.scheme() != "https"
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
            || !is_host_name(host)
        {
            return Err(AddressError::Invalid);
        }
        if host == REMOVED {
            return Err(AddressError::NoService);
        }
        let Some(service) = self.service_of(host) else {
            return Err(AddressError::Unknown(host.to_owned()));
        };
        let target = url[Position::BeforePath..].parse();
        Ok(Address {
            host: host.to_owned(),
            service: service.to_owned(),
            target: target.map_err(|_| AddressError::Invalid)?,
            url,
        })
    }

    /// The service that a host belongs to. `None` if it is not known.
    fn service_of(&self, host: &str) -> Option<&str> {
        match &self.outside.place {
            Place::Nowhere => None,
            Place::Internet => {
                let host_itself = HOSTS.into_iter().find(|name| *name == host);
                host_itself.or_else(|| DOMAINS.into_iter().find(|domain| host.ends_with(domain)))
            }
            Place::ThisComputer(services) => {
                services.get_key_value(host).map(|(name, _)| name.as_str())
            }
        }
    }
}

/// Whether this can be the name of a host. The parser also lets others pass, such as those with an empty
/// part.
fn is_host_name(host: &str) -> bool {
    let is_label = |label: &str| {
        (1..=63).contains(&label.len())
            && label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    host.len() <= 253 && host.split('.').all(is_label)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Address, AddressError> {
        PushServices::public().address(text)
    }

    #[test]
    fn the_known_push_services_are_accepted() {
        for text in [
            "https://fcm.googleapis.com/fcm/send/abc:APA91-_x",
            "https://jmt17.google.com/fcm/send/abc",
            "https://updates.push.services.mozilla.com/wpush/v2/gAAA-_",
            "https://web.push.apple.com/QOabc-_",
            "https://api.push.apple.com/3/device/abc",
            "https://wns2-par02p.notify.windows.com/w/?token=BQYAAAD%2bab%2f%3d",
        ] {
            let address = read(text).expect(text);
            assert_eq!(address.expose(), text);
            let (host, target) = text["https://".len()..].split_once('/').unwrap();
            assert_eq!(address.host(), host);
            assert_eq!(address.origin(), format!("https://{host}"));
            assert!(host.ends_with(address.service()), "{}", address.service());
            assert_eq!(address.target().to_string(), format!("/{target}"));
        }
    }

    #[test]
    fn another_spelling_of_a_known_service_is_the_same_address() {
        let expected = read("https://fcm.googleapis.com/send/a").unwrap();
        for text in [
            "HTTPS://FCM.GoogleAPIs.com/send/a",
            "https://fcm.googleapis.com:443/send/a",
            "https://fcm.googleapis.com:00443/send/a",
            "https://fcm%2Egoogleapis.com/send/a",
            "https://fcm.googleapis.com/x/../send/a",
            "https://@fcm.googleapis.com/send/a",
        ] {
            assert_eq!(read(text).expect(text), expected, "{text}");
        }
    }

    #[test]
    fn everything_that_is_no_plain_address_of_a_host_is_refused() {
        let long = format!("https://fcm.googleapis.com/{}", "a".repeat(MAX_LENGTH));
        // Each of these becomes three.
        let grows = format!("https://fcm.googleapis.com/{}", "\"".repeat(MAX_LENGTH / 3));
        assert!(grows.len() < MAX_LENGTH);
        for text in [
            &grows,
            "",
            "fcm.googleapis.com",
            "//fcm.googleapis.com/a",
            "https://",
            "http://fcm.googleapis.com/a",
            "wss://fcm.googleapis.com/a",
            "file://fcm.googleapis.com/a",
            "data:text/plain,a",
            // Ports and users.
            "https://fcm.googleapis.com:80/a",
            "https://fcm.googleapis.com:8443/a",
            "https://fcm.googleapis.com:99999/a",
            "https://user@fcm.googleapis.com/a",
            "https://user:password@fcm.googleapis.com/a",
            "https://:password@fcm.googleapis.com/a",
            // Numbers in every form that a browser understands.
            "https://127.0.0.1/a",
            "https://127.1/a",
            "https://2130706433/a",
            "https://0x7f.0.0.1/a",
            "https://0177.0.0.1/a",
            "https://192.0.2.1./a",
            "https://[::1]/a",
            "https://[::ffff:127.0.0.1]/a",
            // What parsers disagree about.
            "https:\\\\fcm.googleapis.com\\a",
            "https://example.com\\@fcm.googleapis.com/a",
            "https://fcm.googleapis.com\\@example.com/a",
            "https://fcm.googleapis.com /a",
            " https://fcm.googleapis.com/a",
            "https://fcm.googleapis.com/a\r\nX: y",
            "https://fcm.goo\tgleapis.com/a",
            "https://fcm.googleapis.com/\0",
            "https://fcm.googleapis.com%00.example.com/a",
            "https://fcm.googleapis.com%2f.example.com/a",
            "https://fcm.googleapis.com/a#b",
            // A name with an empty part, and one with the dot of the root.
            "https://.push.apple.com/a",
            "https://a..push.apple.com/a",
            "https://fcm.googleapis.com./a",
            "https://web.push.apple.com./a",
            // Names in other scripts, with a full-width letter and an ideographic full stop.
            "https://\u{ff46}cm.googleapis.com/a",
            "https://fcm\u{3002}googleapis.com/a",
            "https://fcm.googleapis.com/\u{e9}",
            &long,
        ] {
            assert_eq!(read(text), Err(AddressError::Invalid), "{text:?}");
        }
    }

    #[test]
    fn a_host_counts_only_as_a_whole() {
        for (text, host) in [
            ("https://example.com/a", "example.com"),
            ("https://localhost/a", "localhost"),
            ("https://googleapis.com/a", "googleapis.com"),
            ("https://a.fcm.googleapis.com/a", "a.fcm.googleapis.com"),
            ("https://xfcm.googleapis.com/a", "xfcm.googleapis.com"),
            ("https://push.apple.com/a", "push.apple.com"),
            ("https://evilpush.apple.com/a", "evilpush.apple.com"),
            ("https://notify.windows.com/a", "notify.windows.com"),
            (
                "https://web.push.apple.com.example.com/a",
                "web.push.apple.com.example.com",
            ),
            (
                "https://example.com/https://fcm.googleapis.com/a",
                "example.com",
            ),
            ("https://example.com?@fcm.googleapis.com/a", "example.com"),
            (
                "https://xn--cm-1ia.googleapis.com/a",
                "xn--cm-1ia.googleapis.com",
            ),
        ] {
            let expected = AddressError::Unknown(host.to_owned());
            assert_eq!(read(text), Err(expected), "{text}");
        }
        let removed = read("https://permanently-removed.invalid/fcm/send/a");
        assert_eq!(removed, Err(AddressError::NoService));
    }

    #[test]
    fn without_a_choice_there_is_no_push_service() {
        let nowhere = PushServices::default();
        let address = nowhere.address("https://fcm.googleapis.com/a");
        let expected = AddressError::Unknown("fcm.googleapis.com".to_owned());
        assert_eq!(address, Err(expected));
    }

    #[test]
    #[should_panic(expected = "somewhere else")]
    fn a_made_up_service_is_on_this_computer() {
        PushServices::made_up(
            [("push.example.com", "192.0.2.1:443".parse().unwrap())],
            &[],
        );
    }

    #[test]
    fn an_address_and_its_errors_show_nothing_secret() {
        let address = read("https://web.push.apple.com/secret?token=secret").unwrap();
        assert_eq!(
            format!("{address:?}"),
            "Address(web.push.apple.com, hidden)"
        );
        for text in [
            "https://example.com/secret",
            "https://user:secret@example.com/secret",
            "secret",
        ] {
            let error = read(text).unwrap_err();
            assert!(!format!("{error} {error:?}").contains("secret"), "{text}");
        }
    }
}
