# D-Bus API and settings

The session daemon's D-Bus interface, which the GNOME Shell extension, the send window and the `tuxdrop` command use, and the settings they read. How the parts fit together is in [architecture.md](architecture.md).

## Session D-Bus API

Name and object path come from `identifiers.env`: name `io.github.antonin_biernacki.TuxDrop`, object `/io/github/antonin_biernacki/TuxDrop`, interface `io.github.antonin_biernacki.TuxDrop.Daemon1`. This API is internal to the project and may change before 1.0.

### Members

| Member | Kind | Meaning |
|---|---|---|
| `SetVisible(u seconds)` | Method | Takes the radio from owlyd and becomes visible for `seconds`, 0 meaning until `Stop`. When already visible, only the end changes. While visible, the daemon receives |
| `Stop()` | Method | Stops being visible and gives the radio back, unless browsing still uses it. Does nothing when off. Requests still waiting are declined |
| `Browse(u seconds)` | Method | Looks for nearby receivers for `seconds`, at most 120 (clients renew it while they need it), 0 meaning that the caller is done. Each caller, by its D-Bus name, has its own end, and browsing lasts until the latest one: 0 only takes back the caller's end, and browsing stops when no caller is left. A caller that leaves the bus, as when it crashes, is done. A call made while a browse starts waits for it and joins it. Takes the radio for the time of the browse, or shares it when visible |
| `Peers() -> a(sss)` | Method | The receivers found by the running or the last browse: id, name, model, as `PeerFound` gives them. A browse that is already running sends no `PeerFound` again for the receivers it knows, so a client calls `Peers` after `Browse` |
| `Send(a(sh) files, s receiver) -> t` | Method | Sends files to a receiver from `PeerFound`: for each, the name the receiver sees and the file, opened for reading by the client, as a file descriptor. Regular files only: folders are refused. Returns the transfer id at once. At most 16 transfers run at once, 4 for one caller: more fail with `Busy`, since each keeps its files open. Takes the radio for the time of the transfer, or shares it. Does not require being visible |
| `NeedsWifiLeft(s receiver) -> b` | Method | Whether a Quick Share transfer to it stays on Bluetooth, which is slow, unless the Wi-Fi network in use is left: the card can't be on two |
| `MayLeaveWifi()` | Method | Lets the caller's next `Send` leave the Wi-Fi network in use until the transfer ends |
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
| `Compatibility` | Property, `s` | Whether visibility can work now, with AirDrop or Quick Share: `ready` as soon as one can, `turned-off` when both are off or missing, else what stops AirDrop: `unavailable` (owlyd can't be reached), `no-card`, `card-unplugged` (the card owly is set to use is missing), `card-unsupported`, `wifi-disconnected` and `wrong-network` (a card in shared mode, with Wi-Fi off or on a channel AirDrop can't use), or `needs-setup` (a setting or tool that only an administrator can add) |
| `CompatibilityReason` | Property, `s` | Why not, in owly's own words, for logs and `owly doctor`. Empty when ready. The extension words each state itself |
| `AirDrop` | Property, `s` | Where AirDrop stands: `ready`, `off` (the `airdrop` setting), or what stops it, in the words of `Compatibility` |
| `QuickShare` | Property, `s` | Where Quick Share stands: `ready`, `off` (the `quick-share` setting), or `missing` (rquickshare's service isn't installed) |
| `TurnsWifiOff` | Property, `b` | Whether becoming visible turns off the Wi-Fi connection that is up now |
| `Bluetooth` | Property, `s` | Where Bluetooth stands for browsing and sending: `ready`, `off` (turned on while needed, and off again afterwards), `blocked` (by a switch, a key or the firmware), `stopped` (BlueZ isn't running, while the kernel has an adapter) or `missing` (no adapter with LE advertising) |
| `Card` | Property, `a{sv}` | The card owly uses, from owlyd's report: `interface`, `driver`, `device` (USB or PCI id), `status` (`tested`...), `mode` (`shared`, `exclusive`, `active-monitor` or `concurrent`), `channel` (`u`) and `channels` (`au`, the AirDrop channels it can transmit on). Keys owlyd doesn't report are left out |
| `ReceiveFolder` | Property, `s` | The folder received files go to. Fixed while the daemon runs |
| `ReceiveFolderSetting` | Property, `s` | The `receive-folder` setting the folder in use comes from. Fixed while the daemon runs: when the setting differs, the new folder waits for the daemon to be idle |
| `ReceiveFolderProblem` | Property, `s` | Why the folder set is not used, in one sentence, for example `/home/me/.ssh is in a hidden folder.` Received files then go to the default folder. Empty when it is used |
| `Sandbox` | Property, `s` | `full`, `reduced` (the system refuses user namespaces: see [security-model.md](security-model.md#reduced-sandbox)), or `none` when the daemon was not started by its unit |

`State`, `VisibleUntil`, `AskBeforeReceiving`, `AcceptsWithoutAsking`, `Browsing`, `Busy`, `Transferring`, `Compatibility`, `CompatibilityReason`, `AirDrop`, `QuickShare`, `TurnsWifiOff`, `Card` and `Bluetooth` emit `PropertiesChanged`. Request ids and transfer ids are unique for the daemon's lifetime. Peer ids are the receiver's mDNS instance or its AWDL address, or `quickshare:` and its address and port. The model of a Quick Share device is `quickshare:` followed by `phone`, `tablet`, `computer` or nothing. Found receivers stay known after browsing ends, until the next browse. Every string in `IncomingRequest` and `RequestAccepted`, and the name and model in `PeerFound`, come from the other device and must be escaped before display.

### Errors

Errors are under `io.github.antonin_biernacki.TuxDrop.Error`: `Busy` (already starting, or another program holds the radio), `NotNow` (try again later, for example on the wrong Wi-Fi channel), `NoRadio`, `NotAuthorized`, `Unavailable` (owlyd can't be reached), `NoBluetooth` (no adapter, or Bluetooth is off and could not be turned on), `Failed`, `UnknownRequest` (answered, withdrawn or timed out), `UnknownPeer` (not found by browsing), `InvalidFiles` (no file, a relative path, or a file that can't be read), `InvalidUrls` (no link, too many, or not a web link), `UnknownTransfer` (not running).

### Trying it with busctl

```bash
busctl --user call io.github.antonin_biernacki.TuxDrop /io/github/antonin_biernacki/TuxDrop io.github.antonin_biernacki.TuxDrop.Daemon1 SetVisible u 600
busctl --user monitor io.github.antonin_biernacki.TuxDrop
busctl --user call io.github.antonin_biernacki.TuxDrop /io/github/antonin_biernacki/TuxDrop io.github.antonin_biernacki.TuxDrop.Daemon1 Answer tb 1 true
```

### Planned

- Signal: progress while receiving, once owly reports it.

## Settings

The settings are in GSettings, schema `io.github.antonin_biernacki.TuxDrop` (`data/gschema.xml.in`). The daemon checks every value it reads: see [architecture.md](architecture.md#settings).

| Key | Default | Used by |
|---|---|---|
| `display-name` | Empty: GNOME's device name, else the host name | Daemon: the name nearby devices show |
| `airdrop` | `true` | Daemon: use AirDrop |
| `quick-share` | `true` | Daemon: use Quick Share, when rquickshare's service is installed |
| `receive-folder` | Empty: the Downloads folder, or `~/TuxDrop` if that can't be used | Daemon: where received files go |
| `sidebar-bookmark` | `true` | `tuxdrop-daemon --prepare` and `--bookmark`: bookmark the receive folder in the sidebar of Files |
| `ask-before-receiving` | `true` | Daemon: turned off, requests are accepted without asking, only while visible for 10 minutes or less |
| `warn-wifi-off` | `true` | Extension, window, command: ask before becoming visible turns off Wi-Fi |
| `shortcut-send-clipboard` | Empty: none | Extension: keyboard shortcut for "Send Clipboard" |
| `shortcut-visibility` | Empty: none | Extension: keyboard shortcut that clicks the Quick Settings toggle |
