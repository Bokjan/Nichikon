#!/bin/sh
# Runs everything together for development: the database, a simulated device, the collector, the
# server and the pages. Ctrl-C stops all of it.
#
#   scripts/dev-stack.sh [--built] [--push] [--weather] [--reset | --history]
#
# --built  The server delivers the pages itself, as in production. Without it, Vite does, and a
#          change in web/src is seen at once.
# --push   With notifications. They then go to the REAL push services of the browsers (Apple, Google,
#          Mozilla, Microsoft). Without it, the server has no key and cannot send anything.
# --weather
#          Asks the REAL Open-Meteo for the weather of a home that has a postal code. Enter that of a
#          public place, not your own. Without it, the weather is only guessed.
# --reset  Begin anew, for example after a migration has been changed.
# --history
#          Begin anew as well, but with five years of made-up history, which take about 20 seconds.
#          They stay until the next time with --reset or --history.
#
# NICHIKON_DEV_SERVER_PORT  port of the server on 127.0.0.1
# See also scripts/dev-db.sh.
#
# The simulated device takes commands, such as `pv 3000` or `offline`, and answers in its log:
#
#   echo help > .dev/stack/simulator.in
#
# On first use, it creates a made-up user, home and collector in a database of its own. The
# credentials are random and only in .dev/stack/, which nobody else can read.
#
# Everything listens on this machine only. The collector is given the simulated device and a random
# port of its own, so it neither searches the network nor uses UDP port 3610, and a real device never
# hears of it.
set -eu
umask 077

root=$(cd "$(dirname "$0")/.." && pwd)
stack=$root/.dev/stack
lock=$root/.dev/stack.lock
login=$stack/login.txt
token=$stack/collector-token
push_key=$stack/push-key
database=nichikon_stack
bin=${NICHIKON_PG_BIN:-/opt/homebrew/opt/postgresql@18/bin}
target=${CARGO_TARGET_DIR:-$root/target}/debug
port=${NICHIKON_DEV_SERVER_PORT:-8080}
device_port=13610
# The made-up device, whose manufacturer code is the usual one.
device_id=FE00006C53494D554C41544F5230303031

# Not whatever the caller has: only --push may lead to messages, and only --weather to requests.
unset VAPID_PRIVATE_KEY WEATHER

built=
push=
weather=
reset=
history=
for argument in "$@"; do
    case $argument in
    --built) built=1 ;;
    --push) push=1 ;;
    --weather) weather=1 ;;
    --reset) reset=1 ;;
    --history)
        reset=1
        history=1
        ;;
    *)
        echo "Usage: $0 [--built] [--push] [--weather] [--reset | --history]" >&2
        exit 2
        ;;
    esac
done

pids=
stop_database=

stop_all() {
    # Another Ctrl-C must not leave half of it running.
    trap '' INT TERM HUP
    trap - EXIT
    # In the order in which they were started, the last one first.
    for pid in $pids; do
        kill "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
    done
    [ -z "$stop_database" ] || "$root/scripts/dev-db.sh" stop >/dev/null
    rm -f "$lock"
    echo "Stopped."
}

# Two at the same time would share the token, the logs and the database. The lock is a link whose
# target is the number of the process, because a link is created with its content in one step.
mkdir -p "$root/.dev"
if ! ln -s $$ "$lock" 2>/dev/null; then
    owner=$(readlink "$lock" || true)
    # After a crash, the number can belong to another program by now.
    if [ -n "$owner" ] && ps -o command= -p "$owner" | grep -q dev-stack; then
        echo "Already running as process $owner. Stop that one first." >&2
        exit 1
    fi
    rm -f "$lock"
    ln -s $$ "$lock"
fi
trap stop_all EXIT
trap 'exit 130' INT
trap 'exit 143' TERM HUP

# start <name> <command>...: runs it in the background, with its output in .dev/stack/<name>.log and
# its input from .dev/stack/<name>.in if that exists.
start() {
    name=$1
    shift
    input=$stack/$name.in
    [ -p "$input" ] || input=/dev/null
    "$@" <"$input" >"$stack/$name.log" 2>&1 &
    pids="$! $pids"
    eval "name_$!=\$name"
}

# Ends the script if something has ended by itself.
check() {
    for pid in $pids; do
        if ! kill -0 "$pid" 2>/dev/null; then
            eval "name=\$name_$pid"
            echo "$name has ended. The end of $stack/$name.log:" >&2
            tail -n 15 "$stack/$name.log" >&2
            exit 1
        fi
    done
}

echo "Building..."
if [ -n "$built" ] || [ ! -d "$root/web/node_modules" ]; then
    pnpm --dir "$root/web" install --frozen-lockfile
fi
[ -z "$built" ] || pnpm --dir "$root/web" build
# Offline, because the queries are not to be checked against whatever DATABASE_URL says.
(cd "$root" && SQLX_OFFLINE=true cargo build -p nichikon-simulator -p nichikon-collector \
    -p nichikon-server ${history:+-p nichikon-history} ${built:+--features nichikon-server/web})

"$root/scripts/dev-db.sh" status >/dev/null || stop_database=1
url=$("$root/scripts/dev-db.sh" start | sed -n 's/^DATABASE_URL=//p')
[ -n "$url" ] || exit 1
server_url=${url%/*}
export DATABASE_URL="$server_url/$database"

exists=$("$bin/psql" "$server_url/postgres" -Atc \
    "SELECT 1 FROM pg_database WHERE datname = '$database'")
# The database and the files only work together, so if one is missing, all are made anew.
if [ -n "$reset" ] || [ -z "$exists" ] || [ ! -s "$login" ] || [ ! -s "$token" ]; then
    echo "Creating a user, a home and a collector..."
    [ -z "$exists" ] || "$bin/dropdb" --maintenance-db "$server_url/postgres" --force "$database"
    "$bin/createdb" --maintenance-db "$server_url/postgres" "$database"
    rm -rf "$stack"
    mkdir -p "$stack"
    # The beginning is there for the rule that a password has to fit.
    password=Dev-$(od -An -N8 -tx1 /dev/urandom | tr -d ' \n')
    echo "$password" | "$target/nichikon-server" admin create-user demo >/dev/null
    site=$("$target/nichikon-server" admin create-site "サンプルの家" --owner demo)
    "$target/nichikon-server" admin create-collector --site "${site#site }" >"$token"
    if [ -n "$history" ]; then
        echo "Making up five years of history..."
        "$target/nichikon-history" --database-url "$DATABASE_URL" --site "${site#site }" \
            --device "$device_id"
    fi
    # Last, because it says that everything is there.
    printf 'ユーザー名: demo\nパスワード: %s\n' "$password" >"$login"
fi

# Opened here for reading and writing, so that it neither waits for a writer nor ends with the first
# one.
rm -f "$stack/simulator.in"
mkfifo "$stack/simulator.in"
exec 3<>"$stack/simulator.in"
start simulator "$target/nichikon-simulator" --bind "127.0.0.1:$device_port" \
    --unique-id "$device_id"
if [ -n "$push" ]; then
    # Kept, because browsers are registered for one key.
    [ -s "$push_key" ] || "$target/nichikon-server" vapid-key >"$push_key"
    VAPID_PRIVATE_KEY=$(cat "$push_key")
    export VAPID_PRIVATE_KEY
fi
# Cookies without Secure, because Safari does not accept those over plain HTTP, not even from
# localhost.
start server "$target/nichikon-server" --listen "127.0.0.1:$port" --insecure-cookies \
    ${weather:+--weather}
unset VAPID_PRIVATE_KEY
COLLECTOR_TOKEN=$(cat "$token")
export COLLECTOR_TOKEN
start collector env -u INTERFACE_IP "$target/nichikon-collector" \
    --server-url "http://127.0.0.1:$port" --data-dir "$stack/collector" \
    --device-ip 127.0.0.1 --device-port "$device_port" --local-port 0
unset COLLECTOR_TOKEN
# Not "localhost": that can also mean ::1, where another program may listen on the same port.
page=http://127.0.0.1:$port
if [ -z "$built" ]; then
    # Without pnpm in between, which would not pass the signal on.
    NICHIKON_DEV_SERVER=http://127.0.0.1:$port
    export NICHIKON_DEV_SERVER
    start web node "$root/web/node_modules/vite/bin/vite.js" "$root/web" \
        --config "$root/web/vite.config.ts"
    page=http://127.0.0.1:5173
fi

# What they say themselves counts. An answer on the port could come from another program.
until grep -q "listening" "$stack/server.log" &&
    { [ -n "$built" ] || grep -q "ready in" "$stack/web.log"; }; do
    check
    sleep 0.2
done
check
cat <<END

Open   $page
Login  $login
Logs   $stack/*.log
Ctrl-C stops everything.
END
[ -z "$push" ] || cat <<END

NOTIFICATIONS ARE ON. Messages go to the real push services of the browsers (Apple, Google, Mozilla,
Microsoft), for every browser that is registered in this database.
END

while :; do
    check
    sleep 1
done
