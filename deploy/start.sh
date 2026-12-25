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

sed "s/^NICHIKON_VERSION=.*/NICHIKON_VERSION=$version/" .env >.env.new
grep -q "^NICHIKON_VERSION=$version\$" .env.new || echo "NICHIKON_VERSION=$version" >>.env.new
mv .env.new .env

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
