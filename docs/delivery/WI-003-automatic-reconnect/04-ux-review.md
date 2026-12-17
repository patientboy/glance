# WI-003 UX review: Automatic reconnect

Gate: APPROVED WITH CHANGES

Mode: design. Track: standard. Read: `00-request.md`, `01-requirements.md` (User experience, FR-5,
FR-7, FR-8, FR-10), `02-design.md` (For the UX review, page state), `docs/design/ux-guide.md`,
WI-001 `04-ux-review.md`, `index.html` (`#overlay`, `#toast`, `#toast-live`, `#tabs`),
`src/main.ts` (`showOverlay`, `overlay-retry`, `renderTabs`, `closeTab`, `CLOSED` in `onEvent` /
`onBackgroundEvent`, the capture-phase `keydown`, `toast`), `src/style.css` (`#overlay`,
`.overlay-card`, `.spinner`, `.tab*`, `.toast`, reduced motion). On paper only; nothing was run.

The flow in 02 is right: the person sees what Glance is doing, can stop it or hurry it, and a
security question never pops up by itself. The changes below make the overlay fit a phone, keep
a person who was mid-typing from stopping it by accident, give screen readers phase changes
only, and tell a background tab that needs a decision apart from one that is merely dead.

## What people will notice

When a session drops, the remote screen dims behind a card that says "Connection to Studio Mac
lost", "Reconnecting in 4 s (try 3 of 8)" and the reason, with Stop and Reconnect now. Usually the
screen just comes back. A tab in the background shows a static two-arrow icon while it retries.
If a try runs into a server identity or password question, the card (or the tab) says "Check
before reconnecting" with a caution icon, and the question only opens when they press Reconnect.
After 8 tries the card says "Couldn't reconnect" and offers Back and Reconnect, as today.

## Interface specification

### Where it lives and the flow

Everything stays in the existing session overlay (`#overlay`, `index.html:530`) and the tab strip.
No new dialog, no toast for the shown tab, no change to `#trust` or `#unverified`.

1. Shown tab drops with a retryable kind → overlay **Waiting**, focus on Stop (see UX-4 for the
   key grace) → countdown → **Trying** (spinner, Stop still there) → success: overlay hides, focus
   returns to `#screen` if it was inside the overlay; or a retryable failure → Waiting for the next
   try; or a question → **Check before reconnecting**; or another failure → **Couldn't reconnect**.
2. Stop or Escape (Waiting, Trying, Offline) → **Stopped**, focus on Reconnect. Escape never goes
   further: a second Escape does nothing (it must never mean Back, which closes the tab).
3. Reconnect now → Trying at once (counts as a try).
4. After try 8 fails → **Gave up**, focus on Reconnect.
5. Reconnect (primary, in Stopped / Gave up / Check / Couldn't reconnect) is today's
   `overlay-retry`: "Reconnecting…" busy card; a question opens `#trust` / `#unverified` over it,
   exactly as in WI-001.
6. Background tab: no overlay; its tab shows the state (Tab strip below). Only the two outcomes
   that need the person (gave up, check) raise a toast; success and each try are silent.
7. Switching to a tab that is mid-retry shows its current card state with focus on Stop.
8. Phone: the same card, no tab strip. The soft keyboard and `#kbd-bar` are hidden when the overlay
   appears (`soft.hide()`) so the buttons are not covered.

### Components

Markup (`index.html:530`; ids for `main.ts`):

```html
<div id="overlay" class="hidden">
  <div class="overlay-card" role="group" aria-labelledby="overlay-title">
    <div class="spinner" id="overlay-spin"></div>
    <div class="overlay-icon hidden" id="overlay-warn">
      <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 3 2 20h20z" /><path d="M12 10v4M12 17v.01" /></svg>
    </div>
    <h3 id="overlay-title">Connecting…</h3>
    <p id="overlay-msg"></p>
    <p id="overlay-detail" class="muted hidden"></p>
    <div class="overlay-actions" id="overlay-actions">
      <button type="button" class="btn" id="overlay-stop">Stop</button>
      <button type="button" class="btn" id="overlay-now">Reconnect now</button>
      <button type="button" class="btn" id="overlay-back">Back</button>
      <button type="button" class="btn primary" id="overlay-retry">Reconnect</button>
    </div>
  </div>
</div>
```

- Each state shows exactly the buttons in the States table; the others get `hidden`.
- Stop and Reconnect now are plain `.btn`: while Glance is already doing the right thing there is
  no recommended action to emphasise, and a primary "Reconnect now" next to a focused Stop invites
  Enter on the wrong one. `.primary` appears only on Reconnect in the end states.
- Order Stop, then Reconnect now, so Stop never moves between Waiting and Trying. During Trying,
  Reconnect now stays in place with `disabled` (no reflow under the pointer); if it had focus,
  focus moves to Stop first.
- Warning icon: the WI-001 triangle, in a tile like `.dlg-icon` with `--warn` on `--warn-tint`.
  The title words carry the meaning; colour is extra.
- Tab strip: new inline SVG constant `SYNC_ICON` (two opposed arcs with arrowheads, 24 grid,
  stroke 2.4 at 14 px) and the warning triangle `WARN_ICON` at the same size. They replace the OS
  icon in `.tab-icon`; neither animates.

Styles (`src/style.css`, tokens only):

```css
.overlay-card { width: min(380px, calc(100vw - 24px)); }   /* today 380 px: overflows at 375 */
#overlay-msg { color: var(--body); font-variant-numeric: tabular-nums; margin-bottom: 4px; }
#overlay-detail { font-size: 12.5px; margin: 0 0 18px; overflow-wrap: anywhere; }
.overlay-icon { display: grid; place-items: center; width: 40px; height: 40px; margin: 0 auto 12px;
  border-radius: 10px; background: var(--warn-tint); color: var(--warn); }
.overlay-icon svg { width: 22px; height: 22px; }
.overlay-actions { flex-wrap: wrap; }
.mobile .overlay-actions .btn { flex: 1; min-height: 44px; }
.tab.retrying .tab-icon { color: var(--muted); }            /* name stays, no strikethrough */
.tab.ask .tab-icon { color: var(--warn); }                  /* name stays, no strikethrough */
```

`#overlay-msg` loses `.muted` (it is now the status line in `--body`; existing callers that put
the machine name there read fine in either). `.tab.off` is unchanged.

### States

`{machine}` is `tab.target.label`; `{reason}` is the last Rust message (already a sentence);
`k` is the try about to run or running. Seconds: `Math.ceil`, a no-break space before "s"; at 0
the card goes to Trying, never "in 0 s".

| State | Icon | Title | Status (`#overlay-msg`) | Detail (`#overlay-detail`) | Buttons (focus) |
|---|---|---|---|---|---|
| Waiting | spinner | Connection to {machine} lost | Reconnecting in 8 s (try 3 of 8) | {reason} | **Stop**, Reconnect now |
| Trying | spinner | Connection to {machine} lost | Reconnecting… (try 3 of 8) | {reason} | **Stop**, Reconnect now (disabled) |
| Offline (paused) | none | Connection to {machine} lost | Waiting for a network connection. | Glance will reconnect when you're back online. | **Stop**, Reconnect now |
| Stopped (Stop / Escape) | none | Disconnected | Reconnecting stopped. | {reason} | Back, **Reconnect** |
| Gave up | none | Couldn't reconnect | Glance tried 8 times. | {reason} | Back, **Reconnect** |
| Check: identity (`untrusted`) | warning | Check before reconnecting | {machine} has a new or changed server identity, so Glance stopped reconnecting. Nothing was sent. | Press Reconnect to review it. | Back, **Reconnect** |
| Check: login (`unverified`) | warning | Check before reconnecting | Glance didn't send your password automatically, because {machine} uses a login it can't check. | Press Reconnect to choose whether to send it. | Back, **Reconnect** |
| Other failure on a try (wrong password, refused, downgrade, tampered, protocol, other) | none | Couldn't reconnect | {reason} | hidden | Back, **Reconnect** |
| Drop that isn't retryable (no tries) | none | Disconnected | {reason} | hidden | Back, **Reconnect** (as today) |
| Manual Reconnect in progress | spinner | Reconnecting… | {machine} | hidden | none (as today) |
| Success | overlay hidden | | | | focus `#screen` if it was in the overlay |
| Mobile, app in background | nothing visible; on return the card is in Trying | | | | |

The login wording is true whatever the cause (off the tailnet, or a different login kind), so the
page never has to guess why Rust stopped. "Glance tried 8 times" stays true with flapping (FR-4),
because the count runs across drops.

Tab strip (desktop):

| Tab state | Class | Icon | Name | Tooltip (`title`) |
|---|---|---|---|---|
| Waiting / Trying | `.retrying` | `SYNC_ICON`, muted, static | normal | {machine}: reconnecting (try 3 of 8) |
| Offline (paused) | `.retrying` | `SYNC_ICON` | normal | {machine}: waiting for a network connection |
| Check | `.ask` | `WARN_ICON`, `--warn` | normal | {machine}: check before reconnecting |
| Stopped, Gave up, other failure, non-retryable drop | `.off` | OS icon, `--err` (today) | struck through (today) | {machine}: disconnected |

The tooltip changes per phase, not per second. Toasts for a **background** tab only:
gave up → `toast("Couldn't reconnect to {machine}.", "err", 7000)`; check →
`toast("{machine} needs you to check something before it can reconnect.", "", 7000)`.

### Wording

Sentence case. "Reconnect" is the button and the action everywhere (never "retry" or "resume");
"try k of 8" (not "attempt"); "server identity" as in `#trust`; "machine" is the computer.

- Connection to {machine} lost
- Reconnecting in {n} s (try {k} of 8)
- Reconnecting… (try {k} of 8)
- Waiting for a network connection. / Glance will reconnect when you're back online.
- Reconnecting stopped.
- Glance tried 8 times.
- Check before reconnecting
- {machine} has a new or changed server identity, so Glance stopped reconnecting. Nothing was sent. / Press Reconnect to review it.
- Glance didn't send your password automatically, because {machine} uses a login it can't check. / Press Reconnect to choose whether to send it.
- Buttons: Stop · Reconnect now · Back · Reconnect
- Announcements: see UX-5.

Changed from 02: no "Last error:" prefix (the reason is already a sentence, and the first one is a
drop, not an error); the machine moves into the title so the status line stays short at 375 px;
"Reconnect needs you" becomes "Check before reconnecting", which says what to do.

## Usability and accessibility check

| Check | Result |
|---|---|
| Status never colour alone | Card: words in every state, warning shape for Check. Tabs: distinct glyph per state plus tooltip; `.off` keeps the strikethrough. |
| Security-sensitive choices | No dialog opens by itself (FR-7); the Check card says nothing was sent; Reconnect opens the unchanged `#trust` / `#unverified` with their safe choice focused. |
| Accidental stop | A person typing into the remote when it drops would otherwise hit the focused Stop with Space/Enter or a vim Escape: UX-4 grace. |
| Contrast | Status `--body`, detail `--muted` (≥ 4.5:1 on `--panel`, WI-002 table); `--warn` icon on its tint ≥ 4.3:1 Light / 7.2:1 Dark (non-text 3:1); tab icon `--muted` on the tab bar as today. |
| Visible focus | App-wide `:focus-visible` (WI-002) covers the new buttons. |
| Keyboard | Waiting: Stop → Reconnect now. End states: Back → Reconnect. Escape = Stop only while retrying. The capture `keydown` already lets keys through while `inSession` is false. |
| Focus moves | Only in the shown tab, only when no dialog or menu is open, only on entering a state (not on each tick). A background tab never takes focus. |
| Messages announced | UX-5. Countdown never live. |
| Targets | Buttons 36 px tall (44 px on `.mobile`); tab icon is not a control. |
| 375 px | Card 351 px wide with UX-1; "Reconnecting in 15 s (try 5 of 8)" fits on one line at the card's font; two buttons per row, full width on phones; long reasons wrap (`overflow-wrap: anywhere`). |
| Reduced motion | Spinner pulses (existing rule); no rotating tab icon in any mode; the countdown is text only; the card does not re-animate between phases. |
| Remote shortcuts | No new shortcut; Escape is only taken while no session is live. |
| Themes | Tokens only; the card is on `--panel` over `--overlay-strong` in both themes. |

## Changes required

UX-1 Overlay markup and styles as in Components: `#overlay-detail`, `#overlay-warn`,
`#overlay-stop`, `#overlay-now`; `.overlay-card` width `min(380px, calc(100vw - 24px))` (today it
overflows a 375 px phone); 44 px full-width buttons on `.mobile`; `soft.hide()` when the overlay
appears. Replace `showOverlay(title, msg, busy)` with one function that takes a state from the
States table, so every state sets icon, all three text lines and the visible buttons together.

UX-2 Use the words in the States and Wording sections exactly, including the two Check texts that
do not guess the cause, "try k of 8" counting the try about to run, and no "in 0 s".

UX-3 Button roles: Stop and Reconnect now plain `.btn`, Stop first; Reconnect now disabled in
place while Trying (focus to Stop if it had it); `.primary` only on Reconnect in end states, which
gets focus on entering them.

UX-4 Escape and key grace: Escape means Stop only in Waiting, Trying or Offline, in the shown tab,
with no `dialog[open]` or open menu; in other states it does nothing (never Back). For 1 s after
the overlay first appears for a drop, ignore keyboard activation of the overlay buttons and Escape,
and ignore `e.repeat` keydowns, so keys already in flight to the remote don't stop the reconnect.
Pointer clicks are not delayed.

UX-5 Announcements through one `announce(text)` helper on the existing `#toast-live` (outside the
overlay, so `display: none` can't swallow it; clear then set, as `toast` does), shown tab only:
entering the loop "Connection to {machine} lost. Reconnecting."; Offline "Waiting for a network
connection."; success "Reconnected to {machine}."; Gave up "Couldn't reconnect to {machine}.
{reason}"; Check "Check before reconnecting. {status line}". Nothing per try, nothing per second;
Stop is not announced (focus moving to Reconnect is). The card itself has no `aria-live`.

UX-6 Tab strip as in the Tab strip table: `.retrying` with a static `SYNC_ICON`, `.ask` with
`WARN_ICON` in `--warn`, tooltips per phase; the two background-tab toasts. Success in the
background is silent.

## Improvements proposed

| Id | Improvement | Now or later | Why |
|---|---|---|---|
| UX-6 | `.ask` tab state and background toasts | Now (in UX-6) | A tab that needs a decision otherwise looks like any dead tab, and the person may never look at it. |
| — | After a phone returns to the foreground, check the session at once instead of waiting up to 27 s on a frozen screen | Later (backlog line for CORE-05 follow-up; Rust side, no new command allowed here) | FR-10 covers only tabs already dropped; a dead socket looks alive until the watchdog fires. |
| — | For "Login failed" after a reconnect, offer "Log in…" (login dialog, name filled in) instead of a Reconnect that resends the same password | Later (backlog, with CORE-04) | Manual Reconnect must not change in this item; today it can only fail the same way. |

Recorded in `docs/design/ux-guide.md`: "Session status" (the overlay card states, focus and
announcement rules) and the tab-strip status glyphs.

Verification gate: PASS (see 04-ux-verify.md: "UX verify gate: PASS" on cab1c6a; R-4 key-grace fix in 375f88e checked by code review, not re-walked in the browser)
