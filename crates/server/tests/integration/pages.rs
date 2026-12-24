//! The pages beside the API. What is said about each file is tested in `src/web.rs`.

use crate::{
    browser::{get, post},
    common::with_server,
};

#[tokio::test]
async fn pages_do_not_get_in_the_way_of_the_api() {
    with_server(
        |_| {},
        async |server| {
            for path in ["/api", "/api/", "/api/v1/unknown", "/api/index.html"] {
                let request = get(path).body(String::new()).unwrap();
                let answer = server.request(request).await;
                answer.assert_error(404, "not_found");
            }
            // It wants a WebSocket, and says so.
            let request = get("/collector/v1").body(String::new()).unwrap();
            let (head, _) = server.request_bytes(request).await;
            assert!(head.status.is_client_error(), "{}", head.status);
            assert_ne!(head.status, 404);
        },
    )
    .await;
}

/// So a page that has been open for long learns of an update, whatever it asks for.
#[tokio::test]
async fn every_answer_of_the_api_says_which_pages_the_server_has() {
    with_server(
        |_| {},
        async |server| {
            let version = async |path| {
                let request = get(path).body(String::new()).unwrap();
                let (head, body) = server.request_bytes(request).await;
                let version = head.headers.get("nichikon-page-version");
                (
                    version.map(|version| version.to_str().unwrap().to_owned()),
                    body,
                )
            };
            let (first, _) = version("/api/v1/account").await;
            assert_eq!(first.is_some(), cfg!(feature = "web"));
            assert_eq!(version("/api/v1/unknown").await.0, first);
            if let Some(first) = first {
                assert!(first.len() >= 16);
                // The page that has just been loaded finds itself in it.
                let (_, page) = version("/").await;
                let expected = format!("<meta name=\"version\" content=\"{first}\" />");
                assert!(String::from_utf8(page).unwrap().contains(&expected));
            }
        },
    )
    .await;
}

#[cfg(feature = "web")]
#[tokio::test]
async fn browsers_lose_their_service_worker_if_the_server_is_told_so() {
    for no_service_worker in [false, true] {
        with_server(
            |config| config.no_service_worker = no_service_worker,
            async |server| {
                let request = get("/sw.js").body(String::new()).unwrap();
                let (head, body) = server.request_bytes(request).await;
                assert_eq!(head.status, 200);
                let body = String::from_utf8(body).unwrap();
                assert_eq!(body.contains("unregister()"), no_service_worker);
                assert_eq!(body.contains("/assets/"), !no_service_worker);
            },
        )
        .await;
    }
}

#[tokio::test]
async fn pages_are_there_if_they_are_part_of_the_program() {
    with_server(
        |_| {},
        async |server| {
            for path in ["/", "/sites/1"] {
                let request = get(path).body(String::new()).unwrap();
                let (head, body) = server.request_bytes(request).await;
                if cfg!(feature = "web") {
                    assert_eq!(head.status, 200);
                    assert_eq!(head.headers["content-type"], "text/html; charset=utf-8");
                    assert!(body.starts_with(b"<!doctype html>"));
                } else {
                    assert_eq!(head.status, 404);
                }
            }
            let request = post("/login").body("password=secret".to_owned()).unwrap();
            let (head, _) = server.request_bytes(request).await;
            assert!(head.status.is_client_error());
        },
    )
    .await;
}
