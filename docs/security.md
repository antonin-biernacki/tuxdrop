# Security

TuxDrop makes the computer reachable by any device nearby while it is visible, so the code that reads what those devices send is kept away from the rest of the session.

## Threat model

- A nearby device, while the computer is visible to everyone, sends crafted requests or files, either to trick the user or to take over the daemon through a bug.
- A program in the user's session talks to the daemon over D-Bus. It runs as the same user, so it can't gain rights through TuxDrop; it could only deny service or mislead the interface.

## Protections

- Incoming requests need an explicit answer by default. There is no automatic acceptance for everyone.
- Incoming data is parsed in the session daemon, with the user's rights, never in GNOME Shell and never as root. The daemon runs in a sandbox, described below.
- Archives are extracted without absolute paths, `..` components or symbolic links, with limits on size and file count (done by `owly-airdrop`).
- Visibility is limited in time by default, and an icon in the top bar shows it while it is on.
- No telemetry. Logs stay local and never contain file contents.

## Sandbox

The daemon parses data from nearby devices, so a bug there must not give access to the rest of the session. systemd sandboxes it:

- The file system is read-only, except the receive folder, the state directory (`$XDG_STATE_HOME/tuxdrop`) and dconf's shared memory in `$XDG_RUNTIME_DIR/dconf`, which tells GSettings' readers that a value changed. `/tmp` is private.
- The home folder is hidden (`ProtectHome=tmpfs`), but for the state directory, dconf's database (`~/.config/dconf`, read-only) and, when TuxDrop is installed there as in `~/.local`, its programs and settings schema (read-only). The receive folder is mounted at `$XDG_RUNTIME_DIR/tuxdrop-receive`, where the daemon writes; it reports received files under their real path.
- Files to send come open from the client (`Send`). The daemon links each one, under its name, to `/proc/self/fd/N` in a folder of its private `/tmp`, which owly-airdrop reads, and removes the folder when the transfer ends. Folders are refused: a folder's descriptor leads to its parents through `..`.
- Only Unix, IPv6 and netlink sockets are allowed.
- `/run` is empty but for the filter's sockets, the folder link (read-only), the receive folder's mount and dconf's shared memory: no access to the system's sockets (Docker's, libvirt's, the smart card's...), nor to systemd, Wayland, PipeWire or the keyring. The system bus socket is hidden too.
- The daemon sees only its own processes, no device (camera, microphone) and no shared memory of the host. It has no capability, can't create namespaces, and its system calls are limited to those of a service (`@system-service`). Nothing runs from the folders it can write to, and the files it writes are the user's only (`UMask=0077`).
- The daemon reaches both buses through `xdg-dbus-proxy`, as Flatpak applications do. It runs in its own unit, `tuxdrop-dbus-proxy.service`, started and stopped with the daemon, and lets through only:

| Bus | Allowed |
|---|---|
| Session | Owning the daemon's name, and the calls clients make to it; reading and setting the properties of GNOME's Bluetooth block (`org.gnome.SettingsDaemon.Rfkill`); dconf's change signals, without its writes: the daemon can't change its own settings |
| System | owlyd; BlueZ: listing adapters and devices, reading their properties, setting the properties of an adapter (`hci0` to `hci7`) but not of a device, registering an advertisement on an adapter, receiving its object and property signals; hostnamed: reading the device name; NetworkManager: reading devices and connections, receiving its signals, and bringing a connection back up |

Without the filter, any program on the session bus can ask systemd to start a command outside the sandbox. The filter itself is sandboxed the same way, and sees only the two buses.

Before each start of the daemon, `tuxdrop-prepare.service` runs `tuxdrop-daemon --prepare` outside the daemon's sandbox. It checks the receive folder set, creates it, and points the link `$XDG_RUNTIME_DIR/tuxdrop/folder` at it. The daemon's unit mounts the target of that link, writable, at `$XDG_RUNTIME_DIR/tuxdrop-receive`, and the daemon can read the link but not move it. A separate unit, because systemd can't run an `ExecStartPre=+` step outside the sandbox with `TemporaryFileSystem=`. It has a lighter sandbox of its own: it can write to the home folder and reach the session bus, but not change the system, see other processes or use the network.

## Accepted risks

These are known and not fixed, because the fix would cost more than the risk, or because nothing can be done from TuxDrop.

- A program in the session can call `Answer` and accept every request, after making the computer visible with `SetVisible(0)`. It runs as the user already, and could read the same files without TuxDrop.
- A program in the session can take the daemon's D-Bus name before it starts, and would then receive the files clients send. Same reason.
- If the daemon were taken over, it could still turn every radio off through GNOME's rfkill settings, and bring up any NetworkManager connection, a VPN included, or read their settings: the D-Bus filter allows what the Bluetooth advertisement and the return of Wi-Fi need, and is not finer than that yet.
- The daemon can read the whole dconf database, and write dconf's shared memory, which GSettings needs to read its settings.
- The daemon can still reach IPv6 addresses beyond `awdl0` and abstract Unix sockets: systemd's address filters don't apply to user services.
