# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0] - 2026-11-26

### Added

- Session daemon: owns its name on the session bus and serves a first `Version` property. A second daemon stops at once.
- systemd user service and D-Bus activation file for the daemon, installed by Meson.
- Visibility: `SetVisible(seconds)` and `Stop()` take and give back owlyd's radio, with the `State` and `VisibleUntil` properties. Wi-Fi connections are brought back up as the user after exclusive mode.
- Receiving while visible: files go to `~/OwlyPost`. Requests are announced with `IncomingRequest` and answered with `Answer`, or declined after 30 s.
- The mDNS service ID is kept between starts, so that nearby iPhones don't list the computer twice.
- Sandboxing of the user service: read-only file system except the download folder and the state directory.

## [0.0.0] - 2026-11-26

### Added

- Project skeleton: Cargo workspace, Meson build, GNOME Shell extension stub, CI.

[Unreleased]: https://github.com/antonin-biernacki/owlypost/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/antonin-biernacki/owlypost/compare/v0.0.0...v0.1.0
[0.0.0]: https://github.com/antonin-biernacki/owlypost/releases/tag/v0.0.0
