# Testing by hand

This guide first receives from an iPhone with the GNOME Shell extension, without a terminal, and sends to it with the `tuxdrop` command. The rest drives the session daemon with `busctl`, to receive a photo then send one, without any user interface.

## Before starting

- owly is installed and `owly doctor` ends with `ready`.
- The iPhone is unlocked, near the computer, with AirDrop set to "Everyone for 10 Minutes".
- TCP port 8771 is open on `awdl0` in the firewall. Fedora Workstation allows it by default.
- To send: Bluetooth is available. The daemon turns it on for the time of the transfer if it is off.

## Receive with the extension

Install TuxDrop (see [Installation](../README.md#installation), or [development.md](development.md) from the source), log out and back in: the extension turns on at this first login. Check it:

```bash
gnome-extensions info tuxdrop@antonin-biernacki.github.io
```

If it says it is not enabled, as after installing in `~/.local`, `gnome-extensions enable tuxdrop@antonin-biernacki.github.io` turns it on in the running session.

1. Turn on the TuxDrop toggle in Quick Settings. Its subtitle shows the time left, and an icon shows in the top bar.
2. On the iPhone, share a photo with AirDrop: the computer is listed under GNOME's device name.
3. A notification shows the sender, the photo's name and size, and Decline and Accept. Accept: a second notification says the photo was received, and a click opens `~/TuxDrop` in Files with the photo selected.
4. Send another photo and click Decline: nothing is written to `~/TuxDrop`.
5. Send another photo and leave the notification: it goes away after 30 s, and the request is declined.
6. Share a web page from Safari and accept it: a notification shows the link, and Open Link opens it in the default browser.
7. In TuxDrop Settings, Notifications, turn off "Ask Before Receiving": a dialog asks first; choose Stop Asking. Turn the toggle on with "Visible for 10 Minutes": the menu says "Accepting without asking", and a photo shared from the iPhone arrives without a request, with the notification that says it was received. Pick "Visible Until Turned Off": the next photo asks again. Turn "Ask Before Receiving" back on.
8. Turn the toggle off: the top bar icon goes away.

To follow what the daemon does meanwhile:

```bash
journalctl --user -u tuxdrop-daemon -f
```

## Send from the terminal

Install TuxDrop as above. `tuxdrop` is installed in the `bin` folder of the prefix, `~/.local/bin` in [development.md](development.md).

1. Run `tuxdrop send /usr/share/pixmaps/faces/bicycle.jpg`. The iPhone shows up in the list within a few seconds, with `(iPhone)` after its name. If no device answers after 10 s, a reminder of what the iPhone needs shows under the list.
2. Choose it with the arrow keys and press Enter. `Waiting for ... to accept...` shows, and the iPhone shows the request.
3. Accept on the iPhone: `Sending to ...` shows with the progress on the same line, such as `42 % (1.2 MB / 2.9 MB)`, then `Sent to ...`, the exit status is 0, and the photo is in Photos.
4. Send again and decline on the iPhone: `... declined.` shows, and the exit status is 3.
5. Send again and press Ctrl-C while the iPhone shows the request: `Cancelling...` then `Cancelled.` show, the request goes away on the iPhone, and the exit status is 130.
6. Without the list: `tuxdrop send --to "NAME" FILE`, with the iPhone's name exactly as it shows in the list, case included. If no device has this name after 30 s, the exit status is 4.
7. `tuxdrop send --to "NAME" --url https://gnome.org`: once accepted, the page opens in the iPhone's browser.
8. `printf 'Shopping list\nbread, caf\303\251\n' | tuxdrop send --to "NAME" --text -`: it arrives as `Shopping list.txt`, which opens in Files on the iPhone, with the accent of "cafe" shown right (`\303\251` is "e" with an acute accent in UTF-8).

`tuxdrop send --help` lists every exit status.

## Send from Nautilus

With `nautilus-python` installed (`sudo dnf install nautilus-python` on Fedora), run `nautilus -q`, then open Files again.

1. Right-click a photo: the menu has "Send with TuxDrop". Click it: the TuxDrop window opens with the photo in the "To Send" card at its top, with its size, and sends as below.
2. Select several files: the card shows their names, then how many they are and their size. Select a folder: the window says folders can't be sent yet.
3. Right-click a photo in Recent or Starred: the entry is there too.
4. Right-click a file on a remote location, such as an SFTP server: the entry is not there.
5. With the window open after a transfer, send another file from Nautilus: the same window takes it, in its card. During a transfer, a second window opens instead.

## Send with the window

1. Run `~/.local/libexec/tuxdrop-window /usr/share/pixmaps/faces/bicycle.jpg`. The window shows `bicycle.jpg` in its card, and looks for devices: the logo lights up from its dot outwards, again and again, and stays still with Reduced Motion turned on in GNOME's settings, in Accessibility, Seeing. After 10 s without any, it reminds what the iPhone needs.
2. The iPhone shows up in the list within a few seconds, with a phone icon.
3. Click it: the card goes away, the window shows `Waiting for ...` with Cancel, and the iPhone shows the request.
4. The icon of the top bar, still while looking for devices, is animated from the click to the end of the transfer. Accept on the iPhone: the window shows `Sending to ...` with a progress bar and the size sent under it, then `Sent to ...`, as the logo turns into a check mark, with Close and Send to Another Device. The logo stays in the same place from `Waiting for ...` on, whatever the outcome.
5. Click Send to Another Device: the card and the list are back at once, with the iPhone in it. Click it again and decline on the iPhone: the window shows `Declined`, as the logo turns into a cross.
6. Choose a Device, click the iPhone, then Cancel while it shows the request: the window shows `Cancelling...`, then `Cancelled`, as the logo turns into a bar, and the request goes away on the iPhone.
7. Send again and close the window while the iPhone shows the request: the window asks before cancelling. Cancel Sending closes it and the request goes away.
8. Run `DBUS_SESSION_BUS_ADDRESS=unix:path=/nowhere ~/.local/libexec/tuxdrop-window /usr/share/pixmaps/faces/bicycle.jpg`: without the session bus, the window shows `Can't Send`, as the logo turns into an exclamation mark.
9. Run `~/.local/libexec/tuxdrop-window /tmp`: a small window shows `Can't Send` with the same exclamation mark, and Close.
10. Close the window: `journalctl --user -u tuxdrop-daemon` shows `browsing stopped`.

## Send the clipboard

1. Copy nothing yet, or clear the clipboard, and open the TuxDrop menu in Quick Settings: "Send Clipboard" is greyed out.
2. Select two files in Files and press Ctrl+C. "Send Clipboard" opens the window with both in its card.
3. Take a screenshot with Print Screen, then "Send Clipboard": the card shows `Image.png` with an image icon, and its size in pixels. It arrives in Photos.
4. Copy `https://gnome.org`: the card shows the link with a chain icon, and it opens in the iPhone's browser.
5. Copy two lines of text with accents: the card shows their start on one line with a clipboard icon, and they arrive as a `.txt` file named after the first words. Copy a `.txt` file in Files instead: the card shows its name with a sheet.
6. With Clipboard Indicator, copy a photo in Files, copy a text, then pick the photo's path in the history: the card shows the photo's file, not a `.txt`.
7. `~/.local/libexec/tuxdrop-window --clipboard` does the same from a terminal.

While the window is open, `tuxdrop devices` lists the same devices at once: a program that joins a running browse reads them with `Peers`.

Other commands, with the iPhone nearby:

1. `tuxdrop devices` lists the iPhone within 10 s, by the name `--to` expects, then `(iPhone)`.
2. `tuxdrop status` says `TuxDrop is ready, and not visible.`
3. `tuxdrop visible` makes the computer visible for 10 minutes: the Quick Settings toggle turns on, and `tuxdrop status` says the time left. Share a photo from the iPhone: the notification shows as usual. `tuxdrop visible --for 90s` changes the end, and `tuxdrop visible --until-off` stays visible until stopped.
4. `tuxdrop stop` says `TuxDrop is no longer visible.`, and the toggle turns off.

## Build and start the daemon

```bash
cargo build
TUXDROP_LOG=debug ./target/debug/tuxdrop-daemon
```

The daemon stays in the foreground and logs to the terminal. Use a second terminal for the commands below. When the daemon is installed, D-Bus starts it on the first call instead, and its logs are in `journalctl --user -u tuxdrop-daemon`.

To shorten the commands:

```bash
N=io.github.antonin_biernacki.TuxDrop
P=/io/github/antonin_biernacki/TuxDrop
I=$N.Daemon1
```

## Become visible

```bash
busctl --user call $N $P $I SetVisible u 600
busctl --user get-property $N $P $I State
```

```text
s "visible"
```

The computer now appears on the iPhone under GNOME's device name.

## Receive

In a third terminal, follow the daemon's signals:

```bash
busctl --user monitor $N
```

Send a photo from the iPhone. An `IncomingRequest` signal arrives, with the request id first. Answer within 30 s, otherwise the request is declined:

```bash
busctl --user call $N $P $I Answer tb 1 true
```

Once the transfer ends, `TransferDone` gives the paths of the received files, in `~/TuxDrop`.

## Stop

```bash
busctl --user call $N $P $I Stop
```

The radio is given back to owlyd. Stopping the daemon with Ctrl-C does the same.

## Find the iPhone

Sending does not require being visible. Keep `busctl --user monitor $N` running, and look for nearby receivers for 30 s:

```bash
busctl --user call $N $P $I Browse u 30
```

A `PeerFound` signal arrives for the iPhone, usually within a few seconds, with its id first: an mDNS instance such as `8bb34818797e`, or an AWDL address such as `46:58:98:81:7e:c5`. The model may be empty. The iPhone stays known after browsing ends, until the next `Browse`. `Browse u 0` only takes back the end asked by the same connection, and each `busctl` call opens a new one: from `busctl`, the browse runs until its end.

## Send

Send a file to the id from `PeerFound`. The daemon can't open it itself: it takes, for each file, the name the receiver sees and the file opened for reading. Here the shell opens it as file descriptor 3, and `busctl` passes it:

```bash
busctl --user call $N $P $I Send 'a(sh)s' 1 hummingbird.jpg 3 46:58:98:81:7e:c5 3</usr/share/pixmaps/faces/hummingbird.jpg
```

```text
t 1
```

The reply is the transfer id. The iPhone shows the request: once it is accepted, `SendAccepted` then `SendDone` arrive, and the photo is in Photos. If it is declined, `SendDeclined` arrives. To cancel a transfer that is still waiting or uploading:

```bash
busctl --user call $N $P $I Cancel t 1
```

`SendFailed` arrives with `Cancelled.`, and the request goes away on the iPhone.

## When something goes wrong

| Symptom | Check |
|---|---|
| `SetVisible` fails with `Busy` | Another program holds the radio, such as `owly radio up` |
| `SetVisible` fails with `Unavailable` | owlyd can't be reached: is owly installed? |
| `SetVisible` fails with `NotNow` | Read the message: for a card in shared mode, Wi-Fi has to be on channel 6, 44 or 149 |
| The computer doesn't appear on the iPhone | AirDrop on the iPhone set to "Everyone for 10 Minutes", screen on, and the firewall rule for port 8771 |
| `Answer` fails with `UnknownRequest` | More than 30 s went by, or the sender cancelled |
| `Browse` or `Send` fails with `NoBluetooth` | No Bluetooth adapter, or it is blocked (`rfkill list`) |
| No `PeerFound` for the iPhone | Unlocked, screen on, AirDrop set to "Everyone for 10 Minutes", near the computer |
| `Send` fails with `UnknownPeer` | Browse first: the id comes from `PeerFound`, and the daemon forgets it when it restarts or a new browse starts |
| `SendFailed` says the receiver did not answer | The iPhone went to sleep or changed its AWDL address: browse again |
