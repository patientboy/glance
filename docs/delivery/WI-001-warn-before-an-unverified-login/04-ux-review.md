# WI-001 UX review: Warn before an unverified login

Gate: APPROVED WITH CHANGES

Mode: design. Track: standard. Read: `01-requirements.md` (User experience), `02-design.md` (For the
UX review), `docs/design/ux-guide.md`, `index.html` `#login` / `#trust`, `src/main.ts`
(`openLogin`, login submit, `withTrust`, `askTrust`, overlay Reconnect, `m-forget-id`),
`src/style.css` (tokens, `dialog`, `.dlg-*`, `.check`, `.error`, `.hint`, `#trust`).

## What people will notice

The first time they connect to a Mac (Screen Sharing login) or a VNC-password server, a small
warning appears after they press Connect: it names the machine and address, says what would be
sent and that nothing has been sent yet, and offers "Don't connect" (focused) or "Connect anyway",
with a tick box to stop asking for that machine. Declining leaves them in the login dialog with
"Not connected: your password wasn't sent." Encrypted logins, verified servers and password-less
logins look exactly as today. Reconnect in an open tab never asks again for the same login.

## Interface specification

### Where it lives and the flow

A new modal `<dialog id="unverified">` in `index.html`, directly after `#trust` (line ~442). It is
a sibling of `#trust`, not a variant: `#trust` shows fingerprints and must not change (SEC-01), and
this question has no fingerprint to check. It opens on top of whatever started the connection, so
the person keeps their place:

1. **From the login dialog** (normal case). Connect → button reads "Connecting…" (disabled) →
   Rust stops with `UNVERIFIED_LOGIN` → `#unverified` opens over `#login` (both modal; the login
   dialog stays open underneath with its values intact).
   - "Connect anyway" → warning closes, login stays "Connecting…", then succeeds (login closes, tab
     opens, as today) or fails with the usual error in `#login-error`.
   - "Don't connect", Escape, or the platform's back/cancel gesture → warning closes, login shows
     "Not connected: your password wasn't sent.", Connect is enabled again, focus goes to the
     password field (UX-2). Nothing is saved: no password save/forget, no prefs write.
2. **From overlay Reconnect** in a session tab. Same login kind as the tab approved: no dialog
   (FR-9). A different login kind: `#unverified` opens over the session overlay ("Reconnecting…"
   with spinner behind). Decline → overlay shows "Couldn't reconnect" with "Not connected: your
   password wasn't sent." and its existing Back / Reconnect buttons.
3. **Machine settings → Forget server identity**: the confirmation text changes (Wording); the
   warning comes back next time.

Why here: the login kind is only known after the server answers, so the question can't live in the
login form itself; a separate step right after Connect, before anything secret leaves, is where the
decision actually is (same place as `#trust`).

### Components

Markup (reuses existing classes; ids for `askUnverified`):

```html
<!-- A login that gives no way to check the server (Mac Screen Sharing, VNC password) -->
<dialog id="unverified" aria-labelledby="unverified-title" aria-describedby="unverified-msg">
  <div class="dlg-head">
    <div class="dlg-icon">
      <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 3 2 20h20z" /><path d="M12 10v4M12 17v.01" /></svg>
    </div>
    <div>
      <h3 id="unverified-title">Glance can't confirm this server's identity</h3>
      <div id="unverified-sub" class="muted mono"></div>
    </div>
  </div>
  <p id="unverified-msg" class="trust-msg"></p>
  <p class="hint" id="unverified-hint"></p>
  <label class="check" id="unverified-remember-row">
    <input id="unverified-remember" type="checkbox" />
    <span>Don't warn me again for this machine</span>
  </label>
  <div class="dlg-actions">
    <button type="button" class="btn primary" id="unverified-cancel">Don't connect</button>
    <button type="button" class="btn" id="unverified-ok">Connect anyway</button>
  </div>
</dialog>
```

- Icon: inline SVG warning triangle (stroke, inherits `currentColor`, same 22 px as other dialog
  icons; the global `svg` stroke rules apply). `aria-hidden` because the title carries the meaning.
- Buttons: the **safe choice is the primary button and has focus**; "Connect anyway" is a plain
  `.btn`, never `.primary` or `.danger` (red would over-alarm on every first Mac connection; primary
  would nudge towards the risky choice). Order follows `.dlg-actions` (cancel first, then proceed),
  as in `#trust`.
- Checkbox: `.check` label wrapping the input, so the whole text is the tap target. Unticked every
  time the dialog opens. Its value becomes `remember` in the approval only on "Connect anyway".
- `askUnverified(t, u): Promise<{ go: boolean; remember: boolean }>` mirrors `askTrust`: same
  listener add/remove pattern, `cancel` event `preventDefault()` then decline, `showModal()`, then
  focus `#unverified-cancel`.

Styles (append to `src/style.css` next to the `#trust` block; **tokens only**):

```css
/* ───────── Unverified login (Mac Screen Sharing, VNC password) ───────── */
dialog#unverified { width: 480px; }
#unverified .dlg-icon { background: var(--warn-tint); color: var(--warn); }
#unverified .hint { margin: 0 0 14px; }
#unverified .check { min-height: 32px; color: var(--body); }
.mobile #unverified .check { min-height: 44px; }
#unverified .dlg-actions { flex-wrap: wrap; }
```

New tokens (UX-1), in both theme blocks of `:root`:

| Token | Dark (`:root`) | Light (`[data-theme="light"]`) | Use |
|---|---|---|---|
| `--warn` | `#f2b33d` | `#b45309` | caution icon and, later, warning text |
| `--warn-tint` | `rgba(242, 179, 61, 0.14)` | `rgba(180, 83, 9, 0.12)` | caution icon tile |

Carry-over to WI-002 (Genome palette): the dialog references only `--panel`, `--text`, `--body`,
`--muted`, `--border-strong`, `--accent` (focus), `--warn`, `--warn-tint` and the `.btn` /
`.btn.primary` primitives. Genome has no status colours, so WI-002 keeps `--warn`/`--warn-tint` as
Glance-specific (re-checking contrast on its `--card`), and its monochrome primary makes
"Don't connect" black/near-white automatically. No change to this dialog's markup is needed then.
`--warn` must stay distinct from `--err` and from Genome's orange-red `--signal` (`--accent`): if
WI-002 finds them too close, shift `--warn` towards yellow rather than reuse either.

### States

| State | What shows |
|---|---|
| Not needed: encrypted login, pinned server, "None" login, or acknowledged endpoint+kind | Nothing new; flow exactly as today (FR-8, FR-5). |
| Waiting for the server (before the question) | Login: "Connecting…" disabled, as today. No new spinner. |
| Question, Mac Screen Sharing login (`ard`) | Title, address, ARD message, hint, unticked box, buttons; "Don't connect" focused. |
| Question, VNC password (`vnc`) | Same, with the VNC message. |
| Machine has no name (label equals the host) | "This machine" phrasing (see Wording); address still in the subtitle. |
| Long name or address | Title and message wrap; subtitle is `.mono` and may break anywhere (add `word-break: break-all` to `#unverified-sub` if the implementer sees overflow at 375 px). |
| Connect anyway, box unticked | Dialog closes; login "Connecting…" continues; success or the normal error. Next new connection asks again. |
| Connect anyway, box ticked | Same; later connections to this address and login kind don't ask, across restarts. If the acknowledgement can't be saved, no message (the only effect is being asked again after quitting; logged to stderr). |
| Connect anyway, then wrong password | Normal "Login failed…" error in `#login-error`; the approval was one-shot, so pressing Connect again asks again unless the box was ticked. |
| Declined (button, Escape, back gesture) | Login error "Not connected: your password wasn't sent."; focus on password field; nothing saved. |
| Server changed its login kind 3 times | Login error "Not connected: this server keeps changing how it logs in." |
| Server switches from ARD to VNC on the retry | Dialog opens again with the VNC message (not a stale ARD one). |
| Reconnect, same kind as approved | No dialog; overlay "Reconnecting…" then session. |
| Reconnect, different kind | Dialog over the overlay; decline gives overlay "Couldn't reconnect" + decline text. |
| Offline / unreachable | Never reaches the question; existing connect errors unchanged. |
| A server reason containing the marker text | Shown as plain text inside the normal error, never as this dialog (NFR-1). |
| Disabled | No disabled state inside the dialog; both buttons always active. |

### Wording

Sentence case; "server identity" and "confirm" match `#trust` and "Forget server identity";
"machine" is the computer, "server" is what answers at the address.

- **Title (both kinds):** Glance can't confirm this server's identity
- **Subtitle:** `host` when the port is 5900, else `host:port` (same rule as `trust-sub`).
- **Message, `ard`:** `{label} uses the Mac Screen Sharing login, so Glance can't check that the
  server answering is really {label}. If you connect, your macOS username and password go to
  whichever server answers. Nothing has been sent yet.`
- **Message, `vnc`:** `{label} uses a VNC password login, so Glance can't check that the server
  answering is really {label}. If you connect, whichever server answers gets enough to work out
  your VNC password. Nothing has been sent yet.`
- **When `label` equals the host** (no friendly name): start with "This machine uses …" and end the
  first sentence "… that the server answering is the machine you mean."
- **Hint (both):** Usually fine on your own network or a Tailscale address. Be careful on public
  Wi-Fi or with addresses on the internet.
- **Checkbox:** Don't warn me again for this machine
- **Buttons:** Don't connect · Connect anyway
- **After declining (login error or overlay message):** Not connected: your password wasn't sent.
- **Loop limit:** Not connected: this server keeps changing how it logs in.
- **Forget server identity, success (replaces `main.ts:1479`):** Forgotten. Next time you connect,
  Glance will ask you to confirm this server's identity, or warn you if it can't.

## Usability and accessibility check

| Check | Result |
|---|---|
| Status never colour alone | Triangle shape and the title words carry the warning; colour is extra. |
| Security-sensitive choice confirmed, safe option focused | "Don't connect" is primary and focused; Enter or Escape both decline; no global off switch (A5). |
| Errors prevented before reported | The question comes before any secret leaves; the decline message says plainly nothing was sent. |
| Contrast, Dark | `--warn` icon on `--panel` 9.5:1, on its tint 7.2:1 (non-text needs 3:1). Message `--text`, hint `--muted` 5.8:1. |
| Contrast, Light | `--warn` icon on white 5.0:1, on its tint 4.3:1. Hint `--muted` 5.7:1. |
| Primary button text | Existing issue, not new: white on the Dark gradient's top stop `#6d8bff` is 3.1:1 (bottom stop passes). Fixed by WI-002's monochrome primary; recorded as later (UX-06). |
| Visible focus | No `:focus-visible` rule exists today; UX-3 adds one for this dialog (and `#trust`). |
| Keyboard | Opens with focus on "Don't connect"; Tab → "Connect anyway" → (wraps) checkbox; Space toggles the box; Escape declines and does not also close the login dialog underneath (only the top modal gets `cancel`). Focus is trapped by `showModal()`. |
| Labels tied to controls | Checkbox inside its `<label>`; dialog has `aria-labelledby` / `aria-describedby`, so screen readers read title and message on open. |
| Messages announced | Decline and other login errors are not announced today (`#login-error` has no live region); UX-2. |
| Targets ≥ 24 × 24 px | Buttons 36 px tall; checkbox row 32 px (44 px on `.mobile`) with the whole label tappable. |
| Touch (Android, iOS) | Opening the dialog moves focus off the password field, so the soft keyboard closes and the buttons aren't hidden. Android back / iOS cancel, if delivered as the dialog's `cancel`, means "Don't connect", never "Connect anyway". |
| 375 px | Dialog is `calc(100vw - 24px)` = 351 px (existing rule), 303 px content: the two buttons (about 130 + 140 px + 10 gap) fit on one row; with larger system text they wrap (`flex-wrap`) rather than overflow. Height about 340 px; the UA dialog max-height scrolls in landscape. |
| Reduced motion | Uses the existing 0.16 s `pop`; no new motion. A global reduced-motion rule is recorded as later (UX-06). |
| Remote-session shortcuts | Only opens while no session is live (before start, or during Reconnect); takes no keys from a remote machine. |
| Themes | Tokens only; System/Light/Dark follow `html[data-theme]`. |
| Habituation | Box unticked by default (A1); wording kept to three short sentences so Mac users actually read it the once or twice they see it. |

## Changes required

UX-1 Add `--warn` and `--warn-tint` to both theme blocks in `src/style.css` (values above) and use
them for `#unverified .dlg-icon`. No fixed colour in the new rules (the existing `.dlg-icon`
`rgba(109,139,255,.14)` stays for now and goes with WI-002).

UX-2 Make failures in the login dialog heard and keep focus: `role="alert"` on `#login-error`
(`index.html`), and in the login submit `catch` focus `#login-pass` after `showLoginError` (the
Connect button is disabled when the warning closes, so focus would otherwise fall to the page). Same
for declining `#trust`.

UX-3 Visible keyboard focus in the two security dialogs:
`:is(#unverified, #trust) :focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }`
(WI-002 moves this to every control with Genome's `--signal`, which is what `--accent` becomes).

## Improvements proposed

| Id | Improvement | Now or later | Why |
|---|---|---|---|
| UX-2 | Login errors announced; focus back to the password field | Now | The decline message is the only feedback for keyboard and screen-reader users. |
| UX-3 | Focus ring in `#unverified` and `#trust` | Now | Default focus on the safe button must be visible. |
| UX-06 | App-wide accessibility basics: `:focus-visible` on all controls, `prefers-reduced-motion` for dialog/overlay/spinner animations, live region for toasts, Dark primary-button text contrast | Later (backlog UX-06, fold into WI-002) | Beyond this screen; WI-002 touches every primitive anyway. |

## Verification

Mode: verify (not the implementer). Real UI from the uncommitted working tree in Vite (port 1431)
with the browser preview, `__TAURI_INTERNALS__` mocked (invented peers on 100.64.x addresses, a
queue of `connect` results). The page was reloaded after the working tree was restored from a
temporary stash, so everything below was seen on the current code. Read `05-implementation.md` and
the diff of `index.html`, `src/main.ts`, `src/style.css`.

| Spec item | Seen |
|---|---|
| ARD question from login (Tailscale, `can_remember: true`) | Opens over `#login` (still open, "Connecting…" disabled). Title, subtitle `100.64.10.11` (port 5900 hidden), ARD message with the name, hint, box shown unticked; focus on "Don't connect". Words match the Wording section exactly. |
| VNC question, no friendly name, port 5901, `can_remember: false` | "This machine uses a VNC password login … is the machine you mean …"; subtitle `host:5901`; box hidden (`display: none`), per the owner's Tailscale-only decision. |
| Connect anyway, box ticked (keyboard: Space, Tab, Enter) | Second `connect` carries `{login: "ard", remember: true}`; login closes, session tab opens. |
| Connect anyway, box unticked / not offered | `remember: false`. |
| Decline: button and Escape | Login stays open with values; "Not connected: your password wasn't sent." in `#login-error` (`role="alert"`); focus on the password field; Connect re-enabled; no `save_password`, `forget_password` or prefs call. Escape closed only the warning. |
| Connect anyway, then wrong password | Normal "Login failed…" error; pressing Connect again asks again. |
| Server switches ARD → VNC on retry | Second question shows the VNC message (not a stale ARD one). |
| Loop limit (ARD, VNC, ARD) | "Not connected: this server keeps changing how it logs in." |
| Marker inside other text / malformed marker | Shown as plain error text; no dialog. |
| Reconnect, same login | No dialog; `{login: "ard", remember: false}` sent silently. |
| Reconnect, different login | Dialog over the "Reconnecting…" overlay with the VNC message; Escape gives "Couldn't reconnect" + "Not connected: your password wasn't sent." with Back / Reconnect. |
| Forget server identity | "Forgotten. Next time you connect, Glance will ask you to confirm this server's identity, or warn you if it can't." |
| UX-1 tokens | Dark: icon `#f2b33d` on its tint; Light: `#b45309` on `rgba(180,83,9,.12)`. No fixed colours in the new rules. |
| UX-2 | `role="alert"` present; focus returns to `#login-pass` after decline. |
| UX-3 | Keyboard focus shows a 2 px `--accent` outline on both buttons and the checkbox (`:focus-visible`). |
| Keyboard | Tab cycles "Don't connect" → "Connect anyway" → checkbox, trapped in the dialog; Space toggles; Enter activates; Escape declines. |
| Dark and Light | Both read cleanly; "Connect anyway" stays a plain `.btn`, "Don't connect" the primary. Evidence: two screenshots (ARD, Tailscale, box shown; VNC, unnamed, port 5901, box hidden, focus ring), kept out of the repository because the blurred page behind the dialog came from a preview browser with personal saved machines. |
| 375 px | Dialog 349 px inside, no horizontal overflow; both buttons on one row (35 px tall); checkbox row 31 px with the whole label tappable. |
| Console | No errors from this feature. Errors seen came from the test setup only (the unmocked first page load, a relay-settings command mocked as `null`, Vite's HMR socket). |

Not checked: the `.mobile` class (44 px checkbox row, soft keyboard, Android back) because the
preview has no phone platform; a real Mac or VNC server.

Verification gate: PASS
