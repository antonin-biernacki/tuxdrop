# Compatibility

## Hardware

TuxDrop works with the Wi-Fi cards owly supports: see owly's [supported hardware](https://github.com/t4t5/owly#supported-hardware), and check a card with `owly doctor`. Sending also needs a Bluetooth adapter with LE advertising, through BlueZ.

## GNOME

The extension supports GNOME Shell 48, 49, 50 and 51.

## Distributions

| Distribution | Tested versions | Notes |
|---|---|---|
| Arch Linux | rolling | Sending needs the Bluetooth service: `sudo systemctl enable --now bluetooth`. |
| Debian | 13 | |
| Fedora Workstation | 44, 45 | |
| Ubuntu | 26.04 | The sandbox is reduced, as AppArmor refuses user namespaces (see [security-model.md](security-model.md#reduced-sandbox)). If ufw is on, it has to let the iPhone in. |

A Wi-Fi card that isn't connected to a network may not know its country: set it (see [troubleshooting.md](troubleshooting.md)).
