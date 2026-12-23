//! Protection against requests that another web site makes a browser send.
//!
//! The cookie is `SameSite=Strict`, but a "site" includes all subdomains, and the login has no
//! cookie yet. The browser says where a request comes from, so no tokens are needed. This is the
//! algorithm of Go's `http.CrossOriginProtection`.

use axum::http::{HeaderMap, Method, header};

/// Whether a request may be answered. Those that only read always may: the browser keeps the
/// answer from other sites.
pub fn is_allowed(method: &Method, headers: &HeaderMap) -> bool {
    if [Method::GET, Method::HEAD, Method::OPTIONS].contains(method) {
        return true;
    }
    if let Some(site) = headers.get("sec-fetch-site") {
        return site == "same-origin" || site == "none";
    }
    // Browsers from before 2023, and all of them over plain HTTP, except to the same machine.
    if let Some(origin) = headers.get(header::ORIGIN) {
        let host = headers
            .get(header::HOST)
            .and_then(|host| host.to_str().ok());
        let origin = origin
            .to_str()
            .ok()
            .and_then(|origin| origin.split_once("://"));
        return matches!((origin, host), (Some((_, origin)), Some(host)) if origin == host);
    }
    // Not a browser.
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: &str = "battery.example";

    fn allowed(method: Method, fetch_site: Option<&str>, origin: Option<&str>) -> bool {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, HOST.parse().unwrap());
        if let Some(value) = fetch_site {
            headers.insert("sec-fetch-site", value.parse().unwrap());
        }
        if let Some(value) = origin {
            headers.insert(header::ORIGIN, value.parse().unwrap());
        }
        is_allowed(&method, &headers)
    }

    #[test]
    fn reading_is_always_allowed() {
        for method in [Method::GET, Method::HEAD, Method::OPTIONS] {
            assert!(allowed(
                method,
                Some("cross-site"),
                Some("https://other.example")
            ));
        }
    }

    #[test]
    fn sec_fetch_site_decides_if_it_is_there() {
        let same = format!("https://{HOST}");
        for method in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
            for origin in [None, Some(same.as_str()), Some("https://other.example")] {
                for good in ["same-origin", "none"] {
                    assert!(allowed(method.clone(), Some(good), origin), "{good}");
                }
                for bad in ["cross-site", "same-site", "", "Same-Origin"] {
                    assert!(!allowed(method.clone(), Some(bad), origin), "{bad}");
                }
            }
        }
    }

    #[test]
    fn otherwise_the_origin_has_to_be_the_host() {
        let allowed = |origin: &str| allowed(Method::POST, None, Some(origin));
        assert!(allowed("https://battery.example"));
        for other in [
            "https://other.example",
            "https://sub.battery.example",
            "https://battery.example:8443",
            "https://battery.example.other.example",
            "battery.example",
            "null",
            "",
        ] {
            assert!(!allowed(other), "{other}");
        }
    }

    #[test]
    fn the_port_belongs_to_the_origin() {
        let headers = |origin: &str| {
            HeaderMap::from_iter([
                (header::HOST, "127.0.0.1:8080".parse().unwrap()),
                (header::ORIGIN, origin.parse().unwrap()),
            ])
        };
        assert!(is_allowed(&Method::POST, &headers("http://127.0.0.1:8080")));
        assert!(!is_allowed(
            &Method::POST,
            &headers("http://127.0.0.1:3000")
        ));
        assert!(!is_allowed(&Method::POST, &headers("http://127.0.0.1")));
    }

    #[test]
    fn an_origin_needs_a_host_to_compare_with() {
        let origin = "https://battery.example".parse().unwrap();
        let headers = HeaderMap::from_iter([(header::ORIGIN, origin)]);
        assert!(!is_allowed(&Method::POST, &headers));
    }

    #[test]
    fn what_is_no_browser_is_allowed() {
        assert!(allowed(Method::POST, None, None));
    }
}
