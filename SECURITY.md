# Security policy

## Supported versions
Only the latest release receives fixes. The AppImage bundles libraries that get no fixes after it is built,
so please always run a recent release (rebuilt every 3–6 months).

## Reporting a vulnerability
**Do not open a public issue.** Use GitHub's private reporting:
[Report a vulnerability](https://github.com/uxname/IPTiVi/security/advisories/new)
(Security tab → "Report a vulnerability"). Please include the version, steps to reproduce and the impact.
Do not include real provider links or credentials: use invented data.

You can expect an answer within about 7 days. Fixes are released as a new version and credited in the
changelog, unless you prefer to stay anonymous.

## Scope and what we already did
IPTiVi is a single-user desktop program. Its only server is a short-lived page in the local network for adding
a list from a phone (secret address, only `http(s)` links accepted, closes after at most 15 minutes).
The results of a security and reliability review are in [SECURITY-AUDIT.md](SECURITY-AUDIT.md).
That review was partial (see its first section): absence of a known issue is not a guarantee.
