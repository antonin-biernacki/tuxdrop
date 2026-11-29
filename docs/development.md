# Development

How to build TuxDrop, install it in your home directory and try the GNOME Shell extension without logging out. For driving the daemon by hand, see [testing.md](testing.md).

## Requirements

- Rust 1.88 or later, Meson 1.4 or later, Ninja, Node.js and npm (to lint the extension).
- GTK 4.12 and libadwaita 1.6 or later, with their development files: `sudo dnf install gtk4-devel libadwaita-devel` on Fedora.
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
| systemd user services | `~/.local/share/systemd/user/`: `tuxdrop-daemon.service`, and `tuxdrop-dbus-proxy.service` and `tuxdrop-prepare.service`, started with it |
| D-Bus activation file | `~/.local/share/dbus-1/services/` |
| GSettings schema | `~/.local/share/glib-2.0/schemas/`, compiled by `meson install` |
| GNOME Shell extension | `~/.local/share/gnome-shell/extensions/tuxdrop@antonin-biernacki.github.io/` |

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
