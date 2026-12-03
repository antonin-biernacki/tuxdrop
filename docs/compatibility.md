# Compatibility

## Hardware

TuxDrop works with the Wi-Fi cards owly supports: see owly's [supported hardware](https://github.com/t4t5/owly#supported-hardware), and check a card with `owly doctor`. Sending also needs a Bluetooth adapter with LE advertising, through BlueZ.

## GNOME

The extension supports GNOME Shell 48, 49, 50 and 51.

## Distributions

| Distribution | Tested versions | Notes |
|---|---|---|
| Debian | 13 | Installed from source, in a virtual machine with a USB Wi-Fi adapter, with GNOME Shell 48: receiving and the settings tested, sending not yet. A card that isn't connected to a network may not know its country: set it (see [troubleshooting.md](troubleshooting.md)). |
| Fedora Workstation | 45 | |
| Ubuntu | 26.04 | Installed from source, in a virtual machine with a USB Wi-Fi adapter: receiving and the settings tested, sending not yet. The sandbox is reduced, as AppArmor refuses user namespaces (see [security-model.md](security-model.md#reduced-sandbox)). A card that isn't connected to a network may not know its country: set it (see [troubleshooting.md](troubleshooting.md)). If ufw is on, it has to let the iPhone in. |
