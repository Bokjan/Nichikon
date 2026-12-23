#!/bin/sh
# Updates .sqlx after a change of a query or a migration. Needs a PostgreSQL and sqlx-cli:
#
#   cargo install sqlx-cli --no-default-features --features postgres,rustls,sqlx-toml
#
#   DATABASE_URL=postgres://... scripts/sqlx-prepare.sh
#
# Works in a database of its own on that server, so that the development data is not touched.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
: "${DATABASE_URL:?Start scripts/dev-db.sh and set DATABASE_URL to the address it prints.}"
export SQLX_DATABASE_URL="${DATABASE_URL%/*}/nichikon_sqlx_prepare"
export SQLX_OFFLINE=false

cd "$root/crates/server"
cargo sqlx database reset -y --source ../../migrations
cargo sqlx prepare -- --all-targets
# sqlx-cli writes next to the crate, but the macros also look here, where it is easier to find.
rm -rf "$root/.sqlx"
mv .sqlx "$root/.sqlx"
cargo sqlx database drop -y
