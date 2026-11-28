# Testing the daemon by hand

Until the GNOME Shell extension exists (version 0.3), the session daemon is driven with `busctl`. This guide receives a photo from an iPhone, then sends one to it, without any user interface.

## Before starting

- owly is installed and `owly doctor` ends with `ready`.
- The iPhone is unlocked, near the computer, with AirDrop set to "Everyone for 10 Minutes".
- TCP port 8771 is open on `awdl0` in the firewall. Fedora Workstation allows it by default.
- To send: Bluetooth is available. The daemon turns it on for the time of the transfer if it is off.

## Build and start the daemon

```bash
cargo build
OWLYPOST_LOG=debug ./target/debug/owlypost-daemon
```

The daemon stays in the foreground and logs to the terminal. Use a second terminal for the commands below. When the daemon is installed, D-Bus starts it on the first call instead, and its logs are in `journalctl --user -u owlypost-daemon`.

To shorten the commands:

```bash
N=io.github.antonin_biernacki.OwlyPost
P=/io/github/antonin_biernacki/OwlyPost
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

Once the transfer ends, `TransferDone` gives the paths of the received files, in `~/OwlyPost`.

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

A `PeerFound` signal arrives for the iPhone, usually within a few seconds, with its id first: an mDNS instance such as `8bb34818797e`, or an AWDL address such as `46:58:98:81:7e:c5`. The model may be empty. The iPhone stays known after browsing ends, until the next `Browse`. `Browse u 0` stops browsing early.

## Send

Send a file by its absolute path, to the id from `PeerFound`:

```bash
busctl --user call $N $P $I Send ass 1 /usr/share/pixmaps/faces/hummingbird.jpg 46:58:98:81:7e:c5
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
