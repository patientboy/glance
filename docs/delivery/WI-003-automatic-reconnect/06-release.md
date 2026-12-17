# WI-003 Release: Automatic reconnect

Gate: MERGED (pull request #12 into main as d0b7203; all six checks green on 1c48645; nothing tagged)

## CI on 8ddd02d (pull request #12)
| Check | Result |
|---|---|
| Checks / TypeScript and pipeline (typecheck, pipeline, style, new `test:reconnect`, build) | pass (12s) |
| Checks / Rust lint and tests (Windows) | pass (2m25s) |
| Build / Windows installer | pass (6m17s) |
| Build / macOS universal .dmg | pass (9m44s) |
| Build / Android .apk | pass (4m57s) |
| Build / iOS unsigned .ipa | pass (7m41s) |
| Build / Publish release | skipped (only on a tag) |

This record is a documentation-only commit on top of 8ddd02d; CI runs again on it.

Local (Windows, 2026-12-16): `cargo test --lib` 71 passed; clippy 0 errors, warnings 16 lib / 19
test (down from 17 / 20); typecheck, `check:style`, `test:style` 17/17, `test:pipeline` 8/8,
`test:reconnect` 7/7, frontend build.

## Reviews
Security design FAIL → revised → PASS WITH CONDITIONS; UX design APPROVED WITH CHANGES; code
review PASS (fixes rechecked PASS); security code review PASS (SEC-1..SEC-10 met); UX verify PASS
(browser, mocked commands).

## Platforms
| Platform | Built | Tested how | Not tested |
|---|---|---|---|
| Windows | yes (CI) | unit tests with fake servers; browser preview with mocked commands | a real network drop, sleep/wake, the real `tailscale status` |
| macOS | yes (CI) | none beyond the build | real reconnect, the Tailscale CLI at its install paths |
| Android / iOS | yes (CI) | none beyond the build | backgrounding, offline, the "stop and ask" path on a phone |
| Linux | no job (REL-04) | none | everything |

Servers never tried: macOS Screen Sharing, TigerVNC, RealVNC, Glance's own host. The silent-
connection probe (a tiny screen-update request after 12 s of quiet) could cause false drops on a
server that doesn't answer it: check this first.

## What changes for people
- A dropped session reconnects by itself: "Reconnecting in 8 s (try 3 of 8)", with Stop and
  Reconnect now. It gives up after 8 tries, usually within 2 to 4 minutes.
- It never retries after a wrong password or a server identity problem; those wait for you.
- A Mac or VNC-password session reuses your earlier "Connect anyway" only when Glance confirms the
  connection goes through Tailscale; on phones it always stops and asks.
- Fixed: closing a tab while it was still connecting could leave a hidden live session (W-04).

## Release notes (for the next version)
- **Automatic reconnect.** If a session drops, Glance reconnects by itself and shows what it's
  doing. Press Stop (or Escape) to stop it, or Reconnect now to try straight away.
- **Safe by default.** It never retries a wrong password or a server whose identity changed, and
  every try goes through the same checks as connecting for the first time.
- **Fixed** a case where closing a tab during connecting left a session running in the background.

## For the owner
1. Merge #12 when you're ready (merge commit, as before). Nothing is tagged.
2. Before tagging a release, try it once for real: connect to a machine, turn Wi-Fi off and on, and
   watch it reconnect; then stop Tailscale during a session and check a Mac/VNC-password session
   stops at "Check before reconnecting".
3. Rollback: revert the merge; no stored data changes.
