# Troubleshooting

What the TuxDrop toggle says when the computer can't become visible, and what the send window and the `tuxdrop` command say when they can't look for devices, and what to do. The "Help" entry of the toggle's menu, and the "Help" button of the window, open the matching section.

For the exact reason, run `owly doctor` in a terminal, or read the daemon's log:

```bash
journalctl --user -u tuxdrop-daemon
```

## The service isn't running

The toggle can't reach the TuxDrop session daemon.

- Check its log with the command above. A crash shows there.
- The daemon starts only once its D-Bus filter is up: check `journalctl --user -u tuxdrop-dbus-proxy`, and that `xdg-dbus-proxy` is installed.
- `status=226/NAMESPACE` in `systemctl --user status tuxdrop-daemon tuxdrop-dbus-proxy tuxdrop-prepare` means the system refused the user namespace of the sandbox, and `tuxdrop-generator` didn't run: check that it is installed in `/usr/lib/systemd/user-generators` (or `/usr/local/lib`), then run `systemctl --user daemon-reload`. See [reduced sandbox](security-model.md#reduced-sandbox).
- Start it by hand to see what it says: `/usr/libexec/tuxdrop-daemon` (or `~/.local/libexec/tuxdrop-daemon` for a local install).
- If the daemon isn't installed, install TuxDrop again: see [Installation](../README.md#installation).

## A component is missing

TuxDrop uses [owly](https://github.com/t4t5/owly) to drive the Wi-Fi card, through its system service `owlyd`, and can't reach it.

- Check that owly is installed: `owly doctor`.
- Check that its service runs: `systemctl status owlyd`.
- If owly isn't installed, install it: see [owly's installation](https://github.com/t4t5/owly#install).

## Not on this network

The Wi-Fi card works in shared mode: it keeps Wi-Fi connected and runs TuxDrop at the same time, on the same channel as the Wi-Fi network. Apple devices only use channels 6, 44 and 149, so this only works when the network is on one of those.

- On a network you manage, set the router's Wi-Fi to channel 6, 44 or 149. On 5 GHz, 44 or 149 is faster.
- Otherwise, use a compatible USB Wi-Fi adapter: owly runs it in exclusive mode, on a channel of its own, whatever the network. See [the supported hardware](https://github.com/t4t5/owly#supported-hardware).

## Needs setup

owly needs a setting or a tool, which only an administrator can add. `owly doctor` says which. The usual ones:

- **The country.** The card doesn't know where it is, so it follows the strictest radio rules, which forbid the channels TuxDrop needs. Set `country` to your country's two-letter code in `/etc/owly/radio.toml`, for example `country = "FR"`.
- **hostapd.** Some cards have no ad-hoc mode, and owly then runs a hidden access point with hostapd: install it, for example `sudo dnf install hostapd`.
- **owly's settings** in `/etc/owly/radio.toml` can't be read: check the file.

See [owly's configuration](https://github.com/t4t5/owly#configuration) for every setting.

## Nearby devices don't see the computer

TuxDrop is visible, but the computer doesn't show in AirDrop on the other device.

- **The device.** In AirDrop's settings, let everyone send to it ("Everyone for 10 Minutes" on an iPhone or iPad), keep its screen on, and stay within a few meters.
- **The country.** Run `iw reg get`. If it says `country 00`, the card doesn't know where it is: nearby devices may not see the computer on 5 GHz, even when `owly doctor` says `ready`. Set `country` to your country's two-letter code in `/etc/owly/radio.toml`, for example `country = "FR"`, then turn TuxDrop off and on again. Create the file if it doesn't exist. `sudo iw reg set FR` works too, until the next restart.
- **The firewall.** Nearby devices connect to TCP port 8771 on `awdl0`. If a firewall is on, such as ufw (`sudo ufw status`), it has to let TCP 8771 in from `fe80::/10` on `awdl0`. With ufw: `sudo ufw allow in on awdl0 from fe80::/10 to any port 8771 proto tcp`. TuxDrop can't read the firewall's rules, so while ufw is on, the General page of the settings says so, with this command to copy.

## No Bluetooth

Looking for devices and sending need Bluetooth: an iPhone only answers once a Bluetooth advertisement has woken it. Receiving doesn't need it. TuxDrop found no Bluetooth adapter that can advertise.

- Check that the computer has Bluetooth: `bluetoothctl list`.
- A computer without Bluetooth can use a USB Bluetooth adapter.

## The Bluetooth service isn't running

Looking for devices and sending need Bluetooth, and the computer has an adapter, but BlueZ, the Bluetooth service, isn't running. Some distributions, such as Arch Linux, don't start it after it is installed. Start it, and have it start with the computer:

```bash
sudo systemctl enable --now bluetooth
```

TuxDrop sees it as soon as it runs.

## Bluetooth is blocked

A switch, a key or the firmware blocks Bluetooth, and no program can lift it. TuxDrop turns Bluetooth on by itself when it is only off.

- Look for a wireless switch on the computer, or a key with an airplane or a wireless icon.
- `rfkill list bluetooth` shows "Hard blocked: yes" while it lasts.

## Quick Share

Quick Share needs rquickshare's service: see [its instructions](https://github.com/Martichou/rquickshare/tree/master/service). The settings say when it isn't installed. TuxDrop uses AirDrop, Quick Share or both, as set under Devices in the settings.

If an Android device and the computer don't see each other:

- **The network.** Both have to be on the same one. Guest networks and some routers keep devices apart.
- **The device.** Its Quick Share must be set to be visible to everyone. To send to it, open its Quick Share page if it doesn't show up.
- **The firewall.** Android devices connect to TCP port 8772. With ufw: `sudo ufw allow 8772/tcp`.
- **AirDrop's mode.** With a Wi-Fi card in exclusive mode, AirDrop turns Wi-Fi off, and Quick Share loses its network. Turn AirDrop off in the settings meanwhile.

Its logs are in `journalctl --user -u rquickshare-service`.
