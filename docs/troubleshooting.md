# Troubleshooting

What the OwlyPost toggle says when the computer can't become visible, and what to do. The "Help" entry of the toggle's menu opens the matching section.

For the exact reason, run `owly doctor` in a terminal, or read the daemon's log:

```bash
journalctl --user -u owlypost-daemon
```

## The service isn't running

The toggle can't reach the OwlyPost session daemon.

- Check its log with the command above. A crash shows there.
- Start it by hand to see what it says: `/usr/libexec/owlypost-daemon` (or `~/.local/libexec/owlypost-daemon` for a local install).
- If the daemon isn't installed, install OwlyPost again: see [Installation](../README.md#installation).

## A component is missing

OwlyPost uses [owly](https://github.com/t4t5/owly) to drive the Wi-Fi card, through its system service `owlyd`, and can't reach it.

- Check that owly is installed: `owly doctor`.
- Check that its service runs: `systemctl status owlyd`.
- If owly isn't installed, install it: see [owly's installation](https://github.com/t4t5/owly#install).

## Not on this network

The Wi-Fi card works in shared mode: it keeps Wi-Fi connected and runs OwlyPost at the same time, on the same channel as the Wi-Fi network. Apple devices only use channels 6, 44 and 149, so this only works when the network is on one of those.

- On a network you manage, set the router's Wi-Fi to channel 6, 44 or 149. On 5 GHz, 44 or 149 is faster.
- Otherwise, use a compatible USB Wi-Fi adapter: owly runs it in exclusive mode, on a channel of its own, whatever the network. See [the supported hardware](https://github.com/t4t5/owly#supported-hardware).

## Needs setup

owly needs a setting or a tool, which only an administrator can add. `owly doctor` says which. The usual ones:

- **The country.** The card doesn't know where it is, so it follows the strictest radio rules, which forbid the channels OwlyPost needs. Set `country` to your country's two-letter code in `/etc/owly/radio.toml`, for example `country = "FR"`.
- **hostapd.** Some cards have no ad-hoc mode, and owly then runs a hidden access point with hostapd: install it, for example `sudo dnf install hostapd`.
- **owly's settings** in `/etc/owly/radio.toml` can't be read: check the file.

See [owly's configuration](https://github.com/t4t5/owly#configuration) for every setting.
