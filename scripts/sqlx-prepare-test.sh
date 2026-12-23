#!/bin/sh
# Checks which database scripts/sqlx-prepare.sh would use, without PostgreSQL or sqlx-cli: a copy of
# the script runs in a temporary directory with a `cargo` that only writes down what it is given.
set -eu

script=${1:-$(dirname "$0")/sqlx-prepare.sh}
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
mkdir -p "$dir/scripts" "$dir/bin" "$dir/crates/server"
cp "$script" "$dir/scripts/sqlx-prepare.sh"
cat >"$dir/bin/cargo" <<'END'
#!/bin/sh
case "$*" in
*--version*) echo "sqlx-cli-sqlx $FAKE_VERSION" ;;
*)
    echo "$DATABASE_URL" >>"$FAKE_LOG"
    echo "$SQLX_DATABASE_URL" >>"$FAKE_LOG"
    mkdir -p .sqlx
    ;;
esac
END
chmod +x "$dir/bin/cargo"
export PATH="$dir/bin:$PATH" FAKE_VERSION=0.9.1 FAKE_LOG="$dir/log"
failed=0

# Runs the script and prints every address that was used.
used() {
    : >"$FAKE_LOG"
    DATABASE_URL=$1 "$dir/scripts/sqlx-prepare.sh" >/dev/null 2>&1 || echo "refused"
    sort -u "$FAKE_LOG"
}

check() {
    actual=$(used "$1")
    if [ "$actual" != "$2" ]; then
        printf 'FAILED %s\n  expected %s\n  actual   %s\n' "$1" "$2" "$actual"
        failed=1
    fi
}

own=nichikon_sqlx_prepare
check "postgres://u:p@h:5432/nichikon" "postgres://u:p@h:5432/$own?dbname=$own"
check "postgresql://u@h/nichikon" "postgresql://u@h/$own?dbname=$own"
check "postgres://u@h/nichikon?sslmode=require" "postgres://u@h/$own?sslmode=require&dbname=$own"
check "postgres://u@h/nichikon?application_name=a/b" \
    "postgres://u@h/$own?application_name=a/b&dbname=$own"
check "postgres:///nichikon?host=/var/run/pg" "postgres:///$own?host=/var/run/pg&dbname=$own"
check "postgres://u@h" "postgres://u@h/$own?dbname=$own"
check "postgres://u@h/" "postgres://u@h/$own?dbname=$own"
check "postgres://u@h?options=a/b?c" "postgres://u@h/$own?options=a/b?c&dbname=$own"
check "postgres://u@h/x?dbname=nichikon" "postgres://u@h/$own?dbname=nichikon&dbname=$own"
check "postgres://u@h/nichikon#a/b?c" "postgres://u@h/$own?dbname=$own"
check "nichikon" "refused"

for FAKE_VERSION in 0.8.6 0.10.0; do
    check "postgres://u@h/nichikon" "refused"
done

[ "$failed" = 0 ] && echo "ok"
exit "$failed"
