# Security and reliability audit: iptivi (run-1)

## 1. Scope, profile, execution
- **Profile:** standard, two waves. Wave 1: 9 coverage units, 6 hunters. Wave 2: the 5 gaps named by the coverage critic, 3 hunters. Every candidate got a fresh independent verifier (13 verifiers). About 51 agent invocations in total; no budget was set.
- **Source ref audited:** commit 2049319 (AppImage 0.1.0-2049319). Wave 2 read commit 9c64ff6. Fixes are in 9c64ff6, 9d91876 and 7ede8bc; line numbers in findings refer to the audited commit.
- **Execution:** source reading plus local checks only inside a bubblewrap sandbox (no network, read-only host, writes only in a per-agent scratch folder, CPU/memory limits). Evidence files were promoted by a trusted script with no-follow, size-bounded copying. No deployed service or real data was touched; one public HTTPS page was fetched once to test the TLS change.
- **Prior runs:** none (first run).
- **Partial pass, stated plainly:** this run is **incomplete** by the skill's definition. The final-clean coverage critic and the separate Phase 5 re-verification of every final record were not run (the owner asked for a thorough but bounded pass). Do not read the result as 'nothing else exists'.

## 2. Posture
iptivi is a single-user home program with a small attack surface: its only server is a short-lived LAN page protected by an unguessable token; SQL uses bound parameters; imports are transactional. No high or critical issue was found. The real risks were **reliability over years** (a damaged database made the player unusable; a stuck import; slow rot of bundled libraries and frozen certificates) and **hostile or broken provider content** (unbounded input, URL fields trusted). All confirmed issues were fixed in this release.

## 3. Confirmed findings (all fixed in this release)
| Severity | Title | Entry | Status |
|---|---|---|---|
| medium | A damaged database file leaves the player permanently unable to store a list | src/main.rs | fixed in the release |
| low | A non-ASCII character in a guide time attribute stops the import and leaves the loading state stuck | src/xmltv.rs | fixed in the release |
| low | Archive and live-anchor probes have no total time limit: a slow-dripping server keeps each thread and socket open | src/app/archive.rs | fixed in the release |
| low | A small provider logo can make the image decoder use over 1 GB of memory | src/logos.rs | fixed in the release |
| low | libmpv's ytdl helper stays enabled and receives provider URLs | src/player.rs | fixed in the release |
| low | Playlist or guide import has no size limit: a hostile source can make the player run out of memory | src/app.rs | fixed in the release |
| low | Guide address from a playlist header is opened without the http(s)-only check | src/m3u.rs | fixed in the release |
| low | AppRun leaves an empty element in LD_LIBRARY_PATH, so the launch directory is searched for libraries | packaging/inside.sh | fixed in the release |

Highest priority was the damaged-database case (medium): it ends the product's usefulness with no way out without a new release. The rest are low: they need a hostile or compromised provider or an unusual local setup.

## 4. NEEDS VALIDATION (leads, no severity)
| Title | Trace | Blocker | Next step |
|---|---|---|---|
| Closing the window in weak-computer mode (vo=x11) can destroy the X window while the video output is alive | src/main.rs -> src/player.rs | No X server (Xvfb/Xephyr) in the audit sandbox: the crash cannot be reproduced or the fix tested there | see NEEDS-VALIDATION.md |
| Bundled Debian 12 libraries (ffmpeg 5.1, mpv 0.35, OpenSSL 3.0) get no fixes after the AppImage is built | packaging/Dockerfile -> packaging/inside.sh | No vulnerability database is available offline to map the bundled versions to advisories | see NEEDS-VALIDATION.md |
| Mouse pointer could stay hidden over other programs after leaving full screen playback by Alt-Tab | src/app/habits.rs -> src/player.rs | No X server (Xvfb, Xephyr, Xnest) on the audit host: the real effect of the hide request on other windows could not be observed | see NEEDS-VALIDATION.md |

## 5. Hardening applied and positive patterns
- Applied: size limit after unpacking, 64 KiB line cap, http(s)-only guide address, database recovery, `PRAGMA user_version`, `umask 077`, system certificates for HTTPS (built-in list as fallback), `ytdl=no`, hwdec value list, logo header check (png/jpeg/webp up to 2048 px) with start-up cleanup, atomic logo write, cursor hide only while the window is in front, paste limited to one short line, safe ASS text, timeshift folder never a symlink or shared /tmp path, pinned build image digest, AppRun without an empty library-path element, checksum file and one previous release kept by the build, probes with a global timeout and at most 3 redirects, phone page security headers.
- Not done on purpose (recorded as hardening): a confirmation on the TV before a phone replaces a list address; restricting loopback/LAN targets of provider URLs (mpv plays such URLs anyway); a custom minimal ffmpeg build.
- Positive: token path with 404 for everything else, 16 KiB/5 s/8-connection caps on the phone page, `params!` everywhere in SQL, staged atomic imports that keep the old list, URL redaction in logs, escaped ASS text, flock single instance that survives power loss, bounded log and logo cache.
- **Durability for years (no update):** see packaging/README.md. The remaining unavoidable item is that Debian 12 libraries bundled in the AppImage get no fixes: rebuild every 3-6 months and before Debian 12 security support ends (about June 2028).
- libmpv option names differ across versions: two start-up failures had already shipped (opening no channel on the bundled mpv 0.35); `--selftest-player` now runs inside the AppImage build and stops it on any unknown option.

## 6. Coverage summary (ledger, 14 units)
covered: 6, candidate (with verified records): 8, blocked: 0, deferred: 0, planned: 0. Excluded on purpose: browser sessions, federated identity, kernel/privileged interfaces (none exist). Critic result: wave-1 critic found 5 gaps, all assigned to wave 2; no final-clean critic pass.
Rejected claims (kept so they are not repeated): `iptivi/mpv-no-protocol-whitelist-hls-file-read` (the bundled libmpv 0.35.1 already blocks file:// segments), `cargo-lock:advisory-check-not-run` (a process step, not a vulnerability: run `cargo audit` before each release).

## 7. How to re-run
Seed units with /tmp/sa/seed.py style ledger, run hunters per unit under `bwrap --unshare-all`, then `node validate-findings.cjs findings.json` and `node validate-coverage-ledger.cjs coverage-ledger.json`.
