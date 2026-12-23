#!/bin/sh
# Runs a PostgreSQL for development only, with its data in .dev/ inside the repository.
#
#   scripts/dev-db.sh start|stop|status
#
# NICHIKON_PG_BIN   directory with the PostgreSQL programs
# NICHIKON_DEV_PORT port on 127.0.0.1
#
# It has nothing to do with a PostgreSQL started by Homebrew: different data, different port.
set -eu

# Without a valid locale, PostgreSQL refuses to start on macOS.
export LC_ALL=C

root=$(cd "$(dirname "$0")/.." && pwd)
bin=${NICHIKON_PG_BIN:-/opt/homebrew/opt/postgresql@18/bin}
port=${NICHIKON_DEV_PORT:-54329}
data=$root/.dev/postgres
log=$root/.dev/postgres.log
user=nichikon
database=nichikon

if [ ! -x "$bin/pg_ctl" ]; then
    echo "No PostgreSQL in $bin. Set NICHIKON_PG_BIN." >&2
    exit 1
fi

running() {
    [ -f "$data/PG_VERSION" ] && "$bin/pg_ctl" -D "$data" status >/dev/null 2>&1
}

# The port of a running server, which may have been started with another setting.
show_url() {
    port=$(sed -n 4p "$data/postmaster.pid")
    echo "DATABASE_URL=postgres://$user@127.0.0.1:$port/$database"
}

case ${1:-} in
start)
    if running; then
        echo "Already running."
        show_url
        exit
    fi
    if [ ! -f "$data/PG_VERSION" ]; then
        mkdir -p "$root/.dev"
        chmod 700 "$root/.dev"
        # No password: only this machine can connect, and there is only test data.
        "$bin/initdb" -D "$data" -U "$user" -A trust -E UTF8 --locale=C >/dev/null
    fi
    # No Unix socket, because its path would be too long in a deep directory.
    "$bin/pg_ctl" -D "$data" -l "$log" -w \
        -o "-c listen_addresses=127.0.0.1 -c port=$port -c unix_socket_directories=''" \
        start >/dev/null || {
        echo "Cannot start, see $log" >&2
        exit 1
    }
    exists=$("$bin/psql" -h 127.0.0.1 -p "$port" -U "$user" -d postgres -Atc \
        "SELECT 1 FROM pg_database WHERE datname = '$database'")
    [ -n "$exists" ] || "$bin/createdb" -h 127.0.0.1 -p "$port" -U "$user" "$database"
    echo "Started."
    show_url
    ;;
stop)
    if running; then
        "$bin/pg_ctl" -D "$data" -m fast -w stop >/dev/null
        echo "Stopped."
    else
        echo "Not running."
    fi
    ;;
status)
    if running; then
        echo "Running."
        show_url
    else
        echo "Not running."
        exit 3
    fi
    ;;
*)
    echo "Usage: $0 start|stop|status" >&2
    exit 2
    ;;
esac
