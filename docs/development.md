# Development

How to build TuxDrop, install it in your home directory and try the GNOME Shell extension without logging out.

## Requirements

- Rust 1.92 or later, Meson 1.4 or later, Ninja, gettext, Node.js and npm (to lint the extension).
- GTK 4.14 and libadwaita 1.6 or later, with their development files: `sudo dnf install gtk4-devel libadwaita-devel` on Fedora.
- On Fedora, `mutter-devkit` to run GNOME Shell in a window: `sudo dnf install meson mutter-devkit`.
- owly installed, with its `owlyd` service.
- `xdg-dbus-proxy`, installed with Flatpak.

## Install in your home directory

```bash
meson setup build --prefix="$HOME/.local" --buildtype=release
meson install -C build
systemctl --user daemon-reload
```

This installs:

| File | Where |
|---|---|
| Daemon | `~/.local/libexec/tuxdrop-daemon` |
| `tuxdrop` command | `~/.local/bin/tuxdrop` |
| Nautilus extension | `~/.local/share/nautilus-python/extensions/tuxdrop.py`, loaded by Nautilus at start: run `nautilus -q`, then open Files again |
| Receiver picker | `~/.local/libexec/tuxdrop-window`, and `~/.local/share/applications/io.github.antonin_biernacki.TuxDrop.Send.desktop` |
| systemd user services | `~/.local/share/systemd/user/`: `tuxdrop-daemon.service`, and `tuxdrop-dbus-proxy.service` and `tuxdrop-prepare.service`, started with it, each with the part of its sandbox that needs a user namespace in `<unit>.service.d/isolation.conf` |
| Autostart file | `~/.local/etc/xdg/autostart/io.github.antonin_biernacki.TuxDrop.Enable.desktop`, which GNOME doesn't read there: turn the extension on with `gnome-extensions enable tuxdrop@antonin-biernacki.github.io` after logging in again |
| D-Bus activation file | `~/.local/share/dbus-1/services/` |
| GSettings schema | `~/.local/share/glib-2.0/schemas/`, compiled by `meson install` |
| GNOME Shell extension | `~/.local/share/gnome-shell/extensions/tuxdrop@antonin-biernacki.github.io/`, with `locale` linking to the translations |
| Translations | `~/.local/share/locale/<language>/LC_MESSAGES/tuxdrop.mo` |

`tuxdrop-generator`, which picks the [reduced sandbox](security-model.md#reduced-sandbox) where the system refuses user namespaces, is installed only with the `/usr` or `/usr/local` prefix: systemd doesn't look for generators in the home directory. On such a system, as Ubuntu, install with `--prefix=/usr/local` instead, or the services won't start.

The first D-Bus call to the daemon's name starts it. Its logs are in `journalctl --user -u tuxdrop-daemon`. After a change, run `meson install -C build` again, then `systemctl --user restart tuxdrop-daemon` for the daemon.

## Try the extension in a window

On Wayland, GNOME Shell only loads a newly installed extension after logging out, and keeps the code of an extension once loaded. A nested GNOME Shell, in a window, picks up each change when it starts:

```bash
systemctl --user stop tuxdrop-daemon
dbus-run-session -- bash -c '
  gnome-shell --devkit &
  sleep 5
  gnome-extensions enable tuxdrop@antonin-biernacki.github.io
  wait'
```

The nested shell has a session bus of its own, so it starts a daemon of its own: the one of the desktop session is stopped first, so that both don't compete for the radio. Close the window to stop it. Enabling the extension there may not last in the desktop session: after logging in again, check it with `gnome-extensions info tuxdrop@antonin-biernacki.github.io`, and turn it on with `gnome-extensions enable` if needed.

JavaScript errors show in the terminal that started the nested shell. Before a commit, run the linter:

```bash
npm ci
npm run lint
```

## Tests

`meson test -C build` runs the Rust tests (`cargo test`) and checks the files around them: the settings' schema, the `.desktop` file, the Nautilus extension, the translations, the versions, `tuxdrop-generator` (with `unshare` replaced, for both answers of the system), and that no unit asks for a user namespace outside its `isolation.conf`. The CI also runs clippy, rustfmt, ESLint, shellcheck, a build with the oldest Rust supported, and the packages' checks.

What needs a real device is tried by hand: see [testing.md](testing.md).

## Build the packages

`packaging/package.sh` builds the `.deb` for Debian and Ubuntu, the `.rpm` for Fedora or the package for Arch Linux, without root, in the current directory (or in `OUT`):

```bash
packaging/package.sh deb    # needs dpkg-dev
packaging/package.sh rpm    # needs rpm-build; builds the last commit
packaging/package.sh arch   # needs base-devel; builds the last commit
```

The `.rpm` comes from `packaging/rpm/tuxdrop.spec`, and Arch's package from `packaging/arch/PKGBUILD`: both build from the source archive, as a build service such as COPR or the AUR would. The `.deb` packs a Meson install into `/usr`. All download the crates while building. A release changes the version in `meson.build`, `Cargo.toml`, the spec, the PKGBUILD and the README's download links: `meson test` checks they agree.

The CI (`.github/workflows/packages.yml`) builds them for each pull request, in Debian 13, Fedora 44 and Arch Linux containers, installs each with owly's package on Debian 13, Ubuntu 26.04, Fedora 44, Fedora 45 and Arch Linux (`packaging/check-package.sh`), checks what it installed, removes it and checks that nothing is left. For a published release, it attaches the `.deb`, the `.rpm` and Arch's package to it.

## Translations

The texts are written in English in the sources, and translated with gettext in one domain, `tuxdrop`, for every component. `po/` holds one `.po` file per language, listed in `po/LINGUAS`; `po/POTFILES` lists the source files with texts to translate. Meson builds and installs them.

| Component | Marks a text with |
|---|---|
| Rust (daemon, window, command) | `gettext("...")` and `ngettext(...)` from `tuxdrop_common::i18n`, and `n_("...")` for a constant, translated with `gettext` where it shows. Values go in named placeholders, `{name}`, replaced after translating |
| GNOME Shell extension | `_('...')` and `ngettext(...)` from GNOME Shell, with `%s` and `%d` |
| Nautilus extension | `_('...')` |

The command's help is set in `cli/src/main.rs` (`command`), not in doc comments, so that it can be translated. clap's own error messages stay in English.

After changing texts, update the template, then each translation, and fill in what is new or marked `fuzzy`:

```bash
meson compile -C build tuxdrop-pot
meson compile -C build tuxdrop-update-po
```

To add a language, add its code to `po/LINGUAS` and create its file from the template with `msginit -i po/tuxdrop.pot -o po/<language>.po -l <language>`. `meson test` checks each translation with `msgfmt --check`. To see the interface in a language, the daemon and GNOME Shell take it from the session: log out and in again after changing it.
