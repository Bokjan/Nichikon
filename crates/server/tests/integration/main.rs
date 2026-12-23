//! Tests against a real PostgreSQL.
//!
//! Set NICHIKON_TEST_DATABASE_URL to a server on which databases can be created, for example
//! `postgres://nichikon@127.0.0.1:54329/postgres` for the one of `scripts/dev-db.sh`. Without it,
//! the tests are skipped. Each test has a database of its own, which is removed afterwards.

mod access;
mod common;
mod device;
mod live;
mod protocol;
mod random;
mod retention;
mod rollup;
mod storage;
