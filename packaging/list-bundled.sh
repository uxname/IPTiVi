#!/bin/sh
# Prints "<debian package> <version>" for every library inside an AppImage, using the build image.
# Usage: packaging/list-bundled.sh packaging/out/iptivi-*.AppImage > packaging/BUNDLED-LIBRARIES.txt
set -eu
img=$(mktemp -d)
cp "$1" "$img/a.AppImage" && chmod +x "$img/a.AppImage"
(cd "$img" && ./a.AppImage --appimage-extract >/dev/null && ls squashfs-root/usr/lib | grep '\.so' > libs.txt)
docker run --rm -v "$img/libs.txt:/libs.txt:ro" iptivi-build sh -c '
for f in $(cat /libs.txt); do dpkg -S /usr/lib/x86_64-linux-gnu/$f 2>/dev/null | head -1 | cut -d: -f1; done |
  sort -u | grep . | while read p; do echo "$p $(dpkg-query -W -f="\${Version}" $p)"; done'
rm -rf "$img"
