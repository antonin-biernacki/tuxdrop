# Architecture

OwlyPost is a GNOME integration on top of [owly](https://github.com/t4t5/owly).
It does not implement AWDL or the AirDrop protocol itself.

## Components

| Component | Language | Runs as | Role |
|---|---|---|---|
| `owlyd` (from owly, unmodified) | Rust | System service, root with `CAP_NET_ADMIN` and `CAP_NET_RAW` | Takes the Wi-Fi card, runs AWDL, creates `awdl0`, gives the card back |
| Session daemon (`daemon/`) | Rust, on the `owly-airdrop` library | systemd user service | Receiving, sending, discovery, pending requests, writing files |
| GNOME Shell extension (`shell-extension/`) | GJS | Inside GNOME Shell | Quick Settings toggle, notifications, preferences |
| Receiver picker (`window/`, version 0.4) | Rust, GTK4 and libadwaita | User application | Lists nearby devices, sends, shows progress |
| Nautilus extension (`nautilus/`, version 0.4) | Python, `nautilus-python` | Inside Nautilus | "Send with AirDrop" entry, opens the receiver picker |

```text
GNOME Shell extension --+
Receiver picker --------+-- session D-Bus --> session daemon -- system D-Bus --> owlyd --> Wi-Fi card
Nautilus extension -> receiver picker              |
                                                   +-- HTTPS over awdl0 --> iPhone, iPad, Mac
```

Settings are stored in GSettings and read by both the daemon and the extension.

## Starting the daemon

The daemon is a `systemd --user` service (`owlypost-daemon.service`) started by D-Bus activation: the first call to its name starts it. The unit has no `[Install]` section. Logs go to the journal:

```bash
journalctl --user -u owlypost-daemon
```

The log level is set with `OWLYPOST_LOG`, in `tracing` syntax (`debug`, `owlypost_daemon=trace`).

## Why a separate daemon

A GNOME Shell extension runs inside the desktop process. Network code that parses data sent by strangers does not belong there. The daemon also works without the extension, and can be driven with `busctl`.

The daemon only talks to `owlyd` through its versioned D-Bus API, `io.github.t4t5.Owly.Radio1` (`Probe`, `Acquire`, `Release`). All use of `owly-airdrop` goes through a thin internal layer, so replacing owly would only touch that layer. The owly dependency is pinned to a commit.

## Session D-Bus API (draft)

Name and object path come from `identifiers.env`.

- Methods: `SetVisible(duration)` (0 means until turned off), `Stop()`, `Browse(duration)`, `Send(files, receiver) -> transfer`, `Cancel(transfer)`, `Answer(request, accept)`.
- Signals: `PeerFound`, `PeerLost`, `IncomingRequest(request, sender, files, thumbnail)`, `TransferProgress`, `TransferDone`, `TransferFailed`.
- Properties: `State`, `VisibleUntil`, `Compatibility` (taken from `Probe()` in `owlyd`).

This API is internal to the project and may change before 1.0.

## Security

- Incoming requests need an explicit answer by default. There is no automatic acceptance for everyone.
- Incoming data is parsed in the session daemon, with the user's rights, never in GNOME Shell and never as root. The user service is sandboxed by systemd, with write access limited to the download folder.
- Archives are extracted without absolute paths, `..` components or symbolic links, with limits on size and file count (done by `owly-airdrop`).
- Visibility is limited in time by default, and an icon in the top bar shows it while it is on.
- No telemetry. Logs stay local and never contain file contents.

## Identifiers

Every public identifier (D-Bus name, application ID, GSettings schema, extension UUID) is derived from `identifiers.env`. Meson reads it at configure time and `common/build.rs` reads it when building the Rust crates.
