#!/bin/sh
# Brings the database back from a backup. Runs on the server.
#
#   ./restore.sh --rehearse <file>   # into a second database, which is looked at and deleted again
#   ./restore.sh <file>              # refused if there are users already
#   ./restore.sh --replace <file>    # also then
#
# The server is stopped meanwhile, except for a rehearsal. The backup goes into a new database first, which
# takes the place of the present one only when it is complete. The present one is kept under another name.
set -eu
umask 077
service=nichikon-postgres

usage() {
    echo "Usage: $0 [--rehearse | --replace] <file>" >&2
    exit 2
}

mode=
case ${1:-} in
--rehearse | --replace)
    mode=${1#--}
    shift
    ;;
esac
[ $# -eq 1 ] || usage
case $1 in -*) usage ;; esac
if [ ! -f "$1" ]; then
    echo "There is no file $1." >&2
    exit 1
fi
file=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
cd "$(dirname "$0")"

# sql <database> <commands>
sql() {
    docker compose exec -T "$service" psql --no-psqlrc --quiet --tuples-only --no-align \
        --set=ON_ERROR_STOP=1 --username=nichikon \
        --dbname="dbname=$1 options=-cclient_min_messages=warning" --command="$2" </dev/null
}

if [ -z "$(docker compose ps --quiet --status running "$service")" ]; then
    docker compose up --detach --wait "$service"
fi
if ! users=$(./backup.sh --check "$file") || [ "$users" -eq 0 ]; then
    echo "$file is no complete backup with users in it." >&2
    exit 1
fi

new=nichikon_restore
[ "$mode" != rehearse ] || new=nichikon_rehearsal
stopped=
finish() {
    code=$?
    trap - EXIT
    sql postgres "DROP DATABASE IF EXISTS $new" || true
    if [ -n "$stopped" ]; then
        docker compose start nichikon-server || code=1
    fi
    if [ "$code" -ne 0 ]; then
        echo "Nothing has been replaced." >&2
    fi
    exit "$code"
}

if [ "$mode" != rehearse ]; then
    present=0
    exists=$(sql postgres "SELECT count(*) FROM pg_database WHERE datname = 'nichikon'")
    if [ "$exists" = 1 ] && [ "$(sql nichikon "SELECT to_regclass('public.users') IS NOT NULL")" = t ]; then
        present=$(sql nichikon 'SELECT count(*) FROM users')
    fi
    if [ "$present" -gt 0 ] && [ "$mode" != replace ]; then
        echo "The database is in use and has $present users. With --replace, it is replaced:" \
            "everything after the backup is missing then." >&2
        exit 1
    fi
fi

trap finish EXIT
trap 'exit 1' HUP INT TERM
if [ "$mode" != rehearse ]; then
    # Collectors keep what they cannot deliver, and send it to the restored database.
    stopped=1
    docker compose stop nichikon-server
fi

sql postgres "DROP DATABASE IF EXISTS $new"
sql postgres "CREATE DATABASE $new TEMPLATE template0"
docker compose exec -T "$service" pg_restore --username=nichikon --dbname="$new" --no-owner \
    --exit-on-error <"$file"
sql "$new" ANALYZE
echo "Restored:"
sql "$new" "SELECT 'users: ' || count(*) FROM users;
    SELECT 'homes: ' || count(*) FROM sites;
    SELECT 'readings: ' || count(*) || ', the last one at ' || coalesce(max(ts)::text, '-') FROM samples_1m"
if [ "$mode" = rehearse ]; then
    echo "The rehearsal worked. The real database has not been touched."
    exit 0
fi

old=
exchange="ALTER DATABASE $new RENAME TO nichikon"
if [ "$exists" = 1 ]; then
    old=nichikon_before_$(date -u +%Y%m%d%H%M%S)
    # Both or none.
    exchange="ALTER DATABASE nichikon RENAME TO $old; $exchange"
fi
# From here until it is known what has happened, nothing may interrupt this.
trap '' HUP INT TERM
if ! sql postgres "$exchange"; then
    # Only the answer may have been lost. If the new name is gone, it has worked.
    left=$(sql postgres "SELECT count(*) FROM pg_database WHERE datname = '$new'")
    [ "$left" = 0 ] || exit 1
fi
trap - EXIT HUP INT TERM
if [ -n "$old" ]; then
    echo "The former database is kept. To delete it:"
    echo "  docker compose exec $service dropdb --username=nichikon $old"
fi
docker compose up --detach --wait --wait-timeout 180
echo "The backup is in use."
