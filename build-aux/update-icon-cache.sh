#!/bin/sh
# Refreshes the icon cache of the theme the icons were installed into, if it
# has one: a cache older than the icons hides them, as on Arch Linux. None is
# created where there is none, since it would then hide the icons other
# programs install there later.
# Usage: update-icon-cache.sh <theme-dir>
set -eu

theme=$1
[ -f "$theme/icon-theme.cache" ] || exit 0
for tool in gtk4-update-icon-cache gtk-update-icon-cache; do
    if command -v "$tool" >/dev/null 2>&1; then
        exec "$tool" -q -t -f "$theme"
    fi
done
echo "Could not refresh the icon cache of $theme: run gtk-update-icon-cache -f $theme" >&2
