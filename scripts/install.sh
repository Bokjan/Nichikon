#!/bin/sh
# Installs or updates the collector as a service on Linux or macOS. A part of every release, so that
# this always gets the latest one:
#
#   curl --proto '=https' -fsSL https://github.com/Bokjan/Nichikon/releases/latest/download/install.sh |
#       sh -s -- --server-url 'https://example.com'
#
# It downloads the program for this computer, compares its checksum, and starts it with `install`
# and the given options. Everything else is done by the program, which also asks for the credential.
# Without options, it updates an installed collector.
set -eu

releases=https://github.com/Bokjan/Nichikon/releases/latest/download
# Also after a redirect.
protocol='=https'
# Only for tests.
if [ -n "${NICHIKON_RELEASE_URL:-}" ]; then
    releases=$NICHIKON_RELEASE_URL
    protocol='=http,https'
fi

fail() {
    echo "Error: $*" >&2
    exit 1
}

# A function, so that nothing happens if only a part of this file has arrived.
main() {
    system=$(uname -s)
    machine=$(uname -m)
    bits="the collector needs a 64-bit system, and this one has 32 bits."
    case $system/$machine in
    Linux/aarch64 | Linux/arm64) name=linux-arm64 ;;
    Linux/x86_64 | Linux/amd64) name=linux-x64 ;;
    Darwin/arm64) name=macos-arm64 ;;
    Darwin/x86_64)
        # Also what a program for Intel sees on a Mac that has none.
        [ "$(sysctl -n hw.optional.arm64 2>/dev/null)" = 1 ] ||
            fail "there is no collector for a Mac with an Intel processor."
        name=macos-arm64
        ;;
    Linux/arm*) fail "$bits" ;;
    *) fail "there is no collector for this computer ($system, $machine)." ;;
    esac
    # A Raspberry Pi can have a kernel of 64 bits under a system of 32 bits, whose systemd would not let
    # the program run.
    if [ "$system" = Linux ] && [ "$(getconf LONG_BIT 2>/dev/null)" = 32 ]; then
        fail "$bits"
    fi
    archive=nichikon-collector-$name.tar.gz

    sudo=
    if [ "$(id -u)" != 0 ]; then
        command -v sudo >/dev/null || fail "this has to be run as root, because there is no sudo."
        sudo=sudo
    fi

    dir=$(mktemp -d)
    trap 'rm -rf "$dir"' EXIT
    trap 'exit 1' HUP INT TERM

    echo "Downloading $archive ..."
    for file in "$archive" SHA256SUMS; do
        curl --proto "$protocol" -fsSL --retry 3 -o "$dir/$file" "$releases/$file" ||
            fail "cannot download $releases/$file. Nothing was changed."
    done

    # Exactly one line has to be about this file.
    expected=$(awk -v name="$archive" '$2 == name || $2 == "*" name { print $1 }' "$dir/SHA256SUMS")
    if command -v sha256sum >/dev/null; then
        actual=$(sha256sum "$dir/$archive")
    else
        actual=$(shasum -a 256 "$dir/$archive")
    fi
    actual=${actual%% *}
    [ "${#actual}" = 64 ] && [ "$actual" = "$expected" ] ||
        fail "the checksum of $archive is wrong. Nothing was changed. Try again later."

    tar -xzf "$dir/$archive" -C "$dir"
    "$dir/nichikon-collector" --version >/dev/null 2>&1 ||
        fail "this computer does not run programs in $dir. Write TMPDIR=\"\$HOME\" before \"sh\" in the command. Nothing was changed."
    [ -z "$sudo" ] || echo "The next step needs your password for this computer (sudo)."
    # The standard input can be this file. The program asks at the terminal itself.
    $sudo "$dir/nichikon-collector" install "$@"
}

main "$@"
