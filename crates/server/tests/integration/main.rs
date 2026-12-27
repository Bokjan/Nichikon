//! Tests against a real PostgreSQL.
//!
//! Set NICHIKON_TEST_DATABASE_URL to a server on which databases can be created, for example
//! `postgres://nichikon@127.0.0.1:54329/postgres` for the one of `scripts/dev-db.sh`. Without it,
//! the tests are skipped.
//!
//! The tests take turns with four databases, `nichikon_test_1` to `nichikon_test_4`, which are
//! emptied before each test and stay for the next run. What needs no database belongs into the unit
//! tests.

mod access;
mod api;
mod browser;
mod client;
mod common;
mod data;
mod device;
mod event_list;
mod events;
mod homes;
mod live;
mod made_up;
mod minutes;
mod notifications;
mod pages;
mod password;
mod periods;
mod permissions;
mod protocol;
mod push;
mod push_service;
mod random;
mod retention;
mod rollup;
mod sharing;
mod storage;
mod stream;
mod summary;
mod telling;
mod upgrade;
mod weather;
