#!/bin/sh
# One command: packaging/build-appimage.sh -> packaging/out/iptivi-<version>-x86_64.AppImage
set -eu
cd "$(dirname "$0")/.."
mkdir -p packaging/out packaging/tools
docker build -t iptivi-build packaging
HASH=$(git rev-parse --short HEAD)
# "-dirty": the program code differs from that commit
[ -z "$(git status --porcelain src Cargo.lock)" ] || HASH="$HASH-dirty"
docker run --rm -e GIT_HASH="$HASH" -v "$PWD":/src:ro -v "$PWD/packaging/tools":/tools -v iptivi-cache:/cache \
  -v "$PWD/packaging/out":/out iptivi-build sh /src/packaging/inside.sh
