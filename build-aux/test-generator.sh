#!/bin/sh
# Checks tuxdrop-generator: where user namespaces work, it writes nothing;
# where the system refuses them, one isolation.conf per unit, which leaves
# out that part of the sandbox, and tells the daemon so. unshare stands in
# for the system's answer.
# Usage: test-generator.sh <tuxdrop-generator>
set -eu

generator=$1
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/bin"

fail() {
    echo "test-generator.sh: $*" >&2
    exit 1
}

run() { # <unshare's exit status> <output directory>
    printf '#!/bin/sh\nexit %s\n' "$1" > "$work/bin/unshare"
    chmod +x "$work/bin/unshare"
    mkdir "$2"
    PATH="$work/bin:$PATH" "$generator" "$2"
}

run 0 "$work/allowed" || fail "failed where user namespaces work"
[ -z "$(ls -A "$work/allowed")" ] || fail "wrote drop-ins where user namespaces work"

run 1 "$work/refused" || fail "failed where user namespaces are refused"
for unit in tuxdrop-daemon tuxdrop-dbus-proxy tuxdrop-prepare; do
    conf=$work/refused/$unit.service.d/isolation.conf
    [ -f "$conf" ] || fail "no $unit.service.d/isolation.conf"
    # The drop-in replaces the installed one: nothing of it may come back.
    if grep -v '^#' "$conf" | grep -Eq 'Private|Protect|Bind|TemporaryFileSystem'; then
        fail "$unit's isolation.conf still asks for a namespace"
    fi
done
grep -qx 'Environment=TUXDROP_SANDBOX=reduced' "$work/refused/tuxdrop-daemon.service.d/isolation.conf" \
    || fail "the daemon isn't told its sandbox is reduced"
for unit in tuxdrop-dbus-proxy tuxdrop-prepare; do
    if grep -q TUXDROP_SANDBOX "$work/refused/$unit.service.d/isolation.conf"; then
        fail "$unit is given the daemon's setting"
    fi
done

if "$generator" 2>/dev/null; then
    fail "ran without an output directory"
fi
