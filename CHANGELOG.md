# Changelog

All notable changes to this project are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## [0.1.0] - 2026-12-08

First public release.

### Added
- IPTV player: M3U lists (file or http/https, gzip) and XMLTV guide, several catalogs, favorites, groups, search.
- Home screen ("continue", "usually at this time", "most watched"), previous channel, undo for deleting a list.
- Programme guide; archive (catch-up) playback starts with one click; rewind and pause with a colored seek bar
  that shows where you can and cannot jump.
- Pause for channels without an archive is recorded to disk within free space, with a remaining-time line.
- Captions over the picture on a dark panel, in windowed and full screen mode.
- Volume buttons (− / +, steps), mouse pointer hidden in full screen, "no internet" banner, first-run hint.
- Adding a list from a phone through a QR code (short-lived page in the home network).
- Full text editing in input fields (cursor, selection, copy and paste).
- Marquee for long channel and programme names in the channel list.
- AppImage packaging (Debian 12 build image, bundled libmpv 0.35 and ffmpeg 5.1), build checksum, self-test of the player.

### Security
- Size limits for playlists and guides, http(s)-only guide address, recovery from a damaged database,
  `umask 077`, system certificates for HTTPS, `ytdl=no`, logo validation, pinned build image. Details: SECURITY-AUDIT.md.

### Changed
- Removed the "All channels" tab (all channels are reachable through "Groups"); mouse wheel over the video no longer switches channels.

[0.1.0]: https://github.com/uxname/IPTiVi/releases/tag/v0.1.0
