#!/bin/sh
# Checks that Cargo.toml, the RPM's spec, Arch's PKGBUILD and the README
# give the version meson.build does, so that a release changes all five.
# Usage: check-version.sh <version> <Cargo.toml> <tuxdrop.spec> <PKGBUILD> <README.md>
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
# The README's version and its download links, packages' names included.
readme=$(grep -o -e 'Version [0-9][^<]*' -e 'download/v[^/]*/tuxdrop[-_][0-9][^-_]*' "$5" |
    sed -e 's/^Version //' -e 's|^download/v\([^/]*\)/tuxdrop[-_]\(.*\)$|\1 \2|' | tr ' ' '\n' | sort -u)
if [ "$readme" != "$version" ]; then
    echo "$5 gives version $(echo "$readme" | tr '\n' ' ')instead of $version" >&2
    status=1
fi
exit $status
