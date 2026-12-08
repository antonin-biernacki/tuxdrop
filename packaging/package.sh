#!/bin/sh
# Builds TuxDrop as a .deb for Debian and Ubuntu, an .rpm for Fedora or a
# package for Arch Linux, from this checkout, without root. The CI builds
# them for each pull request and release (.github/workflows/packages.yml).
#
#   packaging/package.sh deb|rpm|arch
#
# The packages land in OUT ($PWD by default): for rpm, the source package
# too. rpm and arch build from the committed tree (git archive), with
# packaging/rpm/tuxdrop.spec or packaging/arch/PKGBUILD; arch doesn't
# check that owly is installed. deb builds the working tree with Meson,
# stages it and packs it with dpkg-deb. They need what building needs (see
# docs/development.md), and dpkg-dev, rpm-build or base-devel.
set -eu
umask 022

ROOT=$(cd "$(dirname "$0")/.." && pwd)
FORMAT=${1:-}
case "$FORMAT" in
    deb | rpm | arch) ;;
    *)
        echo "usage: packaging/package.sh deb|rpm|arch" >&2
        exit 2
        ;;
esac
OUT=${OUT:-$PWD}
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)

VERSION=$(sed -n "s/^  version: '\(.*\)',$/\1/p" "$ROOT/meson.build")
[ -n "$VERSION" ] || { echo "packaging/package.sh: no version in meson.build" >&2; exit 1; }
# The packaging's own revision, for a change to the packaging alone.
RELEASE=1

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

if [ "$FORMAT" = rpm ]; then
    mkdir -p "$WORK/rpmbuild/SOURCES"
    git -C "$ROOT" archive --format=tar.gz --prefix="tuxdrop-$VERSION/" \
        -o "$WORK/rpmbuild/SOURCES/tuxdrop-$VERSION.tar.gz" HEAD
    rpmbuild -ba --define "_topdir $WORK/rpmbuild" "$ROOT/packaging/rpm/tuxdrop.spec"
    for pkg in "$WORK"/rpmbuild/RPMS/*/*.rpm "$WORK"/rpmbuild/SRPMS/*.rpm; do
        cp "$pkg" "$OUT/"
        echo "built $OUT/$(basename "$pkg")"
    done
    exit 0
fi

if [ "$FORMAT" = arch ]; then
    # makepkg takes the archive in place of the release's, whose checksum
    # it can't know.
    cp "$ROOT/packaging/arch/PKGBUILD" "$WORK/"
    git -C "$ROOT" archive --format=tar.gz --prefix="tuxdrop-$VERSION/" \
        -o "$WORK/tuxdrop-$VERSION.tar.gz" HEAD
    (cd "$WORK" && PKGDEST=$OUT makepkg --force --nodeps --skipchecksums)
    exit 0
fi

STAGE=$WORK/root
meson setup "$WORK/build" "$ROOT" --prefix=/usr --buildtype=release
meson compile -C "$WORK/build"
meson install -C "$WORK/build" --destdir "$STAGE" --no-rebuild
BINARIES="$STAGE/usr/bin/tuxdrop $STAGE/usr/libexec/tuxdrop-daemon $STAGE/usr/libexec/tuxdrop-window"
# shellcheck disable=SC2086 # BINARIES is a list.
strip --strip-unneeded $BINARIES

# Debian keeps a package's license as its copyright file.
install -d "$STAGE/usr/share/doc/tuxdrop"
install -m 644 "$ROOT/LICENSE" "$STAGE/usr/share/doc/tuxdrop/copyright"

# The libraries the binaries link, as dpkg-shlibdeps finds them. It wants a
# debian/control to read, with only the source stanza, and DEBIAN/ to tell
# where the package's root is.
install -d "$STAGE/DEBIAN"
mkdir "$WORK/debian"
printf 'Source: tuxdrop\n\nPackage: tuxdrop\nArchitecture: any\n' > "$WORK/debian/control"
# shellcheck disable=SC2086 # BINARIES is a list.
SHLIBS=$(cd "$WORK" && dpkg-shlibdeps -O $BINARIES | sed -n 's/^shlibs:Depends=//p')
[ -n "$SHLIBS" ] || { echo "packaging/package.sh: dpkg-shlibdeps found no libraries" >&2; exit 1; }

# Besides the libraries, as in packaging/rpm/tuxdrop.spec: owly, which
# lends the radio; xdg-dbus-proxy, through which the daemon reaches D-Bus;
# the session bus run by systemd, which starts the daemon. Recommended:
# the entry in Files, and Bluetooth, to send.
ARCH=$(dpkg --print-architecture)
cat > "$STAGE/DEBIAN/control" <<CONTROL
Package: tuxdrop
Version: $VERSION-$RELEASE
Architecture: $ARCH
Maintainer: Antonin Biernacki <283715694+antonin-biernacki@users.noreply.github.com>
Installed-Size: $(du -sk --exclude=DEBIAN "$STAGE" | cut -f1)
Depends: $SHLIBS, owly (>= 0.5.0), xdg-dbus-proxy, gnome-shell (>= 48), dbus-user-session
Recommends: python3-nautilus, bluez
Section: net
Priority: optional
Homepage: https://github.com/antonin-biernacki/tuxdrop
Description: Send and receive files with Apple devices on GNOME
 TuxDrop sends and receives files between GNOME and nearby iPhones, iPads
 and Macs, AirDrop compatible, on top of owly. It adds a toggle to Quick
 Settings, an entry in Files, notifications to accept or decline, and the
 tuxdrop command.
CONTROL

# Files in /etc are configuration files, which dpkg keeps if they were
# changed.
(cd "$STAGE" && find etc -type f | sed 's|^|/|') > "$STAGE/DEBIAN/conffiles"

# Fedora's systemd reloads the users' service managers when a package
# installs or removes user units; Debian's doesn't. Without it,
# tuxdrop-generator would run only once the session's manager restarts, which
# logging out and back in doesn't always do: where user namespaces are
# refused, as on Ubuntu, the services would fail until then. Nothing to do
# without systemd, as in a container.
for script in postinst postrm; do
    cat > "$STAGE/DEBIAN/$script" <<'SCRIPT'
#!/bin/sh
set -e
if [ -d /run/systemd/system ]; then
    SYSTEMD_BUS_TIMEOUT=15s systemctl reload 'user@*.service' || true
fi
SCRIPT
    chmod 755 "$STAGE/DEBIAN/$script"
done

PKG=$OUT/tuxdrop_$VERSION-${RELEASE}_$ARCH.deb
dpkg-deb --root-owner-group -Zxz --build "$STAGE" "$PKG" > /dev/null
echo "built $PKG"
