<p align="center">
  <img src="assets/logo.png" alt="IPTiVi logo" width="160">
</p>

<h1 align="center">IPTiVi</h1>

[![CI](https://github.com/uxname/IPTiVi/actions/workflows/ci.yml/badge.svg)](https://github.com/uxname/IPTiVi/actions/workflows/ci.yml)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg)](LICENSE)
[![Release](https://img.shields.io/github/v/release/uxname/IPTiVi)](https://github.com/uxname/IPTiVi/releases)

**A calm IPTV player for Linux TVs.** Big buttons, large text, mouse and keyboard, no manuals needed.
Built in Rust with [GPUI](https://github.com/zed-industries/zed) and [libmpv](https://mpv.io/).

English · [Русский](README.ru.md)

> **IPTiVi contains no channels and no playlists.** You connect your own, legally obtained source
> (an M3U playlist and, optionally, an XMLTV programme guide from your provider). You are responsible
> for the content you watch.

## Who it is for

People who want to sit down in front of a Linux-based TV or media PC with a wireless mouse and a wired
keyboard and simply watch. The interface is scaled for a 1080p TV, the wheel of the mouse is never required
(every scroll area has buttons), and every state has a plain-words explanation.

## Features

- M3U playlists (file or http/https link, gzip supported) and XMLTV programme guides, imported in the background.
- Several catalogs (lists); favorites; groups; search; "previous channel"; "Home" screen with "continue watching",
  "usually at this time", "most watched".
- Programme guide with a click-to-play archive (catch-up: default, Flussonic, shift, append, xtream).
- Rewind, pause and resume. Pause of a channel without an archive is recorded to disk as long as free space allows,
  with an honest "you can pause for about N more minutes" line. The seek bar shows in different colors where you can
  jump and where you cannot.
- Captions over the picture (channel, what is on now, what is next) on a dark panel, readable on any frame.
- Reserve viewing for a weak or unstable connection (Settings: 1, 3, 10 or 30 minutes; key `R` for one channel): the player
  stores the live stream on disk first, then plays without freezes. If the picture keeps freezing, it offers to switch the
  mode on. The panel shows how much is stored and whether it grows or melts. Honest limits: a live stream cannot be
  downloaded faster than real time, so a 3-minute reserve takes about 3 minutes of waiting; it needs free disk space; after
  the stored part runs out the picture can stand still for 10–20 seconds with a new mpv before the stream returns.
- "Weak computer" mode (software decoding, `vo=x11`).
- Adding a list from a phone: a QR code opens a small page in your home network (short-lived, secret address).
- "Undo" instead of "are you sure?", a clear "no internet" banner, first-run hint, hidden mouse pointer in full screen; in full screen the channel list slides over the picture (the "Каналы" button, key `L`, or the pointer at the left edge); "Interface size" in the settings.

## Screenshots

All pictures are made in the program itself. They show neutral real channels (nature and science); the favourites are
chosen for the picture, and no viewing history, list names, addresses or accounts are shown. The broadcast pictures
belong to their owners.

| | |
|---|---|
| ![Home page: continue watching and favorites](docs/screenshots/home.png) | ![Player: channel and programme over the picture, pause and the "К эфиру" (back to live) button](docs/screenshots/player.png) |
| **Home.** "Continue", favorites, what you usually watch at this time. | **Player.** Captions over the picture, a calm control bar, a green "К эфиру" button when you are behind the live edge. |
| ![Search through all channels: favorites first, then the rest](docs/screenshots/search.png) | ![Programme guide of a channel with archive marks](docs/screenshots/guide.png) |
| **Search** looks through all channels, favorites first, like Apple TV. | **Programme guide** with "Архив" (archive), "В эфире" (on air) and "Скоро" (soon) marks. |
| ![Reserve viewing: storing a reserve before playing](docs/screenshots/reserve.png) | ![Settings, Help card: save a problem report without links and passwords](docs/screenshots/help.png) |
| **Reserve viewing** for a bad connection: the stream is stored first, then plays without freezes. | **Help → Save problem report**: one file for the developer, links and names are cut out. |

## Requirements

- Linux x86_64 with **X11 or XWayland** (native Wayland cannot embed the video).
- AppImage: glibc ≥ 2.36 — Debian 12+, Ubuntu 24.04+ and newer. **Ubuntu 22.04 is not supported.**
- System libraries for graphics and desktop (OpenGL/EGL, X11, xkbcommon, fontconfig, freetype) — present on any desktop system.
  On a bare system (Debian/Ubuntu) install them once; they are checked on Debian 12 and Ubuntu 24.04:
  ```sh
  sudo apt install libfontconfig1 libfreetype6 libx11-6 libx11-xcb1 libxcb1 libxkbcommon0 libxkbcommon-x11-0 \
    libwayland-client0 libgl1 libegl1 libvulkan1 libdrm2 libgbm1
  ```
- There is no built-in updater: new versions are on the [Releases](https://github.com/uxname/IPTiVi/releases) page; replace the file by hand.

## Install (AppImage)

Download the latest `iptivi-<version>-x86_64.AppImage` and its `.sha256` file from the
[Releases](https://github.com/uxname/IPTiVi/releases) page, then:

```sh
sha256sum -c iptivi-*.AppImage.sha256     # must print: OK
chmod +x iptivi-*.AppImage
./iptivi-*.AppImage
```

No FUSE (containers, some TV systems): `APPIMAGE_EXTRACT_AND_RUN=1 ./iptivi-*.AppImage`.

The AppImage carries its own libmpv and ffmpeg (Debian 12 builds) and **does not update itself**. Install a newer
release every 3–6 months; see [packaging/README.md](packaging/README.md) (in Russian) for details.

## Build from source

```sh
# Debian/Ubuntu build dependencies
sudo apt install build-essential pkg-config cmake clang libclang-dev libmpv-dev libx11-dev libxcb1-dev \
  libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev libfontconfig-dev libfreetype-dev \
  libssl-dev libasound2-dev libdbus-1-dev
cargo build --release          # Rust 1.96+
cargo run --release
cargo test
```

Build the AppImage (needs Docker): `packaging/build-appimage.sh`.

## Usage

```sh
iptivi                                   # start the GUI
iptivi --size 1600x900                   # window size
iptivi --view home|epg|settings|phone    # open a screen directly
iptivi --import <playlist path or URL>   # import without a window (and the guide from url-tvg)
```

Developer-only `--view` modes (`settings-form`, `phone-loading`, `player`, …) are listed in [CLAUDE.md](CLAUDE.md).

### Keys

| Key | Action | Key | Action |
|---|---|---|---|
| ↑ ↓ | next / previous channel | G | programme guide |
| 0–9 | type a channel number | S | favorite on / off |
| ← → | back / forward 15 s (forward only inside a recording) | L | find the channel in the list (full screen: open the channel drawer) |
| Space | pause | C | next channel list |
| F | full screen | B | back to the previous channel |
| M | sound on / off | / | search |
| + − | volume | Esc | close a screen / leave full screen |

The mouse wheel over the video does **not** switch channels (by design).

## Data and privacy

Everything stays on the device: the database (`~/.local/share/iptivi/iptivi.db`, mode 0600), logs, logo cache.
Provider links often contain secret keys, so they are never written to the log (only scheme and host), and the
program never sends any telemetry. A damaged database is moved aside and a fresh one is created. See
[SECURITY.md](SECURITY.md) and [SECURITY-AUDIT.md](SECURITY-AUDIT.md).

**Something does not work?** Open *Settings → Help → Save problem report* ("Сохранить отчёт о проблеме"). The program writes one
text file to your Documents folder: the last log lines, the version and a few facts about the system. Links, IP addresses,
host names, passwords, keys, e-mails and the names of your lists and channels are cut out; nothing is sent anywhere.
Open the file, look through it and attach it to a bug report.

## Architecture in short

One binary (`src/`): `app.rs` and `src/app/*` — the GPUI interface; `player.rs` — libmpv in a child X11 window;
`db.rs` — the only SQLite access; `m3u.rs`, `xmltv.rs`, `catchup.rs` — parsing and archive URLs; `phone_setup.rs` —
the short-lived phone page. More in [CLAUDE.md](CLAUDE.md).

## Contributing

Issues and pull requests are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md) and the
[Code of Conduct](CODE_OF_CONDUCT.md). **Never post real provider links, playlists or logs in issues.**

## License

[GPL-3.0-or-later](LICENSE). The AppImage bundles third-party libraries under their own licenses:
see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Acknowledgements

[mpv](https://mpv.io/) and [FFmpeg](https://ffmpeg.org/) for playback, [GPUI](https://github.com/zed-industries/zed)
(via the `gpui-ce` community edition) for the interface, [SQLite](https://sqlite.org/), [rustls](https://github.com/rustls/rustls),
[linuxdeploy](https://github.com/linuxdeploy/linuxdeploy) and [appimagetool](https://github.com/AppImage/appimagetool).
