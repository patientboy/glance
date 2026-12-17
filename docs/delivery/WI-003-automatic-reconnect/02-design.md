# WI-003 Design: Automatic reconnect

Gate: READY
Architecture change: YES (the `connect` error becomes a typed object and `CLOSED` carries a kind
byte; Rust keeps a per-tab record and a per-endpoint send count so it can enforce Q1, stop and cap
automatic tries, and cancel a try in flight; automatic tries ask the Tailscale CLI whether it
carries the socket. No new command, capability, plugin or stored data. ADR-003.)

Revision 2 (after the security review FAIL and the UX review). See "Changes after review".

## Summary of the design

**The schedule lives in the page; the rules and the backstops live in Rust.** `src/main.ts` runs one
state machine per tab (waiting, trying, offline, stopped, gave up, check, failed), because the tabs,
overlay, Stop / Reconnect now, Escape, `online`/`offline` and mobile `visibilitychange` live there.
Each automatic try is `connect` with `automatic: true`. Rust decides everything that matters:

1. **Kind.** Every failure has a `FailKind` set where it happens, never from text; Rust computes
   `retryable` (FR-2). Once anything derived from the password has been written, no failure of
   that try is retryable until the server accepts the login (F-2).
2. **Q1, on every automatic try.** Rust ignores `trust` / `unverified` from the page, requires a
   live record for the same endpoint, and lets a "Connect anyway" from that tab, or a remembered
   "don't warn again", count only if **Tailscale is confirmed to carry this socket** (F-1, below).
   Otherwise it stops with `unverified` (not retryable) before the login is named.
3. **Backstops.** Rust clears the record on any non-retryable result (for every tab on that
   endpoint after `loginFailed`, `untrusted`, `downgrade`, `tampered`), refuses automatic tries
   once 8 of them have sent the password since the last working session to that endpoint, and
   refuses an automatic try while the tab's session is still live (F-3).
4. **Cancellation.** A generation per tab; `disconnect`, tab close, tray and window close cancel a
   try in flight, and a session finishing afterwards is dropped, never installed. This also fixes
   W-04 for ordinary connects (F-4).
5. **Liveness.** A reader-side watchdog notices a silent socket within 27 s (FR-9).

**Tailscale carries the socket (F-1).** Checked right after the TCP connect of an automatic try
whose peer address is in 100.64.0.0/10 or fd7a:115c:a1e0::/48, before Glance reads or writes a byte:

| Platform | Confirmed | Not carried → retryable `unreachable`, socket dropped | Unknown |
|---|---|---|---|
| Desktop | `tailscale status --json` reports `BackendState` `Running` and the socket's `local_addr()` is one of `Self.TailscaleIPs` | `BackendState` not `Running`, or `local_addr()` not in `Self.TailscaleIPs` | CLI missing, fails, times out (3 s), or output unparsable |
| Android, iOS | never (no CLI) | `local_addr()` not in the Tailscale ranges | `local_addr()` in range |

Only **Confirmed** lets the `resumed` and `acked` arms say Go on an automatic try. **Unknown**
continues the handshake: encrypted logins are still protected by their pins; ARD / VNC-password
stops with `unverified` ("Check before reconnecting"). Not carried means "Tailscale is down here":
nothing is sent and the loop keeps waiting for it, with the reason "This connection isn't going
through Tailscale right now." Cost: one `tailscale status --json --peers=false` (plain `--json` on
a CLI without that flag) per automatic try with an in-range peer, desktop only: at most 8 per drop
plus Reconnect now presses, about 50-150 ms each, inside the existing 10 s connect timeout. Manual
connects are unchanged (range only, E-2); applying the same check there is a follow-up.

**Phones: no automatic reuse (owner to confirm).** On Android and iOS nothing can confirm that
Tailscale carries the socket: both ends in range is also what a carrier's CGNAT looks like, and
phones on cellular often get 100.64/10 addresses. So an ARD / VNC-password session on a phone
stops at "Check before reconnecting" after each drop, even with "don't warn again". This is how
"Tailscale only" reads when Rust can't confirm it; it does not change the owner's decision, but it
does mean phones get less than desktops. The relaxation (both ends in range, residual recorded) is
the owner's call; recommended: keep it strict.

**Budget (Q4; replaces the "about five minutes" line):** 8 tries; the wait before try k is 1, 2, 4,
8, 15, 30, 30, 30 s, ±20 % jitter: 120 s nominal, 96-144 s. Each try is bounded by 10 s (TCP connect
plus the Tailscale check) and 45 s (handshake through ServerInit, F-5): 55 s. Worst case: 144 + 8 × 55
= 584 s, about 9¾ min (FR-3: under 10). Typical: an unreachable tailnet machine gives up after about
3½ min, a refused port after about 2. Owner wording: "usually gives up after 2 to 4 minutes, never
more than 10".

## Alternatives considered

- **Whole loop in Rust.** Makes "the page can't bypass Q1" literal, but Rust would keep the password
  between tries (a second copy beside SEC-04's) and need new commands for Stop, Reconnect now,
  offline and background. The page could still sidestep through manual Reconnect, which it may.
  The F-3 backstops give Rust the limits without owning the clock.
- **F-1 by peer range only, or both ends in range everywhere.** Rejected: a hostile network answers
  exactly while Tailscale is down, and carrier CGNAT uses the same range.
- **F-1 by listing local interfaces (no CLI).** Shows a 100.x address exists, not that Tailscale
  owns it. The CLI's `Self.TailscaleIPs` with `Running` is Tailscale's own statement.
- **Classify from message text.** Rejected by FR-2.
- **TCP keepalive instead of the probe (FR-9).** Per-OS knobs, a new dependency, untestable with
  fake streams. May be added later as a second layer.

## Components and files

| Component | File (file:line) | Change |
|---|---|---|
| Kinds | `src-tauri/src/rfb/mod.rs` (new, near 33) | `FailKind`, `Failure {kind, message}`, `kind_of(&anyhow::Error)`: `Failure` → its kind; `trust::Untrusted` → `untrusted`; `trust::Unverified` → `unverified`; `io::Error` UnexpectedEof, ConnectionReset, ConnectionAborted, BrokenPipe, TimedOut, NotConnected → `dropped`; else `other`. Checked in that order. |
| Sites | `rfb/mod.rs:100-103` `unreachable`; `:155` `protocol`; `:165` `downgrade`; `:176`, `:211` `refused`; `:209-225`, `:231` `needsLogin` / `protocol`; `:273-279` `loginFailed` | `bail!` → `Err(Failure::new(..))`. Messages unchanged. |
| Login phase (F-2) | `rfb/mod.rs` `start_on` 112, `handshake` arms 2 and 30; `rfb/secure.rs` RSA-AES credential write, VeNCrypt `X509_VNC` / `X509_PLAIN` writes (~385-395) | `Phase { sent: AtomicBool, accepted: AtomicBool }` passed down (via `secure::Expect`). `sent` is set immediately before the first write of password-derived bytes; `accepted` after a zero SecurityResult (or none for type 1). Mapping in `start_on`: `sent && !accepted` → every error and the timeout become `loginFailed` ("Login failed…" as today, or "The machine stopped answering after your password was sent."). |
| ServerInit bound (F-5) | `rfb/mod.rs:113-128` | ClientInit / ServerInit move inside the 45 s timeout; timeout with `accepted` → `loginTimeout`. |
| Tailscale check (F-1) | `rfb/trust.rs` (pure), `src-tauri/src/tailscale.rs`, `rfb/mod.rs` `start` 98-110 | Pure `carriage(peer, local, status: Option<&SelfStatus>, mobile) -> Carriage {Confirmed, NotCarried, Unknown}`. `tailscale::self_status()` runs the CLI with a 3 s timeout (`kill_on_drop`), parses only `BackendState` and `Self.TailscaleIPs`. `rfb::start` takes a `&dyn TailscaleProbe` (lib.rs passes the CLI one; tests a fake). For automatic tries `opts.tailnet = (carriage == Confirmed)`; NotCarried returns `unreachable` before the first read. |
| Login rule | `rfb/trust.rs:280-360` | `decide_login(acked, login, offered, p, resumed)`: `resumed → Go`, never remembers. `check_login(.., resume)` with `resumed = tailnet && resume == Some(login)`; on automatic tries `tailnet` is the confirmed value, so the `acked` arm needs it too. `LoginGrant.once` marks an explicit `Proceed`. |
| Options and secrets (F-7) | `rfb/mod.rs:44-62` | `automatic: bool` (`serde(default)`); `#[serde(skip)] resume: Option<Login>`. Hand-written `Debug` that prints `password: "[hidden]"`. `Failure` messages never built from `opts`. |
| Session end | `rfb/mod.rs:408-424` | Text match removed. `Ok(())` → `closed`; error → `kind_of`; `dropped` reads "The machine closed the connection." (today "The Mac…"). An `on_end(FailKind)` callback from `lib.rs` runs before `CLOSED`. |
| Watchdog (F-6) | `rfb/mod.rs` `reader_task`; `rfb/io.rs` | `io::Activity<R>` stores ms-since-start in an `Arc<AtomicU64>` when a socket read returns bytes (wraps the post-handshake reader; `chain` moves from `secure.rs:56`). Reader-side tick every 2 s: idle ≥ 12 s and no probe outstanding → one `Out::Request{incremental:false, w:1, h:1}`; idle ≥ 25 s → `silent`, the session's tasks are aborted (socket closed), one `CLOSED`. Thresholds in a `Liveness` struct for tests. |
| Integrity | `rfb/secure.rs:110`, `:125-143`, `:252` | Key check → `tampered`; `decrypt_pump` sets `Upgraded.fault` before closing on a bad tag, so the end is `tampered`, not `closed`. |
| Events | `rfb/batch.rs:101` | `closed_event(kind, reason)` → `[5][retryable u8][kind u8][reason]`. |
| Records, cancel, caps | `src-tauri/src/lib.rs:20-45`, `connect` 163-185, `disconnect`, `forget_server_identity` 317, `Destroyed` 372 | See Interfaces. |
| Scheduler | `src/reconnect.ts` (new, no DOM, erasable TS only) | Delays, jitter, 60 s reset, flap guard, pause, limits. |
| Page | `src/main.ts`: `Tab` 483, `startSession` 528, `closeTab` 628, `renderTabs` 668, `CLOSED` 722 and 765, `showOverlay` 1168, `overlay-retry` 1180, `errText` 1201, keydown capture | Tab gains `retry`; `setOverlay(state)` replaces `showOverlay`; `announce()`; Escape and key grace; tab glyphs; background toasts; `errText` reads `{message}`; markers only with the matching `kind`; `gen`/`gone` re-checked after `await invoke("connect")`. |
| Markup, styles | `index.html:530-538`, `src/style.css` | As 04-ux-review UX-1 (ids `overlay-warn`, `overlay-detail`, `overlay-stop`, `overlay-now`; card `min(380px, calc(100vw - 24px))`; 44 px buttons on `.mobile`; `.tab.retrying`, `.tab.ask`). Tokens only. |
| Test runner | `package.json`, `.github/workflows/checks.yml` | `test:reconnect` = `node --experimental-strip-types --test scripts/reconnect.test.mjs` (Node 22); no dependency. |

## Interfaces and data

**`FailKind`** (camelCase, wire byte). Retryable: `unreachable` [1] (TCP error or timeout, a name
that doesn't resolve, Tailscale not carrying the socket), `dropped` [2], `closed` [3] (Q2),
`loginTimeout` [4] (only before `sent` or after `accepted`), `silent` [5]. Not retryable:
`loginFailed` [10] (including anything between `sent` and `accepted`), `untrusted` [11],
`unverified` [12], `downgrade` [13], `refused` [14], `tampered` [15], `needsLogin` [16],
`protocol` [17], `cancelled` [20], `notResumable` [21], `other` [0] (default).

**`connect`** (same name, capability unchanged). `opts.automatic: boolean` (default false). Error:
`{ kind, retryable, message }`; `message` is what the string was, so markers still lead it. The page
accepts a marker only when `kind` is `untrusted` / `unverified` and the text starts with it.

**Rust state** (`AppState`, memory only, never a username or password):

```rust
tabs:  Mutex<HashMap<label, TabState>>      // label = "window:sid"
sends: Mutex<HashMap<endpoint, u8>>         // automatic tries that reached `sent`, per endpoint
struct TabState { gen: u64, cancel: Option<oneshot::Sender<()>>, session: Option<Session>, resume: Option<Resume> }
struct Resume { endpoint: String, once_login: Option<Login> }
```

`connect`, under the lock and never across an await: bump `gen` (creating the record for a new
tab), drop the old `cancel` and session. If `automatic`: refuse with `notResumable` unless `resume`
exists for the same `trust::endpoint(host, port)`, the old session has ended (or there is none),
and `sends[endpoint] < 8`; then `trust = None`, `unverified = None`, `resume = once_login`. Unlock,
run `select!{ rfb::start(..), cancel_rx }`; a fired or dropped sender is `cancelled` (the socket is
dropped). Afterwards, under the lock: if `sent`, `sends[endpoint] += 1` (automatic only). Then
`get_mut(label)` only; a missing record or a newer `gen` → drop the session, `cancelled`. On
success: install, `resume = {endpoint, once_login}` (kept from before for an automatic success),
`sends.remove(endpoint)`. On a non-retryable error: `resume = None`; for `loginFailed`,
`untrusted`, `downgrade`, `tampered` also every record with that endpoint. `on_end` applies the same
clearing when a live session ends non-retryably. `disconnect` and `Destroyed` (`end_window`, by
prefix) remove records. `forget_server_identity` clears `resume` for that endpoint.

**`CLOSED`**: `[5][retryable][kind][reason]`; `onEvent` and `onBackgroundEvent` read from byte 3.

**Page per tab** (`Tab.retry`): `{ phase, tries, dueAt, timer, last: {kind, message}, graceUntil }`
plus `connectedAt`. Phases: `waiting`, `trying`, `offline`, `stopped`, `gaveUp`, `check`, `failed`.
- A retryable drop on a tab that was connected (FR-1): `tries < 8` → `waiting`; else `gaveUp`. A
  non-retryable drop → today's "Disconnected".
- A try's result: success → overlay hides, `connectedAt = now`, `tries` resets after 60 s connected
  (FR-4); retryable → next wait or `gaveUp`; `untrusted` / `unverified` → `check` and no further
  `connect` (F-8); `notResumable` or anything else → `failed`.
- Reconnect now: try at once (counts). Stop / Escape: clear the timer, `++gen`, `disconnect`,
  `stopped`. The scheduler never calls `withTrust` and always sends `automatic: true`,
  `trust: null`, `unverified: null` (F-8). Manual Reconnect (`overlay-retry`) is unchanged and
  resets `tries` on success.
- Offline, or `document.hidden` on mobile: no timer, no try, `tries` kept (`offline` phase; the
  background case is never seen). On `online` / visible: restart (`tries = 0`) and try at once, at
  most once per 5 s per tab. Rust's 8-send cap bounds this whatever the page does.
- `closeTab` (Back, ×, middle-click, `endAll` for the tray) clears the timer before `disconnect`.

No localStorage, app-data or keychain change; the password stays in `lastConnect` (webview memory,
SEC-04) and inside the `connect` future only (NFR-1, F-7).

## Failure, limits and recovery

- **Waits bounded**: per try 10 s + 45 s, the Tailscale check inside the 10 s; the schedule above;
  watchdog 25 s. The offline pause is unbounded on purpose: nothing is sent while paused.
- **Lockout**: after `sent`, nothing is retried until the login is accepted; at most 8 automatic
  sends per endpoint between working sessions, counted by Rust.
- **Tailscale down**: tries end `unreachable` with nothing sent, and the loop waits for it; if it
  stays down the person sees "Couldn't reconnect" with that reason.
- **Try finishing after Stop**: dropped by Rust (record and `gen`) and by the page (`gen`, `gone`).
- **Server garbage**: kinds come from sites; a reason "reset" is still `refused`.
- **Sleep**: tokio and JS clocks skip suspended time; detection after wake takes up to 27 s.
- **False `silent`**: a server ignoring a 1×1 non-incremental request would drop every 25 s.

## Risks and rollback

- Probe false positives (medium): check macOS Screen Sharing, TigerVNC, RealVNC and Glance's host
  in step 1; thresholds are constants; fallback keepalive.
- Tailscale CLI differences (medium): flag support and output across versions and the macOS app
  CLI; anything unexpected is Unknown, which fails closed (ARD/VNC stop at Check).
- Phones get no automatic reuse for ARD / VNC-password (by the F-1 rule; owner may relax).
- Error contract change (medium): `errText` is the single reader; "[object Object]" would show in
  the preview.
- Rollback: revert the pull request (no stored data changes), or `MAX_TRIES = 0` in `reconnect.ts`.

## Platforms

Same Rust and TypeScript everywhere. `tailscale::self_status()` returns Unknown on Android / iOS
(`cfg`), so the check is the range rule in the table. Mobile pause via `visibilitychange` only when
`plat.mobile`. CI runs Rust tests on Windows, macOS, Linux and the Node test; devices aren't needed
for unit tests.

## Test plan

| Test (file :: name) | Proves | Criterion |
|---|---|---|
| `rfb/mod.rs :: retryable_kinds` | the table | FR-1, FR-2 |
| `rfb/mod.rs :: server_words_dont_change_kind` | reasons with "reset", "timed out", "early eof", a marker → `refused` / `loginFailed` | FR-2, SEC-6 |
| `rfb/mod.rs :: nothing_after_credentials_is_retryable` | fake ARD and RSA-AES servers that close after the credentials, or never answer (short limit) → `loginFailed`; `eof_before_hello_is_dropped` stays retryable | SEC-2 |
| `rfb/mod.rs :: stalled_server_init_times_out` | ServerInit inside the limit, `loginTimeout` | SEC-7 |
| `rfb/trust.rs :: carriage_rules` | pure `carriage` over: peer in range / local LAN; both in range, local not in `TailscaleIPs`; `Stopped`; status error; mobile; only Running + local in `TailscaleIPs` is Confirmed | SEC-1 |
| `rfb/mod.rs :: automatic_try_needs_tailscale_to_carry_the_socket` | fake probe: NotCarried → `unreachable`, server got nothing; Unknown with `resume: Some(Ard)` → `unverified`, nothing past the version; acked endpoint likewise | SEC-1, Q1 |
| `rfb/trust.rs :: resume_only_when_confirmed` | `resumed` Go only when confirmed and same login; never remembers | SEC-4 |
| `rfb/mod.rs :: session_end_kinds`, `silent_server_is_noticed`, `answering_server_stays_up` | close kinds, one `CLOSED`, one probe outstanding, tasks aborted | FR-9, F-6 |
| `rfb/secure.rs :: tampered_stream_is_not_retried` | bad tag → `tampered` | FR-2 |
| `rfb/mod.rs :: connect_options_debug_hides_password`, `no_secret_in_errors` | `alice` / `s3cret` in no `Debug`, error or `CLOSED` | SEC-8 |
| `lib.rs :: tab_state_cancel` | finish after remove → dropped, no record; newer `gen` → dropped; dropped sender cancels; `end_window` clears | SEC-5, W-04 |
| `lib.rs :: tab_state_stops_resuming` | after `loginFailed` on A, automatic on A and B (same endpoint) → `notResumable`; 9th sending try → `notResumable`; live session → `notResumable`; automatic clears `trust` / `unverified` | SEC-3, SEC-4 |
| `scripts/reconnect.test.mjs` | delays and jitter (96-144 s), give-up after 8, 60 s reset, flap guard, pause | FR-3, FR-4, FR-10 |

Browser preview (mocked `connect` recording its arguments, mocked `CLOSED`, short clock): every
state in the UX table in light, dark, keyboard and 375 px; Escape and the 1 s key grace; `check`
stops with no dialog and Reconnect then asks; automatic calls carry `automatic: true` and no
approvals (SEC-9); two tabs, background reconnect and toasts (FR-8); close tab, Back and
`hidden-to-tray` mid-wait and mid-try (count `connect`, FR-6); `offline` / `online`.

Real machine (Windows client, required): unplug network; sleep / wake; stop and start the VNC
server; **stop Tailscale during an ARD session with "Connect anyway"**: tries end `unreachable`,
nothing reaches a LAN listener on the same 100.x address, and the session returns when Tailscale
starts; wrong password after a server change (one send, no retry). macOS, Linux, Android, iOS:
untested unless a device is named in 05.

## Implementation plan

1. **Riskiest first: Rust safety core.** `FailKind`, sites, `Phase` (F-2), ServerInit bound, the
   carriage check and `TailscaleProbe` (F-1), with their tests. Try the CLI on Windows and macOS.
2. Watchdog and `tampered`, probe tried against real servers.
3. `lib.rs` records, cancel, caps, typed error (F-3, F-4).
4. `reconnect.ts`, its Node test, the CI step.
5. Page, markup, styles; preview; real-machine checks.

## Traceability

| Requirement | Satisfied by |
|---|---|
| FR-1 | Rust `retryable`; only a tab that was connected; `notResumable` without a record |
| FR-2 | Kinds from sites and io kinds; `Phase` |
| FR-3 | Budget; `reconnect.ts`; Rust 8-send cap; one try per tab |
| FR-4 | 60 s reset |
| FR-5 | Overlay states, Stop, Reconnect now, Escape |
| FR-6 | `closeTab` clears timers; Rust `gen`, cancel, record removal |
| FR-7 | Approvals dropped; carriage check; `check` phase, no dialog |
| FR-8 | Per-tab state; tab glyphs; background toasts |
| FR-9 | Watchdog |
| FR-10 | Pause and restart; Rust cap |
| Q1 | Carriage check (Confirmed only) for `resumed` and `acked` arms |
| NFR-1 | No secrets in records, errors, `Debug`; no storage |
| NFR-2 | No new command or capability |

## For the security review

Look first at `carriage` and where `start` calls it (before any read), then `Phase` in `handshake`
and `secure.rs`, then `lib.rs` `connect` (record lifetime, caps, clearing). Residuals: the page can
still mark a try manual (F-8, B4 as today); a MagicDNS name reassigned inside the tailnet (F-9);
manual connects keep the range rule (E-2) until a follow-up. ADR-003 amends ADR-001's last point.

## For the UX review

The overlay and tab strip follow 04-ux-review exactly (UX-1 to UX-6); this table is the one source.
`{machine}` = `tab.target.label`; `{reason}` = Rust's message; `k` = the try about to run or running;
seconds rounded up with a no-break space, never "in 0 s".

| Phase | Icon | Title | Status line | Detail | Buttons (focus) |
|---|---|---|---|---|---|
| waiting | spinner | Connection to {machine} lost | Reconnecting in 8 s (try 3 of 8) | {reason} | **Stop**, Reconnect now |
| trying | spinner | Connection to {machine} lost | Reconnecting… (try 3 of 8) | {reason} | **Stop**, Reconnect now (disabled) |
| offline | none | Connection to {machine} lost | Waiting for a network connection. | Glance will reconnect when you're back online. | **Stop**, Reconnect now |
| stopped | none | Disconnected | Reconnecting stopped. | {reason} | Back, **Reconnect** |
| gaveUp | none | Couldn't reconnect | Glance tried 8 times. | {reason} | Back, **Reconnect** |
| check (`untrusted`) | warning | Check before reconnecting | {machine} has a new or changed server identity, so Glance stopped reconnecting. Nothing was sent. | Press Reconnect to review it. | Back, **Reconnect** |
| check (`unverified`) | warning | Check before reconnecting | Glance didn't send your password automatically, because {machine} uses a login it can't check. | Press Reconnect to choose whether to send it. | Back, **Reconnect** |
| failed | none | Couldn't reconnect | {reason} | hidden | Back, **Reconnect** |
| non-retryable drop | none | Disconnected | {reason} | hidden | Back, **Reconnect** (today) |
| manual Reconnect | spinner | Reconnecting… | {machine} | hidden | none (today) |

Stop and Reconnect now are plain `.btn`, Stop first; `.primary` only on the end-state Reconnect,
which takes focus. Escape = Stop only in waiting / trying / offline in the shown tab with no dialog
or menu open, never Back; for 1 s after the card appears, keyboard activation, Escape and repeats
are ignored (pointer isn't). `soft.hide()` when the card appears. One `announce()` on `#toast-live`,
shown tab only: "Connection to {machine} lost. Reconnecting.", "Waiting for a network connection.",
"Reconnected to {machine}.", "Couldn't reconnect to {machine}. {reason}", "Check before
reconnecting. {status line}"; never per try or second; the card has no `aria-live`. Tab strip:
`.retrying` with static `SYNC_ICON` ("{machine}: reconnecting (try 3 of 8)" / "…: waiting for a
network connection"), `.ask` with `WARN_ICON` in `--warn` ("{machine}: check before reconnecting"),
`.off` as today. Background-tab toasts only for gave up / failed ("Couldn't reconnect to
{machine}.", err, 7 s) and check ("{machine} needs you to check something before it can
reconnect.", 7 s). The Tailscale-down reason shows as detail: "This connection isn't going
through Tailscale right now."

## Changes after review

| Finding | Change |
|---|---|
| F-1 (High) / SEC-1 | Reviewer's proposal adopted: Confirmed only when `Running` and `local_addr` ∈ `Self.TailscaleIPs`; NotCarried → retryable `unreachable` before any byte; Unknown fails closed for ARD / VNC. Both `resumed` and `acked` arms. Phones: never Confirmed (stricter than the reviewer's "both ends in range", because of carrier CGNAT; owner may relax). Cost and CLI-missing behaviour stated. |
| F-2 / SEC-2 | `Phase.sent` / `accepted`; nothing between them retryable. |
| F-3 / SEC-3 | Rust clears records (endpoint-wide for four kinds), caps 8 sends per endpoint, refuses while live. |
| F-4 / SEC-5, W-04 | Record created at start, `get_mut` only at finish, dropped sender = cancel, no lock across await, `end_window` clears. Applies to manual connects too. |
| F-5 / SEC-7 | ServerInit inside the 45 s limit. |
| F-6 | One probe outstanding, reader-side timer, tasks aborted on `silent`. |
| F-7 / SEC-8 | Redacting `Debug`; no secrets in records or messages. |
| F-8 / SEC-9, F-9 | Scheduler never uses `withTrust`; residuals recorded. |
| SEC-4, SEC-6 | Unchanged in substance; tests named. |
| UX-1 to UX-6 | States table, buttons, Escape and key grace, `announce`, tab glyphs and toasts above. |

Gate: READY
