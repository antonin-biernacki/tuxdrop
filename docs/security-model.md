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
| Session | Owning the daemon's name, and the calls clients make to it; rquickshare's service, for Quick Share; reading and setting the properties of GNOME's Bluetooth block (`org.gnome.SettingsDaemon.Rfkill`); dconf's change signals, without its writes: the daemon can't change its own settings |
| System | owlyd; BlueZ: listing adapters and devices, reading their properties, setting the properties of an adapter (`hci0` to `hci7`) but not of a device, registering an advertisement on an adapter, receiving its object and property signals; hostnamed: reading the device name; NetworkManager: reading devices and connections, receiving its signals, and bringing a connection back up |

Without the filter, any program on the session bus can ask systemd to start a command outside the sandbox. The filter itself is sandboxed the same way, and sees only the two buses.

At the first login after installing, `tuxdrop-daemon --enable-extension` runs from an autostart file, outside any sandbox, as any startup application. It reads nothing from other devices, and only adds the extension to GNOME Shell's `enabled-extensions`, once per user.

### Receive folder

Before each start of the daemon, `tuxdrop-prepare.service` runs `tuxdrop-daemon --prepare` outside the daemon's sandbox. It checks the receive folder set, creates it, and points the link `$XDG_RUNTIME_DIR/tuxdrop/folder` at it. The daemon's unit mounts the target of that link, writable, at `$XDG_RUNTIME_DIR/tuxdrop-receive`, and the daemon can read the link but not move it. A separate unit, because systemd can't run an `ExecStartPre=+` step outside the sandbox with `TemporaryFileSystem=`. It has a lighter sandbox of its own: it can write to the home folder and reach the session bus, but not change the system, see other processes or use the network.

- Missing folders are created one at a time, once the real place of the part that exists is checked, so that a link never makes a folder elsewhere.
- `--prepare` notes the folder's device and inode, and the daemon refuses to start if the folder mounted for it has others: the folder could have been swapped for a link in between.
- When the setting changes, the daemon waits for it to stay the same for 2 seconds and for itself to be idle (not visible, not browsing, not sending), then exits with status 75, which systemd restarts (`RestartForceExitStatus=75`). Meanwhile, the settings window says under the folder that it is used once TuxDrop is no longer visible, searching or sending.
- It restarts the same way, once idle, when the folder is renamed or moved, to the trash or elsewhere, since the mount would follow it: the sandbox hides the folder's path, but the daemon watches the folder itself with inotify (`IN_MOVE_SELF`).
- A deleted folder is kept alive by the mount, and the kernel says nothing: the daemon finds it out when becoming visible, says so, and restarts to create it again. From then on it takes the radio no more: visibility, browsing or sending asked meanwhile fail with `NotNow`, saying to try again in a few seconds.

## Reduced sandbox

systemd hides files from a user service only inside a user namespace. Some systems refuse them to unprivileged programs: Ubuntu does, since 24.04, through AppArmor (`kernel.apparmor_restrict_unprivileged_userns`). There, the three units would not start at all.

So each unit keeps the part of its sandbox that needs a user namespace in a drop-in of its own, `isolation.conf`, next to the unit. Each time the user's service manager starts or reloads, `tuxdrop-generator`, a systemd user generator, tries what systemd does for them: a user namespace, a mount namespace, and a mount in it. If that works, it does nothing, and the sandbox is the one described above. If not, it replaces the three drop-ins with ones that leave that part out. TuxDrop doesn't ask to change the system's setting.

What stays: the D-Bus filter, the system call filter, no new privileges (the daemon has no capability and can't gain one), no namespaces, the address families, a private keyring, and `UMask=0077`. What goes: the read-only and hidden file system, the private `/tmp`, `/run` and devices, and the private process list. The daemon then writes the receive folder in place, and can read and write every file of the user, as any program of the session can. It can also reach the session's other sockets, Wayland's, PipeWire's, and the buses themselves without the filter: the filter then only limits what the daemon does when it works as intended.

The daemon's `Sandbox` property says `reduced` then, and the settings window says it under General. Run `systemctl --user daemon-reload` after changing the system's setting: logging out and back in doesn't always do it.

## Quick Share

What Quick Share devices send is parsed by rquickshare's service, not by the daemon. It listens on the network only while visible, on every interface, a VPN's included. Its unit limits its system calls and privileges, but doesn't hide the files from it: it writes the receive folder in place. The daemon passes it the folder, the name, and the files to send already open. The user is asked as for AirDrop, and received links are never opened by themselves. Turn it off in the settings, or don't install it, to do without.

## Accepted risks

These are known and not fixed, because the fix would cost more than the risk, or because nothing can be done from TuxDrop.

- With "Ask Before Receiving" turned off, any device nearby can send files without being accepted, while the computer is visible for 10 minutes or less. Turning it off asks for confirmation first, visible for longer always asks, a notification says what was received and from whom, and received links are never opened by themselves.
- A program in the session can call `Answer` and accept every request, after making the computer visible with `SetVisible(0)`. It runs as the user already, and could read the same files without TuxDrop.
- A program in the session can take the daemon's D-Bus name before it starts, and would then receive the files clients send. Same reason.
- If the daemon were taken over, it could still turn every radio off through GNOME's rfkill settings, and bring up any NetworkManager connection, a VPN included, or read their settings: the D-Bus filter allows what the Bluetooth advertisement and the return of Wi-Fi need, and is not finer than that yet.
- The daemon can read the whole dconf database, and write dconf's shared memory, which GSettings needs to read its settings.
- The daemon can still reach IPv6 addresses beyond `awdl0` and abstract Unix sockets: systemd's address filters don't apply to user services.
- Where the system refuses user namespaces, the daemon runs in the [reduced sandbox](#reduced-sandbox): a bug in it could reach every file of the user and the session's sockets. Doing better would mean an AppArmor profile that lets every user service create them, or a sandbox of TuxDrop's own, which those systems restrict the same way.
