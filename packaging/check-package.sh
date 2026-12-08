#!/bin/sh
# Installs TuxDrop's package with owly's, checks what it installed, removes
# it and checks that nothing is left. For the CI, as root, in a container
# of the distribution (.github/workflows/packages.yml).
#
#   packaging/check-package.sh deb|rpm|arch <owly package> <tuxdrop package>
set -eu

FORMAT=$1
OWLY=$2
PKG=$3
APP_ID=io.github.antonin_biernacki.TuxDrop
VERSION=$(sed -n "s/^  version: '\(.*\)',$/\1/p" "$(dirname "$0")/../meson.build")

fail() {
    echo "check-package.sh: $*" >&2
    exit 1
}

case "$FORMAT" in
    deb)
        apt-get update
        DEBIAN_FRONTEND=noninteractive apt-get install -y "$OWLY" "$PKG"
        files=$(dpkg -L tuxdrop)
        # Debian's systemd doesn't reload the sessions' managers itself, so
        # that tuxdrop-generator runs: the package does (packaging/package.sh).
        for script in postinst postrm; do
            dpkg-deb -I "$PKG" "$script" | grep -q "systemctl reload 'user@\*.service'" \
                || fail "the .deb's $script doesn't reload the sessions' service managers"
        done
        ;;
    rpm)
        dnf install -y "$OWLY" "$PKG"
        files=$(rpm -ql tuxdrop)
        ;;
    arch)
        pacman -U --noconfirm "$OWLY" "$PKG"
        files=$(pacman -Qlq tuxdrop)
        ;;
    *) fail "usage: check-package.sh deb|rpm|arch <owly package> <tuxdrop package>" ;;
esac

# The programs the units, the D-Bus activation file and the .desktop file
# start are there.
for unit in tuxdrop-daemon tuxdrop-dbus-proxy tuxdrop-prepare; do
    [ -f "/usr/lib/systemd/user/$unit.service" ] || fail "$unit.service is missing"
    [ -f "/usr/lib/systemd/user/$unit.service.d/isolation.conf" ] || fail "the isolation.conf of $unit is missing"
done
sed -n 's/^\(ExecStart\|ExecStartPost\|Exec\)=[-@!+:]*\([^ ]*\).*/\2/p' \
    /usr/lib/systemd/user/tuxdrop-*.service \
    "/usr/share/dbus-1/services/$APP_ID.service" \
    "/usr/share/applications/$APP_ID.Send.desktop" \
    "/etc/xdg/autostart/$APP_ID.Enable.desktop" | sort -u |
    while read -r program; do
        [ -x "$program" ] || fail "$program, started by a unit or a file, is missing"
    done

[ "$(tuxdrop --version)" = "tuxdrop $VERSION" ] || fail "tuxdrop --version says $(tuxdrop --version)"
gsettings list-keys "$APP_ID" > /dev/null || fail "the settings' schema isn't compiled"
grep -q '"uuid": "tuxdrop@antonin-biernacki.github.io"' \
    /usr/share/gnome-shell/extensions/tuxdrop@antonin-biernacki.github.io/metadata.json \
    || fail "the extension's metadata.json is missing"
# In the package, not on the disk: container images leave translations out.
echo "$files" | grep -qx /usr/share/locale/fr/LC_MESSAGES/tuxdrop.mo \
    || fail "the package has no French translation"

# The generator writes its drop-ins, or nothing where user namespaces work.
out=$(mktemp -d)
/usr/lib/systemd/user-generators/tuxdrop-generator "$out" || fail "tuxdrop-generator failed"
rm -rf "$out"

case "$FORMAT" in
    deb) apt-get purge -y tuxdrop ;;
    rpm) dnf remove -y tuxdrop ;;
    arch) pacman -R --noconfirm tuxdrop ;;
esac
left=$(for file in $files; do [ -f "$file" ] && echo "$file"; done || true)
[ -z "$left" ] || fail "left after removing the package: $left"
echo "check-package.sh: the $FORMAT package installs and removes cleanly"
