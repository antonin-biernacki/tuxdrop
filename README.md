<p align="center">
  <img src="data/icons/tuxdrop.svg" width="88" alt="TuxDrop logo: a dot sending waves along the diagonal, in blue on a light tile">
</p>

<h1 align="center">TuxDrop</h1>

<p align="center">
  Share files between GNOME and nearby iPhones and iPads, with AirDrop-compatible wireless sharing.<br>
  A Quick Settings toggle, notifications to accept incoming files and a "Send with TuxDrop" entry in Files,<br>
  on top of <a href="https://github.com/t4t5/owly">owly</a>, which runs the wireless protocols.
</p>

<p align="center">
  <b>Version 0.6.1</b>: download for
  <a href="https://github.com/antonin-biernacki/tuxdrop/releases/download/v0.6.1/tuxdrop-0.6.1-1.fc44.x86_64.rpm">Fedora</a>,
  <a href="https://github.com/antonin-biernacki/tuxdrop/releases/download/v0.6.1/tuxdrop_0.6.1-1_amd64.deb">Debian and Ubuntu</a>
  or <a href="https://github.com/antonin-biernacki/tuxdrop/releases/download/v0.6.1/tuxdrop-0.6.1-1-x86_64.pkg.tar.zst">Arch Linux</a>,
  with <a href="https://github.com/t4t5/owly/releases/latest">owly's package</a>
</p>

<p align="center">
  <a href="#installation">Installation</a> |
  <a href="#usage">Usage</a> |
  <a href="docs/troubleshooting.md">Troubleshooting</a> |
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

## What it does

<img src="docs/screenshots/quick-settings-menu.png" width="380" alt="The TuxDrop menu in Quick Settings">

The TuxDrop toggle in Quick Settings makes the computer visible to nearby iPhones and iPads, for 10 minutes or until turned off. When visibility can't work, for example without a supported Wi-Fi card, the menu says why in one sentence.

<img src="docs/screenshots/request.png" width="520" alt="A notification asking to accept a file">

Each incoming request shows a notification with the sender's name, what it offers and its size. Nothing is received without an answer, unless "Ask Before Receiving" is turned off in the settings, and then only while visible for 10 minutes. Files go to `~/TuxDrop`, bookmarked in the sidebar of Files.

<img src="docs/screenshots/nautilus.png" width="380" alt="The &quot;Send with TuxDrop&quot; entry in the right-click menu of Files"> <img src="docs/screenshots/picker.png" width="380" alt="The send window listing a nearby iPhone">

To send, right-click files in Files and pick "Send with TuxDrop", then click a device in the window, which shows what is sent at its top and the progress. "Send Clipboard", in the menu, sends what was copied last: files copied in Files, a screenshot, a link or a text. The same works from the terminal with `tuxdrop send`.

"TuxDrop Settings", at the bottom of the menu, sets the name nearby devices show and the receive folder. The interface is in English and French.

## What you need

- A Wi-Fi card supported by owly: see [compatibility](docs/compatibility.md). A USB adapter works best.
- GNOME 48, 49, 50 or 51.
- Bluetooth, to send: it wakes the iPhone up.

## Installation

TuxDrop needs owly, installed with it. From version 0.6.0, each release has packages for Fedora, Debian, Ubuntu and Arch Linux. Pick your system:

<details>
<summary>Fedora</summary>

Download the `.rpm` of [TuxDrop](https://github.com/antonin-biernacki/tuxdrop/releases/latest) and the one of [owly](https://github.com/t4t5/owly/releases/latest), then install both:

```bash
sudo dnf install ./owly-*.rpm ./tuxdrop-*.rpm
```

For Fedora 44 or later.

</details>

<details>
<summary>Debian and Ubuntu</summary>

Download the `.deb` of [TuxDrop](https://github.com/antonin-biernacki/tuxdrop/releases/latest) and the one of [owly](https://github.com/t4t5/owly/releases/latest), then install both:

```bash
sudo apt install ./owly_*.deb ./tuxdrop_*.deb
```

For Debian 13 and Ubuntu 26.04 or later.

</details>

<details>
<summary>Arch Linux</summary>

owly is in the AUR: install it with an AUR helper such as yay. Then download the `.pkg.tar.zst` of [TuxDrop](https://github.com/antonin-biernacki/tuxdrop/releases/latest) and install it:

```bash
yay -S owly
sudo pacman -U ./tuxdrop-*.pkg.tar.zst
```

Bluetooth isn't started after it is installed: `sudo systemctl enable --now bluetooth`.

</details>

<details>
<summary>From source</summary>

Install [owly](https://github.com/t4t5/owly#install), `xdg-dbus-proxy`, `nautilus-python` for the entry in Files, and what building needs: Rust 1.92 or later, Meson 1.4 or later, gettext, and the development files of GTK 4.12 and libadwaita 1.6 or later. Then:

```bash
git clone https://github.com/antonin-biernacki/tuxdrop.git
cd tuxdrop
meson setup build --prefix=/usr --buildtype=release
meson compile -C build
sudo meson install -C build
systemctl --user daemon-reload
```

</details>

### After installing

1. Log out and back in. TuxDrop then shows in Quick Settings, and "Send with TuxDrop" in Files.
2. Run `owly doctor`. It should end with `ready`, or say what is missing. If it says `regdom 00`, the Wi-Fi card doesn't know its country, and the iPhone may not see the computer: write your country's two-letter code in `/etc/owly/radio.toml` (create it if needed), for example `country = "FR"`, then run `sudo systemctl restart owlyd`.
3. If a firewall is on, as ufw can be on Ubuntu, let the iPhone in. The General page of TuxDrop Settings gives the command when ufw is on.

### Uninstalling

First turn off "Show in the Files Sidebar" in the settings, which removes TuxDrop's bookmark. Then remove the package (`sudo dnf remove tuxdrop`, `sudo apt remove tuxdrop` or `sudo pacman -R tuxdrop`), or run `sudo ninja -C build uninstall` from the source folder. Received files stay where they are.

## Usage

On the iPhone or iPad, set AirDrop to "Everyone for 10 Minutes", and keep it unlocked with its screen on.

To receive, turn on the TuxDrop toggle in Quick Settings, then send from the iPhone's share sheet. To send, right-click files in Files and pick "Send with TuxDrop", or copy something and pick "Send Clipboard" in the TuxDrop menu. A link opens in the device's browser, and a text arrives as a `.txt` file. To send something copied earlier, a clipboard manager such as [Clipboard Indicator](https://extensions.gnome.org/extension/779/clipboard-indicator/) can put it back in the clipboard first.

From the terminal:

```bash
tuxdrop send photo.jpg               # pick a device in a list, then send
tuxdrop send --to "My iPhone" a.pdf  # send without a list, for scripts
tuxdrop send --url https://gnome.org # send a link, which opens in a browser
tuxdrop send --text "Hello"          # send a text, as a .txt file
tuxdrop visible --for 30m            # be visible for 30 minutes
tuxdrop status                       # say whether TuxDrop can work
tuxdrop --help                       # every command
```

When something doesn't work, the menu's "Help" entry opens the matching section of the [troubleshooting guide](docs/troubleshooting.md).

## Limitations

- Built-in Wi-Fi cards often either turn Wi-Fi off while TuxDrop uses them, or work only when the Wi-Fi network is on channel 6, 44 or 149. A USB adapter supported by owly avoids this.
- Apple devices must be set to "Everyone for 10 Minutes": "Contacts Only" needs an identity signed by Apple.
- Only files can be sent, not folders.
- Photos and videos arrive in the most compatible formats (JPEG, H.264), not as originals (HEIC, HEVC).
- No progress while receiving yet, only while sending, and transfers run at about 0.5 to 1 MB/s.
- The daemon that handles data from nearby devices is sandboxed, but some risks remain: see [security](docs/security-model.md).

## How it works

TuxDrop is a session daemon in Rust, which borrows the Wi-Fi card from owly's system service, with a GNOME Shell extension, a GTK window, a Nautilus extension and a command around it, all talking to the daemon over D-Bus.

- [Architecture](docs/architecture.md): the components and the daemon's D-Bus interface.
- [Security](docs/security-model.md): the threat model and the sandbox.
- [Development](docs/development.md): building, trying the extension in a window, the tests, the packages and the translations.
- [Testing by hand](docs/testing.md): driving the daemon with an iPhone, with or without the interface.

Contributions are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE)

TuxDrop is not affiliated with, authorized or endorsed by Apple Inc. AirDrop and Apple are trademarks of Apple Inc., registered in the U.S. and other countries. The name is only used to describe compatibility.
