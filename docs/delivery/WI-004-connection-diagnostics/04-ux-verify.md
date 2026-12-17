# WI-004 UX verification: Connection diagnostics

Verification gate: PASS (after the recheck below; first pass FAIL)

Mode: verify. Built UI at commit `e89cfcb`, checked against `04-ux-review.md` (UX-1 to UX-8,
States, Wording), the owner's decisions in `00-request.md` and the "Connection check" section of
`docs/design/ux-guide.md`. Read `index.html`, `src/main.ts` (card menu, login check, overlay,
`setOverlay`/`renderCheck`), `src/diagnose.ts`, `src/diagui.ts`, `src/style.css` (`.diag*`,
`.overlay-card`, reduced motion).

## How

- The Vite server already running on port 1432 (started earlier by the implementer; left running),
  opened in a new browser-preview tab. `window.__TAURI_INTERNALS__` mocked before
  `import('/src/main.ts?mock=1')`: `platform` (Windows, desktop), `list_peers` (two made-up
  machines), `probe`, `connect` (scripted: refuse, succeed with an INIT event, fail on a
  reconnect), `diagnose` streaming `StageEvent`s over the real `Channel` (scenarios: S7 refused
  with a server reason, S3 offline, nothing failed, S9 login failed earlier) and honouring
  `diagnose_cancel`. Drops sent as `CLOSED` events (non-retryable `protocol`; retryable `dropped`).
- Read with `innerText`, `getAttribute`, `getBoundingClientRect`, computed styles; real key presses
  (Shift+F10, ContextMenu, arrows, Enter, Tab, Escape) through the preview's keyboard.
- Saved machines in the browser's storage were backed up before and restored exactly afterwards
  (checked equal); the tab was closed. Screenshots were looked at only, none saved.
- Preview limits (as the implementer found): the pane was hidden, so `requestAnimationFrame`
  didn't run (replaced with a 16 ms timer to observe `announce()`), and dialogs fired no `close`
  event (cancel-on-close checked by dispatching it by hand). No screen reader, no real phone
  (`.mobile`), no real clipboard permission prompt, no `prefers-reduced-motion` emulation.

## What was checked

| Item | Result |
|---|---|
| Failed Connect (login dialog) | `#login-error` unchanged; block below it, outside its `role="alert"`; Running "Checking the connection…" + "Connection through Tailscale (2 of 9)" + Show all steps / Cancel; `aria-busy="true"` while running. Result: cross, "Login methods: refused the connection", one next step, "The server said: “…”", links Show all steps / Check again / Copy details. Focus stayed in the password field throughout. Pass |
| UX-1 / O-2 steps closed | List hidden by default (`aria-expanded="false"`, `aria-controls` set); toggles to "Hide steps" with nine rows in order, glyph + hidden word per row; closed again for a new check. `#diag` always shows the rows with no toggle. Pass |
| Cancel during a run | Cancel swaps in place with Check again, focus kept; one `diagnose_cancel`; "Check cancelled." + Check again; no announcement. Connect again cancels and replaces the run; reopening the dialog starts clean; Cancel/close cancels (by dispatched `close`). Pass |
| UX-2 session card | Disconnected (protocol), `failed` after a manual Reconnect, and Stop: block between the reason and the buttons, left-aligned with a top rule; buttons stay Back, Reconnect (primary), focus stays on Reconnect; the block never takes focus; Reconnect during a run cancels it (one `diagnose_cancel`) and the block is cleared; Waiting card shows no block. FR-4 note shown after a drop. **Card width and max-height: fail, see F-1** |
| O-1 after Stop | Only "Check connection" in the block's place; no `diagnose` call until pressed; then runs with `prior: "dropped"` and the "The connection worked, then was lost. Checked again now." note. Pass |
| UX-4 card menu | Pointer: `role="menu"`, `menuitem`s, "Check connection" after "Connect in a new window"; hidden for a machine whose tab is connected, shown for one whose tab is disconnected. Keyboard: Shift+F10 and ContextMenu on a focused card open it with focus on "Connect"; Down moves; Escape and Tab close it and return focus to the card; Enter on "Check connection" opens `#diag`. Pass |
| `#diag` | Title "Check connection to {machine}", sub host (no `:5900`), OS icon; Close focused on open; Cancel / Check again one button swapping in place; Copy details hidden until a result; no primary button. Nothing-failed result "No problem found just now" / "It may have been brief. Connect to try again."; offline result offers "Wake {machine}". Escape closes. Focus after closing: see F-2 |
| UX-8 / owner: copy preview | Title "Copy details", lead sentence exact, focusable `<pre>` labelled "Details to copy", Back and Copy (primary, focused). Copy → clipboard text equal to the preview, dialog closes, toast "Copied. Passwords, names and addresses are left out.", focus back on "Copy details". Clipboard refused → stays open, whole text selected, `.hint.err` "Couldn't copy. The text is selected: press Ctrl+C.", focus on the text. Escape/close returns focus to the opener. The page copies exactly `Report.export` and adds nothing: the on-screen server reason never appeared in the preview or the clipboard. (That Rust's `export` itself has no server text is covered by `diag.rs` tests, not by this preview.) Pass |
| UX-5 announcement | Exactly one per finished run on the shown surface: "Connection check: Login methods failed. Do what the server's message says, or try again later.", "Connection check: {machine} on your tailnet failed. …", "Connection check: no problem found."; none on start, per stage or on cancel; no live region inside the block. Pass |
| UX-3 glyphs, Dark and Light | Check `--ok`, cross `--err`, slashed circle / "i" / dash `--muted`, no `--faint`, no "!"; only the glyph is coloured, no tinted box. Light computed: ok rgb(18,119,61), err rgb(195,8,57), muted rgb(85,85,85) on white. Both themes looked as designed. Pass |
| 375 px | Overlay card 351 px wide, rows wrap evidence under the name, links 24 px tall and wrap; `#diag` and `#diag-copy` fit (17-358 px), `#diag` actions wrap (Close to a second line), labels unbroken. Short heights: F-1 |
| Wording (UX-7) | All strings seen match the Wording table, including stage names, "When you connected:" rows, type names, relay region. Implementer's deviation 5 (S8 remembered wording) accepted as the security review's F-4. Pass |
| Reduced motion | Code: the row spinner is `.spinner`, covered by the existing `prefers-reduced-motion` pulse rule; no `.diag` animation or transition. Not emulated |
| Console | Only the expected error from the first, un-mocked page load. Pass |

## Findings

**F-1 (blocking, UX-2).** The `.has-diag` class goes on the wrong element. `main.ts` uses
`document.querySelector(".overlay-card")` in `setOverlay` and `renderCheck`, which matches the
first `.overlay-card` in the page: the hidden "Updating Glance…" card (`#updating`), not the
session card in `#overlay`. Seen in the preview: `#updating .overlay-card` had
`overlay-card no-detail has-diag`, and the session card had only `overlay-card`, 380 px wide, `max-height: none`,
`overflow: visible`. So the session card is never widened to 440 px and never scrolls. At 375 × 480
with "Show all steps" open, the card ran to 593 px and Reconnect sat at 530-566 px, below the
window and out of reach. Fix: target the session card (`#overlay .overlay-card`, or give it an
id) in all three places. The same selector sets WI-003's `no-detail` (line 1430), so that rule
has never reached the session card either (the reason line's spacing on "Couldn't reconnect" /
"Disconnected"); the same fix repairs it. Re-check: the card is 440 px at desktop width with the
block, and with the list open at 375 × 480 it scrolls and Reconnect can be reached.

**F-2 (minor, keyboard).** After `#diag` closes (Close or Escape), focus goes to `body`: the
dialog returns focus to the menu item that opened it, which no longer exists. A keyboard user
loses their place on the machines page. Suggested: when "Check connection" was chosen from the
menu, give focus back to that machine's card when `#diag` closes. Not required by UX-4's text, so
it doesn't fail the gate alone; fix with F-1 if cheap.

**F-3 (note, outside WI-004).** At 375 px in desktop mode (not `.mobile`) the session toolbar is
wider than the window (scroll width 423 px). Earlier than this change; not counted here.

## Not covered by this verification

A real screen reader, real `prefers-reduced-motion`, phones (`.mobile` 44 px targets, the
press-and-hold copy text, no wake link without a relay), WebView2's clipboard and the real
`close` event, a background tab giving up (silent check shown on switch), the FR-7 wait for a try
in flight, and real servers and Tailscale.

## Recheck (commit 79f239b)

Same setup as above: the Vite server already running on port 1431 (left running), a new preview
tab, the same mocks with made-up machines, real key presses. Saved hosts were backed up and
restored exactly (checked equal), and the tab was closed. Screenshots were looked at only.

| Item | Result |
|---|---|
| F-1 session card | With the block, `#overlay .overlay-card` is `overlay-card no-detail has-diag`. The updater card no longer gets either class. The card is 440 px at desktop width, with `max-height: calc(100% - 24px)` and `overflow-y: auto`. At 375 × 480 with "Show all steps" open, the card is 351 px wide and ends at 468 px, and its content (567 px) scrolls inside it. After scrolling, Reconnect sits at 405-441 px and can be reached. Fixed |
| WI-003 `no-detail` | Now on the session card: "Disconnected" with no reason line gets an 18 px gap under the message before the block's rule. Fixed |
| F-2 focus after `#diag` | Opened from the menu by keyboard (Shift+F10, Down, Down, Enter), Escape returns focus to the machine's card. Opened by pointer, the Close button also returns focus to the card. Fixed |
| Menu Escape / Tab | The Menu key then Escape, and Shift+F10, Down, Tab, both close the menu and return focus to the card. Pass |
| Card-menu check during a reconnect try | The tab was mid-try ("Reconnecting… (try 1 of 8)") when "Check connection" was chosen from the card menu. The dialog showed "Waiting for the current reconnect try to finish…" and sent no `diagnose` until the try failed. Then exactly one `diagnose` ran. The dialog and the "Couldn't reconnect" card showed the same result ("{machine} on your tailnet: offline", the same next step and links). Reconnect stayed focused under the dialog, and only one check announcement was made, next to WI-003's own "Couldn't reconnect" line. Closing the dialog didn't cancel the check, and the card kept its result. Pass |
| Console | Errors came only from the un-mocked first load and a mocked command (`relay_status`) left unanswered in this pass. Nothing from the change |

One more observation, not counted against the change: when the dialog was driven by script while the
session view covered the machines page, the card it returns focus to was hidden, and focus stayed
on the closed dialog's Close button. A person can't open the card menu in that state, so this
is a test artifact.

The limits listed above still apply: no screen reader, real reduced motion, phone or real
`close` event.
