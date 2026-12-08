# Contributing to IPTiVi

Thank you for helping. Small, focused pull requests are easiest to review.

## Before you start
- For anything bigger than a fix, open an issue first and describe the problem in plain words.
- By contributing you agree that your work is released under [GPL-3.0-or-later](LICENSE).
- Be kind: see the [Code of Conduct](CODE_OF_CONDUCT.md).

## Hard rules (privacy)
- **Never** add real provider links, playlists, channel lists, logs, databases or screenshots with real channels
  to the code, tests, issues or pull requests. Tests use invented data (`example.com`, `*.test`).
- Provider links contain secret keys: log them only through `logger::redact_url`.
- Do not commit `*.db`, `*.log`, `.env`, keys or `packaging/out/`.

## Build and test
```sh
cargo build            # needs libmpv-dev and X11 headers (package list: README.md)
cargo test             # unit tests live next to the code (#[cfg(test)])
cargo fmt --check      # formatting (rustfmt.toml, max_width = 120); `cargo fmt` fixes it
cargo clippy --all-targets -- -D warnings   # CI fails on any warning
```
Hide the big formatting commit from `git blame`: `git config blame.ignoreRevsFile .git-blame-ignore-revs`.
Files stay under about 1000 lines: a new screen goes into its own file in `src/app/` (see the module map in [CLAUDE.md](CLAUDE.md)).
Run one test: `cargo test <name>`. Run without a window: `cargo run -- --import <path or URL>`.

## Checking the interface
The program needs an X11 or XWayland session. Open a screen directly with `--view` (see [CLAUDE.md](CLAUDE.md)
for the developer views) and a fixed size, for example `cargo run -- --size 1280x760 --view settings-form`.
Please check at least 1100x700 and 1280x760 and, when you touch the player, full screen too.
Interface rules: text and buttons are big (elderly users, TV at a distance); every scroll area has click buttons because
the mouse wheel is unreliable; fixed pixel sizes go through `self.u(...)`; messages are in plain words, no jargon.

## Commits and pull requests
- Commit messages in the Conventional Commits style: `fix: …`, `feat: …`, `docs: …`, `ci: …`, `chore: …`.
- One topic per pull request; describe what changed and how you checked it. Fill in the template.
- Add or update a unit test for new logic. Behaviour you could not check live (sound, a real TV) — say so.

## Security
Do not report vulnerabilities in public issues: see [SECURITY.md](SECURITY.md).
