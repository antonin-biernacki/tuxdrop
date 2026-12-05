# TuxDrop

<img src="data/icons/tuxdrop.svg" width="96" alt="TuxDrop logo: a dot sending waves along the diagonal, in blue on a light tile">

Share files between GNOME and nearby iPhones and iPads, with AirDrop-compatible wireless sharing. TuxDrop adds a Quick Settings toggle, notifications to accept incoming files and a "Send with TuxDrop" entry in Files, on top of [owly](https://github.com/t4t5/owly), which runs the wireless protocols. See [compatibility](docs/compatibility.md) for the hardware and systems it works on.

**Status: beta.** Receiving and sending work with an iPhone, from the desktop and from the terminal. There is no package yet: TuxDrop is built from source.

TuxDrop is not affiliated with, authorized or endorsed by Apple Inc. AirDrop and Apple are trademarks of Apple Inc., registered in the U.S. and other countries. The name is only used to describe compatibility.

## What it does

### Become visible

![The TuxDrop menu in Quick Settings](docs/screenshots/quick-settings-menu.png)

The TuxDrop toggle in Quick Settings makes the computer visible to nearby iPhones and iPads, for 10 minutes or until turned off. An icon in the top bar shows it while it lasts. When visibility can't work, for example without a supported Wi-Fi card, the menu says why in one sentence.

### Receive

![A notification asking to accept a file](docs/screenshots/request.png)

Each incoming request shows a notification with the sender's name, what it offers and its size, and Decline and Accept. Nothing is received without an answer. Files go to `~/TuxDrop`, bookmarked in the sidebar of Files, and links can be opened from the notification.

### Send

![The "Send with TuxDrop" entry in the right-click menu of Files](docs/screenshots/nautilus.png)

![The send window listing a nearby iPhone](docs/screenshots/picker.png)

Right-click files in Files and pick "Send with TuxDrop". A window lists the devices nearby as they answer: click one, and it shows whether the files were accepted and sent. The same works from the terminal with `tuxdrop send`.

### Settings

"TuxDrop Settings", at the bottom of the menu, sets the name nearby devices show and the receive folder, and shows the Wi-Fi card in use. The interface is in English and French.

## Requirements

- A Wi-Fi card supported by owly, checked with `owly doctor`. See [compatibility](docs/compatibility.md).
- [owly](https://github.com/t4t5/owly) installed, with its `owlyd` system service.
- GNOME 48, 49, 50 or 51.
- Bluetooth, to send: it wakes the iPhone up.
- `xdg-dbus-proxy`, which filters the daemon's access to D-Bus (installed with Flatpak; `sudo dnf install xdg-dbus-proxy` on Fedora). The packages install it.
- For the entry in Files: `nautilus-python` (`sudo dnf install nautilus-python` on Fedora). The packages install it too.
- To build: Rust 1.92 or later, Meson 1.4 or later, Ninja, and the development files of GTK 4.12 and libadwaita 1.6 or later (`gtk4-devel` and `libadwaita-devel` on Fedora).

## Installation

### From the packages

From version 0.6.0, each [release](https://github.com/antonin-biernacki/tuxdrop/releases) has a `.deb` for Debian 13 and Ubuntu 26.04 or later, and an `.rpm` for Fedora 44 or later. They install what TuxDrop needs, except owly: download its package from [its releases](https://github.com/t4t5/owly/releases) too, then install both:

```bash
# Debian and Ubuntu
sudo apt install ./owly_*.deb ./tuxdrop_*.deb
# Fedora
sudo dnf install ./owly-*.rpm ./tuxdrop-*.rpm
```

On Arch Linux, owly is in the AUR. TuxDrop isn't yet: install what building needs, build its package from the source, then install it:

```bash
sudo pacman -S --needed meson cargo gettext desktop-file-utils
git clone https://github.com/antonin-biernacki/tuxdrop.git
cd tuxdrop
packaging/package.sh arch
sudo pacman -U ./tuxdrop-*.pkg.tar.zst
```

### From source

```bash
git clone https://github.com/antonin-biernacki/tuxdrop.git
cd tuxdrop
meson setup build --prefix=/usr --buildtype=release
meson compile -C build
sudo meson install -C build
systemctl --user daemon-reload
```

The last command lets TuxDrop fit its sandbox to the system, as the packages do when installed: logging out and back in doesn't always do it.

Either way, log out and back in afterwards, so that GNOME Shell loads the extension, and turn it on in the Extensions app. Files loads its entry once restarted, for example with `nautilus -q`.

If `owly doctor` says `regdom 00`, the Wi-Fi card doesn't know its country, and the iPhone may not see the computer. Set it in `/etc/owly/radio.toml` with your country's two-letter code, for example `country = "FR"`, then run `sudo systemctl restart owlyd`. Create the file if it doesn't exist. See [troubleshooting](docs/troubleshooting.md#the-iphone-doesnt-see-the-computer).

To uninstall, first turn off "Show in the Files Sidebar" in the settings, which removes TuxDrop's bookmark, then remove the package (`sudo apt remove tuxdrop`, `sudo dnf remove tuxdrop` or `sudo pacman -R tuxdrop`), or run `sudo ninja -C build uninstall` when installed from source. Received files stay in their folder.

## Usage

The iPhone or iPad must be unlocked, with its screen on, and AirDrop set to "Everyone for 10 Minutes".

To receive, turn on the TuxDrop toggle in Quick Settings, then send from the iPhone's share sheet. To send, right-click files in Files and pick "Send with TuxDrop".

From the terminal:

```bash
# Send files, choosing the device in a list with the arrow keys and Enter
tuxdrop send photo.jpg notes.pdf
# Send to the device with this exact name, without a list (for scripts)
tuxdrop send --to "My iPhone" photo.jpg
# List the devices nearby, by the name --to expects
tuxdrop devices
# Become visible for 10 minutes, as in Quick Settings
tuxdrop visible
# Become visible for 30 minutes (90s, 10m, 1h...)
tuxdrop visible --for 30m
# Stay visible until tuxdrop stop
tuxdrop visible --until-off
# Stop being visible
tuxdrop stop
# Say whether TuxDrop can work, and whether the computer is visible
tuxdrop status
# Don't ask before turning off Wi-Fi (send, devices and visible)
tuxdrop send --yes photo.jpg
# Help on a command, with the exit statuses of send
tuxdrop send --help
```

When something goes wrong, see [troubleshooting](docs/troubleshooting.md). How TuxDrop works, its security and how to work on it are in [docs](docs/).

## Limitations

- Built-in Wi-Fi cards often either turn Wi-Fi off while TuxDrop uses them, or work only when the Wi-Fi network is on channel 6, 44 or 149, and can be slow. A USB adapter supported by owly avoids this.
- Apple devices must be set to "Everyone for 10 Minutes": "Contacts Only" needs an identity signed by Apple.
- Only files can be sent, not folders.
- Photos and videos arrive in the most compatible formats (JPEG, H.264), not as originals (HEIC, HEVC).
- No transfer progress, and no preview of the photo in the request.
- Transfers run at about 0.5 to 1 MB/s with a USB adapter.
- The daemon that handles data from nearby devices is sandboxed, but some risks remain: see [security](docs/security-model.md).

## Contributing

Any contribution is welcome, through issues or pull requests.

## License

[MIT](LICENSE)
