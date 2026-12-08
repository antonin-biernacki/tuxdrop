# Contributing to TuxDrop

Bug reports, tests on other hardware, translations and pull requests are all welcome, small ones too.

## Reporting a bug

Open an [issue](https://github.com/antonin-biernacki/tuxdrop/issues/new/choose). The most useful part is the debug information: in TuxDrop Settings, About, the copy button gives the versions and the Wi-Fi card in one go, without any device name, host name or path. Say also which Apple device you used, and paste the daemon's log if you can:

```bash
journalctl --user -u tuxdrop-daemon --since "15 min ago"
```

Read it before pasting: it can hold file and device names.

If the problem also shows with owly alone (`owly send`, `owly receive`), it is probably in [owly](https://github.com/t4t5/owly/issues): reporting it there helps both projects.

## Security issues

Please report them privately, from the [Security tab](https://github.com/antonin-biernacki/tuxdrop/security), rather than in a public issue.

## Pull requests

Small fixes can go straight to a pull request. For a bigger change, opening an issue first saves you work if it doesn't fit.

In the pull request, say what it changes and how you tried it: your distribution, GNOME version and Wi-Fi card, and the Apple device if it touches sending or receiving. The CI runs the tests, linters and package builds on each pull request, so you don't need to set them up; [docs/development.md](docs/development.md) explains how to build, try and test locally if you want to.

New texts in the interface are in English; add the French translation in `po/fr.po` if you can, or leave it and it will be done before the release.

Contributions are under the [MIT license](LICENSE), as the rest of the project.
