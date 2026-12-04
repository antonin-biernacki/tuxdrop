#!/bin/sh
# Checks that Cargo.toml and the RPM's spec give the version meson.build
# does, so that a release changes all three.
# Usage: check-version.sh <version> <Cargo.toml> <tuxdrop.spec>
set -eu

version=$1
cargo=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' "$2")
spec=$(sed -n 's/^Version: *\(.*\)$/\1/p' "$3")
status=0
if [ "$cargo" != "$version" ]; then
    echo "$2 gives version $cargo, meson.build $version" >&2
    status=1
fi
if [ "$spec" != "$version" ]; then
    echo "$3 gives version $spec, meson.build $version" >&2
    status=1
fi
exit $status
