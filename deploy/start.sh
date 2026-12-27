#!/bin/sh
# Starts a version of the server whose image is on this computer: a new one, or an earlier one to go back.
# Makes a backup before. deploy.sh calls this; it runs on the server.
#
#   ./start.sh <version> [--no-backup]
#   docker image ls nichikon-server      # the versions that there are
#
# --no-backup is for the case that the database itself is in trouble.
set -eu
umask 077
cd "$(dirname "$0")"

version=
backup=1
for argument in "$@"; do
    case $argument in
    --no-backup) backup= ;;
    -*) version= && break ;;
    *) version=$argument ;;
    esac
done
case $version in
'' | *[!A-Za-z0-9._-]*)
    echo "Usage: $0 <version> [--no-backup]" >&2
    exit 2
    ;;
esac

if [ ! -f .env ]; then
    password=$(od -An -N24 -tx1 /dev/urandom | tr -d ' \n')
    [ ${#password} -eq 48 ]
    sed "s/^POSTGRES_PASSWORD=.*/POSTGRES_PASSWORD=$password/" .env.example >.env.new
    mv .env.new .env
    echo "Made $PWD/.env with a new password for the database. Fill in the rest, then run:"
    echo "  cd $PWD && ./start.sh $version"
    exit 3
fi
if ! docker image inspect "nichikon-server:$version" >/dev/null; then
    echo "There is no image of version $version here." >&2
    exit 1
fi
# With this version, but before anything is changed.
NICHIKON_VERSION=$version docker compose config --quiet

before=$(sed -n 's/^NICHIKON_VERSION=//p' .env)
# The last version that became healthy. The one in .env may never have worked.
healthy=$(cat .last-healthy 2>/dev/null || true)
if [ -n "$before" ] && [ -n "$backup" ]; then
    if ! ./backup.sh; then
        echo "Nothing has been changed, because there is no backup. Only if this server has no data yet," \
            "or if its database is beyond repair:" >&2
        echo "  cd $PWD && ./start.sh $version --no-backup" >&2
        exit 1
    fi
fi

# The key for notifications, if .env does not mention one. An empty one says that nobody wants them. Whatever
# goes wrong here does not keep the version from being started.
key=
if ! grep -q '^[^#]*VAPID_PRIVATE_KEY' .env; then
    code=0
    # Without a log, because Docker would write the key into it.
    key=$(docker run --rm --pull never --network none --log-driver none --no-healthcheck --read-only \
        --cap-drop ALL --security-opt no-new-privileges:true \
        "nichikon-server:$version" vapid-key 2>/dev/null) || code=$?
    case $key in *[!A-Za-z0-9+/=]*) key= ;; esac
    [ "$code" -eq 0 ] || key=
    # 2 is an earlier version, which does not know the command and has no notifications.
    if [ -z "$key" ] && [ "$code" -ne 2 ]; then
        echo "No key for notifications could be made, so there are none. The next start tries again." \
            "To see why:" >&2
        echo "  docker run --rm --log-driver none nichikon-server:$version vapid-key >/dev/null" >&2
    fi
fi

# Only a Caddy of its own uses this, see compose.caddy.yaml.
checksum=$(cksum 2>/dev/null <Caddyfile | tr ' ' -) || true

# If any of it fails, .env stays as it was.
{
    sed -e "s/^NICHIKON_VERSION=.*/NICHIKON_VERSION=$version/" \
        -e "s/^CADDYFILE_CHECKSUM=.*/CADDYFILE_CHECKSUM=$checksum/" .env
    # Somebody may have written the last line without an end.
    [ -z "$(tail -c 1 .env)" ] || echo
    grep -q '^NICHIKON_VERSION=' .env || echo "NICHIKON_VERSION=$version"
    grep -q '^CADDYFILE_CHECKSUM=' .env || echo "CADDYFILE_CHECKSUM=$checksum"
    # Built into the shell, so the key is in no list of processes.
    [ -z "$key" ] || printf 'VAPID_PRIVATE_KEY=%s\n' "$key"
} >.env.new
mv .env.new .env
[ -z "$key" ] || echo "Added a key for notifications to $PWD/.env, as VAPID_PRIVATE_KEY."

if docker compose up --detach --wait --wait-timeout 180 --remove-orphans; then
    echo "Version $version is running."
    echo "$version" >.last-healthy
else
    docker compose logs --tail 30 nichikon-server >&2 || true
    echo "Version $version does not work." >&2
    result=1
fi
if [ -n "$healthy" ] && [ "$healthy" != "$version" ]; then
    echo "To go back: cd $PWD && ./start.sh $healthy"
    echo "If this version has changed the database, a backup has to be restored too. Give that a name of its own" \
        "first, such as backups/keep.dump, so that it is not deleted: docs/deployment.md"
fi
exit "${result:-0}"
