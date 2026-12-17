# WI-004 Release: Connection diagnostics

Gate: READY TO MERGE (pull request #13 into main; merged only after all six checks pass on this commit; nothing tagged)

The owner asked to finish this up; the coordinator merges #13 once CI is green on the head commit.

## Checks
Local (Windows, 2026-12-16): `cargo test --lib` 111 passed; clippy 0 errors, warnings unchanged
(16 / 19); `test:diagnose` 15/15 (new, in CI), `test:reconnect` 7/7, `test:style` 17/17,
`test:pipeline` 8/8; typecheck, `check:style`, build.
CI: Checks (TypeScript and pipeline; Rust lint and tests) and Build (Windows, macOS, Android, iOS)
on pull request #13; Publish runs only on a tag.

## Reviews
Security design PASS WITH CONDITIONS; UX design APPROVED WITH CHANGES; code review FAIL → fixed →
PASS (two rechecks); security code review PASS → FAIL on recheck (slow-lookup pile-up) → PASS;
UX verify FAIL (wrong card selector) → PASS.

## Platforms
| Platform | Built | Tested how | Not tested |
|---|---|---|---|
| Windows | CI | unit tests with fake servers and sample CLI JSON; browser preview with mocked commands | real servers, the real `tailscale status` |
| macOS | CI | build only | real servers (does Screen Sharing mind the early close?), the CLI at its install paths |
| Android / iOS | CI | build only | "Can't check on this device" stages on a phone |
| Linux | no job (REL-04) | none | everything |

## What changes for people
- A failed connection says which step failed and what to try next; "Show all steps" lists nine.
- "Check connection" in a machine's ⋯ menu (also Shift+F10 / Menu key).
- "Copy details" copies support text with no names, addresses or server text in it.
- Fixed: the reconnect card's layout (WI-003) applied to the wrong card; it now fits and scrolls
  on small screens.

## Release notes (for the next version)
- **Connection check.** When Glance can't connect, it tells you which step failed (Tailscale, the
  machine, the port, the VNC server, the login) and what to try next. Run it any time from a
  machine's menu, and copy the details for support without sharing names or addresses.

## For the owner
1. Nothing is tagged. Before tagging, try a failed connect against a real machine (wrong port,
   Tailscale off) and check the first step blamed is right; check macOS Screen Sharing logs nothing
   odd after a check.
2. Rollback: revert the merge; no stored data changes.
