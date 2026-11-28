# OwlyPost

OwlyPost brings AirDrop-compatible file sharing to the GNOME desktop. It adds a Quick Settings toggle to become visible, a "Send with OwlyPost" entry in Nautilus and notifications to accept incoming files, on top of [owly](https://github.com/t4t5/owly).

**Status: pre-alpha.** Receiving from an iPhone works from the GNOME desktop: a Quick Settings toggle and notifications. Sending works in the session daemon, but has no user interface yet: it is driven with `busctl`. See the [roadmap](docs/roadmap.md).

OwlyPost is not affiliated with, authorized or endorsed by Apple Inc. AirDrop and Apple are trademarks of Apple Inc., registered in the U.S. and other countries. The name is only used to describe compatibility.

## Requirements

- A Wi-Fi card supported by owly. See the [list of tested cards](https://github.com/t4t5/owly#supported-hardware) and check yours with `owly doctor`.
- [owly](https://github.com/t4t5/owly) installed, with its `owlyd` system service.
- GNOME 49, 50 or 51.
- To build: Rust 1.88 or later, Meson 1.4 or later, Ninja.

## Installation

There is no package yet. To build and install from source:

```bash
git clone https://github.com/antonin-biernacki/owlypost.git
cd owlypost
meson setup build --prefix=/usr --buildtype=release
meson compile -C build
meson test -C build
sudo meson install -C build
```

## Usage

To receive, turn on the OwlyPost toggle in Quick Settings. The computer is then listed on nearby iPhones, under GNOME's device name, for 10 minutes or until turned off, as picked in the toggle's menu. Each incoming request shows a notification with Decline and Accept, and received files go to `~/OwlyPost`. When visibility can't work, the toggle's menu says why.

Sending from the desktop arrives in version 0.4. Meanwhile, the daemon can send with `busctl`: see [docs/testing.md](docs/testing.md). To install from a checkout and try the extension, see [docs/development.md](docs/development.md). When something goes wrong, see [docs/troubleshooting.md](docs/troubleshooting.md).

## Architecture

| Component | Role |
|---|---|
| `owlyd`, from owly | System service that runs AWDL on the Wi-Fi card |
| Session daemon (Rust) | Receives, sends and discovers devices, exposes a session D-Bus API |
| GNOME Shell extension (GJS) | Quick Settings toggle and notifications |
| Receiver picker (Rust, GTK4), Nautilus extension (Python) | Sending from the file manager |

The code that parses incoming data runs in the session daemon, outside GNOME Shell and without root rights. Details are in [docs/architecture.md](docs/architecture.md).

## Acknowledgements

- [owly](https://github.com/t4t5/owly), which does all the AWDL and AirDrop work that OwlyPost builds on.
- [OWL](https://github.com/seemoo-lab/owl) and [OpenDrop](https://github.com/seemoo-lab/opendrop), by the Secure Mobile Networking Lab at TU Darmstadt, the first open implementations of AWDL and AirDrop.
- [omdrop-plugin](https://github.com/netmojo-systems/omdrop-plugin), the same idea for Omarchy.
- [Fdrop](https://github.com/Konstiu/Fdrop), an earlier GTK4 interface.
- [awdl-linux-poc](https://github.com/antonin-biernacki/awdl-linux-poc), the proof of concept this project started from.

## License

[MIT](LICENSE)
