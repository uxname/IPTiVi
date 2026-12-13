#!/bin/sh
# Runs inside the build container: release build, AppDir with bundled libmpv & co, then the AppImage.
set -eu
export APPIMAGE_EXTRACT_AND_RUN=1 NO_STRIP=1 ARCH=x86_64
cd /src
cargo build --release --locked
VER=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

# Build tools: pinned official releases; the first download writes its sha256 to SHA256SUMS,
# every later build verifies it (see README.md).
T=/tools
LD=linuxdeploy-1-alpha-20251107-1-x86_64.AppImage
AT=appimagetool-1.9.1-x86_64.AppImage
get() { # file url
  # Downloaded under a temporary name: an interrupted download never leaves a broken tool behind.
  [ -f "$T/$1" ] || { wget -q -O "$T/$1.part" "$2" && chmod +x "$T/$1.part" && mv "$T/$1.part" "$T/$1"; }
  if grep -q " $1\$" "$T/SHA256SUMS"; then
    (cd $T && grep " $1\$" SHA256SUMS | sha256sum -c -) || { echo "CHECKSUM MISMATCH: $1" >&2; exit 1; }
  else
    # A tool without a recorded checksum is never trusted silently: add the line by hand after
    # comparing it with the checksum on the project's release page.
    echo "NO RECORDED CHECKSUM for $1: $(cd $T && sha256sum "$1")" >&2; exit 1
  fi
}
get $LD https://github.com/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-x86_64.AppImage
get $AT https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage

A=/tmp/AppDir; rm -rf $A
# Libraries of the video card and of the desktop stay on the target system (drivers must match it).
EX=""
for l in 'libGL.so*' 'libGLX*' 'libGLdispatch*' 'libEGL*' 'libOpenGL*' 'libvulkan*' 'libdrm*' 'libgbm*' \
         'libX11.so*' 'libX11-xcb*' 'libxcb.so*' 'libwayland-client*' 'libwayland-server*' 'libxkbcommon*' 'libfontconfig*' 'libfreetype*' \
         'libnvidia*' 'libcuda*'; do EX="$EX --exclude-library $l"; done
# linuxdeploy's own exclude list would leave these on the system, but a bare TV system may lack
# them and the program would not even start: bundle them explicitly.
FORCE=""
for l in libasound.so.2 libjack.so.0 libpipewire-0.3.so.0 libfribidi.so.0 libharfbuzz.so.0 libusb-1.0.so.0; do
  FORCE="$FORCE -l $(ldconfig -p | awk -v n=$l '$1==n{print $NF; exit}')"
done
$T/$LD --appdir $A -e /cache/target/release/iptivi \
  -d packaging/iptivi.desktop -i packaging/iptivi.png $EX $FORCE
# PipeWire (audio) looks for its plugins at a path built into the library, which differs between
# distributions: ship them and point the library at them (see AppRun).
L=/usr/lib/x86_64-linux-gnu
mkdir -p $A/usr/lib/spa-0.2 $A/usr/lib/pipewire-0.3
cp -a $L/spa-0.2/support $L/spa-0.2/audioconvert $L/spa-0.2/control $A/usr/lib/spa-0.2/
cp -a $L/pipewire-0.3/. $A/usr/lib/pipewire-0.3/
# libva: drivers on the system are built for the system's libva and refuse to start under an older loader
# ("has no function __vaDriverInit_1_0": Debian 13 drivers under our 2.17, measured). So the bundled copy
# lives apart and AppRun uses it only when the system has no libva of its own.
mkdir -p $A/usr/lib-va
mv $A/usr/lib/libva*.so* $A/usr/lib-va/
rm -f $A/AppRun
cat > $A/AppRun <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
# Programs we start (file manager) get the environment from before this script: see src/extproc.rs.
export IPTIVI_APPDIR="$HERE" IPTIVI_ORIG_LD_LIBRARY_PATH="${LD_LIBRARY_PATH:-}"
# No trailing colon: an empty element would make the loader search the current directory.
export LD_LIBRARY_PATH="$HERE/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
# Whole set from the system, or whole set from the bundle: a mix of two versions does not work.
SYS_VA=$(PATH="$PATH:/sbin:/usr/sbin" ldconfig -p 2>/dev/null | grep -c -E '^[[:space:]]*libva(-drm|-x11|-wayland)?\.so\.2 ')
[ "$SYS_VA" -ge 4 ] || LD_LIBRARY_PATH="$LD_LIBRARY_PATH:$HERE/usr/lib-va"
export SPA_PLUGIN_DIR="$HERE/usr/lib/spa-0.2" PIPEWIRE_MODULE_DIR="$HERE/usr/lib/pipewire-0.3"
exec "$HERE/usr/bin/iptivi" "$@"
EOF
chmod +x $A/AppRun

# The bundled libva must sit only where AppRun looks for it as the fallback, never in the main folder.
[ -f $A/usr/lib-va/libva.so.2 ] && ! ls $A/usr/lib/libva*.so* >/dev/null 2>&1 || { echo "libva is in the wrong place" >&2; exit 1; }

echo "== self-test of the player (libmpv accepts our options)"
$A/AppRun --selftest-player

echo "== system libraries still needed (not bundled):"
for f in $A/usr/bin/iptivi $A/usr/lib/*.so*; do LD_LIBRARY_PATH=$A/usr/lib:$A/usr/lib-va ldd "$f" 2>/dev/null; done \
  | awk '/=>/ && $3 !~ /^\/tmp/ {print $1}' | sort -u
echo "== missing:"; LD_LIBRARY_PATH=$A/usr/lib:$A/usr/lib-va ldd $A/usr/bin/iptivi | grep "not found" || echo none

mkdir -p /out
# The last working release is kept (one generation) in /out/previous until the new one exists.
mkdir -p /out/previous; rm -f /out/previous/*
mv /out/*.AppImage /out/*.sha256 /out/previous/ 2>/dev/null || true
OUT=/out/iptivi-$VER-${GIT_HASH:-nogit}-x86_64.AppImage
$T/$AT $A $OUT
# Checksum next to the file: `sha256sum -c iptivi-*.sha256` proves a copy is intact.
(cd /out && sha256sum "$(basename $OUT)" > "$(basename $OUT).sha256")
ls -l /cache/target/release/iptivi $OUT $OUT.sha256
