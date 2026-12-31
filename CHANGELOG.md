# Changelog

All notable changes to this project are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.6.1] - 2026-12-31

### Security
- The D-Bus library `zbus` is updated (RUSTSEC-2026-0724 and RUSTSEC-2026-0740: one message could cut the program off from
  D-Bus or use up its memory). It is used for the screen lock and by the interface library.

## [0.6.0] - 2026-12-31

### Added
- A daily copy of the lists, favorites and settings (`user-data.json`, next to the database, owner only). If the
  database is damaged and replaced, the copy is put back at the next start and the channels load again by themselves.
  An empty database never overwrites a good copy.
- A picture that stands still for 28 seconds (not a pause) opens the stream again by itself.
- Short notes on the screen when something needs the person: the list was not updated for 3 days, little room on the
  disk (under 2 GB), the video engine did not start. They show on the screens without video and under the channel name.

### Fixed
- The database is no longer rewritten (`VACUUM`) at start: on a slow disk it locked the file for minutes.
  Writes at start (old guide entries, old viewing history) run in the background, the six-hourly cleanup uses its own
  connection, and the interface never waits for them.
- After a list refresh renumbered the channels, the next start could open another channel: the saved "last channel"
  now follows the new number.

## [0.5.2] - 2026-12-31

### Fixed
- On a slow disk the window could take minutes to open after a start: the old guide entries were removed on the main
  thread and waited for the database rewrite (`VACUUM`). The cleanup now runs in the background with the rewrite.

## [0.5.1] - 2026-12-13

### Fixed
- The picture no longer stops for a fraction of a second every second or so. The video output threw frames away that it
  wrongly took for late (under XWayland the screen gives it no timing): 1 to 4 frames a second on a Celeron J1800.
  Now late frames are shown late, and only the decoder skips frames it cannot keep up with. The settings hint about a
  stuttering picture counts both kinds of lost frames.

### Added
- Diagnostics: `IPTIVI_MPV_STATS=1` writes mpv's frame counters to the program log every 2 seconds, and
  `IPTIVI_MPV_OPTS="name=value;name=value"` sets extra libmpv options to try a setting without a new build.

## [0.5.0] - 2026-12-13

### Added
- While a channel plays in the player (not paused), the screen no longer goes dark and does not lock: the program
  asks the desktop over the session bus (`org.freedesktop.ScreenSaver` and `org.freedesktop.PowerManagement.Inhibit`,
  understood by KDE, GNOME and XFCE). The request ends on pause, on leaving the player, and when the program closes
  or crashes (the desktop drops it by itself).

## [0.4.2] - 2026-12-13

### Fixed
- Hardware video decoding now works in the AppImage. Before, the processor did all the work even where the video card
  could help: the bundled libmpv 0.35 rejected the list of decoders, and the bundled libva 2.17 could not start
  the drivers of newer systems. The system libva is used when there is one (the bundled copy is only the fallback),
  and the decoder is chosen so that the picture stays in video memory. On an Intel Celeron J1800 a Full HD channel
  went from 171% to 11% of processor time, and a 4K channel stopped dropping frames.
- The window had no class and no icon for the desktop, so the task bar showed a plain icon. It now has the class
  `iptivi` (the launcher file names it in `StartupWMClass`).
- With the normal picture mode the video could open in a separate window on a Wayland desktop; it now stays inside the
  program window.

### Changed
- The hint in the settings about a stuttering picture now names the cause (format the video card cannot speed up, or a
  channel too heavy for the computer) and advises "Полегче для старого компьютера" only where memory is short:
  that mode moves decoding to the processor.

### Added
- `IPTIVI_MPV_LOG=<file>` writes the decoder and video output messages of libmpv to a file (for bug reports; the file
  can hold stream addresses). The program log now says whether the picture is inside our window.
- `tools/measure/decode_bench.sh`: counts dropped frames for several decoder and video output choices.

## [0.4.1] - 2026-12-09

### Fixed
- Blur pictures (in the memory folder `/dev/shm`) could stay behind: one was left when the player closed while a
  picture was still being made. Now such a picture deletes its own files, files of a crashed run are removed at every
  start, and the app keeps nothing of this on the disk at all (with no memory folder the blur is simply off).

### Changed
- Less memory: three files per blurred picture instead of five, and a picture is not made when the memory folder
  has less than four pictures' worth of room (a 4K window needs about 100 MB per picture).

## [0.4.0] - 2026-12-09

### Added
- Switching a channel or opening a recording no longer looks like a freeze: the old picture (with its title plate)
  melts into a soft blur in about 20 ms, after a third of a second a thin wheel of 12 ticks turns over it, and the
  blur clears when the new picture arrives (after 8 seconds of silence it goes, and the control bar tells "НЕТ СВЯЗИ"). The blurred picture is made in advance while someone is using the controls.
- "Меньше движения" in the settings turns the blur and the wheel off.
- Full screen: moving the pointer to the left edge opens the channel list; it closes when the pointer goes back to the
  picture (the "Каналы" button and the `L` key still keep it open).

### Changed
- The panel and the pointer stay while the channel list is open in full screen.
- The programme guide always opens on today, scrolled to what is on air now.
- After a list refresh the playing channel is found again by its address.
- Removing a favourite tells how to bring it back.

### Fixed
- The blur files are removed when the player closes, and files left by a crashed run are cleaned at the next start.

## [0.3.1] - 2026-12-09

### Changed
- The key help in the settings and both READMEs now say that `L` opens the channel list in full screen.

### Fixed
- Tests for finding the playing channel again after a list refresh and for the fading time of a released panel.

## [0.3.0] - 2026-12-09

### Added
- Full screen: a "Каналы" button on the bar (key `L`, or the pointer at the left edge) slides the channel list over the
  picture; the picture is not resized. Esc, a click on the picture or moving the pointer back closes it.
- "Размер интерфейса" in the settings (1.0–2.0) and a scale that follows the window size and never overflows the bar;
  "Не прятать панель" and "Меньше движения".
- The player bar shows "Programme · 22:55–23:55 · N мин left", a visible timeline with the archive hatching, and a volume slider.
- Colour tokens in `src/theme.rs` with contrast tests (WCAG): text 4.5:1 or better, controls and edges 3:1.

### Changed
- The app starts on the picture (the last channel) instead of the home screen when there is one.
- The guide always opens on today, scrolled to what is on air now.
- The pause button stays in place; the live button has a fixed width; the pause colour is lighter (4.6:1).
- Settings, home and the guide were reworked for narrow windows and large scales; the arrow keys change channels
  only in the player. Texts follow one dictionary; plurals and error messages are in plain Russian.

### Fixed
- Search, plurals ("1 канал, 2 канала, 5 каналов") and leftover English errors.
- The bar and the pointer no longer hide while the channel list is open in full screen.
- After a list refresh the playing channel is found again by its address (the guide no longer says "choose a channel").

## [0.2.2] - 2026-12-08

### Changed
- One colour, one meaning on the player bar: live is sky blue (the "К эфиру" button, the ЭФИР badge, the timeline),
  the archive is green, favourites are gold. Pause no longer turns the play button amber (the icon and the ПАУЗА badge
  say it). The badge fills are darker, so the white text reaches 5:1 or better (it was 3.2–4.1:1).
- The "Избранное" button in the bar looks like its neighbours; only its star shows the state. Home shelves share one
  neutral panel instead of tinted ones.
- The logo is shown once, at the top of the left rail; headers show only the screen title and the clock. The rail is
  8 px wider, so "Избранное" no longer touches the edges of its highlight.
- Header buttons and the catalog chip have a visible border; the clear (×) button in the search field, the scroll
  track and the expandable programme description react to the pointer.
- The search scope toggle reads as an action: "Искать только в: …" / "Искать везде"; "Очистить" next to a field is
  "Очистить поле". While the reserve fills, the strip above the bar no longer repeats the counter shown in the picture.

### Fixed
- "Очистить историю просмотров" erased the data at once. The first press now asks "Нажмите ещё раз, чтобы очистить".
- "Вы отстаёте от эфира на меньше минуты" is now "…меньше чем на минуту"; "..." became "…" in the search hint and in
  the status messages; a number and its unit ("12 мин") no longer break across two lines.
- The search hint was too dim on the dark field (4.06:1); it now reaches 7:1.

## [0.2.1] - 2026-12-08

### Added
- Live button in the player bar that keeps its place: a calm grey "В эфире" while you watch live and a bright
  "К эфиру" as soon as you are behind the live edge for any reason (archive, pause, rewind inside the buffer,
  reserve viewing). One press (or `E` / `End`) goes back to live; with the reserve on the player says that the
  reserve starts to fill again. Analysis of the bar: `docs/ux/player-bar.md`.

### Changed
- Channel search looks through the whole catalog, not only the open group or the favorites, and shows the matches
  in two sections ("В избранном", "Все каналы"), like the search in Apple TV. "Только в: …" narrows it to the open
  group; Esc clears the query; "ё" and "е" are the same letter; an empty result offers "Сбросить поиск".

### Fixed
- "Open folder" after saving the problem report did nothing in the AppImage: the file manager was started with the
  AppImage's library path and failed silently. Programs we start now get the environment from before `AppRun`
  (`src/extproc.rs`), several openers are tried, and the card says "Папка открыта" or shows the path to open by hand.
- After a rewind inside the buffer there was no way back to live except clicking the very end of the bar; the
  "forward" button now also appears while you are behind the live edge inside the buffer.
- The live button is no longer the first thing to disappear in a narrow window: only its words give way.

## [0.2.0] - 2026-12-08

### Added
- Reserve viewing for a weak or unstable connection: presets of 1, 3, 10 and 30 minutes (Settings), a one-channel
  choice (key `R`) and an offer when the picture keeps freezing. The player stores the live stream on disk first
  ("Копим запас", "Start now" / Enter), then plays without freezes; the badge and the captions show how much is stored
  and whether it grows or melts. After an outage the stored part plays out and the stream is queued again.
- `tools/measure/hls_throttle.py` and the `measure_reserve` test: a throttled local HLS live to measure buffering.
- "Save problem report" button (Settings → Help): one text file with the last log lines and a few facts about the
  system; links, addresses, passwords, keys, e-mails and names of lists and channels are cut out. Nothing is sent.
- The log writer cuts addresses and keys out of every message it writes (network and mpv errors carry whole links).

### Fixed
- The switch "Название канала на экране" turned itself off: it showed the transient "panel is visible" flag instead of a
  setting. It is now a saved setting (on by default) that only controls the panel after a channel change.
- ffmpeg messages with segment addresses and signatures no longer appear in the terminal (libmpv gave ffmpeg its printing
  handler back whenever an engine was destroyed, for example when the picture mode was switched).
- The "no internet" banner no longer covers the title of the screen: it sits at the bottom, above the undo pill.
- Buttons of the reserve strip ("Start now", "Turn the reserve off", "Turn on", "Not now") no longer touch its edges.
- A test that depended on fixed dates failed after 8 December; it now follows the clock.

## [0.1.2] - 2026-12-08

### Fixed
- AppImage: `libwayland-cursor` and `libwayland-egl` are bundled, so the program starts on a bare X11 system
  that has none of the Wayland libraries (checked on Debian 12 and Ubuntu 24.04 containers).

### Changed
- README lists the system packages to install on a bare Debian/Ubuntu and says that there is no built-in updater.

## [0.1.1] - 2026-12-08

### Fixed
- The bottom control row never runs past the window edge: labels and buttons are dropped in steps by priority
  (play/pause, rewind, volume, programme and full screen always stay), for any window width.
- Captions on the picture no longer cover the window all the time: they appear with the controls (mouse move,
  key, channel change) and fade, as in full screen. They stay on screen only while paused or without a signal.
- Pause without an archive: after resuming, the disk recording is switched off. Before, the pause file kept
  growing (about 2 GB an hour at 5 Mbit/s) until the next channel change.

### Changed
- Source tree reorganised: `app.rs` split into screen modules (no file above ~1100 lines), `cargo fmt` and
  `clippy -D warnings` are checked in CI, `CLAUDE.md` rewritten as a module map and development guide.
- Dependencies: x11rb 0.14, dirs 7, qrcode 0.15; GitHub Actions: checkout v7.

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
