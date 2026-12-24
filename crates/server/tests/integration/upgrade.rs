//! Migrations that were added after the first deployment, with the data that was there before.

use nichikon_server::{UserId, accounts, db};
use sqlx::{Connection as _, PgConnection};

use crate::{
    browser::{ACCOUNT, PASSWORD, SITES},
    common::{run_server, with_database_url},
};

/// Brings the database to an earlier version.
async fn migrate_to(version: i64, connection: &mut PgConnection) {
    let migrator = sqlx::migrate!("../../migrations");
    migrator.run_to(version, connection).await.unwrap();
}

#[tokio::test]
async fn users_from_before_exact_names_stay() {
    with_database_url(async |url| {
        // The hash of the password is made in the same way as before.
        let hash = {
            let pool = db::connect(&url).await.unwrap();
            accounts::create_user(&pool, "somebody", PASSWORD, false)
                .await
                .unwrap();
            let hash: String = sqlx::query_scalar("SELECT password_hash FROM users")
                .fetch_one(&pool)
                .await
                .unwrap();
            sqlx::raw_sql("DROP SCHEMA public CASCADE; CREATE SCHEMA public")
                .execute(&pool)
                .await
                .unwrap();
            pool.close().await;
            hash
        };
        let mut before = PgConnection::connect(&url).await.unwrap();
        migrate_to(3, &mut before).await;
        for name in ["alice", "bob"] {
            sqlx::query("INSERT INTO users (username, password_hash, is_admin) VALUES ($1, $2, $1 = 'alice')")
                .bind(name)
                .bind(&hash)
                .execute(&mut before)
                .await
                .unwrap();
        }
        let refused = sqlx::raw_sql("UPDATE users SET username = 'Bob' WHERE username = 'bob'");
        assert!(refused.execute(&mut before).await.is_err(), "as it was then");
        let add = "INSERT INTO sites (name) VALUES ('Home');
                   INSERT INTO site_members (site_id, user_id, role)
                   SELECT s.id, u.id, 'owner' FROM sites s, users u WHERE username = 'alice'";
        sqlx::raw_sql(add).execute(&mut before).await.unwrap();
        before.close().await.unwrap();

        run_server(
            url,
            |_| {},
            async |server| {
                let session = "ab".repeat(32);
                let alice = server.session(UserId(1), session).await;
                assert_eq!(server.get(ACCOUNT, &alice).await.body["username"], "alice");
                let sites = server.get(SITES, &alice).await.body;
                assert_eq!(sites["sites"][0]["name"], "Home");
                for (name, status) in [("alice", 200), ("bob", 200), ("Alice", 401)] {
                    assert_eq!(server.login(name, PASSWORD).await.status, status, "{name}");
                }
                let create = async |name: &str| {
                    let user = accounts::create_user(&server.pool, name, PASSWORD, false).await;
                    user.map_err(|error| format!("{error:?}"))
                };
                assert_eq!(create("Alice").await.unwrap_err(), "NameTaken");
                assert!(create("Carol").await.is_ok());

                // Whoever wants the old spelling back, see docs/security.md.
                sqlx::raw_sql("UPDATE users SET username = 'Bob' WHERE username = 'bob'")
                    .execute(&server.pool)
                    .await
                    .unwrap();
                assert_eq!(server.login("Bob", PASSWORD).await.status, 200);
                let twin = sqlx::raw_sql("UPDATE users SET username = 'ALICE' WHERE username = 'Bob'");
                assert!(twin.execute(&server.pool).await.is_err());
            },
        )
        .await;
    })
    .await;
}
