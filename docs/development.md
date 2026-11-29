# Development

How to build OwlyPost, install it in your home directory and try the GNOME Shell extension without logging out. For driving the daemon by hand, see [testing.md](testing.md).

## Requirements

- Rust 1.88 or later, Meson 1.4 or later, Ninja, Node.js and npm (to lint the extension).
- GTK 4.12 and libadwaita 1.6 or later, with their development files: `sudo dnf install gtk4-devel libadwaita-devel` on Fedora.
- On Fedora, `mutter-devkit` to run GNOME Shell in a window: `sudo dnf install meson mutter-devkit`.
- owly installed, with its `owlyd` service.

## Install in your home directory

```bash
meson setup build --prefix="$HOME/.local" --buildtype=release
meson install -C build
systemctl --user daemon-reload
```

This installs:

| File | Where |
|---|---|
| Daemon | `~/.local/libexec/owlypost-daemon` |
| `owlypost` command | `~/.local/bin/owlypost` |
| Nautilus extension | `~/.local/share/nautilus-python/extensions/owlypost.py`, loaded by Nautilus at start: run `nautilus -q`, then open Files again |
| Receiver picker | `~/.local/libexec/owlypost-window`, and `~/.local/share/applications/io.github.antonin_biernacki.OwlyPost.Send.desktop` |
| systemd user service | `~/.local/share/systemd/user/owlypost-daemon.service` |
| D-Bus activation file | `~/.local/share/dbus-1/services/` |
| GNOME Shell extension | `~/.local/share/gnome-shell/extensions/owlypost@antonin-biernacki.github.io/` |

The first D-Bus call to the daemon's name starts it. Its logs are in `journalctl --user -u owlypost-daemon`. After a change, run `meson install -C build` again, then `systemctl --user restart owlypost-daemon` for the daemon.

## Try the extension in a window

On Wayland, GNOME Shell only loads a newly installed extension after logging out, and keeps the code of an extension once loaded. A nested GNOME Shell, in a window, picks up each change when it starts:

```bash
systemctl --user stop owlypost-daemon
dbus-run-session -- bash -c '
  gnome-shell --devkit &
  sleep 5
  gnome-extensions enable owlypost@antonin-biernacki.github.io
  wait'
```

The nested shell has a session bus of its own, so it starts a daemon of its own: the one of the desktop session is stopped first, so that both don't compete for the radio. Close the window to stop it. Enabling the extension there may not last in the desktop session: after logging in again, check it with `gnome-extensions info owlypost@antonin-biernacki.github.io`, and turn it on with `gnome-extensions enable` if needed.

JavaScript errors show in the terminal that started the nested shell. Before a commit, run the linter:

```bash
npm ci
npm run lint
```
