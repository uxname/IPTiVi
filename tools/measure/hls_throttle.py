#!/usr/bin/env python3
"""Throttled local HLS server for the buffer measurements (src/player/measure.rs).

usage: hls_throttle.py <dir with live.m3u8 + segments> <port> [profile]
Profiles (bytes/s relative to the stream bitrate, set by BITRATE_KBIT, default 2000):
  flaky  (default): 25 s at 3x, 10 s at 0.2x, repeated      (average > 1x, dips well below 1x)
  steady: unlimited
  slow:   0.8x forever                                         (average below the bitrate)
Control: GET /_cut?s=N refuses every request for N seconds (an outage), GET /_state shows the profile.
"""
import http.server, os, sys, time, socketserver

root, port = sys.argv[1], int(sys.argv[2])
profile = sys.argv[3] if len(sys.argv) > 3 else "flaky"
kbit = int(os.environ.get("BITRATE_KBIT", "2000"))
base = kbit * 1000 / 8
t0 = time.time()
cut_until = 0.0


def rate_now():
    if profile == "steady":
        return None
    if profile == "slow":
        return base * 0.8
    ph = (time.time() - t0) % 35
    return base * (3.0 if ph < 25 else 0.2)


class H(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *a, **k):
        super().__init__(*a, directory=root, **k)

    def log_message(self, *a):
        pass

    def do_GET(self):
        global cut_until
        if self.path.startswith("/_cut"):
            s = float(self.path.split("s=")[1])
            cut_until = time.time() + s
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b"ok")
            return
        if self.path.startswith("/_state"):
            self.send_response(200)
            self.end_headers()
            self.wfile.write(f"{profile} cut={max(0, cut_until - time.time()):.1f}".encode())
            return
        if time.time() < cut_until:
            self.close_connection = True
            return  # no answer at all: the connection is dropped
        return super().do_GET()

    def copyfile(self, src, dst):
        while True:
            if time.time() < cut_until:
                return
            chunk = src.read(16384)
            if not chunk:
                return
            try:
                dst.write(chunk)
                dst.flush()
            except Exception:
                return
            r = rate_now()
            if r:
                time.sleep(len(chunk) / r)


class S(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads = True


S(("127.0.0.1", port), H).serve_forever()
