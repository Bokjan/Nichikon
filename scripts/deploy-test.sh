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
    sed -n 's/^CADDYFILE_CHECKSUM=//p' .env >"$state/caddy"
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
"run --rm")
    for version in "$@"; do case $version in nichikon-server:*) break ;; esac done
    [ -f "$state/image-${version#nichikon-server:}" ] || exit 125
    if [ -f "$state/earlier-${version#nichikon-server:}" ]; then
        echo "error: unrecognized subcommand" >&2
        exit 2
    fi
    # Not a multiple of 3, so that there is a "=" at the end.
    key=$(head -c 137 /dev/urandom | base64 | tr -d '\n')
    echo "$key" >>"$WORK/keys"
    echo "$key${KEY_REST:-}"
    exit "${KEY_CODE:-0}"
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
    if [ -s "$work/keys" ] && echo "$output" | grep -qFf "$work/keys"; then
        same "$what: a key in the output" yes no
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
backups() {
    find -H "$home/backups" -maxdepth 1 -type f | grep -cE '/nichikon-[0-9]{8}T[0-9]{6}Z\.dump$' || true
}
suspicious() { find -H "$home/backups" -name 'nichikon-2*.suspicious'; }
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
[ ! -e "$work/keys" ] || same "a key before everything is filled in" yes no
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
case $output in *"backups/keep.dump"*) ;; *) same "the hint about the backup" "$output" "with keep.dump" ;; esac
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

# --- Caddyfile ----------------------------------------------------------------------------------------------
# Compose makes the container anew if this is another one than before.
caddy() { cat "$work/state/caddy"; }
# shellcheck disable=SC2016
same "the use of the checksum" \
    "$(grep -c '^      CADDYFILE_CHECKSUM: ${CADDYFILE_CHECKSUM:-}$' "$home/compose.caddy.yaml")" 1
present=$(caddy)
case $present in [0-9]*-[0-9]*) ;; *) same "the checksum" "$present" "two numbers" ;; esac
expect "the same Caddyfile" 0 "is running" start "$second"
same "the checksum of the same file" "$(caddy)" "$present"
cp "$home/Caddyfile" "$work/Caddyfile"
echo "# changed" >>"$home/Caddyfile"
expect "another Caddyfile" 0 "is running" start "$second"
[ "$(caddy)" != "$present" ] || same "the checksum of another file" "as before" changed
# From an .env that was made before there was such a line, whose last one has no end.
cp "$work/Caddyfile" "$home/Caddyfile"
printf '%s' "$(grep -v '^CADDYFILE_CHECKSUM=' "$home/.env")" >"$work/env"
cat "$work/env" >"$home/.env"
expect "an .env without the checksum" 0 "is running" start "$second"
same "the added checksum" "$(caddy)" "$present"
same "the lines with it" "$(grep -c '^CADDYFILE_CHECKSUM=' "$home/.env")" 1
rm "$home/Caddyfile"
expect "no Caddyfile" 0 "is running" start "$second"
says_not "no Caddyfile" "No such file"
cp "$work/Caddyfile" "$home/Caddyfile"
expect "the first Caddyfile again" 0 "is running" start "$first"
same "the checksum of the first one" "$(caddy)" "$present"

# --- Key for notifications ----------------------------------------------------------------------------------
key() { sed -n 's/^VAPID_PRIVATE_KEY=//p' "$home/.env"; }
made() { grep -c . "$work/keys"; }
# without_key [<line>]: with the line in its place
without_key() {
    grep -v '^[^#]*VAPID_PRIVATE_KEY' "$home/.env" >"$work/env"
    [ $# -eq 0 ] || echo "$1" >>"$work/env"
    cat "$work/env" >"$home/.env"
}
# rest: all that is not the key or the version
rest() { grep -v -e '^VAPID_PRIVATE_KEY=' -e '^NICHIKON_VERSION=' "$home/.env"; }

# Everything above used the one from the first start.
same "the keys made so far" "$(made)" 1
same "the key" "$(key)" "$(cat "$work/keys")"
case $(key) in *=) ;; *) same "the end of the key" "$(key)" "with =" ;; esac
echo 'OWN="a $ and = # of somebody"' >>"$home/.env"
rest >"$work/rest"
present=$(key)
touch "$work/state/earlier-$first"
expect "an earlier version with a key" 0 "Version $first is running" start "$first"
expect "forward again" 0 "Version $second is running" start "$second"
says_not "forward again" "key for notifications"
same "the key after going back and forward" "$(key)" "$present"
for line in "VAPID_PRIVATE_KEY=" "export VAPID_PRIVATE_KEY=own" " VAPID_PRIVATE_KEY = own"; do
    without_key "$line"
    expect "a line \"$line\"" 0 "is running" start "$second"
    says_not "a line \"$line\"" "key for notifications"
    same "a line \"$line\"" "$(grep '^[^#]*VAPID_PRIVATE_KEY' "$home/.env")" "$line"
done
same "the keys made for those" "$(made)" 1

without_key
expect "an earlier version without a key" 0 "Version $first is running" start "$first"
says_not "an earlier version without a key" "key for notifications"
says_not "an earlier version without a key" "unrecognized"
same "the key after it" "$(grep -c '^VAPID' "$home/.env" || true)" 0
for how in KEY_CODE=1 KEY_CODE=125 "KEY_REST= and more"; do
    expect "a failure with $how" 0 "No key for notifications could be made" with "$how" start "$second"
    case $output in *"Version $second is running"*) ;; *) same "a failure with $how" "$output" "running" ;; esac
    same "the lines after $how" "$(grep -c '^VAPID' "$home/.env" || true)" 0
done
cp "$home/.env" "$work/env"
before=$(made)
expect "no backup and no key" 1 "Nothing has been changed" with BROKEN=pg_dump with BROKEN_CODE=1 start "$second"
cmp "$home/.env" "$work/env" || same "the file without a backup" changed "as before"
same "the keys without a backup" "$(made)" "$before"

# A disk that is full after so many blocks, whose size depends on the shell. The comment makes the end of the
# file, which is the key, the first that does not fit.
full() (
    trap '' 25
    ulimit -f "$1"
    shift
    "$@"
)
full 1 head -c 5000 /dev/zero >"$work/block" 2>/dev/null || true
block=$(wc -c <"$work/block")
size=$(wc -c <"$home/.env")
blocks=$((size / block + 1))
{ printf '#%*s\n' $((blocks * block - size - 12)) "" && cat "$home/.env"; } >"$work/env"
cat "$work/env" >"$home/.env"
for limit in 1 "$blocks"; do
    expect "a full disk after $limit blocks" 1 "" full "$limit" "$shell" "$home/start.sh" "$second" --no-backup
    cmp "$home/.env" "$work/env" || same "the file on a full disk" changed "as before"
done

# The programs that are started, with what everybody on the computer can see of them.
mkdir "$work/watched"
for program in cat cp grep head mv sed tail tr; do
    printf '#!/bin/sh\necho "$0 $*" >>"$WORK/programs.log"\nexec %s "$@"\n' "$(command -v $program)" \
        >"$work/watched/$program"
done
chmod +x "$work/watched/"*
# The last line without an end.
grep -v '^NICHIKON_VERSION=' "$work/env" >"$home/.env"
printf 'NICHIKON_VERSION=%s' "$second" >>"$home/.env"
expect "a missing key" 0 "Added a key for notifications to $home/.env" \
    with "PATH=$work/watched:$PATH" start "$second"
same "the lines about it" "$(echo "$output" | grep -c 'key for notifications')" 1
same "the added key" "$(key)" "$(tail -n 1 "$work/keys")"
same "the version beside it" "$(sed -n 's/^NICHIKON_VERSION=//p' "$home/.env")" "$second"
# shellcheck disable=SC2012
same "who may read it" "$(ls -l "$home/.env" | cut -c1-10)" -rw-------
rest | grep -v '^# *$' >"$work/rest-now"
cmp "$work/rest" "$work/rest-now" || same "the rest of the file" changed "as before"
grep -q "/sed " "$work/programs.log" || same "the watched programs" none some
if grep -qFf "$work/keys" "$work/programs.log" "$work/docker.log"; then same "a key in the arguments" yes no; fi
same "keys made with a network or a log" \
    "$(grep '^run' "$work/docker.log" | grep -vc -e '--rm .*--network none --log-driver none ' || true)" 0
same "with what" "$(grep '^run' "$work/docker.log" | tail -n 1 | sed 's/.* \(.* .*\)/\1/')" \
    "nichikon-server:$second vapid-key"
expect "back to the first version" 0 "is running" start "$first"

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

cp "$good" "$work/good.dump"

# With the good one, there are 16. Their files are the newer, the older their names are.
dated() { echo "$home/backups/nichikon-202001${1}T000000Z.dump"; }
for day in 15 14 13 12 11 10 09 08 07 06 05 04 03 02 01; do
    cp "$good" "$(dated "$day")"
    touch -t "202101$((32 - ${day#0}))0000" "$(dated "$day")"
done
# Of somebody else. Some come first in the order of the names, some last.
mkdir "$home/backups/kept"
for name in nichikon-20200101T000000Z-kept.dump nichikon-2020.dump "nichikon-before the move.dump" \
    nichikon-20200101T000000Z.dump.copy my-nichikon-20200101T000000Z.dump \
    kept/nichikon-20200101T000000Z.dump nichikon-kept.suspicious; do
    echo mine >"$home/backups/$name"
done
foreign() { grep -rlx mine "$home/backups/" | wc -l | tr -d ' '; }

for code in 0 1; do
    expect "a broken dump with code $code" 1 "backup failed" with BROKEN=pg_dump with BROKEN_CODE=$code backup
done
sleep 1
sql nichikon "BEGIN; CREATE TABLE users_before AS SELECT * FROM users; TRUNCATE users CASCADE; COMMIT"
expect "a backup without users" 1 "no backup deleted" backup
first_suspicious=$(suspicious)
same "backups after failures" "$(backups)" 16
same "suspicious ones" "$(suspicious | wc -l | tr -d ' ')" 1
same "leftovers" "$(find "$home/backups" -name '.*.dump*' -o -name '.nichikon*' | wc -l | tr -d ' ')" 0
sql nichikon "INSERT INTO users OVERRIDING SYSTEM VALUE SELECT * FROM users_before LIMIT 1; DROP TABLE users_before"
sleep 1
expect "a backup that is far too small" 1 "no backup deleted" backup
same "backups after another" "$(backups)" 16
same "suspicious ones after the second" "$(suspicious | wc -l | tr -d ' ')" 1
[ ! -e "$first_suspicious" ] || same "the older suspicious one" there deleted
add_users again 1999
sleep 1
expect "the next good backup" 0 "2000 users" backup
same "backups after 17" "$(backups)" 14
for day in 01 02 03; do
    [ ! -e "$(dated $day)" ] || same "the backup of day $day" there deleted
done
[ -e "$(dated 04)" ] || same "the backup of day 04" deleted there
sleep 1
expect "one more" 0 "2000 users" backup
same "backups after 15" "$(backups)" 14
[ ! -e "$(dated 04)" ] || same "the backup of day 04" there deleted
[ -e "$(dated 05)" ] || same "the backup of day 05" deleted there
rm "$(dated 14)"
sleep 1
expect "the fourteenth" 0 "2000 users" backup
same "backups after 14" "$(backups)" 14
[ -e "$(dated 05)" ] || same "the oldest of 14" deleted there

# The clock was wrong for a while.
for day in 01 02 03 04 05 06 07 08 09 10 11 12 13 14; do
    cp "$good" "$home/backups/nichikon-209901${day}T000000Z.dump"
done
sleep 1
expect "a backup with later ones" 0 "2000 users" backup
made=$(echo "$output" | sed -n 's/.*backup made: \([^,]*\),.*/\1/p')
[ -f "$home/$made" ] || same "the new backup" deleted there
same "backups with later ones" "$(backups)" 14
same "files of somebody else" "$(foreign)" 7

# On another disk.
rm "$home/backups/nichikon-2099"*
mv "$home/backups" "$work/disk"
ln -s "$work/disk" "$home/backups"
for day in 01 02 03 04 05 06 07 08 09 10 11 12 13 14; do
    cp "$work/good.dump" "$(dated "$day")"
done
sleep 1
expect "a backup through a link" 0 "2000 users" backup
same "backups through a link" "$(backups)" 14
[ ! -e "$(dated 01)" ] || same "the oldest one through a link" there deleted
large=$home/backups/nichikon-20980101T000000Z.dump
head -c 5000000 /dev/zero >"$large"
for _ in 1 2; do
    sleep 1
    expect "one that is too small, through a link" 1 "no backup deleted" backup
done
same "suspicious ones through a link" "$(suspicious | wc -l | tr -d ' ')" 1
rm "$large"
same "files of somebody else through a link" "$(foreign)" 7
cp "$work/good.dump" "$good"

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
