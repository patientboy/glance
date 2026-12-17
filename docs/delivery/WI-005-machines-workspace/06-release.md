# WI-005 Release: Machines workspace

Gate: READY TO MERGE (pull request into main once all six checks pass on the head commit; nothing tagged)

## Checks
Local (Windows, 2026-12-17): typecheck, `check:style`, build; `test:style` 19/19, `test:pipeline`
8/8, `test:reconnect` 7/7, `test:diagnose` 15/15, `test:machines` 18/18 (new, in CI);
`cargo test --lib` 114 passed; clippy 0 errors, warnings unchanged (16 / 19).

## Reviews
Owner approved the layout mockup; security design PASS WITH CONDITIONS (SEC-1..7); UX design
APPROVED WITH CHANGES (UX-1..9); security code review PASS; code review FAIL (dead home screen in a
"Connect in a new window" window, plus four should-fixes) → fixed → PASS; UX verify FAIL (focus after
Settings, address overlap on narrow screens, tags cut off) → fixed → PASS.

## Platforms
| Platform | Built | Tested how | Not tested |
|---|---|---|---|
| Windows | CI | logic tests; browser preview with mocked commands and 100 made-up machines, side by side with the mockup | real tailnet peers, probes and connects |
| macOS | CI | build only | everything at runtime |
| Android / iOS | CI | 375 px preview only | real phones |
| Linux | no job (REL-04) | none | everything |

## What changes for people
- A new home screen: one list of all machines with a sidebar (All, Favorites, Recent, Online, your
  groups, Tailscale tags), search, filters, sort, and grid or list view.
- Star machines, make groups, see which machines are open in a tab or reconnecting.
- A Glance menu (top right) holds Refresh, Add machine, Settings, shortcuts and help; each machine's
  ⋯ menu is reorganised, and Remove asks first (the saved password is kept).
- Arrow keys move through the list; Shift+F10 or right-click opens a machine's menu.

## Release notes (for the next version)
- **A new home screen.** All your machines in one place, with favorites, recent, your own groups and
  Tailscale tags in a sidebar, plus search, filters and grid or list view.
- **Tidier menus.** App actions live in the Glance menu; each machine's menu groups connect, manage
  and remove.

## For the owner
1. Merge when ready; nothing is tagged. Tag v0.7.0 after trying it on your own machines.
2. Rollback: revert the merge. Stored data only gains optional fields, so 0.6.0 still reads it.
