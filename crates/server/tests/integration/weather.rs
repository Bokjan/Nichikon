//! Where a home is, and its weather.

use nichikon_server::SiteId;
use serde_json::{Value, json};

use crate::{
    browser::site_path,
    common::{Answer, Log, TestServer, with_server},
};

/// The palace in Tokyo.
const CODE: &str = "1000001";

impl TestServer {
    async fn put_code(&self, site: SiteId, cookie: &str, code: Value) -> Answer {
        let path = site_path(site, "postal-code");
        let body = json!({"postal_code": code});
        self.send("PUT", &path, cookie, Some(body)).await
    }

    async fn code(&self, site: SiteId, cookie: &str) -> Value {
        let answer = self.get(&site_path(site, "postal-code"), cookie).await;
        assert_eq!(answer.status, 200, "{:?}", answer.body);
        answer.assert_common_headers();
        answer.body
    }
}

#[tokio::test]
async fn an_owner_can_say_where_the_home_is_and_take_it_back() {
    let log = Log::capture();
    with_server(
        |_| {},
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            let site = home.site;
            let nothing = json!({"postal_code": null});
            assert_eq!(server.code(site, &alice).await, nothing);

            // One that begins with 0 keeps it.
            for code in ["0600001", CODE] {
                let answer = server.put_code(site, &alice, json!(code)).await;
                assert_eq!((answer.status, &answer.body), (204, &Value::Null));
                assert_eq!(
                    server.code(site, &alice).await,
                    json!({"postal_code": code})
                );
            }
            for (code, error) in [
                (json!(""), "invalid_postal_code"),
                (json!("100"), "invalid_postal_code"),
                (json!("100-0001"), "invalid_postal_code"),
                (json!("１０００００１"), "invalid_postal_code"),
                (json!("0000000"), "unknown_postal_code"),
                (json!("9999999"), "unknown_postal_code"),
                (json!(1000001), "invalid_request"),
                (Value::Null, "invalid_request"),
            ] {
                let answer = server.put_code(site, &alice, code).await;
                answer.assert_error(400, error);
            }
            assert_eq!(
                server.code(site, &alice).await,
                json!({"postal_code": CODE})
            );

            let path = site_path(site, "postal-code");
            for _ in 0..2 {
                assert_eq!(server.send("DELETE", &path, &alice, None).await.status, 204);
                assert_eq!(server.code(site, &alice).await, nothing);
            }
        },
    )
    .await;
    let log = log.text();
    for code in ["0600001", CODE, "9999999"] {
        assert!(!log.contains(code), "the log has a postal code");
    }
}
