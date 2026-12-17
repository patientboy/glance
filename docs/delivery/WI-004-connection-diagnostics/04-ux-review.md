# WI-004 UX review: Connection diagnostics

Gate: APPROVED WITH CHANGES

Mode: design. Track: standard. Read: `00-request.md`, `01-requirements.md` (stage table, FR-1 to
FR-9), `02-design.md` (Interfaces, "For the UX review"), `docs/design/ADR-004-connection-diagnostics.md`,
`docs/design/ux-guide.md` (Principles, Palette, Focus and motion, Session status), WI-003
`04-ux-review.md`, `index.html` (`#login`, `#login-error`, `#overlay`, `#toast-live`, `#trust`,
`#unverified`), `src/main.ts` (`wireCard`, `cardMenu`, `openLogin`, login submit, `setOverlay`,
`cardFor`, `setPhase`, `overlay-retry`, `announce`, `toast`, `wakeMachine`), `src/style.css`
(tokens, `dialog`, `.error`, `.overlay-card`, `.spinner`, `.menu`, `.card-more`, `button.link`,
`.fp`, focus, reduced motion). On paper only; nothing was run.

The flow in 02 is right: the check is credential-free, runs once at the moments a person is
already looking at a failure, and turns one ambiguous line into "this step failed, do this". The
changes below keep it from adding a second red box and a nine-row wall to every failure, keep the
WI-003 card's focus and buttons exactly as they are, make the on-demand entry reachable from the
keyboard, and fix three glyph/colour choices that break the palette rules.

## What people will notice

When a connection fails, a short line appears under the error a moment later: a cross, "Port
5900: nothing is listening", and one thing to do ("Turn on Screen Sharing on Studio Mac, or check
the port in Machine settings."), with "Show all steps", "Check again" and "Copy details". The same
line sits under "Couldn't reconnect" on the session card. A machine card's ⋯ menu gains "Check
connection", which opens a small dialog with the nine steps ticking through in a few seconds.
"Copy details" shows exactly what will be copied, with names and addresses replaced, before
anything reaches the clipboard.

## Interface specification

### Where it lives and the flow

Three surfaces, one component (the **check block**), one export dialog.

1. **Login dialog, automatic.** A manual Connect fails (any kind except the person answering
   "Don't connect" in `#trust` / `#unverified`, which is `cancelled`) → `#login-error` shows the
   Rust message exactly as today → the check block appears directly below it in Running → Result.
   Focus stays where the login code puts it today (password field). Pressing Connect again,
   Cancel, Escape or closing the dialog cancels the run and clears the block; `openLogin` clears
   it too.
2. **Session overlay, automatic.** In the WI-003 end states `gaveUp`, `failed`, the manual
   `overlay-retry` failure and a non-retryable drop ("Disconnected"), the block appears between
   `#overlay-detail` and `#overlay-actions`. Not in Waiting, Trying, Offline, Check (identity or
   login question), `cancelled` or `notResumable`. `stopped`: see owner choice O-1. The card's
   buttons, their order and focus (Reconnect, primary) do not change; the block never takes
   focus. Reconnect, Back or closing the tab cancels the run.
3. **Card menu, on demand.** "Check connection" after "Connect" (after "Connect in a new window"
   on desktop), on saved and tailnet cards, hidden when that machine's tab is connected. It opens
   `<dialog id="diag">` (below) and starts at once. "Check again" re-runs in place.
4. **Copy details** (any surface, only once a run has finished) opens `<dialog id="diag-copy">`
   stacked above whatever is open; Copy writes the text and closes it; Back closes it.
5. **Background tab.** A tab that gives up in the background runs its check silently; the result
   is kept on the tab and shown when the person switches to it. No extra toast, no announcement
   (WI-003's one background toast is unchanged).
6. **While WI-003 is retrying (FR-7)**, from the card menu: Waiting/Offline → the dialog runs at
   once; Trying → the dialog shows "Waiting for the current reconnect try to finish…" first.

### Components

**Check block** (`.diag`, one per surface: `#login-diag` after `#login-error`, `#overlay-diag`
after `#overlay-detail`, and the body of `#diag`):

```html
<div class="diag" id="overlay-diag">
  <div class="diag-head">                     <!-- the one finding -->
    <span class="diag-glyph failed"><svg …/><span class="sr-only">Failed:</span></span>
    <p class="diag-title">Port 5900: nothing is listening</p>
  </div>
  <p class="diag-note muted">The connection worked, then was lost. Checked again now.</p>  <!-- FR-4 only -->
  <p class="diag-step">Turn on Screen Sharing on Studio Mac, or check the port in Machine settings.</p>
  <p class="diag-server hidden"><span class="muted">The server said:</span> “…”</p>
  <ol class="diag-steps hidden" id="overlay-diag-steps" aria-busy="false">
    <li class="failed"><span class="diag-glyph"><svg …/><span class="sr-only">Failed:</span></span>
      <span class="diag-name">Port 5900</span> <span class="diag-ev">Nothing is listening</span></li>
    …nine rows, always in order S1–S9…
  </ol>
  <div class="diag-links">
    <button type="button" class="link" aria-expanded="false" aria-controls="overlay-diag-steps">Show all steps</button>
    <button type="button" class="link">Check again</button>      <!-- Cancel while running -->
    <button type="button" class="link">Copy details</button>    <!-- hidden until a result -->
    <button type="button" class="link hidden">Wake Studio Mac</button> <!-- S3 offline only -->
  </div>
</div>
```

- Left-aligned inside the centred overlay card; separated from the card's text by a 1 px
  `--border` top rule and 14 px padding. In the login dialog no rule (it follows the error box).
- Neutral: no tint, no red box. Only the glyph is coloured; the `.error` box above stays the one
  red thing.
- `.diag-title` 13.5 px `--text`, weight 600; `.diag-step` 13 px `--body`; `.diag-note`,
  `.diag-ev` 12.5 px `--muted`; `.diag-server` 12.5 px `--body`, `overflow-wrap: anywhere`.
- Rows: 16 px glyph, 8 px gap, name (`--text`, 13 px) then evidence (`--muted`, 12.5 px) inline,
  wrapping under the name; 6 px between rows. The failed row's next step is **not** repeated in
  the list (one next step, in `.diag-step`).
- `.diag-links`: `button.link`, 12.5 px, gap 14 px, wrap; each at least 24 px tall
  (`min-height: 24px; display: inline-flex; align-items: center`), 44 px on `.mobile`.
- Overlay card: whenever the block is present, width `min(440px, calc(100vw - 24px))` (fixed, so
  "Show all steps" never makes the card jump sideways) and `max-height: calc(100% - 24px);
  overflow-y: auto`. Login dialog and `#diag`: same `max-height` with internal scroll.

**Glyphs** (inline SVG, 24 grid, stroke 2.4 at 16 px per ux-guide Icons, `currentColor`, no
`<text>`; one meaning each). Every glyph carries a visually hidden result word.

| Result | Glyph | Colour | Hidden word |
|---|---|---|---|
| Passed | check mark | `--ok` | Passed: |
| Failed | cross (X) | `--err` | Failed: |
| Can't check | circle with a diagonal slash | `--muted` | Can't check: |
| Info | circle with "i" (line + dot paths) | `--muted` | Info: |
| Not checked / not a Tailscale address | short horizontal dash | `--muted` | Not checked: / Skipped: |
| Running | the existing `.spinner` at 14 px, 2 px border | `--text` on `--tint-strong` | Checking: |
| Pending (not reached yet) | empty 16 px slot, name in `--muted` | | (none) |

Not `--faint` (02 proposed it for Not checked): it is "separators only, never text" and is below
3:1 for a glyph. Not "!" for Can't check: the triangle/"!" means caution (`--warn`) in this app.

**`<dialog id="diag">`** (on demand), standard `.dlg-head` like `#login`:

- Icon: the machine's OS icon (`iconFor(t.os)`), as `#login-icon`.
- Title `Check connection to {machine}`; sub (`.muted.mono`) `{host}` or `{host}:{port}`, as
  `#login-sub`.
- Body: the check block with the step list **always shown** (no "Show all steps" link) and the
  head above it.
- Actions (`.dlg-actions`): `Copy details` (plain `.btn`, hidden until a result), spacer,
  `Cancel` / `Check again` (one `.btn`, label swaps in place, so it never moves), `Close`
  (`.btn`, focused on open). Escape = Close, which also cancels a run. No `.primary`: nothing is
  recommended.
- Width 460 px (`max-width: calc(100vw - 24px)` already applies).

**`<dialog id="diag-copy">`** (export preview):

- Title `Copy details`; no icon.
- Lead (`.hint`): `Passwords are never included. Usernames, machine and tailnet names and
  addresses are replaced.`
- `<pre id="diag-copy-text" tabindex="0" aria-label="Details to copy">`: styled as `.fp`
  (`--field`, `--border`, mono 12 px), `white-space: pre-wrap`, `max-height: 240px; overflow:
  auto`, `user-select: text`.
- Actions: `Back` (`.btn`), `Copy` (`.btn.primary`, focused on open). Escape = Back.
- Copy succeeds → close, `toast("Copied. Passwords, names and addresses are left out.", "ok")`.
  Copy rejects → stay open, select the `<pre>` text, show `.hint.err` under it: `Couldn't copy.
  The text is selected: press Ctrl+C.` (macOS `⌘C`; phones `Couldn't copy. Press and hold the
  text to copy it.`).

### States

`{machine}` = `t.label`; `N` = port; `{step}` = the stage name from the Wording table.

| Block state | Glyph | `.diag-title` | `.diag-step` | Links / buttons |
|---|---|---|---|---|
| Running | spinner | Checking the connection… | `{step} ({k} of 9)`, `--muted`, k = first unfinished stage; not live | Show all steps, **Cancel** |
| Waiting for a try (FR-7, `#diag` only) | spinner | Waiting for the current reconnect try to finish… | hidden | Cancel |
| Failed at a stage | cross | `{step}: {evidence, lower-case first letter}` | that stage's next step | Show all steps, Check again, Copy details (+ Wake on S3 offline) |
| Only the earlier login failed (S9 from the original failure, S1–S8 fine) | cross | Login: the username or password was wrong | Check the username and password… (S9 table) + second line `--muted`: `The network, port and server all answered.` | as Failed |
| Nothing failed, something couldn't be checked | slash | No problem found in the steps Glance could check | the first Can't-check row's hint (e.g. `Make sure the Tailscale app is on and logged in.`) | Show all steps, Check again, Copy details |
| Nothing failed | check | No problem found just now | Login: `It may have been brief. Connect to try again.` Overlay: `It may have been brief. Reconnect to try again.` | Show all steps, Check again, Copy details |
| Cancelled | none | Check cancelled. | hidden | Check again |
| Error `busy` | none | Too many checks are running. | Try again in a moment. | Check again |
| Error `invalid` | none | Glance can't check this address. | hidden | none |
| Took too long (whole run 20 s) | slash on open rows | as the rest of the result; open rows read `Took too long to check` | | as result |

FR-4 drops (`dropped`, `closed`, `silent`): `.diag-note` shows `The connection worked, then was
lost. Checked again now.` above the next step. Stages marked from the original failure (S8, S9,
S7 `refused`, S6 `protocol`) say so in their evidence: `When you connected: …`.

The block is part of the WI-003 card state: `setOverlay` clears it on every state that is not an
automatic-check state (Waiting, Trying, Offline, Check, Reconnecting…), so a stale result never
sits under a new title. Results are kept per tab (so switching tabs shows the right one) and
dropped on the next connect or reconnect try.

### Wording

Sentence case; "check" is the noun and verb everywhere ("Check connection", "Check again", "Check
cancelled"), never "diagnose", "test" or "run diagnostics". "Machine" is the other computer,
"this computer" (desktop) / "this device" (phone) is this one. "Server identity" as in `#trust`.
"Reconnect" in the overlay, "Connect" in the login dialog. Names below are the screen names; the
Rust export uses the same names with "machine" for `{machine}` (UX-7).

**Stage names:** S1 `Tailscale on this computer` (phones: `Tailscale on this device`) · S2
`Connection through Tailscale` · S3 `{machine} on your tailnet` · S4 `Path` · S5 `Port N` · S6
`VNC server` · S7 `Login methods` · S8 `Server identity` · S9 `Login`.

**Evidence and next step** (next step only on the first Failed row, or as noted):

| Stage | Result (code) | Evidence | Next step |
|---|---|---|---|
| S1 | passed | Running | |
| S1 | failed `stopped` | Turned off | Turn on Tailscale on this computer, then check again. |
| S1 | failed `needsLogin` (`NeedsLogin`) | Logged out | Log in to Tailscale on this computer, then check again. |
| S1 | failed `needsApproval` (`NeedsMachineAuth`, UX-6) | Waiting for approval | Ask your tailnet admin to approve this computer in the Tailscale admin console. |
| S1 | cantCheck `starting` | Starting | Tailscale is starting. Wait a moment, then check again. |
| S1 | cantCheck `noCli` | Can't find Tailscale on this computer | If Tailscale is installed, make sure it's on and logged in. |
| S1 | cantCheck `cliError` | Tailscale didn't answer | Make sure Tailscale is on and logged in. |
| S1 | cantCheck `device` | Can't check on this device | Make sure the Tailscale app is on and logged in. |
| S1 | info `notTailnetTarget` | Not needed for this address | |
| S2 | passed | This connection goes through Tailscale | |
| S2 | failed `notCarried` | This connection isn't going through Tailscale | Check the address, or turn off any other VPN, then check again. |
| S2 | cantCheck | Can't tell which network was used | |
| S2-S4 | cantCheck `device` / `noCli` | Can't check on this device / Can't check without Tailscale | |
| S2-S4 | `notTailnetTarget` (dash) | Not a Tailscale address | |
| S3 | passed | Online | |
| S3 | failed `offline` | Offline | {machine} is asleep, turned off or logged out of Tailscale. Wake it or turn it on, then check again. (+ `Wake {machine}` link; on a phone without a wake relay, no link) |
| S3 | failed `keyExpired` | Its Tailscale key has expired | Log in to Tailscale again on {machine}, or turn off key expiry for it in the Tailscale admin console. |
| S3 | info `notAPeer` | Not one of your tailnet's machines | |
| S3 | cantCheck | Tailscale didn't say | |
| S4 | info `direct` | Direct | |
| S4 | info `relayed` | Relayed through {region}: slower than direct (no region: `Relayed: slower than direct`) | |
| S4 | info `unknown` | Not known yet (no recent traffic) | |
| S5 | passed | Open | |
| S5 | failed `unresolved` | Couldn't find {host} | Check the name. For a MagicDNS name, make sure MagicDNS is on in Tailscale. |
| S5 | failed `refused` | Nothing is listening | Turn on Screen Sharing (Mac) or the VNC server on {machine}, or check the port in Machine settings. |
| S5 | failed `timedOut` | No answer | {machine} may be asleep, or a firewall or Tailscale access rule blocks port N. |
| S5 | failed `noRoute` | No route to it | This computer has no route to {machine}. Check your network or VPN. |
| S5 | failed `other` | Couldn't connect | Check that {machine} is on and the port is right, then check again. (The `io` name goes to the export only.) |
| S5 | any failure, FR-6 address | | the step above + ` If this is a home-network address, it only works from that network.` |
| S6 | passed | Answered as VNC {major}.{minor} | |
| S6 | failed `notVnc` | Not a VNC server | Port N isn't a VNC server. Check the port in Machine settings: Screen Sharing and most VNC servers use 5900. |
| S6 | failed `closedBeforeHello` | Closed the connection straight away | The server may be busy or allow only one viewer. Close other viewers, then check again. |
| S6 | failed (original `protocol`) | When you connected: the server sent something Glance didn't expect | Restart the VNC server on {machine}, then check again. |
| S7 | passed | Offers {names, comma-separated} | |
| S7 | failed `refused` | Refused the connection | Do what the server's message says, or try again later. (+ `.diag-server`: `The server said: “{text}”`) |
| S7 | failed `noneSupported` | Offers only logins Glance can't use ({names or "type n"}) | Turn on a supported login on the server: a VNC password, or encryption (RSA-AES or VeNCrypt). |
| S8 | passed `remembered` | Matches the identity Glance remembers ({certificate / RSA key}) | |
| S8 | info `notRemembered` | Not seen before. Glance will ask you to confirm it when you connect. | |
| S8 | info `cannotProve` | This login can't prove the server's identity | |
| S8 | failed `untrusted` (original) | When you connected: new or changed identity | Connect to review the new identity. (Overlay: Reconnect to review the new identity.) |
| S8 | failed `downgrade` | Offers only logins that can't prove its identity, though it proved it before | Your password wasn't sent. If you changed the server's settings on purpose, use Forget server identity in this machine's settings. |
| S8 | failed `tampered` (original) | When you connected: the connection was tampered with or got out of step | Someone may be intercepting the connection. Don't retry on this network. |
| S9 | info `notTested` | Not tested: the check never sends your password | |
| S9 | failed `loginFailed` (original) | When you connected: the username or password was wrong | Check the username and password. On a Mac, use the account name and password you log in to the Mac with. |
| S9 | failed `needsLogin` (original) | When you connected: the server asked for a login | Enter the username and password for {machine}. |
| S9 | failed `slow` (original `loginTimeout`) | When you connected: the login took too long | The server was slow to accept the login. Try again; if it keeps happening, restart the VNC server. |
| any | notChecked | Not checked | |
| any | cantCheck `tookTooLong` | Took too long to check | |

Security type names (S7): 1 `no password`, 2 `VNC password`, 5 and 129 `RSA-AES`, 19
`VeNCrypt`, 30 `Mac login`; others `type n`. Region: shown as the code Rust validated (`fra`).

**Announcements** (one, via `announce()` on `#toast-live`, shown tab / open dialog only, when the
run finishes): Failed → `Connection check: {step} failed. {next step}`; nothing failed →
`Connection check: no problem found.`; cancelled → nothing (focus already says it). Nothing on
start, nothing per stage. The `ol` has `aria-busy="true"` while running and no `aria-live`; the
block is **outside** `#login-error`'s `role="alert"` so a stage update never re-reads the alert.

## Usability and accessibility check

| Check | Result |
|---|---|
| Clutter | One finding and one next step by default; the list is one click away (UX-1). One red element (the existing error box); glyph colour only in the block. WI-003 card keeps its buttons and focus. |
| Status never colour alone | Distinct glyph shape per result plus a hidden result word; evidence text states the outcome. |
| Security-sensitive | The check never opens `#trust` / `#unverified`; the identity rows send people to Connect/Reconnect, where the unchanged question asks. Tampered says not to retry. Export preview before copy, with the replacement rule stated. |
| Contrast | `--ok`, `--err`, `--muted`, `--body` ≥ 4.5:1 on `--panel` and `--field` (WI-002 table) in both themes; no `--faint` text or glyph (UX-3). |
| Visible focus | App-wide `:focus-visible`; the `<pre>` is focusable so keyboard users can scroll it and see the ring. |
| Keyboard | Login: … error → Show all steps → Check again → Copy details → Cancel → Connect. Overlay: block links → Back → Reconnect (focus starts on Reconnect, WI-003). `#diag`: Close focused; Escape closes and cancels. Card menu: UX-4. |
| Focus moves | Never on stage updates or on finishing. Only: `#diag` opens on Close; `#diag-copy` opens on Copy and returns focus to "Copy details" when closed; Cancel/Check again swap in place. |
| Messages announced | Once, on finish (UX-5). |
| Targets | Links ≥ 24 px tall, 44 px on phones; dialog buttons as today. |
| 375 px | Overlay card 351 px wide, 299 px content: "Port 5900: nothing is listening" fits on one line at 13.5 px; rows wrap evidence under the name; card and dialogs scroll inside `max-height`. `#diag` and `#diag-copy` buttons wrap (`.dlg-actions { flex-wrap: wrap }` for both). |
| Waiting time | Up to 20 s with a spinner, the current step and Cancel; the person can Reconnect/Connect/Back at any time, which cancels it. |
| Reduced motion | Row spinner uses `.spinner` so the existing pulse rule applies; rows and the block appear without animation in every mode; dialogs fade (existing). |
| Themes | Tokens only: `--text`, `--body`, `--muted`, `--ok`, `--err`, `--border`, `--field`, `--tint-strong`. No new token. |
| Remote shortcuts | None added; the block is only shown when no session is live. |

## Changes required

UX-1 **Compact by default.** In the login dialog and the overlay the block shows the one finding,
its next step and the links; the nine rows sit behind "Show all steps" / "Hide steps"
(`aria-expanded`). `#diag` always shows the rows. The block is neutral (no tint or box), below
and outside `#login-error`; only the glyph is coloured.

UX-2 **Fit the WI-003 card without changing it.** `#overlay-diag` between `#overlay-detail` and
`#overlay-actions`, left-aligned, top rule; only in `gaveUp`, `failed`, the `overlay-retry`
failure and the non-retryable drop. `setOverlay` clears it in every other state. The block never
takes focus; Reconnect stays primary and focused. Card width `min(440px, calc(100vw - 24px))` and
`max-height: calc(100% - 24px); overflow-y: auto` whenever the block is present. Reconnect, Back,
closing the tab, Connect again, Cancel and closing a dialog cancel the run.

UX-3 **Glyphs and colours** as in the Glyphs table: SVG originals, hidden result words; Failed is
a cross in `--err`, Can't check a slashed circle in `--muted`, Not checked a dash in `--muted`.
No `--faint` and no "!" (02 used both).

UX-4 **Keyboard path to "Check connection".** The card's ⋯ is a `span` inside the card button and
cannot be focused, so the menu is pointer-only today. On a focused card, the ContextMenu key and
Shift+F10 open `cardMenu` with focus on the first item; Up/Down move, Enter activates, Escape or
Tab closes it and returns focus to the card. Menu `role="menu"`, items `role="menuitem"`. (It
also makes Wake and Machine settings reachable.)

UX-5 **Announce the result once** with the texts in Wording, via `announce()`; nothing on start or
per stage; `aria-busy` on the list while running; no live region inside the block.

UX-6 **Split S1's login code.** `NeedsMachineAuth` gets its own code `needsApproval` ("Waiting for
approval" / "Ask your tailnet admin to approve this computer…"): "Log in to Tailscale" is wrong
for someone who is logged in and waiting for an admin.

UX-7 **Use the words in Wording exactly**, including the stage names (S2 `Connection through
Tailscale`, S5 `Port N`), "When you connected:" for stages taken from the original failure, the
FR-6 sentence, and the export's stage names matching the screen's (with "machine"). The page's
code-to-words table (`diagnose.ts`) is where these live; the Rust export uses the same names.

UX-8 **Export preview** as `#diag-copy` (above): lead sentence, focusable `<pre>`, Copy focused,
Back; the success toast and the selected-text fallback with its platform wording. "Copy details"
is hidden until a run has finished.

## Improvements proposed

| Id | Improvement | Now or later | Why |
|---|---|---|---|
| UX-4 | Keyboard opening of the card menu | Now (in UX-4) | The on-demand check would otherwise be pointer-only (WCAG 2.1.1); Wake and Machine settings get it too. |
| UX-1 | "No problem found just now" and "The network, port and server all answered." for login-only failures | Now (in UX-1/UX-7) | Tells the person the network is fine, so they look at the password instead of the network. |
| — | After a check that ends at S9 `loginFailed` in the overlay, offer "Log in…" (login dialog, name filled in) | Later (the WI-003 backlog line already covers it) | Reconnect would resend the same wrong password. |

## For the owner to choose

- **O-1 Auto-check after Stop.** FR-1 runs the check on `stopped`. The person just pressed Stop,
  so Glance contacting the machine again a moment later can read as not stopping. Recommended:
  on `stopped`, show only a `Check connection` link in the block's place (nothing runs) and run
  the check when they press it. Alternative: run automatically, as FR-1 says.
- **O-2 Steps open or closed by default** in the login dialog and overlay. Recommended: closed
  (UX-1). Alternative: open on desktop, closed on phones.

`docs/design/ux-guide.md` gains a "Connection check" section recording the block, glyphs, one next
step, announcements and the export preview.

Verification gate: PASS (see 04-ux-verify.md, Recheck)
