#!/bin/sh
# Writes the database into backups/ and deletes backups that are older than 14 days. Runs on the server,
# also with cron (as the user who may use Docker):
#
#   15 3 * * *  $HOME/nichikon/backup.sh >>$HOME/nichikon/backups/backup.log 2>&1
#
#   ./backup.sh
#   ./backup.sh --check <file>      # reads a backup completely and prints how many users are in it
#
# Older backups are only deleted if the new one is complete and does not look as if data was missing.
# Otherwise the exit code is not 0.
set -eu
umask 077
days=14
service=nichikon-postgres

fail() {
    echo "$(date -u +%FT%TZ) backup failed: $*" >&2
    exit 1
}

# Turns all of it into SQL and counts the rows of the users. Listing the contents would only read the
# beginning, and not notice that the rest is missing.
check() {
    docker compose exec -T "$service" pg_restore --file=- <"$1" | awk '
        /^COPY public\.users / { inside = 1; next }
        inside && $0 == "\\." { inside = 0 }
        inside { users++ }
        !inside && /^-- PostgreSQL database dump complete/ { complete = 1 }
        END { if (!complete) exit 1; print users + 0 }'
}

if [ "${1:-}" = --check ] && [ $# -eq 2 ]; then
    # Relative to where the caller is.
    file=$(cd "$(dirname "$2")" && pwd)/$(basename "$2")
    cd "$(dirname "$0")"
    check "$file"
    exit
fi
if [ $# -gt 0 ]; then
    echo "Usage: $0 [--check <file>]" >&2
    exit 2
fi
cd "$(dirname "$0")"

mkdir -p backups
chmod 700 backups
name=nichikon-$(date -u +%Y%m%dT%H%M%SZ)
new=backups/.$name.$$
trap 'rm -f "$new"' EXIT
trap 'exit 1' HUP INT TERM

if [ -z "$(docker compose ps --quiet --status running "$service")" ]; then
    docker compose up --detach --wait "$service" || fail "the database does not run"
fi
docker compose exec -T "$service" pg_dump --username=nichikon --format=custom nichikon >"$new" ||
    fail "pg_dump failed"
users=$(check "$new") || fail "the new file cannot be read completely"

size=$(($(wc -c <"$new")))
# The names contain the time.
last=$(find backups -name 'nichikon-*.dump' -type f | sort | tail -n 1)
if [ -n "$last" ]; then
    last_size=$(($(wc -c <"$last")))
    # Before the first user has been created, there are none in the last one either.
    if [ $((size * 4)) -lt "$last_size" ] || { [ "$users" -eq 0 ] && [ "$(check "$last")" != 0 ]; }; then
        mv "$new" "backups/$name.suspicious"
        # Only the newest of these, or they would fill the disk.
        find backups -name 'nichikon-*.suspicious' -type f ! -name "$name.suspicious" -exec rm -f {} +
        fail "there are $users users and $size bytes, but $last has $last_size bytes." \
            "Kept as backups/$name.suspicious, no backup deleted. If this is right, move the older ones away"
    fi
fi
mv "$new" "backups/$name.dump"
find backups -name 'nichikon-*.dump' -type f -mtime +$((days - 1)) -exec rm -f {} +
echo "$(date -u +%FT%TZ) backup made: backups/$name.dump, $size bytes, $users users"
