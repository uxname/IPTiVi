#!/bin/sh
# Counts frames dropped in 20 s for several decoder / video output choices, with the system `mpv`.
# Usage: DISPLAY=:0 tools/measure/decode_bench.sh <stream address or file>
# Nothing is printed about the address. Needs a running X11 session (it opens a small window).
set -u
SRC=${1:?usage: decode_bench.sh <stream address or file>}
run() { # label, options...
  label=$1; shift
  out=$(timeout 60 mpv --no-config --ao=null --geometry=1366x768 --no-border --length=20 \
    --msg-level=all=no,statusline=status \
    --term-status-msg='dropped=${frame-drop-count} decoder=${hwdec-current} vo=${current-vo}' \
    "$@" "$SRC" 2>&1 | tr '\r' '\n' | grep '^dropped=' | tail -1)
  echo "$label -> ${out:-no result}"
}
run "gpu + vaapi (no copy)"   --vo=gpu --gpu-api=opengl --gpu-context=x11egl --hwdec=vaapi
run "gpu + vaapi-copy"        --vo=gpu --gpu-api=opengl --gpu-context=x11egl --hwdec=vaapi-copy
run "gpu + processor"         --vo=gpu --gpu-api=opengl --gpu-context=x11egl --hwdec=no
run "x11 + processor (weak mode)" --vo=x11 --hwdec=no
