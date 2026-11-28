# Roadmap

Each version has a matching milestone on GitHub.

| Version | Content | Done when | Status |
|---|---|---|---|
| 0.0 | Skeleton: Meson and Cargo build, CI, license, minimal README | CI passes on the empty project | Done |
| 0.1 | Daemon: receive files into `~/OwlyPost`, pending requests waiting for an answer, session D-Bus API | A photo sent from an iPhone is accepted with `busctl` | Done |
| 0.2 | Daemon: discovery and sending | A file reaches an iPhone through `busctl` | Done |
| 0.3 | GNOME Shell extension: Quick Settings toggle, visibility timer, notifications with Accept and Decline, compatibility state | Receiving works without a terminal | Planned |
| 0.4 | GTK4 window to pick a receiver, Nautilus extension, `owlypost send` command | Sending works from Nautilus and from the terminal, without `busctl` | Planned |
| 0.5 | Settings, French translation, sidebar bookmark for the download folder, warnings | All features planned for 1.0 are in | Planned |
| 1.0 | RPM package on COPR, complete README | Someone else can install it | Planned |

## Later

- Transfer progress in notifications.
- Sending links.
- `.deb` package.
- Publication on extensions.gnome.org.
- Firewall check for TCP port 8771 on `awdl0`.
