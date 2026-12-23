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
