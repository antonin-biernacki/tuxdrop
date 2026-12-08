# TuxDrop's RPM, for Fedora. packaging/package.sh rpm builds it from this
# checkout; the CI builds it for each pull request and release
# (.github/workflows/packages.yml). Cargo downloads the crates while
# building, owly's from GitHub: the build needs the network.

# The binaries come from Cargo, whose debug information isn't split out.
%global debug_package %{nil}
# The date of the files is the build's: CHANGELOG.md has the changes.
%global source_date_epoch_from_changelog 0

%global app_id io.github.antonin_biernacki.TuxDrop
%global extension_uuid tuxdrop@antonin-biernacki.github.io

Name:           tuxdrop
Version:        0.6.0
Release:        1%{?dist}
Summary:        Send and receive files with Apple devices on GNOME
License:        MIT
URL:            https://github.com/antonin-biernacki/tuxdrop
Source0:        %{url}/archive/v%{version}/%{name}-%{version}.tar.gz

BuildRequires:  cargo >= 1.92
BuildRequires:  rust >= 1.92
BuildRequires:  gcc
BuildRequires:  meson >= 1.4
BuildRequires:  gettext
BuildRequires:  desktop-file-utils
BuildRequires:  pkgconfig(gtk4) >= 4.12
BuildRequires:  pkgconfig(libadwaita-1) >= 1.6
BuildRequires:  systemd-rpm-macros

# The radio, which owlyd lends to the daemon.
Requires:       owly >= 0.5.0
# The daemon reaches D-Bus only through it.
Requires:       xdg-dbus-proxy
Requires:       gnome-shell >= 48
Requires:       hicolor-icon-theme
# The entry in Files, and sending, which wakes the iPhone up over Bluetooth.
Recommends:     nautilus-python
Recommends:     bluez

%description
TuxDrop sends and receives files between GNOME and nearby iPhones, iPads
and Macs, AirDrop compatible, on top of owly. It adds a toggle to Quick
Settings, an entry in Files, notifications to accept or decline, and the
tuxdrop command.

%prep
%autosetup

%build
%meson
%meson_build

# The tests need cargo test, which the CI runs apart.

%install
%meson_install
%find_lang %{name}

%files -f %{name}.lang
%license LICENSE
%doc README.md CHANGELOG.md
%{_bindir}/tuxdrop
%{_libexecdir}/tuxdrop-daemon
%{_libexecdir}/tuxdrop-window
%{_userunitdir}/tuxdrop-daemon.service
%{_userunitdir}/tuxdrop-dbus-proxy.service
%{_userunitdir}/tuxdrop-prepare.service
%{_userunitdir}/tuxdrop-daemon.service.d/
%{_userunitdir}/tuxdrop-dbus-proxy.service.d/
%{_userunitdir}/tuxdrop-prepare.service.d/
%{_systemdusergeneratordir}/tuxdrop-generator
%{_datadir}/glib-2.0/schemas/%{app_id}.gschema.xml
%{_datadir}/dbus-1/services/%{app_id}.service
%{_datadir}/applications/%{app_id}.Send.desktop
%config(noreplace) %{_sysconfdir}/xdg/autostart/%{app_id}.Enable.desktop
%{_datadir}/icons/hicolor/scalable/apps/%{app_id}.svg
%{_datadir}/icons/hicolor/symbolic/apps/%{app_id}-*symbolic.svg
%{_datadir}/icons/hicolor/scalable/places/%{app_id}-folder.svg
%{_datadir}/gnome-shell/extensions/%{extension_uuid}/
# nautilus-python is only recommended: its folders are ours too.
%dir %{_datadir}/nautilus-python
%dir %{_datadir}/nautilus-python/extensions
%{_datadir}/nautilus-python/extensions/tuxdrop.py
