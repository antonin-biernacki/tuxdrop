# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Session daemon: owns its name on the session bus and serves a first `Version` property. A second daemon stops at once.
- systemd user service and D-Bus activation file for the daemon, installed by Meson.
- Visibility: `SetVisible(seconds)` and `Stop()` take and give back owlyd's radio, with the `State` and `VisibleUntil` properties. Wi-Fi connections are brought back up as the user after exclusive mode.

## [0.0.0] - 2026-11-26

### Added

- Project skeleton: Cargo workspace, Meson build, GNOME Shell extension stub, CI.

[Unreleased]: https://github.com/antonin-biernacki/owlypost/compare/v0.0.0...HEAD
[0.0.0]: https://github.com/antonin-biernacki/owlypost/releases/tag/v0.0.0
