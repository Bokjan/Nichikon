#!/bin/sh
# Installs the collector on this computer for real, with a simulated device and without a server,
# updates it and removes it again. For GitHub Actions, or a computer that has no collector yet.
# It takes about three minutes and needs sudo without a password, or somebody to type it.
#
#   scripts/collector-service-test.sh <collector> <simulator>
#
# It listens on this computer only and does not use UDP port 3610.
set -eu

[ $# = 2 ] || { sed -n '2,8s/^# \{0,1\}//p' "$0" >&2; exit 2; }
new=$1
simulator=$2
installed=/usr/local/bin/nichikon-collector
root=$(cd "$(dirname "$0")/.." && pwd)

if [ -e "$installed" ]; then
    echo "There is a collector on this computer. This test would replace and remove it." >&2
    exit 1
fi
case $(uname -s) in
Darwin)
    token="/Library/Application Support/Nichikon Collector/token"
    left="/Library/Application Support/Nichikon Collector
/Library/Logs/Nichikon Collector
/Library/LaunchDaemons/io.github.bokjan.nichikon-collector.plist"
    ;;
*)
    token=/etc/nichikon-collector/token
    left="/etc/nichikon-collector
/etc/systemd/system/nichikon-collector.service
/var/lib/nichikon-collector
/var/lib/private/nichikon-collector"
    ;;
esac

work=$(mktemp -d)
"$simulator" --bind 127.0.0.1:13610 </dev/null >"$work/simulator.log" 2>&1 &
pids=$!
finish() {
    code=$?
    trap - EXIT
    if [ "$code" != 0 ]; then
        echo "FAILED" >&2
        sudo "$installed" status || true
        sudo "$new" uninstall --delete-data || true
    fi
    # shellcheck disable=SC2086
    kill $pids || true
    rm -rf "$work"
    exit "$code"
}
trap finish EXIT
trap 'exit 1' HUP INT TERM

say() { printf '\n== %s\n' "$*"; }
status() { sudo "$installed" status; }
unsent() { status | sed -n 's/^Not sent: *\([0-9]*\) readings$/\1/p'; }

say "Install. Nothing answers at the server, so it has to say that there is no connection."
output=$(echo nkc_made-up | sudo "$new" install --token-stdin --server-url http://127.0.0.1:9 \
    --device-ip 127.0.0.1 --device-port 13610 --local-port 0 2>&1) && exit 1
echo "$output"
echo "$output" | grep -q "no connection so far. The service is installed"

say "It runs, not as root, and nobody else can read the credential."
status
status | grep -q "^Service: *running"
status | grep -q "^Connection: *not connected"
status | grep -q "using the device"
user=$(ps -axo user=,command= | awk '$2 == "/usr/local/bin/nichikon-collector" { print $1 }')
echo "runs as $user"
[ -n "$user" ] && [ "$user" != root ]
if [ "$(id -u)" != 0 ] && cat "$token" 2>/dev/null; then exit 1; fi
sudo grep -q nkc_made-up "$token"
if status | grep nkc_made-up; then exit 1; fi

say "Readings wait on the disk."
seconds=0
until [ "$(unsent)" -ge 1 ]; do
    [ "$seconds" -lt 150 ]
    sleep 5
    seconds=$((seconds + 5))
done
before=$(unsent)
echo "$before after $seconds seconds"

say "Update through the script, from a release on this computer. The settings and readings stay."
case $(uname -s)/$(uname -m) in
Darwin/*) name=macos-arm64 ;;
*/x86_64) name=linux-x64 ;;
*) name=linux-arm64 ;;
esac
mkdir "$work/release"
cp "$new" "$work/release/nichikon-collector"
(
    cd "$work/release"
    tar -czf "nichikon-collector-$name.tar.gz" nichikon-collector
    if command -v sha256sum >/dev/null; then sha256sum ./*.gz; else shasum -a 256 ./*.gz; fi |
        sed 's# \./# #' >SHA256SUMS
)
python3 -m http.server 13680 --bind 127.0.0.1 --directory "$work/release" 2>/dev/null &
pids="$pids $!"
sleep 2
NICHIKON_RELEASE_URL=http://127.0.0.1:13680 sh -s <"$root/scripts/install.sh" >"$work/update.log" 2>&1 &&
    exit 1
cat "$work/update.log"
grep -q "Updated the service" "$work/update.log"
[ "$(unsent)" -ge "$before" ]
status | grep -q "^Server: *http://127.0.0.1:9$"
sudo grep -q nkc_made-up "$token"

say "Remove it. The readings stay."
output=$(sudo "$installed" uninstall)
echo "$output"
echo "$output" | grep -q "readings have not been sent yet"
[ ! -e "$installed" ]

say "Delete them as well. Nothing is left."
sudo "$new" uninstall --delete-data
echo "$left" | while read -r path; do
    if sudo test -e "$path" || sudo test -L "$path"; then
        echo "$path is still there" >&2
        exit 1
    fi
done
if pgrep -f "$installed"; then exit 1; fi
say "Everything works."
