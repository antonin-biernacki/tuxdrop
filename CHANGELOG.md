# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Quick Share, with Android devices and others, on the same network or nearby over Bluetooth, beside AirDrop: the same toggle, notifications, send window and command. It needs rquickshare's D-Bus service, and nothing changes without it. AirDrop and Quick Share can each be turned off under Devices in the settings (`airdrop` and `quick-share`). When AirDrop can't work on the computer, Quick Share still does. The daemon has two new properties, `AirDrop` and `QuickShare`.
- Without a shared network, Quick Share moves from Bluetooth to a Wi-Fi network that the receiver opens, or the computer when it receives, while the computer stays on its own. AirDrop pauses meanwhile. With a card that can't be on two networks, the send window asks whether to disconnect Wi-Fi or to stay on Bluetooth. The daemon has two new methods, `NeedsWifiLeft` and `MayLeaveWifi`.
- Keyboard shortcuts for "Send Clipboard" and for the Quick Settings toggle, none by default, set in a new Keyboard Shortcuts group of the General page of the settings. A shortcut must use Super, or Ctrl and Alt together, and one GNOME or the other shortcut already uses is refused. In Files, Ctrl+C then the clipboard shortcut sends the selected files. The settings are `shortcut-send-clipboard` and `shortcut-visibility`.

### Changed

- Received files go to the Downloads folder by default, in place of `~/TuxDrop`, which is used only when the Downloads folder can't be, as when it links to another disk. A folder chosen in the settings stays. Files received before stay in `~/TuxDrop`. The Downloads folder keeps its own icon and its own place in the Files sidebar.
- The README opens with a short video, from turning TuxDrop on to sending a photo both ways with an iPhone, in place of the screenshots.
- In the send window, the sign that ends a sending turns to the theme's green once sent, or red when declined or failed, while its circle closes. A cancelled sending keeps the accent color.
- The percent of the sending progress is in bold, before the sizes.

### Fixed

- A click on the notification of an incoming request asks with "Accept" and "Decline" in a dialog. It did nothing, and in the list of notifications GNOME folds the buttons away.

## [0.7.0] - 2026-12-16

### Added

- "Send Clipboard" in the Quick Settings menu, in place of "Open the Receive Folder", which stays in the Files sidebar and in the notification of received files. It sends the files copied in Files, even picked again from a clipboard manager that kept only their paths, an image such as a screenshot, a web link, or a text as a `.txt` file. The send window shows what is sent in a card above the devices, with its kind and its size, for files sent from Files too. `tuxdrop-window --clipboard` does the same.
- `tuxdrop send --url URL` sends a web link, which opens in the device's browser, and `tuxdrop send --text TEXT` sends a text as a `.txt` file named after its first words; `--text -` reads it from the standard input. The daemon sends links with the new `SendUrls` method.
- Sending progress: the send window shows a progress bar with the size sent, and `tuxdrop send` shows `Sending to X... 42 % (12.3 MB / 29.1 MB)` on one line in a terminal. The daemon reports it with the `SendProgress` signal.
- "Ask Before Receiving" in the Notifications page of the settings, on by default. Turned off, after a confirmation, files and links are accepted without asking, but only while visible for 10 minutes or less; the Quick Settings menu then says "Accepting without asking", and `tuxdrop status` says it too. The setting is `ask-before-receiving`.

### Changed

- A click on the notification of received files opens the receive folder with the files selected, even for a single file, which no longer opens in its application. The Open Folder button goes away.
- The icon of the top bar also shows while looking for devices and sending, when the Wi-Fi card is in use without being visible, and is animated while sending or receiving. The daemon says so with the new `Transferring` property.
- The send window animates TuxDrop's logo while looking for devices, waiting and sending, in place of the spinner, and turns it into a check mark once sent, with Close as the first button. When nothing was sent, the logo turns the same way into a cross if declined, a bar if cancelled or an exclamation mark for a problem, in place of GNOME's icons. It keeps the same place until the end. It stays still when GNOME's animations are turned off or reduced. Building needs GTK 4.14 or later.
- A device that doesn't give its model, as an iPhone, gets its icon in the send window, and its type in the terminal, from its name when it holds iPhone, iPad or Mac, in any case. Otherwise the window shows a computer and a phone, in place of the share icon.
- The packages install with any version of GNOME that has the libraries they need, and the extension also loads on GNOME 47, 52 and 53, which weren't tried. [compatibility.md](docs/compatibility.md) lists the versions tested.
- Shorter sentences in the menu, the settings and the messages, in English and in French: the one under TuxDrop's name in the menu no longer gets cut. They say "nearby devices" where they only named the iPhone.

### Fixed

- A transfer that the other device cancels, or that loses the connection, says so in the user's language, in place of an error for developers.
- When the TuxDrop service stops during a sending, the send window and `tuxdrop send` say so, in place of waiting without end, and the window looks for devices again at once.
- The TuxDrop toggle is next to Bluetooth after every login. It came last when the extension started before GNOME Shell had added its own toggles.
- The Arch package brings `wireless-regdb`. Without it, the Wi-Fi country set for owly had no effect, and the computer and the iPhone didn't see each other.

## [0.6.1] - 2026-12-07

### Added

- CONTRIBUTING.md: how to report a bug or a security problem, and how to open a pull request.
- The extension turns on by itself at the first login after installing, once per user: installing needs only logging out and back in, without the Extensions app or `nautilus -q`. One turned off by the user stays off.

### Changed

- The top of the README gives the version, with download links for each system, and links to the main sections. The notice about Apple's trademarks moved to the end.

### Fixed

- Releases no longer have the source `.rpm`, which `dnf install ./tuxdrop-*.rpm` would pick up too.

## [0.6.0] - 2026-12-05

### Added

- Packages: a `.deb` for Debian 13 and Ubuntu 26.04, an `.rpm` for Fedora 44 and later, and a package for Arch Linux, attached to each release, with the PKGBUILD it is built from. They depend on owly's package.
- GNOME Shell 48, as in Debian 13.
- Daemon: property `Sandbox`, `full`, `reduced` or `none`.
- When BlueZ, the Bluetooth service, isn't running while the computer has an adapter, as after installing it on Arch Linux, the send window and `tuxdrop send` and `tuxdrop devices` say so with the command that starts it, instead of saying that there is no Bluetooth. Daemon: `Bluetooth` can be `stopped`.

### Changed

- The README gives the installation for each system, folded, and what to do after it, with smaller screenshots.
- New logo: a dot sending waves along the diagonal, simpler and readable at 16 px. It replaces the phone and laptop in the app icon, the top bar and quick settings icons, and ~/TuxDrop's folder icon.
- Building needs Rust 1.92 or later, as the GTK and GLib bindings in use do: the 1.88 given before no longer built.
- Built on owly 0.5.0, the version its packages install, instead of a commit 5 commits before it. Among those: a connection whose upload was being discarded is closed as soon as it ends, instead of at its idle timeout.
- The settings window says under "Receive Folder" that a new folder is used once TuxDrop is no longer visible, searching or sending, not only while it is.

### Fixed

- Installing from source refreshes the system's icon cache when it has one, as on Arch Linux, where TuxDrop's icons, such as the one of its folder in Files, didn't show until something else refreshed it.
- While the radio is given back after TuxDrop stops being visible, which can take several seconds, the menu says "Stopping..." instead of looking off, and turning visibility on again says to try again in a few seconds. Daemon: `State` can be `stopping`; `tuxdrop status` says so.
- The debug information says the Wi-Fi card is unknown when the daemon isn't running, instead of "none reported", and gives the state of the three services, with their exit status when they failed.
- While ufw is on, the General page of the settings says it may keep the iPhone from seeing the computer, with the command that allows it to copy: TuxDrop can't read its rules. The line shows and hides as soon as ufw is turned on or off, without opening the window again. The troubleshooting guide gives the command too.
- After Wi-Fi is turned back on, the menu no longer says for up to a minute that TuxDrop can't become visible: the daemon checks the card again as soon as NetworkManager's Wi-Fi switch changes, even when another connection stays up or the card is one NetworkManager doesn't manage.
- The menu no longer says "No Wi-Fi" while TuxDrop is visible: the card's state was checked while owly was setting the card up, and kept until the radio was given back. `Busy` is now true from the moment the daemon starts taking the radio, a check that ends after that is dropped, and the card is checked again 5 seconds after the radio is given back.
- docs: troubleshooting says what to check when TuxDrop is visible but the iPhone doesn't see the computer: its AirDrop setting, the Wi-Fi country, which `owly doctor` can miss, and the firewall.
- The services no longer fail with `226/NAMESPACE` on systems that refuse user namespaces to unprivileged programs, as Ubuntu does through AppArmor. There, `tuxdrop-generator`, a systemd user generator, leaves out the part of the sandbox that needs one: the files are no longer hidden from the daemon, and the rest of the sandbox stays. Elsewhere, the sandbox is the same as before. The settings window says so under General, and the debug information gives the sandbox in use.

## [0.5.0] - 2026-12-01

### Added

- Settings in GSettings (`io.github.antonin_biernacki.TuxDrop`): the name nearby devices show, the receive folder, and whether to warn before turning off Wi-Fi. The daemon checks every value it reads, and uses the default instead of a bad one.
- The receive folder can be any folder in the home folder that isn't hidden. The daemon can write only to that folder, and restarts to use a new one once idle. A folder that can't be used is replaced by `~/TuxDrop`, with a notification that says why.
- Settings window, the extension's preferences, opened from "TuxDrop Settings" at the bottom of the Quick Settings menu or from the Extensions app. General: the name, with the reason shown below it at once when it can't be used, and the receive folder, picked with the folder chooser. Notifications: the Wi-Fi warning. Wi-Fi Card: the card owly uses, whether owly tested it, its mode and channels, and the same state as the menu, read only.
- Daemon: property `Card`, what owlyd reports about the card it uses.
- About page in the settings window: version, links to the source code, the issue form, owly, the contributors and the license, and debug information to copy into a bug report.
- The receive folder is bookmarked in the sidebar of Files, and the bookmark follows the folder chosen. "Show in the Files Sidebar", in the settings window, turns it off; removing the bookmark in Files turns the switch off.
- Before taking the radio turns off the Wi-Fi connection that is up, TuxDrop asks: a dialog from the Quick Settings toggle and from the send window (and so Nautilus), with "Don't ask again", and "Continue? [y/N]" in the terminal for `tuxdrop send`, `devices` and `visible`, which take `--yes` not to ask. The settings window brings the question back.
- Logo: a phone and a laptop, linked by an arc with an arrow at each end. In color for the send window, its `.desktop` file, notifications, the About page and the README; symbolic for the Quick Settings toggle, whose icon is crossed out while not visible, and the top bar. Installed in the `hicolor` icon theme under the application id, and shipped with the extension.
- `~/TuxDrop` has its own folder icon in Files, as Downloads or Music do. The menu's two periods have icons, a clock and an infinity sign, and the send window shows a check mark in a circle once the files are sent.
- Bluetooth is checked before looking for devices: without Bluetooth, or with Bluetooth blocked by a switch or a key, the send window and `tuxdrop send` and `devices` say so in one sentence, with a link to the troubleshooting guide. When it is only off, it is turned on without asking, as before.
- Daemon: property `Bluetooth`.
- Daemon: property `Busy`, whether it holds the radio: visible, browsing or sending. The Wi-Fi warning and the settings window use it.
- When the receive folder is deleted while the daemon runs, becoming visible says so, and the daemon restarts to create it again. When it is renamed or moved to the trash, the daemon restarts at once, or once idle, to use the folder set again: received files went to the folder's new place.
- French translation, with gettext, of every component: the Quick Settings toggle and its notifications, the settings window, the send window, the Nautilus entry, the `tuxdrop` command and its help, and the daemon's messages. The interface follows the session's language, and other languages can be added in `po/`.
- Bug report form for GitHub issues, with the `bug` label. Only the description is required; blank issues stay possible.

### Changed

- owly updated to c237b2e. A declined request is answered with 401 instead of 403, which iPhones show at once.
- "Open the TuxDrop Folder" in the Quick Settings menu is now "Open the Receive Folder", and opens the folder in use.
- At most 253 files can be sent at once, the most descriptors one D-Bus message carries. Named pipes and other files that aren't regular are refused before being opened.
- Folders can't be sent for now: the Nautilus entry, the window and `tuxdrop send` say so. A folder's descriptor would give the daemon its parents.
- Renamed from OwlyPost to TuxDrop: commands, D-Bus name `io.github.antonin_biernacki.TuxDrop`, extension `tuxdrop@antonin-biernacki.github.io`, download folder `~/TuxDrop`. Received files stay in `~/OwlyPost`, which is no longer used.

### Fixed

- A card in owly's concurrent mode, which keeps Wi-Fi connected, no longer counts as turning Wi-Fi off.
- Bluetooth stays on after sending when a device connected to it meanwhile, such as headphones, instead of cutting their sound.
- Compatibility follows the card owly uses connecting to a Wi-Fi network or leaving it while another card stays connected. "Turns Wi-Fi off" and its warning were wrong until the daemon restarted.
- Visibility asked while the daemon was restarting to use a new receive folder started, then stopped at once. It is now refused with a message to try again in a few seconds, and the settings window says when a new folder waits for TuxDrop to be idle.
- A program that started the daemon could read `Compatibility` before the daemon's first check, and say that a component is missing. The daemon now checks once before taking its name on the bus.
- After logging out and back in, the Quick Settings toggle could be missing: the D-Bus filter ignored the request to stop and held the daemon back for over two minutes, and the extension gave up after 25 seconds. The filter is now stopped at once, and the extension shows the toggle without waiting for the daemon, which it starts next.

### Security

- The daemon no longer sees the home folder, but for its state, its settings and the receive folder. To send, clients open the files and give them to the daemon open: `Send` now takes `a(sh)`, a name and a file descriptor for each file, instead of paths.
- The daemon reaches D-Bus only through `xdg-dbus-proxy`, which lets through the calls it makes and nothing else, and no longer sees the other sockets of the session. A bug in the code that parses data from nearby devices could otherwise have used the session bus to run commands outside the daemon's sandbox. `xdg-dbus-proxy` is a new dependency.
- The thumbnail the sender attaches to a request is left out: GNOME Shell decoded it, whatever its format, some of them in its own process. iPhones send a JPEG 2000 image, which GNOME Shell never could show.
- A file counts as a photo or a video by its name, and only when its announced type agrees: a disk image announced as a photo showed as "1 photo". A single file shows its name and the size announced. Received files are described from the files themselves.
- A click on a received file opens it only when it is an image, a video, a sound, a PDF or text; for any other file, the folder opens instead. Files outside the receive folder are not shown.
- A received item whose name starts with a dot, such as `.git`, is renamed `_git`: a `.git` folder can run a command at the next `git status` in the receive folder.
- Text from the sender loses invisible format characters, which could change how it shows (`report<U+202E>fdp.exe` showed as `reportexe.pdf`), in notifications, the send window and `tuxdrop`.
- Incoming requests no longer show as critical, over Do Not Disturb. At most three wait at once, one per sender name; requests that offer nothing are declined.
- A shared link request shows and opens at most five links.
- "Open the Receive Folder" opens only a folder, and creates only `~/TuxDrop`.
- `Browse` lasts at most 120 s, and ends for a caller that leaves the bus: a program could hold the radio, and turn Wi-Fi off, for years.
- Only the caller that sent a transfer can cancel it, and a caller runs at most 4 transfers at once, 16 in all.
- `tuxdrop send --to NAME` fails when two devices answer with that name: anyone nearby can take a name.
- The files to send are opened without blocking, so that a named pipe put in a file's place can't freeze the send window or `tuxdrop`. Names with invisible format characters are refused by `Send`.
- The daemon's sandbox hides `/run`: it could reach the system's sockets, such as Docker's, which gives root to a member of the `docker` group. It also sees only its own processes, no camera, microphone or shared memory, can't run files from the folders it writes to, and filters its system calls. Received files are readable by the user only.
- The D-Bus filter hides `/run` too, and lets the daemon set the properties of a Bluetooth adapter only, not those of a device (such as `Trusted`).
- `tuxdrop-prepare.service` runs in a sandbox.
- `tuxdrop-daemon --prepare` and `--bookmark`, which run outside the daemon's sandbox, keep their state in `$XDG_STATE_HOME/tuxdrop-prepare`, out of the daemon's reach, and never write through a link: a compromised daemon could have made them overwrite any file of the user, or change another bookmark.
- The daemon refuses to start when the folder mounted for it is not the one `--prepare` checked, which a link swapped in between could have changed.
- A receive folder is created one folder at a time, after checking where its existing part really is: a link in the path could create folders in a hidden folder or outside the home folder. `~/TuxDrop` is checked like any other folder.
- The name nearby devices show can't contain invisible characters that change how text shows, such as U+202E, and a long value set by another program is cut in the log.

## [0.4.0] - 2026-11-28

### Added

- `tuxdrop send FILE...` command, through the daemon: lists nearby devices as they answer, sends to the one chosen with the arrow keys and Enter, and shows the outcome. Ctrl-C cancels. `--to NAME` sends without the list, for scripts, and the exit status tells sent, failed, declined, not found and cancelled apart.
- `tuxdrop status`, `tuxdrop visible` (10 minutes by default, `--for DURATION` or `--until-off`), `tuxdrop stop` and `tuxdrop devices`, which lists the devices nearby by the name `--to` expects.
- Receiver picker window, in GTK4 and libadwaita: lists the devices nearby as they answer, with an icon for their kind, and sends to the one clicked. It says why when the radio can't be used, and reminds what the device needs when none answers.
- The window follows the transfer: waiting for the receiver to accept, sending, then sent, declined, failed or cancelled. Cancel stops it, and closing the window during a transfer asks first. After the outcome, another device can be picked without reopening the window, and Try Again starts over after a failure.
- "Send with TuxDrop" in the right-click menu of Nautilus, for local files and folders, with `nautilus-python`. It opens the receiver picker.
- `Peers` method in the daemon's API: the receivers a browse already found, for a program that joins a browse already running.

### Changed

- Browsing is shared by the programs that ask for it: each has its own end, and browsing lasts until the latest one. `Browse(0)` from one of them no longer stops it for the others, and a `Browse` made while another one starts joins it instead of failing with `Busy`.

## [0.3.0] - 2026-11-28

### Added

- GNOME Shell extension, for GNOME Shell 49, 50 and 51.
- Quick Settings toggle to become visible, for 10 minutes or until turned off, as picked last in its menu. Its subtitle shows the time left, and an icon shows in the top bar while visible. The menu opens the TuxDrop folder. The toggle sits right after Bluetooth, with the other connections.
- When visibility can't work, the toggle looks greyed out and its menu says why in plain words, with a link to `docs/troubleshooting.md` or to the cards owly supports. When the card would turn off the Wi-Fi in use, the toggle says so.
- Notifications: an incoming request with the sender, what it offers, its thumbnail, and Decline and Accept. It goes away when the request is withdrawn or times out. Received files open with a click, shared web links with Open Link, and a failed transfer says why.
- Daemon: properties `Compatibility`, `CompatibilityReason` and `TurnsWifiOff`, from owlyd's report, refreshed when the network or owlyd change.
- `docs/troubleshooting.md`, and `docs/development.md` for installing in the home directory and trying the extension in a nested GNOME Shell.

### Changed

- Meson installs the user units in `<datadir>/systemd/user` for a prefix other than `/usr`, where systemd finds them.

## [0.2.0] - 2026-11-27

### Added

- Browsing: `Browse(seconds)` finds nearby receivers over mDNS and by `/Discover` at the radio's AWDL peers, and announces them with `PeerFound` and `PeerLost`. Property `Browsing`.
- Sending: `Send(files, receiver)` sends files to a receiver found by browsing, without being visible. The outcome comes with `SendAccepted`, `SendDeclined`, `SendDone` or `SendFailed`. `Cancel` stops a transfer, and the request goes away on the iPhone.
- Bluetooth LE advertisement through BlueZ while browsing and sending, which wakes nearby iPhones. Bluetooth is turned on for it if it was off or blocked by GNOME's toggle, and turned off again after the last advert. Error `NoBluetooth` when it can't be sent.
- Visibility, browsing and transfers share one lease from owlyd, given back when the last one ends. When the daemon stops, it waits for them to give back the radio and Bluetooth.

### Fixed

- When the visibility timer ran out, the radio was not given back.
- `Stop()` while visibility starts now stops it once started, and gives the radio back.
- When the service ID can't be read, the receiver no longer keeps port 8771 after `SetVisible` failed.

## [0.1.0] - 2026-11-26

### Added

- Session daemon: owns its name on the session bus and serves a first `Version` property. A second daemon stops at once.
- systemd user service and D-Bus activation file for the daemon, installed by Meson.
- Visibility: `SetVisible(seconds)` and `Stop()` take and give back owlyd's radio, with the `State` and `VisibleUntil` properties. Wi-Fi connections are brought back up as the user after exclusive mode.
- Receiving while visible: files go to `~/TuxDrop`. Requests are announced with `IncomingRequest` and answered with `Answer`, or declined after 30 s.
- The mDNS service ID is kept between starts, so that nearby iPhones don't list the computer twice.
- Sandboxing of the user service: read-only file system except the download folder and the state directory.

## [0.0.0] - 2026-11-26

### Added

- Project skeleton: Cargo workspace, Meson build, GNOME Shell extension stub, CI.

[Unreleased]: https://github.com/antonin-biernacki/tuxdrop/compare/v0.7.0...HEAD
[0.7.0]: https://github.com/antonin-biernacki/tuxdrop/compare/v0.6.1...v0.7.0
[0.6.1]: https://github.com/antonin-biernacki/tuxdrop/compare/v0.6.0...v0.6.1
[0.6.0]: https://github.com/antonin-biernacki/tuxdrop/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/antonin-biernacki/tuxdrop/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/antonin-biernacki/tuxdrop/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/antonin-biernacki/tuxdrop/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/antonin-biernacki/tuxdrop/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/antonin-biernacki/tuxdrop/compare/v0.0.0...v0.1.0
[0.0.0]: https://github.com/antonin-biernacki/tuxdrop/releases/tag/v0.0.0
