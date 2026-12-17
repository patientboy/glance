# WI-003 UX verify: Automatic reconnect

Mode: verify. Build: commit `cab1c6a`. Checked against `04-ux-review.md` (UX-1 to UX-6) and the
states, wording and tab-strip tables there and in `02-design.md`.

## How

- Read `index.html` (`#overlay`), `src/main.ts` (`startSession`, `sessionClosed`, `renderTabs`,
  `overlayKey`, `setOverlay`, `announce`, `cardFor`, `setPhase`, `startRetry`, `schedule`,
  `tryNow`, `stopRetry`, `resumeRetries` / `pauseRetries`, the overlay button handlers),
  `src/style.css` (overlay card, `.overlay-icon`, `.mobile` buttons, `.tab.retrying` / `.tab.ask`,
  reduced motion) and `src/reconnect.ts`.
- Ran the real frontend in the browser preview (the Vite server already on port 1431) with
  `window.__TAURI_INTERNALS__` mocked: invented machines `studio-mac` and `lab-pc`, a scripted
  `connect` (succeed, fail with a given kind, or hang until released) and `CLOSED` events pushed
  through the session channel. Windows desktop platform. Live region and toast text were recorded
  with MutationObservers. Escape, Enter and Space were real key presses; Reconnect now was a real
  click. Saved browser data was put back as it was afterwards; no screenshot is kept in the
  repository.
- This proves the page's logic, words and look with mocked answers, not the native side, real
  servers, phones or a real screen reader.

## What was checked

| Check | Result |
|---|---|
| Waiting (UX-1, UX-2) | Spinner; "Connection to studio-mac lost"; "Reconnecting in 3 s (try 2 of 8)" with a no-break space; reason as detail; Stop, Reconnect now; focus on Stop. Countdown ticks in place, never "in 0 s". |
| Trying (UX-3) | "Reconnecting… (try 4 of 8)"; Reconnect now stays in place, `disabled`; after a real click on it focus moved to Stop. |
| Stop / Escape (UX-4) | Real Escape during a try: "Disconnected / Reconnecting stopped." with the reason, Back and Reconnect (primary, focused), one `disconnect`, no further `connect` (the cancelled try was then released as a success and ignored). A second Escape did nothing; the tab stayed open. |
| 1 s key grace (UX-4) | Real Space, Enter and Escape within 1 s of a drop: nothing pressed, no `disconnect`, still waiting. |
| Success | Overlay hides, focus back on `#screen`, "Reconnected to studio-mac." announced once. |
| Gave up | Seven automatic `connect`s after a drop that carried one try from 40 s earlier (8 in all, FR-4); "Couldn't reconnect / Glance tried 8 times." with the reason; Reconnect primary and focused. |
| Check, login and identity | Both texts exactly as specified; warning tile shown; Back and Reconnect (focused); no dialog opened and no further `connect`. |
| Other failure on a try | "Couldn't reconnect" with the reason as status, no detail line. Non-retryable drop: "Disconnected" with the reason, no try. |
| Offline | Offline event: "Waiting for a network connection." / "Glance will reconnect when you're back online.", no spinner, Stop focused, no `connect` for 2.5 s; online event: one try at once. |
| Announcements (UX-5) | `#toast-live` received only phase lines: lost, offline, check, gave up, reconnected. Nothing per try, nothing per second, nothing for Stop. |
| Background tab (UX-6) | Static `SYNC_ICON`, `--muted`, name not struck through, tooltip "studio-mac: reconnecting (try 2 of 8)" (changes per try, not per second); offline tooltip "studio-mac: waiting for a network connection"; Check: `WARN_ICON` in `--warn`, "studio-mac: check before reconnecting"; gave up: `.off`, "studio-mac: disconnected". No overlay, no focus taken, no announcement while retrying. Toasts: one for Check ("studio-mac needs you to check something before it can reconnect.") and one for gave up ("Couldn't reconnect to studio-mac.", error style); none for tries or success. |
| Switching to a tab | Mid-retry: its waiting card with Stop focused. In Check: the Check card with Reconnect focused. |
| 375 px | Card 351 px wide (12 px each side); "Reconnecting in 15 s (try 5 of 8)" on one line; long reasons wrap. With `.mobile`: buttons 44 px tall, two per row at full width. |
| Dark and Light | Status line on the card 12.1:1 (Dark) and 13.6:1 (Light); detail 6.9:1 and 7.5:1; warning glyph on its tint about 7.3:1 (Dark) and 4.6:1 (Light). Focus ring visible on the focused button in both themes. Tokens only. |
| Reduced motion | The spinner pulses under the existing rule (read from the stylesheet; the OS setting was not emulated); tab glyphs have no animation in any mode. |
| Console | Only the first, unmocked page load's error and one from a command the mock did not answer (`showRelay`); none from WI-003 code. |

## Findings

1. No blocking problem. UX-1 to UX-6 are built as specified, and the words match the States and
   Wording tables.
2. Not in the spec: a background tab also raises a toast for "other failure on a try" (for
   example a wrong password): `Couldn't reconnect to {machine}.` The spec named only gave up and
   Check. It is the right call, because that tab also needs the person, but it is listed in
   `05-implementation.md` without being marked as a deviation. Record it in the "Session status"
   part of `docs/design/ux-guide.md`. Not blocking.
3. The first try's countdown can read "Reconnecting in 2 s" for a wait of just over 1 s (whole
   seconds rounded up, as specified). Correct; nothing to do.
4. Already there before this item, not WI-003: without `.mobile` the session toolbar runs past a
   375 px window (its right edge at 423 px). Phones use the `.mobile` layout, so this only affects
   a very narrow desktop window. A candidate for the backlog.
5. Not exercised here: Reconnect opening `#unverified` / `#trust` from the Check card (the
   implementer ran it), the phone soft keyboard being hidden and `visibilitychange`, a real screen
   reader, and the OS reduced-motion setting. These are for the real-machine checks.

UX verify gate: PASS
