#!/bin/sh
# Updates .sqlx after a change of a query or a migration. Needs a PostgreSQL and sqlx-cli 0.9:
#
#   cargo install sqlx-cli --version '^0.9' --locked \
#       --no-default-features --features postgres,rustls,sqlx-toml
#
#   DATABASE_URL=postgres://... scripts/sqlx-prepare.sh
#
# Works in a database of its own on that server, so that the development data is not touched.
# After a change of this script, run scripts/sqlx-prepare-test.sh.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
own=nichikon_sqlx_prepare
: "${DATABASE_URL:?Start scripts/dev-db.sh and set DATABASE_URL to the address it prints.}"

version=$(cargo sqlx --version) || version=none
case ${version##* } in
0.9.*) ;;
*)
    echo "This needs sqlx-cli 0.9, not $version. The first lines of $0 say how to install it." >&2
    exit 1
    ;;
esac

case $DATABASE_URL in
postgres://* | postgresql://*) ;;
*)
    echo "DATABASE_URL has to start with postgres:// or postgresql://." >&2
    exit 1
    ;;
esac
# The query is kept, because it can say how to connect. It can also contain slashes, and a `dbname`
# that counts instead of the path. The last one wins, so the own name comes at the very end.
rest=${DATABASE_URL#*://}
rest=${rest%%#*}
server=${rest%%[/?]*}
query=
case $rest in
*\?*) query="${rest#*\?}&" ;;
esac
url="${DATABASE_URL%%://*}://$server/$own?${query}dbname=$own"
# sqlx.toml selects SQLX_DATABASE_URL. The other variable is replaced as well: whatever ignores that
# file would otherwise reset the development database.
export DATABASE_URL="$url" SQLX_DATABASE_URL="$url" SQLX_OFFLINE=false

cd "$root/crates/server"
cargo sqlx database reset -y --source ../../migrations
cargo sqlx prepare -- --all-targets
# sqlx-cli writes next to the crate, but the macros also look here, where it is easier to find.
rm -rf "$root/.sqlx"
mv .sqlx "$root/.sqlx"
cargo sqlx database drop -y
