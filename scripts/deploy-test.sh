#!/bin/sh
# Tries the scripts in deploy/ with a made-up docker, ssh and compiler, and a real PostgreSQL of its own that
# is deleted afterwards. Nothing is installed, and no other computer is asked.
#
#   scripts/deploy-test.sh [<shell>]      # sh by default; the server probably has dash
#
# NICHIKON_PG_BIN   directory with the PostgreSQL programs
set -eu
export LC_ALL=C

shell=${1:-sh}
root=$(cd "$(dirname "$0")/.." && pwd)
pg=${NICHIKON_PG_BIN:-/opt/homebrew/opt/postgresql@18/bin}
# Short, because the path of a socket must not be long.
work=$(mktemp -d /tmp/nichikon-deploy.XXXXXX)
finish() {
    "$pg/pg_ctl" -D "$work/data" -m immediate stop >/dev/null 2>&1 || true
    rm -rf "$work"
}
trap finish EXIT
trap 'exit 1' HUP INT TERM

"$pg/initdb" -D "$work/data" -U nichikon --auth=trust --no-sync >/dev/null
"$pg/pg_ctl" -D "$work/data" -o "-k $work -c listen_addresses= -c fsync=off" -l "$work/postgres.log" \
    -w start >/dev/null
export PGHOST="$work"

mkdir "$work/bin" "$work/home" "$work/state" "$work/repository"
export WORK="$work" PG="$pg" SHELL_TO_TEST="$shell"

# Programs in the container of the database are run here, everything else is only written down.
cat >"$work/bin/docker" <<'END'
#!/bin/sh
echo "$*" >>"$WORK/docker.log"
state=$WORK/state
case "$1 ${2:-}" in
"compose version") exit ;;
"compose config") exit "${CONFIG_CODE:-0}" ;;
"compose logs") exit ;;
"compose ps") [ ! -f "$state/database" ] || echo 0123456789ab ;;
"compose up")
    touch "$state/database"
    case "$*" in *nichikon-postgres) exit ;; esac
    sed -n 's/^NICHIKON_VERSION=//p' .env >"$state/server"
    exit "${UP_CODE:-0}"
    ;;
"compose stop") rm "$state/server" ;;
"compose start") echo again >"$state/server" ;;
"compose exec")
    [ "$3 $4" = "-T nichikon-postgres" ] && [ -f "$state/database" ] || exit 9
    shift 4
    program=$1
    shift
    [ "$program" != "${BROKEN:-}" ] || { head -c 2000 "$WORK/some.dump" 2>/dev/null; exit "$BROKEN_CODE"; }
    case "$*" in
    *"RENAME TO nichikon"*)
        code=0
        "$PG/$program" "$@" || code=$?
        [ -z "${SIGNAL:-}" ] || kill -s "$SIGNAL" "$PPID"
        exit "${EXCHANGE_CODE:-$code}"
        ;;
    esac
    exec "$PG/$program" "$@"
    ;;
"image inspect") [ -f "$state/image-${3#nichikon-server:}" ] ;;
"build --quiet")
    [ -x image/nichikon-server ] && [ -f image/Dockerfile ] || exit 9
    touch "$state/image-${6#nichikon-server:}"
    ;;
*) exit 9 ;;
esac
END
cat >"$work/bin/ssh" <<'END'
#!/bin/sh
echo "$1" >>"$WORK/ssh.log"
cd "$WORK/home" && exec "$SHELL_TO_TEST" -c "$2"
END
cat >"$work/bin/uname" <<'END'
#!/bin/sh
echo "$FAKE_MACHINE"
END
cat >"$work/bin/pnpm" <<'END'
#!/bin/sh
END
cat >"$work/bin/cargo" <<'END'
#!/bin/sh
while [ "$1" != --target ]; do shift; done
mkdir -p "target/$2/release"
echo "$2" >"target/$2/release/nichikon-server"
chmod +x "target/$2/release/nichikon-server"
END
chmod +x "$work/bin/"*
PATH=$work/bin:$PATH
unset CARGO_TARGET_DIR

failures=0
# expect <what> <code> <text in the output> <command>...
expect() {
    what=$1 code=$2 text=$3
    shift 3
    actual=0
    output=$("$@" 2>&1 </dev/null) || actual=$?
    case $output in *"$text"*) found=1 ;; *) found= ;; esac
    if [ "$actual" -ne "$code" ] || [ -z "$found" ]; then
        echo "FAILED: $what: code $actual instead of $code, or not \"$text\" in:"
        echo "$output" | sed 's/^/    /'
        failures=$((failures + 1))
    fi
}
# with <variable>=<value> <command>...
with() (
    export "${1?}"
    shift
    "$@"
)
# same <what> <actual> <expected>
same() {
    if [ "$2" != "$3" ]; then
        echo "FAILED: $1: \"$2\" instead of \"$3\""
        failures=$((failures + 1))
    fi
}
# says_not <what> <text that must not be in the output of the last command>
says_not() {
    case $output in *"$2"*) same "$1" "$2" "nothing of it" ;; esac
}
sql() { PGOPTIONS="-c client_min_messages=warning" "$pg/psql" -XqAt -v ON_ERROR_STOP=1 -U nichikon -d "$1" -c "$2"; }
server() { cat "$work/state/server" 2>/dev/null || echo stopped; }
backups() { find "$home/backups" -name 'nichikon-*.dump' | wc -l | tr -d ' '; }
databases() { sql postgres "SELECT string_agg(datname, ' ' ORDER BY datname) FROM pg_database WHERE datname LIKE 'nichikon%'"; }

# --- Deployment ---------------------------------------------------------------------------------------------
cp -R "$root/deploy" "$work/repository/"
cd "$work/repository"
echo target >.gitignore
commit() {
    git add -A
    git -c user.name=test -c user.email=test@example.com commit -q --allow-empty -m "$1"
    git rev-parse --short=12 HEAD
}
git init -q
first=$(commit first)
home=$work/home/nichikon
deploy() { "$shell" deploy/deploy.sh "$@"; }

expect "no host" 2 Usage deploy
expect "a folder elsewhere" 2 "below the home" deploy battery.example.com /etc
expect "a folder above" 2 "below the home" deploy battery.example.com ../other
expect "an unknown machine" 1 "no program" with FAKE_MACHINE=riscv64 deploy battery.example.com
export FAKE_MACHINE=x86_64
touch new-file
expect "changes" 1 "not committed" deploy battery.example.com
rm new-file

# Nothing starts before .env has been filled in.
expect "the first time" 3 "Fill in the rest" deploy battery.example.com
same "the server" "$(server)" stopped
same "the program" "$(cat "$home/image/nichikon-server")" x86_64-unknown-linux-musl
password=$(sed -n 's/^POSTGRES_PASSWORD=//p' "$home/.env")
same "the length of the password" "${#password}" 48
# shellcheck disable=SC2012
same "who may read it" "$(ls -l "$home/.env" | cut -c1-10)" -rw-------
same "who may read the folder" "$(ls -ld "$home" | cut -c1-10)" drwx------
same "who may read the file for Caddy" "$(ls -l "$home/Caddyfile" | cut -c1-10)" -rw-r--r--
start() { "$shell" "$home/start.sh" "$@"; }
expect "an .env that lacks something" 1 "" with CONFIG_CODE=1 start "$first"
same "the version after that" "$(sed -n 's/^NICHIKON_VERSION=//p' "$home/.env")" ""
expect "the first start" 0 "Version $first is running" start "$first"
same "the server" "$(server)" "$first"
[ ! -d "$home/backups" ] || same "backups before there was a database" yes no
expect "an unknown version" 1 "no image" start 000000000000
expect "no version" 2 Usage start

# As the server does at its first start.
sql postgres "CREATE DATABASE nichikon"
for file in "$root"/migrations/*.sql; do
    "$pg/psql" -Xq -v ON_ERROR_STOP=1 -U nichikon -d nichikon -f "$file" >/dev/null
done
add_users() {
    sql nichikon "INSERT INTO users (username, password_hash)
        SELECT '$1-' || i, (SELECT string_agg(md5(random()::text || i || j), '') FROM generate_series(1, 9) AS j)
        FROM generate_series(1, $2) AS i"
}
FAKE_MACHINE=aarch64
second=$(commit second)
expect "an update" 0 "To go back: cd $home && ./start.sh $first" deploy somebody@battery.example.com
same "the server" "$(server)" "$second"
same "the program" "$(cat "$home/image/nichikon-server")" aarch64-unknown-linux-musl
same "the password" "$(sed -n 's/^POSTGRES_PASSWORD=//p' "$home/.env")" "$password"
same "backups of an empty database" "$(backups)" 1

expect "going back" 0 "Version $first is running" start "$first"
same "the server" "$(server)" "$first"
expect "a version that does not work" 1 "does not work" with UP_CODE=1 start "$second"
third=$(git -C "$work/repository" rev-parse --short=12 HEAD~1)0
touch "$work/state/image-$third"
expect "the version after one that never worked" 0 "To go back: cd $home && ./start.sh $first" start "$third"
expect "the same version again" 0 "Version $third is running" start "$third"
says_not "the same version again" "To go back"
expect "another one that does not work" 1 "./start.sh $third" with UP_CODE=1 start "$second"
expect "no backup" 1 "./start.sh $first --no-backup" with BROKEN=pg_dump with BROKEN_CODE=1 start "$first"
same "the version after that" "$(sed -n 's/^NICHIKON_VERSION=//p' "$home/.env")" "$second"
expect "without a backup" 0 "is running" with BROKEN=pg_dump with BROKEN_CODE=1 start "$first" --no-backup

# --- Backup -------------------------------------------------------------------------------------------------
rm -rf "$home/backups"
backup() { "$shell" "$home/backup.sh" "$@"; }
add_users first 2000
cd /
expect "a backup" 0 "2000 users" backup
good=$(find "$home/backups" -name 'nichikon-*.dump')
# shellcheck disable=SC2012
same "who may read it" "$(ls -l "$good" | cut -c1-10)" -rw-------
expect "a check" 0 2000 backup --check "$good"
head -c 20000 "$good" >"$work/some.dump"
expect "a check of a part" 1 "" backup --check "$work/some.dump"

# Older than 14 days, and younger.
old=$home/backups/nichikon-20200101T000000Z.dump
recent=$home/backups/nichikon-20200102T000000Z.dump
cp "$good" "$old"
cp "$good" "$recent"
days_ago() { python3 -c "import time; print(time.strftime('%Y%m%d%H%M', time.localtime(time.time() - $1 * 86400)))"; }
touch -t "$(days_ago 15)" "$old"
touch -t "$(days_ago 13)" "$recent"

for code in 0 1; do
    expect "a broken dump with code $code" 1 "backup failed" with BROKEN=pg_dump with BROKEN_CODE=$code backup
done
sleep 1
sql nichikon "BEGIN; CREATE TABLE users_before AS SELECT * FROM users; TRUNCATE users CASCADE; COMMIT"
expect "a backup without users" 1 "no backup deleted" backup
suspicious=$(find "$home/backups" -name '*.suspicious')
same "backups after failures" "$(backups)" 3
same "suspicious ones" "$(find "$home/backups" -name '*.suspicious' | wc -l | tr -d ' ')" 1
same "leftovers" "$(find "$home/backups" -name '.*.dump*' -o -name '.nichikon*' | wc -l | tr -d ' ')" 0
sql nichikon "INSERT INTO users OVERRIDING SYSTEM VALUE SELECT * FROM users_before LIMIT 1; DROP TABLE users_before"
sleep 1
expect "a backup that is far too small" 1 "no backup deleted" backup
same "suspicious ones after the second" "$(find "$home/backups" -name '*.suspicious' | wc -l | tr -d ' ')" 1
[ ! -e "$suspicious" ] || same "the older suspicious one" there deleted
add_users again 1999
sleep 1
expect "the next good backup" 0 "2000 users" backup
[ ! -e "$old" ] || same "the backup of 15 days ago" there deleted
[ -e "$recent" ] || same "the backup of 13 days ago" deleted there
same "backups" "$(backups)" 3

# --- Restore ------------------------------------------------------------------------------------------------
restore() { "$shell" "$home/restore.sh" "$@"; }
count() { sql nichikon "SELECT count(*) FROM users"; }
add_users late 5
expect "no file" 2 Usage restore
expect "a missing file" 1 "no file" restore "$work/missing"
expect "a rehearsal" 0 "users: 2000" restore --rehearse "$good"
says_not "a rehearsal" NOTICE
same "the users after it" "$(count)" 2005
same "the databases after it" "$(databases)" nichikon
same "the server after it" "$(server)" "$first"

expect "a database in use" 1 "has 2005 users" restore "$good"
expect "a part of a backup" 1 "no complete backup" restore --replace "$work/some.dump"
same "the server, which was never stopped" "$(server)" "$first"
expect "a broken pg_restore" 1 "no complete" with BROKEN=pg_restore with BROKEN_CODE=1 restore --replace "$good"
# One that is complete, but does not fit.
sql postgres "CREATE DATABASE other"
sql other "CREATE TABLE users AS SELECT 1 AS id"
"$pg/pg_dump" -U nichikon -Fc other >"$work/other.dump"
expect "another database" 1 "Nothing has been replaced" restore --replace "$work/other.dump"
same "the server, which was started again" "$(server)" again
same "the users" "$(count)" 2005
same "the databases" "$(databases)" nichikon

cd "$home/backups"
expect "a replacement" 0 "former database is kept" restore --replace "$(basename "$good")"
same "the users" "$(count)" 2000
same "the server" "$(server)" "$first"
kept=$(databases)
case $kept in "nichikon nichikon_before_"*) ;; *) same "the databases" "$kept" "with the former one" ;; esac
same "the users of the former one" "$(sql "${kept#nichikon }" "SELECT count(*) FROM users")" 2005

# Interrupted while the names are exchanged, and an exchange whose answer is lost.
for how in SIGNAL=HUP SIGNAL=INT SIGNAL=TERM EXCHANGE_CODE=1; do
    sleep 1
    add_users "late" 3
    expect "an exchange with $how" 0 "The backup is in use" with "$how" restore --replace "$good"
    says_not "an exchange with $how" "Nothing has been replaced"
    same "the users after $how" "$(count)" 2000
    same "the server after $how" "$(server)" "$first"
done
# One that really fails: a connection is in the way.
"$pg/psql" -XqAt -U nichikon -d nichikon -c "SELECT pg_sleep(60)" >/dev/null 2>&1 &
sleep 1
expect "an exchange that fails" 1 "Nothing has been replaced" restore --replace "$good"
sql postgres "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = 'nichikon'" >/dev/null
same "the server after it" "$(server)" again
same "the databases after it" "$(databases | tr ' ' '\n' | grep -c restore || true)" 0

# A new server has the tables, but nobody in them.
sleep 1
sql nichikon "TRUNCATE users CASCADE"
expect "a new server" 0 "The backup is in use" restore "$good"
same "the users" "$(count)" 2000
sql postgres "DROP DATABASE nichikon"
expect "no database at all" 0 "The backup is in use" restore "$good"
same "the users" "$(count)" 2000

if grep -q "$password" "$work/docker.log"; then same "the password in the arguments" yes no; fi
[ "$failures" -eq 0 ] || exit 1
echo "All tests passed with $shell."
