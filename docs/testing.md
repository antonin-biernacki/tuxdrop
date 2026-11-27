# Testing the daemon by hand

Until the GNOME Shell extension exists (version 0.3), the session daemon is driven with `busctl`. This guide receives a photo from an iPhone without any user interface.

## Before starting

- owly is installed and `owly doctor` ends with `ready`.
- The iPhone is unlocked, near the computer, with AirDrop set to "Everyone for 10 Minutes".
- TCP port 8771 is open on `awdl0` in the firewall. Fedora Workstation allows it by default.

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

## When something goes wrong

| Symptom | Check |
|---|---|
| `SetVisible` fails with `Busy` | Another program holds the radio, such as `owly radio up` |
| `SetVisible` fails with `Unavailable` | owlyd can't be reached: is owly installed? |
| `SetVisible` fails with `NotNow` | Read the message: for a card in shared mode, Wi-Fi has to be on channel 6, 44 or 149 |
| The computer doesn't appear on the iPhone | AirDrop on the iPhone set to "Everyone for 10 Minutes", screen on, and the firewall rule for port 8771 |
| `Answer` fails with `UnknownRequest` | More than 30 s went by, or the sender cancelled |
