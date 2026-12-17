# WI-003 Requirements: Automatic reconnect

Gate: READY (the owner answered Q1-Q4 on 2026-12-16; see Owner decisions)
Track: standard (reuses credentials without a click; touches server identity and the unverified-login warning)
Risk flags: credentials | server identity

## For the owner (five lines)

1. When a working session drops (network blip, sleep, server restart), Glance tries again by itself, waiting longer between tries, and gives up after 8 tries: usually within 2 to 4 minutes, never more than 10 (budget in 02-design.md).
2. You see what it is doing ("Reconnecting in 8 s, try 3 of 8") and can stop it or try now; closing the tab stops it.
3. It never retries after a wrong password, a refused or changed server identity, or a login warning nobody answered; those wait for you.
4. Every try goes through the same identity checks and warnings as a first connection; nothing is sent earlier.
5. One question needs you (Q1): may an automatic try reuse a Mac/VNC-password "Connect anyway" you gave earlier in that tab?

## What is being asked, and why

Today a dropped session shows "Disconnected" with a Reconnect button (`overlay-retry`). People on
laptops and phones lose sessions to sleep, Wi-Fi changes and remote reboots, and must notice and
press it each time. The owner wants Glance to recover on its own (CORE-05), without ever turning a
reconnect into a way to send a password somewhere the person hasn't approved, and without hammering
a server or locking an account.

## Impact

### App behaviour
- Session end (`CLOSED` event) gains a retry loop per tab; manual Reconnect stays.
- Errors are strings today (`format!("{e:#}")`, lib.rs:182; `closed_event(&reason)`, rfb/mod.rs:423). Deciding "retryable" needs a kind decided in Rust, not text matching: server text reaches errors ("Server refused the connection: {reason}", "Login failed: {reason}").
- No liveness check: `read_loop` (rfb/mod.rs:430) waits forever on a socket that went silent after sleep or a network change, so `CLOSED` may never come.
- Stored data: none (no new localStorage keys, app-data files or credential entries).

### User experience
- Session overlay: countdown, attempt count, "Stop" and "Reconnect now"; final state as today.
- Tab strip: a reconnecting tab says so (word or icon, not colour alone).
- No security dialog appears unprompted from an automatic try.

### Platforms
Same Rust and TypeScript everywhere. Differences: desktop sleep/wake; Android/iOS suspend a
backgrounded app and kill its sockets; Wi-Fi to cellular changes. Testable here: Windows client
(sleep, unplug network, stop the VNC server, stop Tailscale). macOS, Linux, Android, iOS: untested
unless a real device is named.

### Trust
Each automatic try sends the in-memory password again without a click (SEC-04: passwords stay in
webview memory for reconnect). Safe only if every try runs the full Rust checks (SEC-01 identity,
WI-001 warning) and stops on any question. Q1 decides whether a one-time "Connect anyway" carries over.

## Requirements

FR-1 Retry only a session that was connected and then dropped for a retryable reason.
  - Acceptance: Given a connected tab, when the connection ends with a retryable kind (table below), then Glance starts reconnecting. A failed first connect (login dialog) is not retried.
  - Proven with: browser preview with mocked `connect` and a mocked `CLOSED` event.

Retryable (from the code):

| Kind | Where |
|---|---|
| Couldn't reach / timed out reaching (10 s) | rfb/mod.rs:100-103 |
| Server closed or reset the session, I/O error mid-session | rfb/mod.rs:408-424, 439 |
| Timed out while logging in (45 s) | rfb/mod.rs:113-115 |
| Connection went silent (FR-9) | new |

Never retried (stop, show the reason, keep manual Reconnect):

| Kind | Where |
|---|---|
| Wrong username or password ("Login failed…") | rfb/mod.rs:273-279 |
| New or changed server identity (`UNTRUSTED_SERVER`) | trust.rs:53, secure.rs |
| Unverified-login warning not already answered (`UNVERIFIED_LOGIN`), or declined | trust.rs:269, mod.rs:244-254 |
| Downgrade from a pinned server | rfb/mod.rs:165 |
| Server refused the connection (any reason) | rfb/mod.rs:176, 222 |
| Key check failed / encrypted stream tampered | secure.rs:252, 110 |
| Needs a password, no supported login, protocol or decoder error | rfb/mod.rs:209-225, 487, 561+ |
| Anything not classified | default |

FR-2 Rust decides the kind; server text can't change it.
  - Acceptance: Given a server whose refusal reason or close text contains "reset", "timed out" or a marker, then the kind is not retryable.
  - Proven with: Rust tests with fake servers.

FR-3 Bounded, growing waits.
  - Acceptance: Waits of about 1, 2, 4, 8, 15, 30, 30, 30 s (±20% jitter): 8 tries, about 2 min of waiting, under 10 min including timeouts; then "Couldn't reconnect" with the last reason and the Reconnect button. One try in flight per tab.
  - Proven with: browser preview with mocked failures and a shortened clock.

FR-4 No storm from flapping.
  - Acceptance: Given a session that reconnects and drops again within 60 s, then the count continues (not reset); it resets only after 60 s connected.
  - Proven with: browser preview.

FR-5 The person can stop or hurry it.
  - Acceptance: While reconnecting, the overlay shows the machine, "Reconnecting in N s" and "try k of 8", with "Stop" (focused; Escape) and "Reconnect now". Stop leaves "Disconnected" with Reconnect. Reconnect now tries at once. Keyboard and touch.
  - Proven with: browser preview (light, dark, keyboard, mobile size).

FR-6 Deliberate ends never reconnect.
  - Acceptance: When the person closes the tab, presses Back/Disconnect, closes the window, or the window hides to the tray (`endAll`), then no further try starts and a try in flight is discarded and disconnected.
  - Proven with: browser preview with mocked commands (count `connect` calls).

FR-7 Every try runs the full checks; questions stop the loop.
  - Acceptance: Given a try that meets a new/changed identity or an unanswered warning, then nothing derived from the password is sent, no dialog opens by itself, retrying stops, and the overlay says why; pressing Reconnect asks the question as today.
  - Proven with: existing Rust tests (nothing sent before trust) plus a preview showing the stop.

FR-8 Background tabs reconnect too.
  - Acceptance: Given several tabs, when one drops, then only it reconnects; its tab shows "Reconnecting" and, on success, connected; the shown tab is not disturbed.
  - Proven with: browser preview with two tabs.

FR-9 A silent connection is noticed.
  - Acceptance: Given a session whose network vanished without a close (sleep, cable out, Wi-Fi change), then within 30 s it counts as dropped and FR-1 applies.
  - Proven with: real machine (Windows: unplug network, sleep/wake).

FR-10 Sleep, offline and mobile background.
  - Acceptance: No tries while the app is backgrounded on Android/iOS or while the device reports no network; on return to the foreground or network, a dropped tab tries at once and the schedule restarts. A session still alive after returning is left alone.
  - Proven with: real devices (name which in 05); preview for the offline case.

NFR-1 Passwords are never written by the retry path: no logs, errors, localStorage, files; no keychain write, no change to saved machines (`glance.hosts`).
NFR-2 No new Tauri command or capability unless the design shows why; any new one validates input in Rust.

## Must not change

Manual Reconnect, including WI-001's reuse of that tab's "Connect anyway". Trust prompts and their
wording. The login dialog flow. Saved-machine, trust-file and credential formats.

## Out of scope

- Diagnosing why (Tailscale off, peer offline, relay) and next steps: CORE-04. Here the overlay shows the last reason only.
- Retrying a first connection that never succeeded.
- A setting to turn automatic reconnect off (see Q3).
- Keeping a session alive while a mobile app is backgrounded.

## Assumptions

- A1 Waits and limits as in FR-3; 30 s for FR-9.
- A2 A clean server close is retried (server reboots often look like that).
- A3 Tailscale down shows as "couldn't reach" and is retried within the budget.
- A4 Reconnect uses the in-memory credentials that last worked, not a fresh keychain read.

## Owner decisions (2026-12-16)

- Q1: **Tailscale only.** An automatic try may reuse a one-time "Connect anyway" only when Rust
  confirms on that try that the address is a Tailscale machine; elsewhere the loop stops and the
  person presses Reconnect.
- Q2: **Yes**, retry after a clean server close, within the same limits.
- Q3: **No setting.** Stop / Escape is the way out.
- Q4: **8 tries, about 2 minutes** of waits (FR-3).

## Questions for the owner (answered above)

### Blocking
- Q1 After a dropped Mac (ARD) or VNC-password session where you chose "Connect anyway" without
  "don't warn again", may an automatic try send the password again without asking?
  - **Recommended: only when the address is a Tailscale one** (Rust checks this on every try, as it
    does for "don't warn again"); elsewhere the loop stops and you press Reconnect.
  - Never: every such session stops and waits for you.
  - Always, as manual Reconnect does today.

### Not blocking (assumed as stated above)
- Q2 Retry after the server closes the session cleanly? Recommended: yes (A2). Alternative: only after resets and timeouts.
- Q3 Setting to turn it off? Recommended: no, Stop is enough for now. Alternative: setting, on by default.
- Q4 Budget? Recommended: 8 tries over about 2 minutes of waits (FR-3). Alternative: keep trying every 30 s for 10 min.

## For the architect

- `src/main.ts`: `startSession` 524-556 (`gen` drops stale events), `Tab.lastConnect` 494, `closeTab` 628, `endAll` 657 and `hidden-to-tray` 1674, `CLOSED` in `onEvent` 721-731 and `onBackgroundEvent` 765-769, `showOverlay` 1168, `overlay-retry` 1180-1190, `withTrust` 1224 (its `answered` parameter is how a tab's "Connect anyway" is reused).
- `src-tauri/src/lib.rs`: `connect` 163-185 replaces any session for the tab (`state.end`), errors flattened to strings at 182.
- `src-tauri/src/rfb/mod.rs`: `start` 98 (10 s connect timeout; `tailnet` from the socket), `start_on` 112 (45 s handshake), `reader_task` 408-424 classifies by matching text; `read_loop` has no idle timeout; no TCP keepalive anywhere.
- Kinds must be typed in Rust and carried in `CLOSED` and in `connect` errors without breaking the marker parsing (`untrustedFrom`, `unverifiedFrom`).
- Binding: SEC-01 and WI-001 decisions; THREAT-MODEL B1, B5, W-03; ux-guide principles (status not colour alone, safe option focused).
