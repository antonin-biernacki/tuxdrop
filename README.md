# TuxDrop

<img src="data/icons/tuxdrop.svg" width="96" alt="TuxDrop logo: a phone and a laptop, linked by an arc with an arrow at each end">

TuxDrop brings AirDrop-compatible file sharing to the GNOME desktop. It adds a Quick Settings toggle to become visible, a "Send with TuxDrop" entry in Nautilus and notifications to accept incoming files, on top of [owly](https://github.com/t4t5/owly).

**Status: pre-alpha.** Receiving from an iPhone works from the GNOME desktop, with a Quick Settings toggle and notifications. Sending works from Nautilus and from the terminal. Settings are in a window opened from the toggle's menu. The interface is in English and French. See the [roadmap](docs/roadmap.md).

TuxDrop is not affiliated with, authorized or endorsed by Apple Inc. AirDrop and Apple are trademarks of Apple Inc., registered in the U.S. and other countries. The name is only used to describe compatibility.

## Requirements

- A Wi-Fi card supported by owly. See the [list of tested cards](https://github.com/t4t5/owly#supported-hardware) and check yours with `owly doctor`.
- [owly](https://github.com/t4t5/owly) installed, with its `owlyd` system service.
- GNOME 49, 50 or 51.
- `xdg-dbus-proxy`, which filters the daemon's access to D-Bus (installed with Flatpak; `sudo dnf install xdg-dbus-proxy` on Fedora).
- For the Nautilus entry: `nautilus-python` (`sudo dnf install nautilus-python` on Fedora).
- To build: Rust 1.88 or later, Meson 1.4 or later, Ninja, and the development files of GTK 4.12 and libadwaita 1.6 or later (`gtk4-devel` and `libadwaita-devel` on Fedora).

## Installation

There is no package yet. To build and install from source:

```bash
git clone https://github.com/antonin-biernacki/tuxdrop.git
cd tuxdrop
meson setup build --prefix=/usr --buildtype=release
meson compile -C build
meson test -C build
sudo meson install -C build
```

To uninstall, first turn off "Show in the Files Sidebar" in the settings, which removes TuxDrop's bookmark, then run `sudo ninja -C build uninstall`. Received files stay in their folder.

## Usage

To receive, turn on the TuxDrop toggle in Quick Settings. The computer is then listed on nearby iPhones, under GNOME's device name or the name set in the settings, for 10 minutes or until turned off, as picked in the toggle's menu. Each incoming request shows a notification with Decline and Accept, and received files go to `~/TuxDrop`, or to the folder set in the settings ("TuxDrop Settings" at the bottom of the menu), which is bookmarked in the sidebar of Files. When visibility can't work, the toggle's menu says why.

To send, right-click files in Files (Nautilus) and pick "Send with TuxDrop". A window lists the devices nearby as they answer: click one, then the window shows whether it was accepted and sent. Nautilus loads the entry once restarted, for example with `nautilus -q`.

From the terminal:

```bash
tuxdrop send photo.jpg                   # choose the device with the arrow keys and Enter
tuxdrop send --to "iPhone A12" photo.jpg # for scripts: the exit status tells the outcome
tuxdrop devices                          # the devices nearby, by the name --to expects
tuxdrop visible --for 30m                # become visible; tuxdrop stop to stop
tuxdrop status
```

`tuxdrop send --help` lists the exit statuses. The device has to be unlocked, with its screen on, and AirDrop set to Everyone for 10 Minutes.

To try every part by hand, see [docs/testing.md](docs/testing.md). To install from a checkout, see [docs/development.md](docs/development.md). When something goes wrong, see [docs/troubleshooting.md](docs/troubleshooting.md).

## Architecture

| Component | Role |
|---|---|
| `owlyd`, from owly | System service that runs AWDL on the Wi-Fi card |
| Session daemon (Rust) | Receives, sends and discovers devices, exposes a session D-Bus API |
| GNOME Shell extension (GJS) | Quick Settings toggle, notifications and settings window |
| Receiver picker (Rust, GTK4), Nautilus extension (Python) | Sending from the file manager |
| `tuxdrop` command (Rust) | Sending and visibility from the terminal |

The code that parses incoming data runs in the session daemon, outside GNOME Shell and without root rights. Details are in [docs/architecture.md](docs/architecture.md).

## Acknowledgements

- [owly](https://github.com/t4t5/owly), which does all the AWDL and AirDrop work that TuxDrop builds on.
- [OWL](https://github.com/seemoo-lab/owl) and [OpenDrop](https://github.com/seemoo-lab/opendrop), by the Secure Mobile Networking Lab at TU Darmstadt, the first open implementations of AWDL and AirDrop.
- [awdl-linux-poc](https://github.com/antonin-biernacki/awdl-linux-poc), the proof of concept this project started from.

## License

[MIT](LICENSE)
