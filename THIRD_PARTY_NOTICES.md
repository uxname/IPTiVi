# Third-party notices

IPTiVi itself is licensed under [GPL-3.0-or-later](LICENSE).

## Rust crates
The program statically links Rust crates (GPUI community edition, rusqlite with bundled SQLite, ureq with rustls,
quick-xml, image, chrono, x11rb, qrcode and others). Their licenses are permissive (MIT, Apache-2.0, BSD, ISC,
Zlib, Unicode-3.0) or weak copyleft that is compatible with GPL-3.0 (MPL-2.0: `dwrote`, `option-ext`;
LGPL-2.1: `libmpv2` bindings). The exact list with versions is in `Cargo.lock`; check it with
`cargo deny check licenses` (configuration: `deny.toml`).

## Libraries inside the AppImage
The AppImage bundles about 200 shared libraries from **Debian 12 "bookworm"**, among them:

| Library | Version | License (main) |
|---|---|---|
| libmpv (mpv) | 0.35.1 | GPL-2.0-or-later (as built by Debian) |
| FFmpeg (libavcodec, libavformat, libswscale, …) | 5.1.x | GPL-2.0-or-later / LGPL-2.1-or-later (as built by Debian) |
| OpenSSL (libssl, libcrypto) | 3.0.x | Apache-2.0 |
| SQLite | 3.40.1 | Public domain |
| libass, libplacebo, libzimg, libx264/x265 and codec libraries | see list | GPL / LGPL / BSD |
| PipeWire, ALSA, libjack, libusb, FriBidi, HarfBuzz | see list | MIT / LGPL |

The full list with exact package versions is in [packaging/BUNDLED-LIBRARIES.txt](packaging/BUNDLED-LIBRARIES.txt).
Each library stays under **its own license**; the license text is in the Debian package
(`/usr/share/doc/<package>/copyright`).

## Source code of the bundled libraries
- Debian 12 source packages: `apt-get source <package>` on Debian 12, or <https://snapshot.debian.org/>
  and <https://sources.debian.org/>.
- The build recipe of the AppImage (image, tools, exact steps) is in `packaging/`: `Dockerfile`, `inside.sh`,
  `build-appimage.sh`. Rebuilding gives the same set of Debian packages (the image is pinned by digest).
- Written offer: if a source package is not reachable from the links above, open an issue and we will provide it.

To regenerate the list after a build: `packaging/list-bundled.sh packaging/out/iptivi-*.AppImage > packaging/BUNDLED-LIBRARIES.txt`.
