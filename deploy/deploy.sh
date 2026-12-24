#!/bin/sh
# Builds the committed state on this computer, brings it to a server and starts it there. See
# docs/deployment.md.
#
#   deploy/deploy.sh <host> [<folder>]
#
# <host>    as for ssh, such as somebody@battery.example.com. That user has to be allowed to use Docker.
# <folder>  below the home directory there, "nichikon" by default
set -eu

if [ $# -lt 1 ] || [ $# -gt 2 ]; then
    echo "Usage: $0 <host> [<folder>]" >&2
    exit 2
fi
host=$1
folder=${2:-nichikon}
case $host in -*) echo "$host is no host." >&2 && exit 2 ;; esac
case $folder in
'' | [-/]* | *..* | *[!A-Za-z0-9._/-]*)
    echo "The folder has to be below the home directory, without special characters." >&2
    exit 2
    ;;
esac
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

# The version is the commit, so that has to be all.
if [ -n "$(git status --porcelain)" ]; then
    echo "There are changes that are not committed." >&2
    exit 1
fi
version=$(git rev-parse --short=12 HEAD)

# Before the long part.
machine=$(ssh "$host" 'docker compose version >&2 && uname -m')
case $machine in
x86_64) target=x86_64-unknown-linux-musl ;;
aarch64 | arm64) target=aarch64-unknown-linux-musl ;;
*)
    echo "There is no program for \"$machine\"." >&2
    exit 1
    ;;
esac

pnpm --dir web install --frozen-lockfile
pnpm --dir web build
cargo zigbuild --release --locked --target "$target" -p nichikon-server --features web

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
trap 'exit 1' HUP INT TERM
mkdir "$stage/image"
cp deploy/Dockerfile "${CARGO_TARGET_DIR:-target}/$target/release/nichikon-server" "$stage/image/"
cp deploy/compose.yaml deploy/compose.edge.yaml deploy/compose.caddy.yaml deploy/Caddyfile \
    deploy/.env.example deploy/start.sh deploy/backup.sh deploy/restore.sh "$stage/"
# Only the user has to read them, except for the file that is given to Caddy.
chmod 700 "$stage" "$stage"/*.sh
chmod 644 "$stage/Caddyfile"

# Without the variable and the option, the tar of macOS adds things of its own. Not every tar knows the option.
option=--no-xattrs
tar "$option" -C "$stage" -cf /dev/null . 2>/dev/null || option=
COPYFILE_DISABLE=1 tar ${option:+"$option"} -C "$stage" -cf - . |
    ssh "$host" "mkdir -p $folder && tar -C $folder --no-same-owner -xpf -"
ssh "$host" "cd $folder &&
    docker build --quiet --build-arg VERSION=$version --tag nichikon-server:$version image &&
    ./start.sh $version"
