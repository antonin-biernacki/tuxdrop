#!/bin/sh
# Checks that Cargo.toml, the RPM's spec and Arch's PKGBUILD give the
# version meson.build does, so that a release changes all four.
# Usage: check-version.sh <version> <Cargo.toml> <tuxdrop.spec> <PKGBUILD>
set -eu

version=$1
cargo=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' "$2")
spec=$(sed -n 's/^Version: *\(.*\)$/\1/p' "$3")
pkgbuild=$(sed -n 's/^pkgver=\(.*\)$/\1/p' "$4")
status=0
if [ "$cargo" != "$version" ]; then
    echo "$2 gives version $cargo, meson.build $version" >&2
    status=1
fi
if [ "$spec" != "$version" ]; then
    echo "$3 gives version $spec, meson.build $version" >&2
    status=1
fi
if [ "$pkgbuild" != "$version" ]; then
    echo "$4 gives version $pkgbuild, meson.build $version" >&2
    status=1
fi
exit $status
