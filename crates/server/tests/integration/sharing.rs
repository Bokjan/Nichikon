//! Invitations, with whom homes are shared, and what administrators do.

use std::time::Duration;

use futures_util::future::join_all;
use jiff::{SignedDuration, Timestamp};
use nichikon_server::{
    Clock, LinkToken, SiteId, UserId,
    accounts::{create_site, create_user},
    invitations::{self, Scope},
    resets,
};
use serde_json::{Value, json};
use sqlx::PgConnection;
use tokio::time::{Instant, sleep, timeout};

use crate::{
    browser::{ACCOUNT, PASSWORD, SITES, assert_account, change_request, request, site_path},
    common::{Answer, Log, PATIENCE, TestServer, at, with_server},
};

const LOOKUP: &str = "/api/v1/invitations/lookup";
const ACCEPT: &str = "/api/v1/invitations/accept";
const USERS: &str = "/api/v1/admin/users";
const TO_SERVER: &str = "/api/v1/admin/invitations";
const NEW: &str = "Another-password";

impl TestServer {
    async fn admin(&self, name: &str) -> UserId {
        let user = create_user(&self.pool, name, PASSWORD, true).await;
        user.unwrap()
    }

    /// Issues an invitation at this address and returns its number and its token.
    async fn invite_at(&self, path: &str, cookie: &str) -> (i64, String) {
        let answer = self.send("POST", path, cookie, Some(json!({}))).await;
        assert_eq!(answer.status, 201, "{:?}", answer.body);
        answer.assert_common_headers();
        let token = answer.body["token"].as_str().unwrap();
        (answer.body["id"].as_i64().unwrap(), token.to_owned())
    }

    /// Issues one for somebody who may not be allowed to, or at another time, and returns its token.
    async fn issue_as(&self, scope: Scope, issuer: UserId, time: Timestamp) -> String {
        let mut tx = self.pool.begin().await.unwrap();
        let issued = invitations::issue(&mut tx, scope, issuer, None, time).await;
        tx.commit().await.unwrap();
        issued.unwrap().token.expose().to_owned()
    }

    async fn invite(&self, site: SiteId, cookie: &str) -> String {
        self.invite_at(&site_path(site, "invitations"), cookie)
            .await
            .1
    }

    /// The notes of the invitations that can still be used.
    async fn notes(&self, path: &str, cookie: &str) -> Vec<Value> {
        let answer = self.get(path, cookie).await;
        assert_eq!(answer.status, 200);
        answer.assert_common_headers();
        let open = answer.body["invitations"].as_array().unwrap();
        open.iter().map(|open| open["note"].clone()).collect()
    }

    async fn lookup_invitation(&self, token: &str, cookie: &str) -> Answer {
        let body = json!({"token": token});
        self.send("POST", LOOKUP, cookie, Some(body)).await
    }

    /// Accepts as the user who is logged in.
    async fn join(&self, token: &str, cookie: &str, username: &str) -> Answer {
        let body = json!({"token": token, "username": username, "new_password": null});
        self.send("POST", ACCEPT, cookie, Some(body)).await
    }

    /// Accepts with a new account.
    async fn sign_up(&self, token: &str, cookie: &str, username: &str, password: &str) -> Answer {
        let body = json!({"token": token, "username": username, "new_password": password});
        self.send("POST", ACCEPT, cookie, Some(body)).await
    }

    async fn viewers(&self, site: SiteId, cookie: &str) -> Vec<(i64, String)> {
        let answer = self.get(&site_path(site, "members"), cookie).await;
        assert_eq!(answer.status, 200);
        answer.assert_common_headers();
        let viewers = answer.body["viewers"].as_array().unwrap().iter();
        let viewers = viewers.map(|viewer| {
            let name = viewer["username"].as_str().unwrap();
            (viewer["id"].as_i64().unwrap(), name.to_owned())
        });
        viewers.collect()
    }

    async fn remove(&self, site: SiteId, cookie: &str, user: UserId) -> Answer {
        let path = site_path(site, &format!("members/{}", user.0));
        self.send("DELETE", &path, cookie, None).await
    }

    async fn leave(&self, site: SiteId, cookie: &str) -> Answer {
        let path = site_path(site, "membership");
        self.send("DELETE", &path, cookie, None).await
    }

    async fn execute(&self, query: &'static str, number: i64) {
        sqlx::query(query)
            .bind(number)
            .execute(&self.pool)
            .await
            .unwrap();
    }

    async fn number(&self, query: &'static str) -> i64 {
        sqlx::query_scalar(query)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}

const COUNT_INVITATIONS: &str = "SELECT count(*) FROM invitations";
const COUNT_USERS: &str = "SELECT count(*) FROM users";

/// Holds everything that uses up or withdraws an invitation until `ROLLBACK`.
async fn hold_invitations(server: &TestServer) -> PgConnection {
    let mut outside = server.outside().await;
    sqlx::raw_sql("BEGIN; SELECT FROM invitations FOR UPDATE")
        .execute(&mut outside)
        .await
        .unwrap();
    outside
}

async fn end(mut outside: PgConnection, how: &'static str) {
    sqlx::raw_sql(how).execute(&mut outside).await.unwrap();
}

#[tokio::test]
async fn somebody_without_an_account_gets_to_see_a_home() {
    let now = at("2031-05-06T07:08:09Z");
    with_server(
        |config| config.clock = Clock::starting_at(now),
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            let path = site_path(home.site, "invitations");
            let note = json!({"note": " For Bob "});
            let issued = server.send("POST", &path, &alice, Some(note)).await;
            assert_eq!(issued.status, 201);
            issued.assert_common_headers();
            let token = issued.body["token"].as_str().unwrap();
            assert!(LinkToken::generate().unwrap().expose().len() == token.len());
            let until: Timestamp = issued.body["expires_at"].as_str().unwrap().parse().unwrap();
            let days = until.duration_since(now + SignedDuration::from_hours(7 * 24));
            assert!(days.abs() < SignedDuration::from_mins(1));

            let list = server.get(&path, &alice).await.body;
            let open = &list["invitations"][0];
            assert_eq!(open["id"], issued.body["id"]);
            assert_eq!(open["note"], "For Bob");
            assert_eq!(open["issued_by"], "alice");
            assert_eq!(open["expires_at"], issued.body["expires_at"]);
            assert!(!list.to_string().contains(token));
            let row: String = sqlx::query_scalar("SELECT i::text FROM invitations i")
                .fetch_one(&server.pool)
                .await
                .unwrap();
            assert!(!row.contains(token), "only the hash is stored");

            // As often as they like, without using it up. The note is not for them.
            for _ in 0..2 {
                let answer = server.lookup_invitation(token, "").await;
                let expected = json!({"site_name": "Home", "invited_by": "alice",
                                      "expires_at": issued.body["expires_at"],
                                      "already_member": false});
                assert_eq!((answer.status, &answer.body), (200, &expected));
                answer.assert_common_headers();
            }

            let answer = server.sign_up(token, "", "Bob", NEW).await;
            assert_eq!(
                (answer.status, &answer.body["site_id"]),
                (200, &json!(home.site.0))
            );
            assert_account(&answer.body["account"], "bob", false, false, now);
            answer.assert_common_headers();
            let bob = answer.cookie().0;
            assert_eq!(server.get(ACCOUNT, &bob).await.body, answer.body["account"]);
            let shared = json!({"id": home.site.0, "name": "Home", "timezone": "Asia/Tokyo",
                                "role": "viewer", "shared_by": "alice"});
            let sites = server.get(SITES, &bob).await.body;
            assert_eq!(sites, json!({"sites": [shared]}));
            let current = server.get(&site_path(home.site, "current"), &bob).await;
            assert_eq!(current.body["site"], shared);
            // To the owner, it is not shared by anybody.
            let sites = server.get(SITES, &alice).await.body;
            let own = json!({"id": home.site.0, "name": "Home", "timezone": "Asia/Tokyo",
                             "role": "owner", "shared_by": null});
            assert_eq!(sites, json!({"sites": [own]}));
            let current = server.get(&site_path(home.site, "current"), &alice).await;
            assert_eq!(current.body["site"], own);
            assert_eq!(server.login("bob", NEW).await.status, 200);

            // Once, and it is gone from the list. Whether it was used is not told.
            let again = server.lookup_invitation(token, "").await;
            again.assert_error(404, "invalid_link");
            let again = server.sign_up(token, "", "carol", NEW).await;
            again.assert_error(404, "invalid_link");
            assert!(server.notes(&path, &alice).await.is_empty());
            let viewers = server.viewers(home.site, &alice).await;
            assert_eq!(viewers.len(), 1);
            assert_eq!(viewers[0].1, "bob");
        },
    )
    .await;
}

#[tokio::test]
async fn somebody_with_an_account_joins_with_it() {
    with_server(
        |_| {},
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            server.user("bob").await;
            let bob = server.cookie("bob").await;
            let path = site_path(home.site, "invitations");
            let token = server.invite(home.site, &alice).await;

            // The owner has a look at the link, and even presses the button. It is still good after that.
            let answer = server.lookup_invitation(&token, &alice).await;
            assert_eq!(answer.body["already_member"], true);
            let answer = server.join(&token, &alice, "alice").await;
            answer.assert_error(409, "already_member");

            let answer = server.lookup_invitation(&token, &bob).await;
            assert_eq!(answer.body["already_member"], false);
            let answer = server.join(&token, &bob, "Bob").await;
            assert_eq!(
                (answer.status, &answer.body["site_id"]),
                (200, &json!(home.site.0))
            );
            assert_account(
                &answer.body["account"],
                "bob",
                false,
                false,
                Timestamp::now(),
            );
            assert_eq!(answer.header("set-cookie"), None, "the session goes on");
            assert_eq!(server.viewers(home.site, &alice).await.len(), 1);

            // A second invitation gives nothing more, and can go to somebody else.
            let second = server.invite(home.site, &alice).await;
            let answer = server.lookup_invitation(&second, &bob).await;
            assert_eq!(answer.body["already_member"], true);
            let answer = server.join(&second, &bob, "bob").await;
            answer.assert_error(409, "already_member");
            assert_eq!(server.notes(&path, &alice).await.len(), 1);
            assert_eq!(server.sign_up(&second, "", "carol", NEW).await.status, 200);
            let names = server.viewers(home.site, &alice).await;
            let names: Vec<_> = names.iter().map(|(_, name)| name.as_str()).collect();
            assert_eq!(names, ["bob", "carol"]);
        },
    )
    .await;
}

#[tokio::test]
async fn an_invitation_to_the_server_gives_an_account_and_nothing_else() {
    with_server(
        |_| {},
        async |server| {
            server.home("alice", "Asia/Tokyo").await;
            server.admin("admin").await;
            server.admin("second").await;
            let (admin, second) = (server.cookie("admin").await, server.cookie("second").await);
            let (id, token) = server.invite_at(TO_SERVER, &admin).await;
            let answer = server.lookup_invitation(&token, "").await;
            assert_eq!(answer.body["site_name"], Value::Null);
            assert_eq!(answer.body["invited_by"], "admin");

            // Whoever has an account already gains nothing.
            let alice = server.cookie("alice").await;
            let answer = server.lookup_invitation(&token, &alice).await;
            assert_eq!(answer.body["already_member"], true);
            let answer = server.join(&token, &alice, "alice").await;
            answer.assert_error(409, "already_member");

            let answer = server.sign_up(&token, "", "bob", NEW).await;
            assert_eq!(
                (answer.status, &answer.body["site_id"]),
                (200, &Value::Null)
            );
            assert_account(
                &answer.body["account"],
                "bob",
                false,
                false,
                Timestamp::now(),
            );
            let bob = answer.cookie().0;
            assert_eq!(server.get(SITES, &bob).await.body, json!({"sites": []}));
            let answer = server.get(USERS, &bob).await;
            answer.assert_error(403, "not_admin");
            let withdrawn = format!("{TO_SERVER}/{id}");
            let answer = server.send("DELETE", &withdrawn, &admin, None).await;
            answer.assert_error(404, "not_found");

            // Administrators look after those of each other.
            let (id, token) = server.invite_at(TO_SERVER, &admin).await;
            let open = server.get(TO_SERVER, &second).await.body;
            assert_eq!(open["invitations"][0]["issued_by"], "admin");
            let path = format!("{TO_SERVER}/{id}");
            let answer = server.send("DELETE", &path, &second, None).await;
            assert_eq!(answer.status, 204);
            let answer = server.sign_up(&token, "", "carol", NEW).await;
            answer.assert_error(404, "invalid_link");
        },
    )
    .await;
}

#[tokio::test]
async fn invitations_that_do_not_work_all_look_the_same() {
    let now = at("2031-05-06T07:08:09Z");
    with_server(
        |config| config.clock = Clock::starting_at(now),
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            let owner = server.number("SELECT id FROM users").await;
            let admin = server.admin("admin").await;
            server.user("bob").await;
            let bob = server.cookie("bob").await;
            let site = Scope::Site(home.site);
            let issue = async |scope, issuer, time| server.issue_as(scope, issuer, time).await;
            let week = SignedDuration::from_hours(7 * 24);
            let used = issue(site, UserId(owner), now).await;
            assert_eq!(server.join(&used, &bob, "bob").await.status, 200);
            let path = site_path(home.site, "invitations");
            let (id, withdrawn) = server.invite_at(&path, &alice).await;
            let open = format!("{path}/{id}");
            let answer = server.send("DELETE", &open, &alice, None).await;
            assert_eq!(answer.status, 204);
            let useless = [
                String::new(),
                "x".to_owned(),
                LinkToken::generate().unwrap().expose().to_owned(),
                used,
                withdrawn,
                issue(site, UserId(owner), now - week).await,
                issue(Scope::Server, admin, now - week).await,
                // Issued by somebody who must not.
                issue(site, admin, now).await,
                issue(Scope::Server, UserId(owner), now).await,
            ];
            let nearly = now - week + SignedDuration::from_mins(5);
            let valid = [
                issue(site, UserId(owner), nearly).await,
                issue(Scope::Server, admin, nearly).await,
            ];
            for token in &valid {
                assert_eq!(server.lookup_invitation(token, "").await.status, 200);
            }
            let assert_useless = async |tokens: &[String]| {
                let users = server.number(COUNT_USERS).await;
                for token in tokens {
                    for cookie in ["", &alice, &bob] {
                        let answer = server.lookup_invitation(token, cookie).await;
                        answer.assert_error(404, "invalid_link");
                    }
                    let answer = server.join(token, &bob, "bob").await;
                    answer.assert_error(404, "invalid_link");
                    let answer = server.sign_up(token, "", "carol", NEW).await;
                    answer.assert_error(404, "invalid_link");
                }
                assert_eq!(server.number(COUNT_USERS).await, users);
            };
            assert_useless(&useless).await;
            // From now on, both issuers are just users.
            let lists = async |home_cookie, server_cookie| {
                let of_home = server.notes(&path, home_cookie).await.len();
                (of_home, server.notes(TO_SERVER, server_cookie).await.len())
            };
            let (dave, _) = (server.user("dave").await, server.admin("second").await);
            let second = server.cookie("second").await;
            assert_eq!(lists(&alice, &second).await, (1, 1));
            server
                .execute(
                    "UPDATE site_members SET role = 'viewer' WHERE user_id = $1",
                    owner,
                )
                .await;
            server
                .execute("UPDATE users SET is_admin = false WHERE id = $1", admin.0)
                .await;
            assert_useless(&valid).await;
            // Nor are they shown to those who are responsible now.
            server
                .execute(
                    "INSERT INTO site_members (site_id, user_id, role) SELECT id, $1, 'owner' FROM sites",
                    dave.0,
                )
                .await;
            let dave = server.cookie("dave").await;
            assert_eq!(lists(&dave, &second).await, (0, 0));
        },
    )
    .await;
}

#[tokio::test]
async fn a_failed_attempt_does_not_use_an_invitation_up() {
    with_server(
        |_| {},
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            server.user("bob").await;
            let bob = server.cookie("bob").await;
            let token = server.invite(home.site, &alice).await;
            let long = "x".repeat(255);
            for (name, password, status, code) in [
                ("", NEW, 400, "invalid_username"),
                ("ann lee", NEW, 400, "invalid_username"),
                ("アン", NEW, 400, "invalid_username"),
                (long.as_str(), NEW, 400, "invalid_username"),
                ("carol", "Shrt-1", 400, "password_too_short"),
                ("carol", "only-lower-case", 400, "password_too_simple"),
                (
                    "carol",
                    "With a space 1",
                    400,
                    "password_invalid_characters",
                ),
                ("Bob", NEW, 409, "username_taken"),
            ] {
                let answer = server.sign_up(&token, "", name, password).await;
                answer.assert_error(status, code);
            }
            let answer = server.join(&token, "", "bob").await;
            answer.assert_error(401, "unauthenticated");
            // The page was still showing somebody else.
            let answer = server.join(&token, &bob, "alice").await;
            answer.assert_error(409, "other_user");
            // What is left out is not taken for the user who is logged in.
            let body = json!({"token": token, "username": "bob"});
            let answer = server.send("POST", ACCEPT, &bob, Some(body)).await;
            answer.assert_error(400, "invalid_request");

            assert_eq!(server.number(COUNT_USERS).await, 2);
            assert!(server.viewers(home.site, &alice).await.is_empty());
            assert_eq!(server.sign_up(&token, "", "carol", NEW).await.status, 200);
        },
    )
    .await;
}

#[tokio::test]
async fn of_two_uses_of_an_invitation_at_the_same_time_one_counts() {
    with_server(
        |_| {},
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            let token = server.invite(home.site, &alice).await;
            let outside = hold_invitations(server).await;
            // Both have found it valid by then.
            let go = async {
                server.wait_for_locks(2).await;
                end(outside, "ROLLBACK").await;
            };
            let (first, second, ()) = tokio::join!(
                server.sign_up(&token, "", "bob", NEW),
                server.sign_up(&token, "", "carol", NEW),
                go
            );
            let (won, lost, name) = if first.status == 200 {
                (first, second, "bob")
            } else {
                (second, first, "carol")
            };
            assert_eq!(won.status, 200);
            lost.assert_error(404, "invalid_link");
            let viewers = server.viewers(home.site, &alice).await;
            assert_eq!((viewers.len(), viewers[0].1.as_str()), (1, name));
            assert_eq!(
                server.number(COUNT_USERS).await,
                2,
                "no account is left over"
            );
        },
    )
    .await;
}

#[tokio::test]
async fn an_invitation_that_is_withdrawn_while_it_is_used_does_not_count() {
    with_server(
        |_| {},
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            let token = server.invite(home.site, &alice).await;
            let mut outside = server.outside().await;
            sqlx::raw_sql("BEGIN; DELETE FROM invitations")
                .execute(&mut outside)
                .await
                .unwrap();
            let withdraw = async {
                server.wait_for_locks(1).await;
                end(outside, "COMMIT").await;
            };
            let (answer, ()) = tokio::join!(server.sign_up(&token, "", "bob", NEW), withdraw);
            answer.assert_error(404, "invalid_link");
            assert_eq!(server.number(COUNT_USERS).await, 1);
        },
    )
    .await;
}

/// Without a free turn, every hash is refused, so the answers tell for whom one would be calculated.
#[tokio::test]
async fn only_a_valid_invitation_and_a_free_name_cost_a_hash() {
    with_server(
        |config| {
            config.login.hashes = 0;
            config.login.hash_wait = Duration::from_millis(50);
        },
        async |server| {
            let admin = server.admin("admin").await;
            let token = server
                .issue_as(Scope::Server, admin, Timestamp::now())
                .await;
            let unknown = LinkToken::generate().unwrap();
            let answer = server.sign_up(unknown.expose(), "", "bob", NEW).await;
            answer.assert_error(404, "invalid_link");
            let answer = server.sign_up(&token, "", "bob", "Shrt-1").await;
            answer.assert_error(400, "password_too_short");
            let answer = server.sign_up(&token, "", "Admin", NEW).await;
            answer.assert_error(409, "username_taken");
            let answer = server.sign_up(&token, "", "bob", NEW).await;
            answer.assert_error(503, "unavailable");
        },
    )
    .await;
}

#[tokio::test]
async fn a_name_can_be_taken_while_the_hash_is_calculated() {
    with_server(
        |_| {},
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            let token = server.invite(home.site, &alice).await;
            let outside = hold_invitations(server).await;
            let other = async {
                server.wait_for_locks(1).await;
                server.user("bob").await;
                end(outside, "ROLLBACK").await;
            };
            let (answer, ()) = tokio::join!(server.sign_up(&token, "", "bob", NEW), other);
            answer.assert_error(409, "username_taken");
            assert_eq!(server.login("bob", PASSWORD).await.status, 200);
            assert_eq!(server.lookup_invitation(&token, "").await.status, 200);
        },
    )
    .await;
}

/// Whoever deletes a home or a user locks that first, and then what belongs to it. There is no way to do so
/// yet.
#[tokio::test]
async fn an_invitation_does_not_block_the_end_of_its_home_or_its_issuer() {
    for (lock, delete) in [
        (
            "BEGIN; SELECT FROM sites FOR UPDATE",
            "DELETE FROM sites; COMMIT",
        ),
        (
            "BEGIN; SELECT FROM users WHERE username = 'alice' FOR UPDATE",
            "DELETE FROM users WHERE username = 'alice'; COMMIT",
        ),
    ] {
        with_server(
            |_| {},
            async |server| {
                let (home, alice) = server.home("alice", "Asia/Tokyo").await;
                let token = server.invite(home.site, &alice).await;
                let mut outside = server.outside().await;
                sqlx::raw_sql(lock).execute(&mut outside).await.unwrap();
                let go = async {
                    server.wait_for_locks(1).await;
                    end(outside, delete).await;
                };
                let (answer, ()) = tokio::join!(server.sign_up(&token, "", "bob", NEW), go);
                answer.assert_error(404, "invalid_link");
            },
        )
        .await;
    }
}

/// Between two tabs: the page shows a user who has just logged out.
#[tokio::test]
async fn nobody_joins_after_logging_out() {
    with_server(
        |_| {},
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            server.user("bob").await;
            let bob = server.cookie("bob").await;
            let token = server.invite(home.site, &alice).await;
            let outside = hold_invitations(server).await;
            let logout = async {
                server.wait_for_locks(1).await;
                assert_eq!(server.logout(&bob).await.status, 204);
                end(outside, "ROLLBACK").await;
            };
            let (answer, ()) = tokio::join!(server.join(&token, &bob, "bob"), logout);
            answer.assert_error(401, "unauthenticated");
            assert!(server.viewers(home.site, &alice).await.is_empty());
            assert_eq!(server.lookup_invitation(&token, "").await.status, 200);
        },
    )
    .await;
}

#[tokio::test]
async fn one_person_uses_up_only_one_of_two_invitations() {
    with_server(
        |_| {},
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            server.user("bob").await;
            let bob = server.cookie("bob").await;
            let tokens = [
                server.invite(home.site, &alice).await,
                server.invite(home.site, &alice).await,
            ];
            let outside = hold_invitations(server).await;
            let go = async {
                server.wait_for_locks(2).await;
                end(outside, "ROLLBACK").await;
            };
            let (first, second, ()) = tokio::join!(
                server.join(&tokens[0], &bob, "bob"),
                server.join(&tokens[1], &bob, "bob"),
                go
            );
            let lost = if first.status == 200 { second } else { first };
            lost.assert_error(409, "already_member");
            assert_eq!(server.number(COUNT_INVITATIONS).await, 1);
            assert_eq!(server.viewers(home.site, &alice).await.len(), 1);
        },
    )
    .await;
}

#[tokio::test]
async fn a_home_can_be_shared_with_twenty_people() {
    with_server(
        |_| {},
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            sqlx::raw_sql(
                "INSERT INTO users (username, password_hash)
                 SELECT 'user' || n, '' FROM generate_series(1, 17) n;
                 INSERT INTO site_members (site_id, user_id, role)
                 SELECT s.id, u.id, 'viewer' FROM sites s, users u WHERE u.username <> 'alice'",
            )
            .execute(&server.pool)
            .await
            .unwrap();
            // Does not count, because nobody can use it any more.
            let long_ago = Timestamp::now() - SignedDuration::from_hours(200);
            let owner = UserId(
                server
                    .number("SELECT id FROM users WHERE username = 'alice'")
                    .await,
            );
            let site = Scope::Site(home.site);
            server.issue_as(site, owner, long_ago).await;
            // Neither does that of somebody who does not own the home any more. It is not in the list, so
            // nobody could withdraw it.
            let former = server.user("former").await;
            server.issue_as(site, former, Timestamp::now()).await;

            let path = site_path(home.site, "invitations");
            let invite = || server.send("POST", &path, &alice, Some(json!({"note": null})));
            let answers = join_all((0..5).map(|_| invite())).await;
            let (issued, refused): (Vec<_>, Vec<_>) =
                answers.into_iter().partition(|answer| answer.status == 201);
            assert_eq!(issued.len(), 3);
            for answer in refused {
                answer.assert_error(409, "too_many_invitations");
            }
            // Whoever has been invited finds a place, which stays taken.
            let token = issued[0].body["token"].as_str().unwrap();
            assert_eq!(server.sign_up(token, "", "bob", NEW).await.status, 200);
            invite().await.assert_error(409, "too_many_invitations");
            // One that is withdrawn or removed makes room.
            let open = format!("{path}/{}", issued[1].body["id"]);
            let answer = server.send("DELETE", &open, &alice, None).await;
            assert_eq!(answer.status, 204);
            assert_eq!(invite().await.status, 201);
            let (user, _) = server.viewers(home.site, &alice).await[0].clone();
            let answer = server.remove(home.site, &alice, UserId(user)).await;
            assert_eq!(answer.status, 204);
            assert_eq!(invite().await.status, 201);
            invite().await.assert_error(409, "too_many_invitations");
        },
    )
    .await;
}

#[tokio::test]
async fn every_administrator_can_have_twenty_open_invitations() {
    with_server(
        |_| {},
        async |server| {
            let admin = server.admin("admin").await;
            server.admin("second").await;
            let (cookie, second) = (server.cookie("admin").await, server.cookie("second").await);
            // Nobody can use these any more.
            let long_ago = Timestamp::now() - SignedDuration::from_hours(200);
            for _ in 0..3 {
                server.issue_as(Scope::Server, admin, long_ago).await;
            }
            server
                .execute(
                    "INSERT INTO invitations (issued_by, token_hash, created_at, expires_at)
                     SELECT $1, sha256(convert_to(n::text, 'UTF8')), now(), now() + interval '1 day'
                     FROM generate_series(1, 18) n",
                    admin.0,
                )
                .await;
            let invite = |cookie| server.send("POST", TO_SERVER, cookie, Some(json!({})));
            let answers = join_all((0..4).map(|_| invite(&cookie))).await;
            let issued = answers.iter().filter(|answer| answer.status == 201);
            assert_eq!(issued.count(), 2);
            invite(&cookie)
                .await
                .assert_error(409, "too_many_invitations");
            assert_eq!(invite(&second).await.status, 201);
        },
    )
    .await;
}

/// Bob was invited by alice, and has a home himself by now. What he does counts for her as well: otherwise
/// each new account could bring in as many again.
#[tokio::test]
async fn one_user_and_their_guests_can_bring_in_twenty_new_users_in_thirty_days() {
    with_server(
        |_| {},
        async |server| {
            let admin = server.admin("admin").await;
            let own = create_site(&server.pool, "admin", "Own", "Asia/Tokyo").await;
            let own = own.unwrap();
            let admin_cookie = server.cookie("admin").await;
            let (alices, alice) = server.home("alice", "Asia/Tokyo").await;
            let (carols, carol) = server.home("carol", "Asia/Tokyo").await;
            // What an administrator has done does not make these two one.
            server
                .execute(
                    "UPDATE users SET invited_by = $1 WHERE username IN ('alice', 'carol')",
                    admin.0,
                )
                .await;
            let token = server.invite(alices.site, &alice).await;
            let answer = server.sign_up(&token, "", "bob", NEW).await;
            let bob_cookie = answer.cookie().0;
            let bob = server.number("SELECT max(id) FROM users").await;
            let bobs = create_site(&server.pool, "bob", "Home", "Asia/Tokyo").await;
            let bobs = bobs.unwrap();
            // Nobody can use these any more.
            let long_ago = Timestamp::now() - SignedDuration::from_hours(200);
            for _ in 0..3 {
                server
                    .issue_as(Scope::Site(bobs), UserId(bob), long_ago)
                    .await;
            }
            // 16 that count, and 5 that were longer ago. With bob, that makes 17.
            server
                .execute(
                    "INSERT INTO users (username, password_hash, invited_by, created_at)
                     SELECT 'user' || n, '', $1,
                            now() - CASE WHEN n <= 16 THEN interval '29 days' ELSE interval '31 days' END
                     FROM generate_series(1, 21) n",
                    bob,
                )
                .await;
            // Somebody who has become an administrator since, with guests who do not count.
            server
                .execute(
                    "WITH chief AS (
                         INSERT INTO users (username, password_hash, is_admin, invited_by, created_at)
                         VALUES ('chief', '', true, $1, now() - interval '31 days') RETURNING id
                     )
                     INSERT INTO users (username, password_hash, invited_by)
                     SELECT 'staff' || n, '', id FROM chief, generate_series(1, 5) n",
                    bob,
                )
                .await;
            let invite = |site, cookie| {
                let path = site_path(site, "invitations");
                async move { server.send("POST", &path, cookie, Some(json!({}))).await }
            };
            // Whoever is removed still has the account.
            let answer = server.remove(alices.site, &alice, UserId(bob)).await;
            assert_eq!(answer.status, 204);

            let mut issued = Vec::new();
            for (site, cookie) in [
                (alices.site, &alice),
                (bobs, &bob_cookie),
                (alices.site, &alice),
            ] {
                let answer = invite(site, cookie).await;
                assert_eq!(answer.status, 201);
                issued.push(answer.body);
            }
            for (site, cookie) in [(alices.site, &alice), (bobs, &bob_cookie)] {
                let answer = invite(site, cookie).await;
                answer.assert_error(409, "too_many_new_users");
            }
            assert_eq!(invite(carols.site, &carol).await.status, 201, "not hers");

            // Whoever has been invited meets no limit, and the place stays taken.
            let token = issued[0]["token"].as_str().unwrap();
            assert_eq!(server.sign_up(token, "", "dave", NEW).await.status, 200);
            let answer = invite(alices.site, &alice).await;
            answer.assert_error(409, "too_many_new_users");
            // Somebody who has an account already is not a new user.
            let token = issued[1]["token"].as_str().unwrap();
            assert_eq!(server.join(token, &carol, "carol").await.status, 200);
            assert_eq!(invite(bobs, &bob_cookie).await.status, 201);
            let open = format!("invitations/{}", issued[2]["id"]);
            let open = site_path(alices.site, &open);
            assert_eq!(server.send("DELETE", &open, &alice, None).await.status, 204);
            assert_eq!(invite(alices.site, &alice).await.status, 201);
            let answer = invite(alices.site, &alice).await;
            answer.assert_error(409, "too_many_new_users");

            // Administrators are not limited: neither at the server nor in a home of theirs.
            server
                .execute(
                    "INSERT INTO users (username, password_hash, invited_by)
                     SELECT 'guest' || n, '', $1 FROM generate_series(1, 30) n",
                    admin.0,
                )
                .await;
            assert_eq!(invite(own, &admin_cookie).await.status, 201);
            server.invite_at(TO_SERVER, &admin_cookie).await;
            assert_eq!(invite(carols.site, &carol).await.status, 201);
        },
    )
    .await;
}

#[tokio::test]
async fn two_users_do_not_both_get_the_last_place_for_a_new_user() {
    with_server(
        |_| {},
        async |server| {
            let (alices, alice) = server.home("alice", "Asia/Tokyo").await;
            let (bobs, bob) = server.home("bob", "Asia/Tokyo").await;
            sqlx::raw_sql(
                "UPDATE users SET invited_by = (SELECT id FROM users WHERE username = 'alice')
                 WHERE username = 'bob';
                 INSERT INTO users (username, password_hash, invited_by)
                 SELECT 'user' || n, '', id FROM users, generate_series(1, 18) n
                 WHERE username = 'alice'",
            )
            .execute(&server.pool)
            .await
            .unwrap();
            let mut outside = server.outside().await;
            // Only this one, so that both have to wait for the same.
            sqlx::raw_sql("BEGIN; SELECT FROM users WHERE username = 'alice' FOR NO KEY UPDATE")
                .execute(&mut outside)
                .await
                .unwrap();
            let go = async {
                server.wait_for_locks(2).await;
                end(outside, "ROLLBACK").await;
            };
            let paths = [alices.site, bobs.site].map(|site| site_path(site, "invitations"));
            let (first, second, ()) = tokio::join!(
                server.send("POST", &paths[0], &alice, Some(json!({}))),
                server.send("POST", &paths[1], &bob, Some(json!({}))),
                go
            );
            let (won, lost) = if first.status == 201 {
                (first, second)
            } else {
                (second, first)
            };
            assert_eq!(won.status, 201);
            lost.assert_error(409, "too_many_new_users");
        },
    )
    .await;
}

/// Two owners could otherwise both get the last place of a home.
#[tokio::test]
async fn an_invitation_waits_for_another_one_to_the_same_home() {
    with_server(
        |_| {},
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            let mut outside = server.outside().await;
            sqlx::raw_sql("BEGIN; SELECT FROM sites FOR NO KEY UPDATE")
                .execute(&mut outside)
                .await
                .unwrap();
            let go = async {
                server.wait_for_locks(1).await;
                end(outside, "ROLLBACK").await;
            };
            tokio::join!(server.invite(home.site, &alice), go);
        },
    )
    .await;
}

#[tokio::test]
async fn a_new_password_withdraws_all_invitations_of_the_user() {
    with_server(
        |_| {},
        async |server| {
            // An administrator, so that there are both kinds.
            let alice = server.admin("alice").await;
            let site = create_site(&server.pool, "alice", "Home", "Asia/Tokyo").await;
            let site = site.unwrap();
            let bob = server.user("bob").await;
            server.add_viewer(site, bob).await;
            let (carols, carol) = server.home("carol", "Asia/Tokyo").await;
            let others = server.invite(carols.site, &carol).await;
            let cookie = server.cookie("alice").await;
            let long_ago = Timestamp::now() - SignedDuration::from_hours(200);

            let change = async |cookie: &str| {
                let answer = server.request(change_request(cookie, PASSWORD, NEW)).await;
                (answer.cookie().0, answer.body)
            };
            let with_link = async |_: &str| {
                let link = server.issue_reset(alice, Timestamp::now()).await;
                let body = json!({"token": link.unwrap().0.expose(), "new_password": NEW});
                let path = "/api/v1/password-resets/complete";
                let answer = server.send("POST", path, "", Some(body)).await;
                (answer.cookie().0, answer.body)
            };
            let withdrawn = async |cookie: &str| {
                let tokens = [
                    server.invite(site, cookie).await,
                    server.invite_at(TO_SERVER, cookie).await.1,
                ];
                server.issue_as(Scope::Site(site), alice, long_ago).await;
                tokens
            };
            let assert_withdrawn = async |tokens: &[String], cookie: &str, body: &Value| {
                assert_eq!(body["withdrawn_invitations"], 2, "without the expired one");
                for token in tokens {
                    let answer = server.lookup_invitation(token, "").await;
                    answer.assert_error(404, "invalid_link");
                }
                let path = site_path(site, "invitations");
                assert!(server.notes(&path, cookie).await.is_empty());
                assert_eq!(server.lookup_invitation(&others, "").await.status, 200);
                assert_eq!(server.number(COUNT_INVITATIONS).await, 1);
                // They stay, and it is up to the user to remove them.
                assert_eq!(server.viewers(site, cookie).await.len(), 1);
            };
            let tokens = withdrawn(&cookie).await;
            let (cookie, body) = change(&cookie).await;
            assert_withdrawn(&tokens, &cookie, &body).await;
            let tokens = withdrawn(&cookie).await;
            let (cookie, body) = with_link(&cookie).await;
            assert_withdrawn(&tokens, &cookie, &body).await;
        },
    )
    .await;
}

/// What the change of a password looks like from here: the row of the user is locked, and the session is gone
/// afterwards.
#[tokio::test]
async fn no_invitation_is_issued_with_a_session_that_has_just_ended() {
    with_server(
        |_| {},
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            let mut outside = server.outside().await;
            sqlx::raw_sql("BEGIN; SELECT FROM users FOR NO KEY UPDATE")
                .execute(&mut outside)
                .await
                .unwrap();
            let change = async {
                server.wait_for_locks(1).await;
                end(outside, "DELETE FROM sessions; COMMIT").await;
            };
            let path = site_path(home.site, "invitations");
            let invite = server.send("POST", &path, &alice, Some(json!({})));
            let (answer, ()) = tokio::join!(invite, change);
            answer.assert_error(401, "unauthenticated");
            assert_eq!(server.number(COUNT_INVITATIONS).await, 0);
        },
    )
    .await;
}

/// Alice opens her own link and creates a second account, just when her password is changed. Both have to do
/// with the invitation and with her session.
#[tokio::test]
async fn an_invitation_and_a_new_password_do_not_block_each_other() {
    with_server(
        |_| {},
        async |server| {
            let (home, browser) = server.home("alice", "Asia/Tokyo").await;
            let phone = server.cookie("alice").await;
            let token = server.invite(home.site, &browser).await;
            let mut outside = server.outside().await;
            sqlx::raw_sql("BEGIN; SELECT FROM sessions FOR UPDATE")
                .execute(&mut outside)
                .await
                .unwrap();
            let sign_up = async {
                server.wait_for_locks(1).await;
                server.sign_up(&token, &browser, "bob", NEW).await
            };
            let go = async {
                server.wait_for_locks(2).await;
                end(outside, "ROLLBACK").await;
            };
            let change = server.request(change_request(&phone, PASSWORD, NEW));
            let (changed, signed_up, ()) = tokio::join!(change, sign_up, go);
            assert_eq!(changed.status, 200, "{:?}", changed.body);
            signed_up.assert_error(404, "invalid_link");
        },
    )
    .await;
}

#[tokio::test]
async fn notes_have_to_fit_on_a_line() {
    with_server(
        |_| {},
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            let path = site_path(home.site, "invitations");
            let invite = |note: Value| {
                let body = json!({"note": note});
                server.send("POST", &path, &alice, Some(body))
            };
            for wrong in ["a\nb", "\u{202e}a", &"あ".repeat(51)] {
                let answer = invite(json!(wrong)).await;
                answer.assert_error(400, "invalid_name");
            }
            // An empty field of a form is no note.
            for note in ["", " \t ", &"あ".repeat(50)] {
                assert_eq!(invite(json!(note)).await.status, 201);
            }
            let notes = server.notes(&path, &alice).await;
            assert_eq!(notes, [Value::Null, Value::Null, json!("あ".repeat(50))]);
        },
    )
    .await;
}

#[tokio::test]
async fn a_new_account_takes_the_place_of_the_session_in_the_browser() {
    with_server(
        |_| {},
        async |server| {
            let (home, browser) = server.home("alice", "Asia/Tokyo").await;
            let phone = server.cookie("alice").await;
            let token = server.invite(home.site, &browser).await;
            let mut watching = server.watch(home.site, &browser).await;
            let mut other = server.watch(home.site, &phone).await;
            watching.expect("state").await;
            other.expect("state").await;

            let answer = server.sign_up(&token, &browser, "bob", NEW).await;
            assert_eq!(answer.status, 200);
            watching.end().await;
            other.expect_nothing(Duration::from_millis(200)).await;
            let old = server.get(ACCOUNT, &browser).await;
            old.assert_error(401, "unauthenticated");
            let new = server.get(ACCOUNT, &answer.cookie().0).await;
            assert_eq!(new.body["username"], "bob");
        },
    )
    .await;
}

#[tokio::test]
async fn whoever_is_removed_sees_nothing_from_then_on() {
    with_server(
        |_| {},
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            let (bob, carol) = (server.user("bob").await, server.user("carol").await);
            let own = create_site(&server.pool, "bob", "Own", "Asia/Tokyo").await;
            let own = own.unwrap();
            for user in [bob, carol] {
                server.add_viewer(home.site, user).await;
            }
            let (bob_cookie, carol_cookie) =
                (server.cookie("bob").await, server.cookie("carol").await);
            let mut removed = server.watch(home.site, &bob_cookie).await;
            let mut others = [
                server.watch(own, &bob_cookie).await,
                server.watch(home.site, &carol_cookie).await,
                server.watch(home.site, &alice).await,
            ];
            for events in others.iter_mut().chain([&mut removed]) {
                events.expect("state").await;
            }
            let started = Instant::now();
            let answer = server.remove(home.site, &alice, bob).await;
            assert_eq!(answer.status, 204);
            removed.end().await;
            assert!(started.elapsed() < Duration::from_secs(5));
            for events in &mut others {
                events.expect_nothing(Duration::from_millis(100)).await;
            }
            for what in ["live", "current", "settings", "members"] {
                let answer = server.get(&site_path(home.site, what), &bob_cookie).await;
                answer.assert_error(404, "not_found");
            }
            let sites = server.get(SITES, &bob_cookie).await.body;
            assert_eq!(sites["sites"].as_array().unwrap().len(), 1);
            assert_eq!(server.get(ACCOUNT, &bob_cookie).await.status, 200);

            // Twice, somebody who never saw it, and nobody.
            for user in [bob.0, server.user("dave").await.0, 0, i64::MAX] {
                let answer = server.remove(home.site, &alice, UserId(user)).await;
                answer.assert_error(404, "not_found");
            }
            let viewers = server.viewers(home.site, &alice).await;
            assert_eq!(viewers, [(carol.0, "carol".to_owned())]);

            // The way back is another invitation.
            let token = server.invite(home.site, &alice).await;
            assert_eq!(server.join(&token, &bob_cookie, "bob").await.status, 200);
            let mut again = server.watch(home.site, &bob_cookie).await;
            again.expect("state").await;
        },
    )
    .await;
}

/// The role is looked up a second time after the stream is known to the hub. Until then, a lock on the homes
/// holds the request, which has seen the role once.
#[tokio::test]
async fn a_stream_that_opens_during_the_removal_does_not_stay() {
    with_server(
        |_| {},
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            let bob = server.user("bob").await;
            server.add_viewer(home.site, bob).await;
            let cookie = server.cookie("bob").await;
            let mut outside = server.outside().await;
            sqlx::raw_sql("BEGIN; LOCK TABLE site_members")
                .execute(&mut outside)
                .await
                .unwrap();
            let path = site_path(home.site, "live");
            let removal = async {
                server.wait_for_locks(1).await;
                sqlx::query("DELETE FROM site_members WHERE user_id = $1")
                    .bind(bob.0)
                    .execute(&mut outside)
                    .await
                    .unwrap();
                end(outside, "COMMIT").await;
            };
            let (answer, ()) = tokio::join!(server.get(&path, &cookie), removal);
            answer.assert_error(404, "not_found");
            assert_eq!(server.hub.viewers(home.site), 0);
            assert!(server.viewers(home.site, &alice).await.is_empty());
        },
    )
    .await;
}

#[tokio::test]
async fn viewers_leave_by_themselves_and_owners_stay() {
    with_server(
        |_| {},
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            let owner = UserId(server.number("SELECT id FROM users").await);
            let bob = server.user("bob").await;
            server.add_viewer(home.site, bob).await;
            let bob = server.cookie("bob").await;
            let mut events = server.watch(home.site, &bob).await;
            events.expect("state").await;

            assert_eq!(server.leave(home.site, &bob).await.status, 204);
            events.end().await;
            let answer = server.get(&site_path(home.site, "current"), &bob).await;
            answer.assert_error(404, "not_found");
            let again = server.leave(home.site, &bob).await;
            again.assert_error(404, "not_found");

            for answer in [
                server.leave(home.site, &alice).await,
                server.remove(home.site, &alice, owner).await,
            ] {
                answer.assert_error(409, "owner_cannot_leave");
            }
            let mut events = server.watch(home.site, &alice).await;
            events.expect("state").await;
        },
    )
    .await;
}

#[tokio::test]
async fn every_role_can_do_only_what_belongs_to_it() {
    with_server(
        |_| {},
        async |server| {
            let (home, owner) = server.home("alice", "Asia/Tokyo").await;
            let viewer = server.user("bob").await;
            server.add_viewer(home.site, viewer).await;
            let (other, stranger) = server.home("carol", "Asia/Tokyo").await;
            server.admin("admin").await;
            let (bob, admin) = (server.cookie("bob").await, server.cookie("admin").await);
            let path = site_path(home.site, "invitations");
            let (id, token) = server.invite_at(&path, &owner).await;
            let (admin_id, _) = server.invite_at(TO_SERVER, &admin).await;

            let of_site = |site: SiteId| {
                let member = format!("members/{}", viewer.0);
                let invitation = format!("invitations/{id}");
                [
                    ("GET", site_path(site, "members"), None),
                    ("DELETE", site_path(site, &member), None),
                    ("GET", site_path(site, "invitations"), None),
                    ("POST", site_path(site, "invitations"), Some(json!({}))),
                    ("DELETE", site_path(site, &invitation), None),
                ]
            };
            let of_server = [
                ("GET", USERS.to_owned(), None),
                ("POST", format!("{USERS}/{}/password-reset", viewer.0), None),
                ("GET", TO_SERVER.to_owned(), None),
                ("POST", TO_SERVER.to_owned(), Some(json!({}))),
                ("DELETE", format!("{TO_SERVER}/{admin_id}"), None),
            ];
            for (cookie, status, code) in [
                ("", 401, "unauthenticated"),
                (bob.as_str(), 403, "not_owner"),
                (&stranger, 404, "not_found"),
                // No exception for administrators.
                (&admin, 404, "not_found"),
            ] {
                for (method, path, body) in of_site(home.site) {
                    let answer = server.send(method, &path, cookie, body).await;
                    answer.assert_error(status, code);
                }
            }
            for (cookie, status, code) in [
                ("", 401, "unauthenticated"),
                (bob.as_str(), 403, "not_admin"),
                (&owner, 403, "not_admin"),
            ] {
                for (method, path, body) in &of_server {
                    let answer = server.send(method, path, cookie, body.clone()).await;
                    answer.assert_error(status, code);
                }
            }
            for (cookie, status, code) in [
                ("", 401, "unauthenticated"),
                (stranger.as_str(), 404, "not_found"),
                (&admin, 404, "not_found"),
            ] {
                let answer = server.leave(home.site, cookie).await;
                answer.assert_error(status, code);
            }

            // Numbers of one home are worth nothing in another one, not even to its owner, and those of
            // homes nothing among those for the server.
            let foreign = [
                site_path(other.site, &format!("members/{}", viewer.0)),
                site_path(other.site, &format!("invitations/{id}")),
                site_path(other.site, &format!("invitations/{admin_id}")),
            ];
            for path in &foreign {
                let answer = server.send("DELETE", path, &stranger, None).await;
                answer.assert_error(404, "not_found");
            }
            for (path, cookie) in [
                (format!("{TO_SERVER}/{id}"), &admin),
                (
                    site_path(home.site, &format!("invitations/{admin_id}")),
                    &owner,
                ),
                (site_path(home.site, &format!("invitations/0{id}")), &owner),
                (
                    site_path(home.site, &format!("members/+{}", viewer.0)),
                    &owner,
                ),
                (site_path(home.site, "members/x"), &owner),
                (format!("{TO_SERVER}/0{admin_id}"), &admin),
            ] {
                let answer = server.send("DELETE", &path, cookie, None).await;
                answer.assert_error(404, "not_found");
            }
            for user in ["0", "x", "99999999", "99999999999999999999"] {
                let path = format!("{USERS}/{user}/password-reset");
                let answer = server.send("POST", &path, &admin, None).await;
                answer.assert_error(404, "not_found");
            }

            // Another web site cannot do any of it in their name.
            let link = json!({"token": token});
            let join = json!({"token": token, "username": "carol", "new_password": null});
            let sign_up = json!({"token": token, "username": "dave", "new_password": NEW});
            let changes = of_site(home.site)
                .into_iter()
                .map(|(method, path, body)| (method, path, body, &owner))
                .chain(
                    of_server
                        .into_iter()
                        .map(|(method, path, body)| (method, path, body, &admin)),
                )
                .chain([
                    ("DELETE", site_path(home.site, "membership"), None, &bob),
                    ("POST", LOOKUP.to_owned(), Some(link), &stranger),
                    ("POST", ACCEPT.to_owned(), Some(join), &stranger),
                    ("POST", ACCEPT.to_owned(), Some(sign_up), &stranger),
                ])
                .filter(|(method, ..)| *method != "GET");
            for (method, path, body, cookie) in changes {
                let mut foreign = request(method, &path, cookie, body.clone());
                let origin = "cross-site".parse().unwrap();
                foreign.headers_mut().insert("sec-fetch-site", origin);
                let answer = server.request(foreign).await;
                answer.assert_error(403, "forbidden_origin");
                if body.is_some() {
                    // What a form of another site can send without asking.
                    let mut form = request(method, &path, cookie, body);
                    let text = "text/plain".parse().unwrap();
                    form.headers_mut().insert("content-type", text);
                    let answer = server.request(form).await;
                    answer.assert_error(415, "unsupported_media_type");
                }
            }

            // None of it has changed anything.
            let viewers = server.viewers(home.site, &owner).await;
            assert_eq!(viewers, [(viewer.0, "bob".to_owned())]);
            assert_eq!(server.number(COUNT_INVITATIONS).await, 2);
            assert_eq!(server.number(COUNT_USERS).await, 4);
            assert_eq!(
                server.number("SELECT count(*) FROM password_resets").await,
                0
            );
        },
    )
    .await;
}

#[tokio::test]
async fn administrators_see_users_and_nothing_of_their_homes() {
    with_server(
        |_| {},
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            let admin = server.admin("admin").await;
            let cookie = server.cookie("admin").await;
            let answer = server.get(USERS, &cookie).await;
            assert_eq!(answer.status, 200);
            answer.assert_common_headers();
            let users = answer.body["users"].as_array().unwrap();
            assert_eq!(users.len(), 2);
            for (user, name, is_admin) in [(&users[0], "alice", false), (&users[1], "admin", true)]
            {
                // Exactly these, so that nothing is added without a thought.
                let mut fields: Vec<_> = user.as_object().unwrap().keys().collect();
                fields.sort();
                assert_eq!(
                    fields,
                    ["created_at", "id", "invited_by", "is_admin", "username"]
                );
                assert_eq!(user["invited_by"], Value::Null, "created by a command");
                assert_eq!(
                    (&user["username"], &user["is_admin"]),
                    (&json!(name), &json!(is_admin))
                );
                let created: Timestamp = user["created_at"].as_str().unwrap().parse().unwrap();
                assert!(
                    Timestamp::now().duration_since(created).abs() < SignedDuration::from_mins(5)
                );
            }
            assert_eq!(users[1]["id"], admin.0);
            let answer = server.get(&site_path(home.site, "current"), &cookie).await;
            answer.assert_error(404, "not_found");

            // Who has brought in whom, also from the home of somebody else.
            let (_, token) = server.invite_at(TO_SERVER, &cookie).await;
            server.sign_up(&token, "", "bob", NEW).await;
            let token = server.invite(home.site, &alice).await;
            server.sign_up(&token, "", "carol", NEW).await;
            let users = server.get(USERS, &cookie).await.body;
            let inviter = |index: usize| users["users"][index]["invited_by"].clone();
            assert_eq!([inviter(2), inviter(3)], [json!("admin"), json!("alice")]);
        },
    )
    .await;
}

/// The link is the only way for an administrator into an account, and the user is locked out by it.
#[tokio::test]
async fn a_link_for_a_new_password_replaces_everything_from_before() {
    with_server(
        |_| {},
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            let user = UserId(server.number("SELECT id FROM users").await);
            server.admin("admin").await;
            let admin = server.cookie("admin").await;
            let from_command = server.issue_reset(user, Timestamp::now()).await;
            let from_command = from_command.unwrap().0;

            let path = format!("{USERS}/{}/password-reset", user.0);
            let issued = server.send("POST", &path, &admin, None).await;
            assert_eq!(issued.status, 201);
            issued.assert_common_headers();
            let until: Timestamp = issued.body["expires_at"].as_str().unwrap().parse().unwrap();
            let day = until.duration_since(Timestamp::now()) - SignedDuration::from_hours(24);
            assert!(day.abs() < SignedDuration::from_mins(1));
            // Until it is used, nothing changes.
            assert_eq!(server.get(ACCOUNT, &alice).await.status, 200);

            let complete = |token: &str| {
                let body = json!({"token": token, "new_password": NEW});
                server.send("POST", "/api/v1/password-resets/complete", "", Some(body))
            };
            let replaced = complete(from_command.expose()).await;
            replaced.assert_error(404, "invalid_link");
            let mut events = server.watch(home.site, &alice).await;
            events.expect("state").await;
            let token = issued.body["token"].as_str().unwrap();
            assert_eq!(complete(token).await.status, 200);
            events.end().await;
            let answer = server.get(ACCOUNT, &alice).await;
            answer.assert_error(401, "unauthenticated");
            let answer = server.login("alice", PASSWORD).await;
            answer.assert_error(401, "invalid_credentials");
        },
    )
    .await;
}

/// Otherwise, somebody who has been in the account of an administrator could get into another one later, whatever
/// is done about it.
#[tokio::test]
async fn a_new_password_withdraws_the_links_that_an_administrator_has_issued() {
    with_server(
        |_| {},
        async |server| {
            let admin = server.admin("admin").await;
            server.admin("other").await;
            let mut users = Vec::new();
            for name in ["alice", "bob", "carol"] {
                users.push(server.user(name).await);
            }
            let other = server.cookie("other").await;
            let reset = async |user: UserId, cookie: &str| {
                let path = format!("{USERS}/{}/password-reset", user.0);
                let issued = server.send("POST", &path, cookie, None).await;
                assert_eq!(issued.status, 201);
                issued.body["token"].as_str().unwrap().to_owned()
            };
            let status = async |token: &str| {
                let body = Some(json!({"token": token}));
                let path = "/api/v1/password-resets/lookup";
                server.send("POST", path, "", body).await.status
            };
            let change = async |cookie: &str, present, new| {
                let answer = server.request(change_request(cookie, present, new)).await;
                (answer.cookie().0, answer.body["withdrawn_resets"].clone())
            };
            let with_link = async |_: &str, _, new| {
                let (token, _) = server.issue_reset(admin, Timestamp::now()).await.unwrap();
                let body = Some(json!({"token": token.expose(), "new_password": new}));
                let path = "/api/v1/password-resets/complete";
                let answer = server.send("POST", path, "", body).await;
                answer.body["withdrawn_resets"].clone()
            };
            let issue = async |cookie: &str| {
                // The second one replaces that of the other administrator, and the third one is replaced.
                reset(users[1], &other).await;
                let own = [reset(users[0], cookie).await, reset(users[1], cookie).await];
                reset(users[2], cookie).await;
                (own, reset(users[2], &other).await)
            };

            let cookie = server.cookie("admin").await;
            let (own, others) = issue(&cookie).await;
            let (cookie, count) = change(&cookie, PASSWORD, NEW).await;
            assert_eq!(count, 2);
            for token in &own {
                assert_eq!(status(token).await, 404);
            }
            assert_eq!(status(&others).await, 200, "of somebody else");

            let (own, others) = issue(&cookie).await;
            assert_eq!(with_link(&cookie, NEW, PASSWORD).await, 2);
            for token in &own {
                assert_eq!(status(token).await, 404);
            }
            assert_eq!(status(&others).await, 200, "of somebody else");

            // Those from the command belong to nobody.
            let (command, _) = server
                .issue_reset(users[0], Timestamp::now())
                .await
                .unwrap();
            let cookie = server.cookie("admin").await;
            let long_ago = Timestamp::now() - SignedDuration::from_hours(25);
            let mut connection = server.pool.acquire().await.unwrap();
            let expired = resets::issue(&mut connection, users[1], Some(admin), long_ago).await;
            expired.unwrap();
            let (_, count) = change(&cookie, PASSWORD, NEW).await;
            assert_eq!(count, 0, "without the expired one");
            assert_eq!(status(command.expose()).await, 200);
        },
    )
    .await;
}

#[tokio::test]
async fn a_link_for_a_new_password_ends_with_the_rights_of_its_administrator() {
    with_server(
        |_| {},
        async |server| {
            let admin = server.admin("admin").await;
            let cookie = server.cookie("admin").await;
            let alice = server.user("alice").await;
            let path = format!("{USERS}/{}/password-reset", alice.0);
            let issued = server.send("POST", &path, &cookie, None).await;
            let send = |action, new: Option<&str>| {
                let mut body = json!({"token": issued.body["token"]});
                if let Some(new) = new {
                    body["new_password"] = json!(new);
                }
                let path = format!("/api/v1/password-resets/{action}");
                async move { server.send("POST", &path, "", Some(body)).await }
            };
            let set_admin = async |is_admin: bool| {
                sqlx::query("UPDATE users SET is_admin = $2 WHERE id = $1")
                    .bind(admin.0)
                    .bind(is_admin)
                    .execute(&server.pool)
                    .await
                    .unwrap();
            };
            set_admin(false).await;
            for answer in [
                send("lookup", None).await,
                send("complete", Some(NEW)).await,
            ] {
                answer.assert_error(404, "invalid_link");
            }
            set_admin(true).await;
            assert_eq!(send("lookup", None).await.status, 200);
            // It must not become one of those from the command.
            sqlx::query("DELETE FROM users WHERE id = $1")
                .bind(admin.0)
                .execute(&server.pool)
                .await
                .unwrap();
            send("lookup", None).await.assert_error(404, "invalid_link");
            assert_eq!(server.login("alice", PASSWORD).await.status, 200);
        },
    )
    .await;
}

/// See `no_invitation_is_issued_with_a_session_that_has_just_ended`.
#[tokio::test]
async fn no_link_for_a_password_is_issued_with_a_session_that_has_just_ended() {
    with_server(
        |_| {},
        async |server| {
            let admin = server.admin("admin").await;
            let cookie = server.cookie("admin").await;
            let alice = server.user("alice").await;
            let mut outside = server.outside().await;
            sqlx::raw_sql("BEGIN").execute(&mut outside).await.unwrap();
            // Only the row of the administrator.
            sqlx::query("SELECT FROM users WHERE id = $1 FOR NO KEY UPDATE")
                .bind(admin.0)
                .execute(&mut outside)
                .await
                .unwrap();
            let change = async {
                server.wait_for_locks(1).await;
                end(outside, "DELETE FROM sessions; COMMIT").await;
            };
            let path = format!("{USERS}/{}/password-reset", alice.0);
            let issue = server.send("POST", &path, &cookie, None);
            let (answer, ()) = tokio::join!(issue, change);
            answer.assert_error(401, "unauthenticated");
            assert_eq!(
                server.number("SELECT count(*) FROM password_resets").await,
                0
            );
        },
    )
    .await;
}

/// Each of them has issued a link for the other one, so both changes delete the same two links.
#[tokio::test]
async fn new_passwords_of_two_administrators_do_not_block_each_other() {
    with_server(
        |_| {},
        async |server| {
            let (first, second) = (server.admin("a").await, server.admin("b").await);
            let mut cookies = [server.cookie("a").await, server.cookie("b").await];
            let mut passwords = [PASSWORD, NEW];
            for _ in 0..5 {
                for (cookie, user) in cookies.iter().zip([second, first]) {
                    let path = format!("{USERS}/{}/password-reset", user.0);
                    let issued = server.send("POST", &path, cookie, None).await;
                    assert_eq!(issued.status, 201);
                }
                let mut outside = server.outside().await;
                sqlx::raw_sql("BEGIN; SELECT FROM password_resets FOR UPDATE")
                    .execute(&mut outside)
                    .await
                    .unwrap();
                let go = async {
                    server.wait_for_locks(2).await;
                    end(outside, "ROLLBACK").await;
                };
                let change =
                    |cookie| server.request(change_request(cookie, passwords[0], passwords[1]));
                let (one, two, ()) = tokio::join!(change(&cookies[0]), change(&cookies[1]), go);
                assert_eq!((one.status, two.status), (200, 200));
                cookies = [one.cookie().0, two.cookie().0];
                passwords.reverse();
            }
        },
    )
    .await;
}

#[tokio::test]
async fn expired_invitations_are_deleted_by_the_clock_of_the_server() {
    let now = at("2031-05-06T07:08:09Z");
    with_server(
        |config| {
            config.clock = Clock::starting_at(now);
            config.maintenance_interval = Duration::from_millis(100);
        },
        async |server| {
            let admin = server.admin("admin").await;
            for hours in [7 * 24 - 1, 7 * 24] {
                let time = now - SignedDuration::from_hours(hours);
                server.issue_as(Scope::Server, admin, time).await;
            }
            let deleted = async {
                while server.number(COUNT_INVITATIONS).await == 2 {
                    sleep(Duration::from_millis(20)).await;
                }
            };
            timeout(PATIENCE, deleted).await.expect("one is deleted");
            sleep(Duration::from_millis(300)).await;
            assert_eq!(server.number(COUNT_INVITATIONS).await, 1);
        },
    )
    .await;
}

#[tokio::test]
async fn the_clean_up_does_not_wait_for_an_invitation_that_is_being_deleted() {
    with_server(
        |config| config.maintenance_interval = Duration::from_millis(100),
        async |server| {
            let admin = server.admin("admin").await;
            let mut outside = server.outside().await;
            sqlx::raw_sql("BEGIN").execute(&mut outside).await.unwrap();
            // Nobody else sees them before they are locked.
            sqlx::query(
                "INSERT INTO invitations (issued_by, token_hash, created_at, expires_at)
                 SELECT $1, sha256(convert_to(n::text, 'UTF8')), now(), now() - interval '1 day'
                 FROM generate_series(1, 2) n",
            )
            .bind(admin.0)
            .execute(&mut outside)
            .await
            .unwrap();
            let query =
                "COMMIT; BEGIN; SELECT FROM invitations WHERE token_hash = sha256('1') FOR UPDATE";
            sqlx::raw_sql(query).execute(&mut outside).await.unwrap();
            let down_to = async |count| {
                let going = async {
                    while server.number(COUNT_INVITATIONS).await > count {
                        sleep(Duration::from_millis(20)).await;
                    }
                };
                timeout(PATIENCE, going).await.expect("they are deleted");
            };
            down_to(1).await;
            end(outside, "ROLLBACK").await;
            down_to(0).await;
        },
    )
    .await;
}

#[tokio::test]
async fn an_invitation_survives_a_database_that_is_stuck() {
    with_server(
        |config| config.limits.step_timeout = Duration::from_secs(1),
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            server.user("bob").await;
            let bob = server.cookie("bob").await;
            let token = server.invite(home.site, &alice).await;
            let mut outside = server.outside().await;
            sqlx::raw_sql("BEGIN; LOCK TABLE invitations")
                .execute(&mut outside)
                .await
                .unwrap();
            let answers = tokio::join!(
                server.lookup_invitation(&token, ""),
                server.sign_up(&token, "", "carol", NEW),
                server.join(&token, &bob, "bob"),
            );
            for answer in [answers.0, answers.1, answers.2] {
                answer.assert_error(503, "unavailable");
            }
            end(outside, "ROLLBACK").await;
            assert_eq!(server.lookup_invitation(&token, "").await.status, 200);
            assert_eq!(server.number(COUNT_USERS).await, 2);
        },
    )
    .await;
}

#[tokio::test]
async fn no_link_no_name_and_no_note_gets_into_the_log() {
    let log = Log::capture();
    with_server(
        |_| {},
        async |server| {
            let (home, alice) = server.home("alice", "Asia/Tokyo").await;
            server.admin("root-user").await;
            let admin = server.cookie("root-user").await;
            let path = site_path(home.site, "invitations");
            let note = Some(json!({"note": "secret-note"}));
            let issued = server.send("POST", &path, &alice, note).await;
            let token = issued.body["token"].as_str().unwrap();
            server.lookup_invitation(token, "").await;
            for body in [
                json!({"token": [token], "username": "bob", "new_password": NEW}),
                json!({"token": token, "username": "bob", "new_password": 4815162342_u64}),
            ] {
                let answer = server.send("POST", ACCEPT, "", Some(body)).await;
                answer.assert_error(400, "invalid_request");
            }
            server.sign_up(token, "", "ALICE", NEW).await;
            let bob = server
                .sign_up(token, "", "bob-viewer", NEW)
                .await
                .cookie()
                .0;
            server.leave(home.site, &bob).await;
            let again = server.invite(home.site, &alice).await;
            let answer = server.join(&again, &bob, "bob-viewer").await;
            assert_eq!(answer.status, 200);
            let (id, to_server) = server.invite_at(TO_SERVER, &admin).await;
            let open = format!("{TO_SERVER}/{id}");
            server.send("DELETE", &open, &admin, None).await;
            let reset = format!("{USERS}/1/password-reset");
            let reset = server.send("POST", &reset, &admin, None).await;
            let reset = reset.body["token"].as_str().unwrap();

            let text = log.text();
            for expected in [
                "invitation issued",
                "account created with an invitation",
                "invitation accepted",
                "sharing ended",
                "invitation withdrawn",
                "link for a new password issued",
            ] {
                assert!(text.contains(expected), "{expected}");
            }
            let cookie = bob.split_once('=').unwrap().1;
            for secret in [
                token,
                &again,
                &to_server,
                reset,
                cookie,
                NEW,
                "4815162342",
                "alice",
                "ALICE",
                "bob-viewer",
                "root-user",
                "secret-note",
            ] {
                assert!(!text.contains(secret), "{secret}");
            }
        },
    )
    .await;
}
