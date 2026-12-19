# Architecture

TuxDrop is a GNOME integration on top of [owly](https://github.com/t4t5/owly).
It does not implement AWDL or the AirDrop protocol itself.

## Components

| Component | Language | Runs as | Role |
|---|---|---|---|
| `owlyd` (from owly, unmodified) | Rust | System service, root with `CAP_NET_ADMIN` and `CAP_NET_RAW` | Takes the Wi-Fi card, runs AWDL, creates `awdl0`, gives the card back |
| Session daemon (`daemon/`) | Rust, on the `owly-airdrop` library | systemd user service | Receiving, sending, discovery, pending requests, writing files |
| GNOME Shell extension (`shell-extension/`) | GJS | Inside GNOME Shell, and the Extensions app for its preferences | Quick Settings toggle, notifications, settings window |
| `tuxdrop` command (`cli/`) | Rust | Command run by the user | `tuxdrop send`: lists nearby devices in the terminal, sends, shows the outcome |
| Receiver picker (`window/`) | Rust, GTK4 and libadwaita | User application | Lists nearby devices, sends, shows progress |
| Nautilus extension (`nautilus/`) | Python, `nautilus-python` | Inside Nautilus | "Send with TuxDrop" entry, opens the receiver picker |

```text
GNOME Shell extension --+
tuxdrop command -------+
Receiver picker --------+-- session D-Bus --> session daemon -- system D-Bus --> owlyd --> Wi-Fi card
Nautilus extension -> receiver picker              |
                                                   +-- HTTPS over awdl0 --> iPhone, iPad, Mac
```

Settings are stored in GSettings and read by both the daemon and the extension.

## Starting the daemon

The daemon is a `systemd --user` service (`tuxdrop-daemon.service`) started by D-Bus activation: the first call to its name starts it. The unit has no `[Install]` section. The daemon checks compatibility once before taking its name, so that a program that starts it never reads a state that wasn't checked. Logs go to the journal:

```bash
journalctl --user -u tuxdrop-daemon
```

The log level is set with `TUXDROP_LOG`, in `tracing` syntax (`debug`, `tuxdrop_daemon=trace`).

## The tuxdrop command

`tuxdrop send FILE...` goes through the session daemon, unlike `owly send`, which takes the radio itself. It reads `Compatibility` first and stops with the same sentence as the Quick Settings menu if the radio can't be used. When taking the radio turns off the Wi-Fi connection that is up (`TurnsWifiOff`, while nothing holds the radio), it says so and asks "Continue? [y/N]" in the terminal, never in a window; `--yes`, the `warn-wifi-off` setting off, or no terminal, as in a script, only say so. `tuxdrop devices` and `tuxdrop visible` do the same. `tuxdrop send` and `tuxdrop devices` also stop with one sentence when `Bluetooth` is `missing`, `stopped` or `blocked`. It then calls `Browse`, then `Peers` for the receivers an earlier browse already found, and lists the receivers from `PeerFound` and `PeerLost`, renewing the browse while the user chooses. Once one is chosen, it calls `Send`, stops browsing, and follows `SendAccepted`, `SendDeclined`, `SendDone` and `SendFailed` for its transfer id. Ctrl-C calls `Cancel`. Names from other devices are printed without their control characters.

`tuxdrop send --url URL` sends a web link with `SendUrls`. `tuxdrop send --text TEXT` sends a text as a `.txt` file, as an iPhone sends a text selection: the command writes it to a file in memory (`memfd`), in UTF-8 with a byte order mark, without which Files on an iPhone guesses another encoding, and sends it with `Send`, named after its first words, at most 30 characters (`Text.txt` when none is usable). `--text -` reads it from the standard input, which then can't be used to choose a device: `--to` is needed. A text is at most 1 MB. While a transfer runs in a terminal, `tuxdrop send` shows its progress from `SendProgress` on one line that it writes over.

`--to NAME` waits up to 30 s for a receiver with exactly this name, case included, instead of listing them, for scripts. Names are not checked by anyone, so it then waits 2 s more, and fails if another device answers with the same name. The exit status tells sent (0), failed (1), wrong arguments (2), declined (3), not found (4) and cancelled (130) apart.

The other commands read or change visibility, like the Quick Settings toggle. `tuxdrop status` reads `Compatibility`, `State`, `VisibleUntil` and `TurnsWifiOff`. `tuxdrop visible` calls `SetVisible`, for 10 minutes by default, `--for DURATION` or `--until-off`, and `tuxdrop stop` calls `Stop`. `tuxdrop devices` browses for 10 s and prints each device once, by its name. They exit with 0 on success, 1 on failure and 2 on wrong arguments.

The D-Bus client and the sentences about compatibility are in `common/`, for the receiver picker to use as well.

## Receiver picker

`tuxdrop-window FILE...` opens a GTK4 and libadwaita window to send files. Its application id is `io.github.antonin_biernacki.TuxDrop.Send`, under the daemon's name but not the same, and its `.desktop` file is hidden from the app grid. Launched again with other files, a window that is open and not sending takes them; during a transfer, a second window opens. Opened without files, it asks for them with the file chooser. Only local files can be sent, and no folder yet: the window then only says so. It opens the files itself when sending and gives them to the daemon already open, as does `tuxdrop send`.

It reads `Compatibility` first and shows the same sentence as the Quick Settings menu, with a Help button, when the radio can't be used. When looking for devices turns off the Wi-Fi connection that is up, it asks first in a dialog with the same title, sentence, "Don't ask again" and buttons as the Quick Settings one; Cancel closes the window. When `Bluetooth` is `missing`, `stopped` or `blocked`, it shows why, with a Help button, before browsing. It then calls `Browse`, renewed while the window is open, then `Peers`, and lists the receivers from `PeerFound` and `PeerLost`, with an icon for phones, tablets and computers. Names are shown as plain text, without their control characters. After 10 s without any receiver, it reminds what the device needs. Clicking a receiver calls `Send`, then the window follows `SendAccepted`, `SendDeclined`, `SendDone` and `SendFailed` for its transfer id: waiting for the receiver, sending, then the outcome. Cancel calls `Cancel`. After the outcome, the user can pick a receiver again; after a failure to reach the daemon or the radio, Try Again starts over. Browsing goes on during the transfer, so that the list is ready for the next one and the radio is taken once; closing the window stops it, after asking, during a transfer, whether to cancel it.

A card at the top of the window, above the devices, shows what is sent on one line, then what it is and its size: the files' names and their number, a link, the start of a text, or an image. Files have the icon of their kind (image, video, sound or archive) when they all share it, else a sheet; a text copied has a clipboard, which a `.txt` file never has. It goes away once a device is chosen, and comes back with the devices. `tuxdrop-window --clipboard` sends what the clipboard holds instead; a second launch asks the running instance, through the `send-clipboard` action. A Wayland client sees the clipboard only once it has the focus, so the card says "Reading the clipboard..." until then, and no device can be chosen. Files copied in Files come first, then an image, sent as `Image.png`, then a text made only of the paths of existing files, sent as these files, then a single web link, checked as `SendUrls` checks it, then any other text, sent as a `.txt` file as `tuxdrop send --text` does. The paths are there for clipboard managers: Files copies the paths as text too, and Clipboard Indicator keeps only that text in its history. The image and the text are kept in memory (`memfd`), never written to disk. An empty clipboard, or a text over 1 MB, closes the window and says why. The `.desktop` file has a `send-clipboard` action that runs `tuxdrop-window --clipboard`: the Quick Settings menu's "Send Clipboard" launches it, greyed out while the clipboard is empty.

zbus runs on a tokio runtime in a thread of its own; the window talks with it through channels.

## Nautilus extension

`nautilus/tuxdrop.py` is a `nautilus-python` extension. For a selection of local files and folders, it adds "Send with TuxDrop" to the right-click menu, which runs `tuxdrop-window` with their paths. It adds nothing when one item is not local, such as a file on a remote server. Items in views such as Recent and Starred are found by their activation URI, the file itself. Meson installs it into `<datadir>/nautilus-python/extensions` even without `nautilus-python`, which only loads it at run time, and checks that it compiles. Nautilus loads its extensions when it starts: `nautilus -q` stops it.

## GNOME Shell extension

The extension adds a toggle to Quick Settings, and an icon to the top bar while the computer is visible, looks for devices or sends, as the Wi-Fi card is in use then. During a transfer (`Transferring`), the icon's arcs appear one pair after the other, from its dot outwards, then go away, at the rhythm of the send window's logo (`shell-extension/logo.js`); it stays still when GNOME's animations are off or reduced. Clicking the toggle turns visibility on for the period picked last in its menu (10 minutes, or until turned off), or turns it off. Its subtitle shows the time left. It reads the daemon's `State` and `VisibleUntil`, and creating its D-Bus proxy starts the daemon through D-Bus activation.

Two keyboard shortcuts, none by default, do what "Send Clipboard" and a click on the toggle do (`shortcut-send-clipboard`, `shortcut-visibility`); the extension binds them while enabled, in the desktop and the overview. When visibility can't be turned on, the toggle's shortcut opens Quick Settings, so that the menu says why. The settings window takes a new shortcut in a dialog (`shell-extension/shortcuts.js`). It must use Super, or Ctrl and Alt together: other modifiers belong to applications, and a global shortcut such as Ctrl+C would take copying from all of them. It is refused when GNOME uses it already (GNOME Shell's, the window manager's and the media keys' settings, and the custom shortcuts of GNOME's Settings), or the other TuxDrop shortcut does. GNOME's own shortcuts keep working while the dialog is open: they do what they do and never reach it, so no permission to inhibit them is asked.

GNOME Shell's API puts the toggles of extensions last. The extension moves its own toggle right after Bluetooth, or after the network toggles without Bluetooth, with the other connections. At login, the extension may start before GNOME Shell has added its own toggles: it then waits for them. This reads GNOME Shell's own indicators, which are not part of its API: if they aren't found, the toggle stays last.

When visibility can't be turned on, the toggle looks greyed out but still opens its menu, which says why in plain words and links to [troubleshooting.md](troubleshooting.md) or to the cards owly supports. When the card would turn off the Wi-Fi in use, the subtitle says so before, and the menu while visible. Turning visibility on then first asks in a dialog, with Cancel, Turn Off Wi-Fi and "Don't ask again", which turns `warn-wifi-off` off; the settings window turns it back on. These sentences are in `shell-extension/compat.js`, shared with the settings window. While ufw is on, the General page of the settings says it may keep nearby devices out, with the command that allows it to copy, and shows or hides as soon as ufw is turned on or off (it follows `/etc/ufw/ufw.conf`, the only part readable without root).

GNOME Shell looks for extensions only when it starts, so installing TuxDrop needs logging out and back in; Files, a Wayland client, starts again then too, with the Nautilus extension. At that login, the autostart file `/etc/xdg/autostart/io.github.antonin_biernacki.TuxDrop.Enable.desktop` runs `tuxdrop-daemon --enable-extension`, which adds the extension to GNOME Shell's `enabled-extensions` setting: GNOME Shell has found it by then, and loads it at once. It does so once per user, and remembers it in `$XDG_STATE_HOME/tuxdrop-prepare/extension-enabled`: an extension the user turns off later, or turned off before (`disabled-extensions`), stays off.

"TuxDrop Settings", at the bottom of the menu, opens the extension's preferences (`prefs.js`), also opened from the Extensions app. They run in the Extensions app's own process, not in GNOME Shell. Four pages: General (name, receive folder and its sidebar bookmark, while ufw is on the firewall, and the keyboard shortcuts), Notifications (the Wi-Fi warning, and Ask Before Receiving), Wi-Fi Card (the daemon's `Card` and `Compatibility`, read only) and About (version, links to the repository, the issue form, owly, the contributors and the license, and a button that copies debug information for a bug report). The debug information holds the versions of the extension, the daemon (with its state), owly (from `owly --version`), GNOME Shell, the distribution and the kernel, and the card's driver, id, status, mode and channel: no device name, host name or path. The window writes GSettings and checks the name as it is typed, and refuses a folder outside the home folder or in a hidden one at once; the daemon checks both again. The device name shown when none is set comes from `hostnamed`.

An incoming request shows a notification with the sender's name, what it offers ("3 photos", "a link", or the name of a single file) and the size announced, and Decline and Accept. A file counts as a photo or a video by its name, and only when its announced type agrees. The notification shows over full-screen windows, but not in Do Not Disturb. It goes away when the sender withdraws the request or it times out. At most three requests wait at once, one per sender name; others, and requests that offer nothing, are declined without asking. Received files get a notification that says what arrived, from the files themselves. A click opens the receive folder with the received files selected (through `org.freedesktop.FileManager1`, or the folder alone when no file manager answers); no file is opened, even one alone. Files outside the receive folder are not shown. Shared links are shown, at most five, and only web links (`http`, `https`) among them can be opened, never without a click. Notifications show plain text, without markup, and sender strings lose their control and invisible format characters (such as U+202E, which writes the rest from right to left) and are shortened, file names in the middle so that their extension shows.

"Ask Before Receiving", in the Notifications page of the settings, is on by default. Turning it off first asks in a dialog, with Cancel and Stop Asking; the switch also follows `gsettings set io.github.antonin_biernacki.TuxDrop ask-before-receiving false`. Off, the daemon itself accepts requests while the computer is visible for 10 minutes or less (`RequestAccepted`), and the menu says "Accepting without asking"; visible for longer, or until turned off, it still asks. The setting is not reset at each login: the 10 minutes already limit the risk. A notification still says what was received and from whom, and links still need a click. `tuxdrop status` says when files are accepted without asking.

The daemon leaves out the thumbnail the sender attaches: iPhones send a JPEG 2000 image, which GdkPixbuf, and so GNOME Shell, can't show, and nothing from another device is decoded in GNOME Shell. It cuts the sender's and model's names to 128 characters. A received item whose name starts with a dot, such as `.git`, is renamed `_git`: hidden, it would go unseen, and some, read by programs run in the folder, can run commands.

## Why a separate daemon

A GNOME Shell extension runs inside the desktop process. Network code that parses data sent by strangers does not belong there. The daemon also works without the extension, and can be driven with `busctl`. How the daemon is sandboxed is in [security-model.md](security-model.md).

The daemon only talks to `owlyd` through its versioned D-Bus API, `io.github.t4t5.Owly.Radio1` (`Probe`, `Acquire`, `Release`). All use of `owly-airdrop` goes through a thin internal layer, so replacing owly would only touch that layer. The owly dependency is pinned to a commit.

## Session D-Bus API

Name and object path come from `identifiers.env`: name `io.github.antonin_biernacki.TuxDrop`, object `/io/github/antonin_biernacki/TuxDrop`, interface `io.github.antonin_biernacki.TuxDrop.Daemon1`. This API is internal to the project and may change before 1.0.

### Available

| Member | Kind | Meaning |
|---|---|---|
| `SetVisible(u seconds)` | Method | Takes the radio from owlyd and becomes visible for `seconds`, 0 meaning until `Stop`. When already visible, only the end changes. While visible, the daemon receives |
| `Stop()` | Method | Stops being visible and gives the radio back, unless browsing still uses it. Does nothing when off. Requests still waiting are declined |
| `Browse(u seconds)` | Method | Looks for nearby receivers for `seconds`, at most 120 (clients renew it while they need it), 0 meaning that the caller is done. Each caller, by its D-Bus name, has its own end, and browsing lasts until the latest one: 0 only takes back the caller's end, and browsing stops when no caller is left. A caller that leaves the bus, as when it crashes, is done. A call made while a browse starts waits for it and joins it. Takes the radio for the time of the browse, or shares it when visible |
| `Peers() -> a(sss)` | Method | The receivers found by the running or the last browse: id, name, model, as `PeerFound` gives them. A browse that is already running sends no `PeerFound` again for the receivers it knows, so a client calls `Peers` after `Browse` |
| `Send(a(sh) files, s receiver) -> t` | Method | Sends files to a receiver from `PeerFound`: for each, the name the receiver sees and the file, opened for reading by the client, as a file descriptor. Regular files only: folders are refused. Returns the transfer id at once. At most 16 transfers run at once, 4 for one caller: more fail with `Busy`, since each keeps its files open. Takes the radio for the time of the transfer, or shares it. Does not require being visible |
| `SendUrls(as urls, s receiver) -> t` | Method | Sends web links, which open in the receiver's browser, as `Send` does files: at most 16, each `http` or `https`, at most 2048 bytes, without spaces or control characters |
| `Cancel(t id)` | Method | Cancels a running transfer, which ends with `SendFailed`. Only the caller that sent it can |
| `Answer(t id, b accept)` | Method | Accepts or declines an incoming request |
| `IncomingRequest(t id, s sender, s model, a(sst) files, as urls, ay thumbnail)` | Signal | A nearby device wants to send files (name, type as a UTI, size in bytes, 0 if unknown) or links. `thumbnail` is always empty for now: the daemon leaves out the preview the sender attached. `sender` and `model` are cut to 128 characters |
| `RequestAccepted(t id, s sender, s model, a(sst) files, as urls)` | Signal | The daemon accepted the request without asking: `ask-before-receiving` is off, and the computer is visible for 10 minutes or less. Its files or links follow, as for an accepted `IncomingRequest`. A request that offers nothing still comes as `IncomingRequest` |
| `RequestWithdrawn(t id)` | Signal | The request ended before an answer: the sender left, or 30 s went by and it was declined |
| `TransferDone(t id, as paths)` | Signal | The accepted files are in the download folder |
| `UrlsReceived(t id, as urls)` | Signal | The accepted links. They are never opened without the user |
| `TransferFailed(t id, s reason)` | Signal | The accepted transfer failed |
| `PeerFound(s id, s name, s model)` | Signal | A receiver answered while browsing. `model` may be empty. Sent again if its name or model changes |
| `PeerLost(s id)` | Signal | The receiver went away, or a new browse started |
| `SendAccepted(t id)` | Signal | The receiver accepted the transfer: the upload starts |
| `SendProgress(t id, t sent, t total)` | Signal | Bytes uploaded so far, out of `total`, the size of the compressed archive: at most four times a second, and once all are sent |
| `SendDeclined(t id)` | Signal | The receiver declined, or did not answer in time |
| `SendDone(t id)` | Signal | The files reached the receiver |
| `SendFailed(t id, s reason)` | Signal | The transfer failed, or was cancelled |
| `Version` | Property, `s` | Version of the running daemon |
| `State` | Property, `s` | `off`, `starting`, `visible`, or `stopping` while the radio is given back, which can take several seconds. `SetVisible` then fails with `NotNow` |
| `VisibleUntil` | Property, `t` | End of visibility in seconds since the Unix epoch. 0 when off, or when visible until `Stop` |
| `AskBeforeReceiving` | Property, `b` | The `ask-before-receiving` setting |
| `AcceptsWithoutAsking` | Property, `b` | Whether requests are accepted without asking now: visible for 10 minutes or less, with `ask-before-receiving` off. Visible for longer, or until `Stop`, always asks |
| `Browsing` | Property, `b` | Whether browsing is starting or running |
| `Busy` | Property, `b` | Whether the daemon holds the radio, or is taking it: visible, browsing or sending. False once Wi-Fi is back, or when taking the radio failed |
| `Transferring` | Property, `b` | Whether a transfer is under way: sending, from the call to `Send` or `SendUrls` to its outcome, or receiving a request that was accepted |
| `Compatibility` | Property, `s` | Whether visibility can work now: `ready`, `unavailable` (owlyd can't be reached), `no-card`, `card-unplugged` (the card owly is set to use is missing), `card-unsupported`, `wifi-disconnected` and `wrong-network` (a card in shared mode, with Wi-Fi off or on a channel AirDrop can't use), or `needs-setup` (a setting or tool that only an administrator can add) |
| `CompatibilityReason` | Property, `s` | Why not, in owly's own words, for logs and `owly doctor`. Empty when ready. The extension words each state itself |
| `TurnsWifiOff` | Property, `b` | Whether becoming visible turns off the Wi-Fi connection that is up now |
| `Bluetooth` | Property, `s` | Where Bluetooth stands for browsing and sending: `ready`, `off` (turned on while needed, and off again afterwards), `blocked` (by a switch, a key or the firmware), `stopped` (BlueZ isn't running, while the kernel has an adapter) or `missing` (no adapter with LE advertising) |
| `Card` | Property, `a{sv}` | The card owly uses, from owlyd's report: `interface`, `driver`, `device` (USB or PCI id), `status` (`tested`...), `mode` (`shared`, `exclusive`, `active-monitor` or `concurrent`), `channel` (`u`) and `channels` (`au`, the AirDrop channels it can transmit on). Keys owlyd doesn't report are left out |
| `ReceiveFolder` | Property, `s` | The folder received files go to. Fixed while the daemon runs |
| `ReceiveFolderSetting` | Property, `s` | The `receive-folder` setting the folder in use comes from. Fixed while the daemon runs: when the setting differs, the new folder waits for the daemon to be idle |
| `ReceiveFolderProblem` | Property, `s` | Why the folder set is not used, in one sentence, for example `/home/me/.ssh is in a hidden folder.` Received files then go to `~/TuxDrop`. Empty when it is used |
| `Sandbox` | Property, `s` | `full`, `reduced` (the system refuses user namespaces: see [security-model.md](security-model.md#reduced-sandbox)), or `none` when the daemon was not started by its unit |

`State`, `VisibleUntil`, `AskBeforeReceiving`, `AcceptsWithoutAsking`, `Browsing`, `Busy`, `Transferring`, `Compatibility`, `CompatibilityReason`, `TurnsWifiOff`, `Card` and `Bluetooth` emit `PropertiesChanged`. Request ids and transfer ids are unique for the daemon's lifetime. Peer ids are the receiver's mDNS instance or its AWDL address. Found receivers stay known after browsing ends, until the next browse. Every string in `IncomingRequest` and `RequestAccepted`, and the name and model in `PeerFound`, come from the other device and must be escaped before display.

Errors are under `io.github.antonin_biernacki.TuxDrop.Error`: `Busy` (already starting, or another program holds the radio), `NotNow` (try again later, for example on the wrong Wi-Fi channel), `NoRadio`, `NotAuthorized`, `Unavailable` (owlyd can't be reached), `NoBluetooth` (no adapter, or Bluetooth is off and could not be turned on), `Failed`, `UnknownRequest` (answered, withdrawn or timed out), `UnknownPeer` (not found by browsing), `InvalidFiles` (no file, a relative path, or a file that can't be read), `InvalidUrls` (no link, too many, or not a web link), `UnknownTransfer` (not running).

```bash
busctl --user call io.github.antonin_biernacki.TuxDrop /io/github/antonin_biernacki/TuxDrop io.github.antonin_biernacki.TuxDrop.Daemon1 SetVisible u 600
busctl --user monitor io.github.antonin_biernacki.TuxDrop
busctl --user call io.github.antonin_biernacki.TuxDrop /io/github/antonin_biernacki/TuxDrop io.github.antonin_biernacki.TuxDrop.Daemon1 Answer tb 1 true
```

### Planned

- Signal: progress while receiving, once owly reports it.

## Compatibility

The daemon reads owlyd's `Probe()` report: the card, its mode, and what stands in the way, most fundamental first. The first item decides the state, with the card's mode, whether its Wi-Fi is connected, and whether the card `/etc/owly/radio.toml` names is plugged in. Its sentence is the reason. Becoming visible turns Wi-Fi off when the card runs in exclusive mode (`exclusive` or `active-monitor`) and carries the Wi-Fi connection that is up. Shared and concurrent modes keep it connected. The report is refreshed when NetworkManager sees a device come or go, its global state change or a device connect or disconnect, when owlyd comes or goes, and every minute. While the daemon holds the radio, the last report stands, since the probe would see the radio's own changes to Wi-Fi.

## Receiving

While visible, the daemon runs owly-airdrop's receiver on the lease's link (`awdl0`), on TCP port 8771, and announces it over mDNS at the pace owlyd gives. The name nearby devices show is the one set in the settings, else GNOME's device name (`PrettyHostname`), else the host name. Received files go to the receive folder (see Settings); an existing file is never overwritten (`name (2).ext`). Photos and videos arrive in the most compatible formats (JPEG, H.264): the daemon announces legacy media capabilities. The TLS identity and the mDNS service ID are kept in `$XDG_STATE_HOME/tuxdrop`. Keeping the service ID means that an iPhone which still remembers an earlier announcement updates that entry instead of listing the computer twice. When visibility stops, the daemon waits a second before giving the radio back, so that the mDNS goodbye can go out.

## Browsing

While browsing, the daemon looks for receivers two ways at once, as `owly browse` does: over mDNS on `awdl0`, and by `/Discover` at each AWDL peer the radio hears, round after round. A receiver is listed only once it answers `/Discover` with its name. One found both ways is listed once. Browsing fails at once with `NoBluetooth` when the Bluetooth LE advertisement can't be sent, since nearby iPhones would not answer without it.

## Sending

A transfer goes to a receiver found by browsing, which may have ended. It takes a share of the radio and sends the Bluetooth LE advertisement for its whole length. It first sends `/Discover` until the receiver answers, for up to 30 s, since an iPhone opens its port some seconds after the advertisement reached it. Then owly-airdrop's sender asks, and uploads the files once accepted. The archive is prepared in the service's private `/tmp`. On `Cancel`, the connection is closed and the daemon waits a second before giving the radio back, so that the close reaches the receiver, which then withdraws the request.

## Bluetooth LE advertisement

An iPhone only opens its AirDrop port once a Bluetooth LE advertisement has woken it. While browsing or sending, the daemon advertises through BlueZ (`org.bluez.LEAdvertisingManager1`) on the first adapter that supports it: Apple's company ID with an anonymous AirDrop advert and a random tag, every 100 ms. It withdraws the advert afterwards. An adapter that was off is turned on for the advert, and off again once the daemon's last advert is withdrawn, unless a device connected to it meanwhile, such as headphones: turning it off would then cut their sound. Turning Bluetooth off in GNOME also blocks it with rfkill: the daemon then lifts the block through GNOME's own setting (`BluetoothAirplaneMode` of gsd-rfkill), as the Bluetooth toggle does, and puts it back afterwards. This code is adapted from owly's CLI.

The daemon also knows where Bluetooth stands before browsing (`Bluetooth`): the first adapter with LE advertising, whether it is powered, and whether `/sys/class/rfkill` says a switch blocks it. It reads BlueZ again when an adapter comes or goes or changes, when BlueZ comes or goes, and every minute. Turning Bluetooth on for the advert asks nothing: it cuts no connection, and a device that connects meanwhile keeps Bluetooth on.

## Radio lease

The daemon holds at most one lease from owlyd, shared by visibility, browsing and each transfer: the first one takes it, the last one to finish gives it back. The lease has no time limit of its own; the daemon keeps the timers, so that a visibility period or a browse can change while it runs. owlyd ends the lease when the daemon leaves the bus, including after a crash. When the radio goes down on its own (card unplugged, failure), `State` goes back to `off`.

In exclusive mode, owlyd brings Wi-Fi back as root, which fails when the Wi-Fi password is in the user's keyring. The daemon notes the Wi-Fi connections that are up before taking the radio and brings them back up as the user afterwards, with `nmcli`. This code is adapted from owly's CLI.

## Settings

The settings are in GSettings, schema `io.github.antonin_biernacki.TuxDrop` (`data/gschema.xml.in`):

| Key | Default | Used by |
|---|---|---|
| `display-name` | Empty: GNOME's device name, else the host name | Daemon: the name nearby devices show |
| `receive-folder` | Empty: `~/TuxDrop` | Daemon: where received files go |
| `sidebar-bookmark` | `true` | `tuxdrop-daemon --prepare` and `--bookmark`: bookmark the receive folder in the sidebar of Files |
| `ask-before-receiving` | `true` | Daemon: turned off, requests are accepted without asking, only while visible for 10 minutes or less |
| `warn-wifi-off` | `true` | Extension, window, command: ask before becoming visible turns off Wi-Fi |
| `shortcut-send-clipboard` | Empty: none | Extension: keyboard shortcut for "Send Clipboard" |
| `shortcut-visibility` | Empty: none | Extension: keyboard shortcut that clicks the Quick Settings toggle |

Any program in the session can write GSettings, so the daemon checks every value it reads, and uses the default instead of a bad one, with a line in its log:

- Display name: spaces trimmed at both ends; no control character (line breaks, tabs, escape sequences); at most 63 bytes in UTF-8, the length of an mDNS label. It is only ever sent to other devices. A new name is used from the next visibility period, browse or transfer.
- Receive folder: an absolute path, in the home folder but not the home folder itself, and not in a hidden folder (`~/.config`, `~/.ssh`): the daemon could otherwise write there. Links are resolved before checking. The folder is created if it doesn't exist, and must be writable. When it can't be used, files go to `~/TuxDrop`, `ReceiveFolderProblem` says why, and the extension shows it in a notification.

The receive folder is bookmarked in the sidebar of Files, in GTK's bookmarks (`~/.config/gtk-3.0/bookmarks`), by `tuxdrop-daemon --prepare` before each start, and by `tuxdrop-daemon --bookmark`, which the settings window runs when `sidebar-bookmark` changes, when it opens, and when the bookmarks change while it is open: the daemon itself can't reach that file. The bookmark TuxDrop added is kept in `$XDG_STATE_HOME/tuxdrop-prepare/bookmark`, which the daemon can't see, so that it can't decide which line is changed: only that line is ever changed, in its place, and it follows the folder. A folder the user bookmarked already is left alone. When the user removes TuxDrop's bookmark, `sidebar-bookmark` turns off, and turning it on adds the bookmark again. Turned off, TuxDrop's line is removed.

The receive folder is checked before the daemon starts, outside its sandbox (see [security-model.md](security-model.md#sandbox)). Missing folders are created one at a time, once the real place of the part that exists is checked, so that a link never makes a folder elsewhere. `--prepare` notes the folder's device and inode, and the daemon refuses to start if the folder mounted for it has others: the folder could have been swapped for a link in between. When the setting changes, the daemon waits for it to stay the same for 2 seconds and for itself to be idle (not visible, not browsing, not sending), then exits with status 75, which systemd restarts (`RestartForceExitStatus=75`). It restarts the same way, once idle, when the folder is renamed or moved, to the trash or elsewhere, since the mount would follow it: the sandbox hides the folder's path, but the daemon watches the folder itself with inotify (`IN_MOVE_SELF`). A deleted folder is kept alive by the mount, and the kernel says nothing: the daemon finds it out when becoming visible, says so, and restarts to create it again. From then on it takes the radio no more: visibility, browsing or sending asked meanwhile fail with `NotNow`, saying to try again in a few seconds. Meanwhile, the settings window says under the folder that it is used once TuxDrop is no longer visible, searching or sending.

## Identifiers

Every public identifier (D-Bus name, application ID, GSettings schema, extension UUID) is derived from `identifiers.env`. Meson reads it at configure time and `common/build.rs` reads it when building the Rust crates.

## Icons

The logo is in `data/icons`: `tuxdrop.svg` in color, `tuxdrop-symbolic.svg` and `tuxdrop-disabled-symbolic.svg` on Adwaita's 16 px grid. Meson installs them in the `hicolor` icon theme as `io.github.antonin_biernacki.TuxDrop.svg`, `-symbolic.svg` and `-disabled-symbolic.svg`, which the send window, its `.desktop` file and its status pages use. The extension ships its own copy and loads it from its folder (`shell-extension/icons.js`), so that it shows even without the theme's: the symbolic icons for the toggle (crossed out while not visible) and the top bar, the color one for notifications and the About page. `tuxdrop-folder.svg` is `~/TuxDrop`'s icon in Files: `tuxdrop-daemon --prepare` sets it as the folder's `metadata::custom-icon-name`, through GIO, only on `~/TuxDrop`, so that a folder the user picked keeps its own. `tuxdrop-device-symbolic.svg` is a device of an unknown kind in the send window's list, `tuxdrop-link-symbolic.svg` a link to send, and `tuxdrop-ten-minutes-symbolic.svg` and `tuxdrop-until-off-symbolic.svg` are the icons of the menu's two periods. `tuxdrop-dot-symbolic.svg`, `tuxdrop-near-arcs-symbolic.svg` and `tuxdrop-far-arcs-symbolic.svg` are the logo's parts, which the top bar lights up in turn. While looking for devices, waiting and sending, the send window draws the logo itself (`window/src/logo.rs`), in the accent color, to light up its arcs one pair after the other. Once the sending ends, its far arcs join into a circle around a sign (`window/src/ending.rs`): a check mark once sent, a cross if declined, a bar if cancelled, an exclamation mark for a problem. `window/src/steady.rs` keeps the logo in the same place from one page to the next, where a status page alone would center the whole. Both stay still when GNOME's animations are off or reduced. The icons are drawn with fills only: GTK's own SVG renderer, which draws symbolic icons, leaves out strokes.

