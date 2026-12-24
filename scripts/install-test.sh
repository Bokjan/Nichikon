#!/bin/sh
# Tries scripts/install.sh with made-up releases on a web server of this computer. The program in them
# only prints what it gets, and nothing is installed.
#
#   scripts/install-test.sh [<shell>]      # sh by default
set -eu

shell=${1:-sh}
root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
server=
trap '[ -z "$server" ] || kill "$server"; rm -rf "$work"' EXIT
trap 'exit 1' HUP INT TERM

# A release in which every archive says for which system it is.
mkdir -p "$work/release" "$work/bin" "$work/tmp"
for name in linux-arm64 linux-x64 macos-arm64; do
    cat >"$work/nichikon-collector" <<END
#!/bin/sh
[ "\$1" != --version ] || exit "\${VERSION_CODE:-0}"
printf '%s' "ran $name:"
printf ' [%s]' "\$@"
echo
exit "\${PROGRAM_CODE:-0}"
END
    chmod +x "$work/nichikon-collector"
    tar -czf "$work/release/nichikon-collector-$name.tar.gz" -C "$work" nichikon-collector
done
sums() {
    (cd "$work/release" && if command -v sha256sum >/dev/null; then
        sha256sum -- *.tar.gz
    else
        shasum -a 256 -- *.tar.gz
    fi)
}
sums >"$work/release/SHA256SUMS"

# Port 0 lets the system choose one, which the server prints.
python3 -u -m http.server 0 --bind 127.0.0.1 --directory "$work/release" >"$work/server.log" 2>&1 &
server=$!
until port=$(sed -n 's/.* port \([0-9]*\) .*/\1/p' "$work/server.log") && [ -n "$port" ]; do
    kill -0 "$server"
    sleep 0.1
done

# These pretend to be another computer, and that sudo does what it is told.
cat >"$work/bin/uname" <<'END'
#!/bin/sh
[ "$1" = -s ] && echo "$FAKE_SYSTEM" || echo "$FAKE_MACHINE"
END
cat >"$work/bin/sudo" <<'END'
#!/bin/sh
echo "with sudo"
exec "$@"
END
cat >"$work/bin/sysctl" <<'END'
#!/bin/sh
echo "${FAKE_ARM:-0}"
END
cat >"$work/bin/getconf" <<'END'
#!/bin/sh
echo "${FAKE_BITS:-64}"
END
# Notes what it is told about the protocol.
real_curl=$(command -v curl)
cat >"$work/bin/curl" <<END
#!/bin/sh
echo "\$*" >>"$work/curl.log"
exec "$real_curl" "\$@"
END
chmod +x "$work/bin/"*

failures=0
# try <system> <machine> <code> <text in the output> [<option>...]: the script comes through a pipe, as
# in the command of the pages.
try() {
    system=$1 machine=$2 code=$3 expected=$4
    shift 4
    actual=0
    output=$(FAKE_SYSTEM=$system FAKE_MACHINE=$machine PATH=$work/bin:$PATH TMPDIR=$work/tmp \
        NICHIKON_RELEASE_URL=http://127.0.0.1:$port/$path \
        "$shell" -s -- "$@" <"$script" 2>&1) || actual=$?
    case $output in
    *"$expected"*) found=1 ;;
    *) found= ;;
    esac
    # Nothing may start if something is wrong, and nothing may be left.
    if [ "$actual" != "$code" ] || [ -z "$found" ] || [ -n "$(ls "$work/tmp")" ] ||
        { [ "$code" = 1 ] && [ "${output#*ran }" != "$output" ]; }; then
        failures=$((failures + 1))
        echo "FAILED: $system $machine: expected $code and \"$expected\", got $actual:" >&2
        echo "$output" >&2
    fi
}
path=
script=$root/scripts/install.sh

try Linux aarch64 0 "ran linux-arm64: [install] [--server-url] [https://example.com]" \
    --server-url https://example.com
try Linux x86_64 0 "ran linux-x64: [install] [a  b] [\$HOME]" 'a  b' '$HOME'
try Darwin arm64 0 "ran macos-arm64: [install]"
[ "$(id -u)" = 0 ] || try Linux x86_64 0 "with sudo"
export FAKE_ARM=1
try Darwin x86_64 0 "ran macos-arm64: [install]"
unset FAKE_ARM
try Darwin x86_64 1 "Intel"
try Linux armv7l 1 "needs a 64-bit system"
export FAKE_BITS=32
try Linux aarch64 1 "needs a 64-bit system"
unset FAKE_BITS
try FreeBSD amd64 1 "no collector for this computer"
path=missing/
try Linux aarch64 1 "Nothing was changed"
path=

# A folder in which programs cannot be started.
export VERSION_CODE=126
try Linux aarch64 1 "TMPDIR="
unset VERSION_CODE

# Nothing but https, also after a redirect, unless a test says where the release is.
grep -v -- "^--proto =http,https " "$work/curl.log" && exit 1
cat >"$work/bin/curl" <<END
#!/bin/sh
echo "\$*" >"$work/curl.log"
exit 1
END
output=$(FAKE_SYSTEM=Linux FAKE_MACHINE=aarch64 PATH=$work/bin:$PATH TMPDIR=$work/tmp \
    "$shell" -s <"$script" 2>&1) && exit 1
grep -q -- "^--proto =https .* https://github.com/" "$work/curl.log" || {
    echo "FAILED: the protocol is not restricted" >&2
    exit 1
}
cat >"$work/bin/curl" <<END
#!/bin/sh
exec "$real_curl" "\$@"
END

# The code of the program is that of the script.
export PROGRAM_CODE=7
try Linux aarch64 7 "ran linux-arm64"
unset PROGRAM_CODE

# An archive that is not the one in the list, a list without it, and one with two answers.
cp "$work/release/SHA256SUMS" "$work/right"
printf 'more' >>"$work/release/nichikon-collector-linux-arm64.tar.gz"
try Linux aarch64 1 "checksum"
try Linux x86_64 0 "ran linux-x64"
sums | grep -v arm64 >"$work/release/SHA256SUMS"
try Linux aarch64 1 "checksum"
{ sums && cat "$work/right"; } >"$work/release/SHA256SUMS"
try Linux aarch64 1 "checksum"
: >"$work/release/SHA256SUMS"
try Linux x86_64 1 "checksum"

# A script of which the end is missing does nothing.
script=$work/part.sh
grep -v '^main ' "$root/scripts/install.sh" >"$script"
sums >"$work/release/SHA256SUMS"
try Linux x86_64 0 ""
[ -z "$output" ] || failures=$((failures + 1))

[ "$failures" = 0 ] || exit 1
echo "install.sh works with $shell"
