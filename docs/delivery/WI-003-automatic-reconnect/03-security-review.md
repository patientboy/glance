# WI-003 Security review: Automatic reconnect

Gate: PASS WITH CONDITIONS

Mode: design, 2026-12-16. Read `01-requirements.md`, `02-design.md`, ADR-003, ADR-001,
THREAT-MODEL, WI-001's review, and the code the design names: `lib.rs` `AppState`/`connect`/
`disconnect`/`Destroyed` (20-45, 163-190, 372), `rfb/mod.rs` `ConnectOptions`, `start`,
`start_on`, `handshake`, `weak_login_grant`, `read_reason`, `reader_task`/`read_loop` (44-470),
`rfb/trust.rs` `decide_login`/`check_login_in`/`is_tailnet` (280-370), `rfb/secure.rs`
`decrypt_pump`, `rsa_aes`, `vencrypt` (125-400), `rfb/batch.rs` `closed_event`, `tailscale.rs`
(command list), `src/main.ts` `startSession`, `closeTab`, `endAll`, overlay Reconnect, `withTrust`.

## What the design leans on, checked

- **The page can't claim tailnet or resume.** `tailnet` is `#[serde(skip)]` and set only in
  `start` from `peer_addr()` (mod.rs:61, 106); the design makes `resume` the same. Holds.
- **Identity checks can't be skipped on an automatic try.** Pins are read in `handshake` from the
  endpoint (mod.rs `trust::pinned`), `trust::check` runs inside `rsa_aes`/`vencrypt` before any
  credential, and the only page input that relaxes them is `opts.trust`, which Rust drops when
  `automatic`. A changed key on an automatic try returns `Untrusted` (not retryable). Holds.
- **`Untrusted` / `Unverified` reach `kind_of` unwrapped**: `trust::check` and `check_login` return
  them straight into anyhow (no `io::Error` wrapper, whose `source()` would hide them). Holds.
- **"Each try is bounded by 10 s + 45 s"**: not quite. ServerInit (mod.rs `start_on`, the reads
  after the 45 s `timeout`) has no limit (F-5).
- **"An error after credentials is `loginFailed`"**: only the `SecurityResult` read is mapped
  (mod.rs, `rd.u32().map_err`). Write/flush errors after the password-derived bytes, and the 45 s
  timeout while waiting for the result, are io/timeout errors (F-2).
- **Q1 "Rust confirms the address is a Tailscale machine"**: Rust checks only that the peer
  address is in 100.64.0.0/10 or fd7a:115c:a1e0::/48 (trust.rs:316). That is not the same (F-1).
- **Existing race, released**: `connect` ends the old session, awaits `rfb::start`, then inserts
  (lib.rs:172-184). A `disconnect` during the await finds nothing, so a tab closed while connecting
  (or `endAll` on hide-to-tray) leaves a live, invisible session. The design's generation fixes it
  if the success path never recreates a removed record (F-4).

## What this change exposes

| Flow | Crosses | New? | STRIDE |
|---|---|---|---|
| Page timer → `connect{automatic:true}` with the in-memory password, no click | B4 → B1 | Yes | **E/I**: password sent with no person present, up to 8 times per drop, timed to network changes (F-1, F-2, F-3) |
| Rust `TabState{gen, cancel, session, resume{endpoint, once_login}}` | Rust memory | Yes | **E**: the record is the Q1 grant; lifetime and clearing (F-3, F-4). No secret in it |
| Typed `{kind, retryable, message}` error and `CLOSED [5][r][k][reason]` | B1 → B4 | Yes | **T/S**: server text can't pick the kind (sites set it); markers still need kind + prefix |
| 1×1 update probe after 12 s idle, `silent` at 25 s | Glance → B1 | Yes | **D**: 10 bytes per 12 s idle; answer goes through existing decoders; no new parsing (F-6) |
| `online`/`visibilitychange` restart (`tries = 0`) | webview | Yes | **D**: unbounded tries on a flapping network (F-3) |

## Vectors

| Vector | Touched? | Attack considered | Severity | Answered by the design? |
|---|---|---|---|---|
| Hostile servers | Touched | Stalling after login, trickling bytes to defeat the watchdog, garbage close text to look retryable | Low (F-5, F-6) | Partly: kinds yes; ServerInit wait no |
| Server identity | Touched | Automatic try reusing `trust`; changed key/cert on retry; ARD offered on a retry to a pinned endpoint | — | Yes: `trust` dropped, pin and downgrade checks unchanged |
| Credentials | **Touched (core)** | No-click resend to whoever answers when Tailscale is down; lockout by repeated sends; password lifetime | **High (F-1)**, Medium (F-2, F-3), Low (F-7) | No (F-1) |
| Who connects to this computer | Not touched | No change to `share.rs`, `host/`, whois or approvals | — | — |
| Webview to native | Touched | Page forging `automatic`/resume, bypassing Q1 via `automatic:false`, cancel races, other window's tabs (key is the caller's own window label) | Low (F-4, F-8) | Mostly; conditions below |
| Local privilege | Not touched | No elevation, firewall or sign-in change | — | — |
| Wake relay and Taildrop | Not touched | No change to `wake.rs` or file send | — | — |
| Updates and supply chain | Touched (CI) | New Node test step only; no new dependency | — | Yes |
| Logs and privacy | Touched | `ConnectOptions` derives `Debug` with the password; new error/CLOSED text | Low (F-7) | Partly |

## Findings

### F-1 "Tailscale machine" is only an address range, and automatic tries run exactly when Tailscale may be down (High)
Attack: a Mac session (ARD, so "Connect anyway" or "Don't warn me again") drops because Tailscale
stopped, restarted for an update, lost its key, or sits behind a captive portal (A3 retries this on
purpose). Traffic to a 100.x address now follows the default route. Whoever runs that network (a
hostile hotspot, a captive-portal operator, an ARP spoofer of the gateway) answers on 100.x:5900, or
answers the MagicDNS name with a 100.x address, and offers type 30. `peer_addr` is in range, so
`tailnet` is true and the `resumed` arm (and the `acked` arm, for "don't warn again") returns `Go`.
Impact: the macOS username and password (anonymous DH) go to the attacker with nobody at the
keyboard, up to 8 times. E-2 was Low because a person had to press Connect; here no one does, and
the retry window lines up with the Tailscale outage. It also misses the owner's Q1 wording ("Rust
confirms on that try that the address is a Tailscale machine").
Fix (design change): on an automatic try, `tailnet` means **Tailscale carries this socket**, not
"peer in range". Desktop: `tailscale status --json` shows `BackendState` `Running` and this
socket's `local_addr()` is one of `Self.TailscaleIPs`; any error is false. Mobile (no CLI):
`local_addr()` and `peer_addr()` both in range, recorded as a residual (a rogue AP that also hands
out 100.x by DHCP), or the owner chooses no reuse on mobile. Suggested shape: when the peer is in
range but Tailscale doesn't carry the socket, drop it before reading the version and fail with a
retryable `unreachable` (nothing sent; the loop keeps waiting for Tailscale). Applies to both the
`resumed` and `acked` arms on automatic tries; recommended for manual connects too (closes E-2).
Test: `rfb/mod.rs :: automatic_try_needs_tailscale_to_carry_the_socket`: a pure
`tailnet_confirmed(peer, local, status)` over (peer in range, local LAN), (peer and local in range,
local not in `TailscaleIPs`), (`BackendState` `Stopped`), (status error) → false; only (Running,
local in `TailscaleIPs`) → true; plus a fake-server handshake with `resume: Some(Ard)` and
confirmation false: the server receives nothing past the version (or nothing at all).

### F-2 Errors after the password was sent can still be retryable (Medium)
Attack: an ARD reply is written (`w.write_all(&msg)?`, `w.flush()?`, mod.rs arm 30), or the VeNCrypt
Plain / RSA-AES credentials (`secure.rs` X509_PLAIN write, `up.w.write_all(&creds)`), and the
connection then resets, or the server sits on the SecurityResult until the 45 s timeout. `kind_of`
maps these to `dropped` / `loginTimeout`, both retryable. A server whose password changed and that
throttles failed logins (or a hostile one that stalls on purpose) gets the password 8 times; the
design itself says "only `loginTimeout` can repeat a send". Impact: account lockout; a hostile
server collects 8 DES responses or ARD replies instead of 1. Fix: a `secret_sent` phase set before
the first write of anything derived from the password (types 2, 30, RA2/RA2_256 creds, X509_VNC,
X509_PLAIN); after it, every error and the 45 s timeout become `loginFailed` (or a new
non-retryable `loginUnanswered`). Retry is allowed only for failures before that point or after a
successful SecurityResult. Test: `rfb/mod.rs :: nothing_after_credentials_is_retryable`: fake ARD
and RSA-AES servers that (a) close after reading the credentials, (b) never send the result (short
timeout via the test's handshake limit): kind not retryable; and `eof_before_hello_is_dropped`
stays retryable.

### F-3 Retry limits and stop-on-failure exist only in the page (Medium)
Attack: a page bug (or the FR-10 rule itself: `online`/visible sets `tries = 0`, flap guard 5 s)
keeps calling `connect{automatic:true}`; Rust accepts every call while `resume` stands, including
after a `loginFailed`. Several tabs to the same Mac each send on the same `online` event. Impact:
unbounded no-click sends of a password that no longer works (lockout), or to a server that just
showed a changed identity. Fix: Rust clears `resume` for the tab on any non-retryable result, and
for every tab record with the same endpoint on `loginFailed`, `untrusted`, `downgrade`, `tampered`;
Rust counts automatic tries that reached `secret_sent` since the last successful session and
refuses the 9th with `notResumable`. The page schedule stays as designed; these are backstops.
Test: `lib.rs :: tab_state_stops_resuming`: after `loginFailed` on tab A, automatic connect on A
and on tab B (same endpoint) → `notResumable`; 9th credential-sending automatic try → `notResumable`.

### F-4 Cancel and record lifetime races (Low; fixes a released weakness)
Today a tab closed while connecting keeps a hidden live session (above). In the design: `disconnect`
or `Destroyed` removes the record while `rfb::start` is in flight; the success path must find no
record and return `cancelled`, never `entry().or_default()` a new one; the cancel `select!` must
treat a dropped sender (`RecvError`) as cancel; the tabs lock is never held across an await;
`end_window` clears `tabs` records with the window prefix. Test: `lib.rs :: tab_state_*`: finish
after `remove` → session dropped, no record; finish after a newer `gen` → dropped; dropped sender
cancels.

### F-5 ServerInit wait is unbounded (Low)
After the 45 s handshake timeout, `start_on` reads ServerInit with no limit, before the reader and
watchdog exist. A server (or a network that dies right after login) leaves the try in `trying`
forever; no later try starts and the budget claim fails. Fix: include ClientInit/ServerInit in the
handshake timeout or give it its own 10 s. Test: `rfb/mod.rs :: stalled_server_init_times_out`.

### F-6 Watchdog (Low)
The probe adds no parsing and no amplification (one 10-byte request per idle period, server answers
through the existing decoders). A server can trickle bytes to stay "alive": no harm, the session
is the person's. Keep: at most one probe outstanding; `silent` decided by the reader-side timer,
not by the writer (writes block on a dead socket); on `silent` the session's tasks are aborted so
the socket closes; one `CLOSED`. Tests as in the design (`silent_server_is_noticed`,
`answering_server_stays_up`).

### F-7 Password lifetime and logs (Low)
The password stays where SEC-04 put it (`Tab.lastConnect`, webview memory, tab lifetime); this
change resends it without a click for up to ~10 min per drop. Rust holds it only inside the
`connect` future (`ConnectOptions`), dropped on return or cancel. `ConnectOptions` derives `Debug`
with `password`: one `{:?}` in a new error or log would print it. Fix: `TabState`/`Resume` hold no
`ConnectOptions`, username or password; `Failure` messages never built from `opts`; `Debug` for
`ConnectOptions` redacts `password`. Test: `rfb/mod.rs :: connect_options_debug_hides_password`.

### F-8 The page can still mark a try as manual (Low, accepted)
A buggy or compromised page can call `connect{automatic:false}` and auto-answer through
`withTrust(..., answered)`, skipping Q1. Same standing as WI-001's B4 residual (the page already
holds the password). Keep the automatic path from reaching that code: the scheduler never calls
`withTrust`, sends `automatic: true`, `trust: null`, `unverified: null`, and makes no further
`connect` after a marker. Test: browser preview with mocked `connect` recording arguments.

### F-9 A name can resolve to another tailnet machine between tries (Low, accepted)
`resume.endpoint` is the name; each try resolves again. A MagicDNS name reassigned to another node
on the owner's tailnet gets the ARD password on a `resumed` try (encrypted logins are still caught
by the pin). Within the owner's Q1 choice and W-03's remembered-name residual; recorded.

## Conditions for the build

The design must take F-1 before the build starts. Then:

SEC-1 Tailscale confirmed per automatic try for the `resumed` and `acked` arms (F-1). (test:
`automatic_try_needs_tailscale_to_carry_the_socket`)
SEC-2 Nothing after `secret_sent` is retryable (F-2). (test: `nothing_after_credentials_is_retryable`)
SEC-3 Rust backstops: `resume` cleared on non-retryable results (all same-endpoint tabs for
`loginFailed`/`untrusted`/`downgrade`/`tampered`), at most 8 credential-sending automatic tries
between successes (F-3). (test: `tab_state_stops_resuming`)
SEC-4 Automatic tries: `trust`/`unverified` cleared, `resume` `#[serde(skip)]`, `notResumable`
without a record for the same endpoint. (tests: design's `tab_state_*`,
`automatic_try_sends_nothing_off_tailnet`, `resume_only_on_tailnet`)
SEC-5 Cancel: no record recreated after removal; dropped sender cancels; `end_window` clears
records (F-4). (test: `tab_state_*` cases in F-4)
SEC-6 Kinds only from construction sites; `kind_of` checks `Failure`, `Untrusted`, `Unverified`
before io kinds; default not retryable; markers accepted by the page only with the matching kind.
(tests: `server_words_dont_change_kind`, `retryable_kinds`, `session_end_kinds`)
SEC-7 ServerInit bounded (F-5). (test: `stalled_server_init_times_out`)
SEC-8 No secret in the record, errors or `Debug` (F-7). (test: `connect_options_debug_hides_password`;
`unverified_login_sends_nothing` style check that `alice`/`s3cret` appear in no error or `CLOSED`)
SEC-9 Scheduler path is `automatic: true` only, never `withTrust` (F-8). (test: browser preview)

## Threat model updated

Added now: W-04 (released: a tab closed while connecting keeps a hidden session) and the review
log line. After the design takes F-1, at implementation: B1 (automatic tries; Q1 reuse only when
Tailscale carries the socket), B4 (`connect.automatic`, typed error, Rust per-tab record; page can
still mark a try manual), B5 (password resent without a click from webview memory, at most 8
credential sends per drop), W-03 residual line (E-2 closed for automatic tries; mobile residual).

## Recheck (2026-12-16)

Design revision 2 (`02-design.md` "Changes after review", Summary, Components, Interfaces;
ADR-003). Code re-read: `tailscale.rs` `tailscale_exe`, `tailscale_cmd`, `run_cmd`, `tailscale`.

| Finding | Status | Where |
|---|---|---|
| F-1 (High) | **Closed in design.** Desktop Confirmed only for `Running` and `local_addr()` in `Self.TailscaleIPs`; applies to both `resumed` and `acked` on automatic tries (`opts.tailnet = carriage == Confirmed`); CLI missing, error, 3 s timeout or unparsable → Unknown → ARD / VNC stop with `unverified`; peer in range but not carried → `unreachable` (retryable) before the first read or write. Pure `carriage()` with a fake probe in tests. | Summary table; Components "Tailscale check" |
| F-2 | Closed in design (Rust): `Phase{sent, accepted}` covers types 2, 30, RSA-AES creds, X509_VNC/PLAIN; every error and the timeout between them → `loginFailed`. | Components "Login phase" |
| F-3 | Closed in design (Rust): record cleared on non-retryable (endpoint-wide for four kinds), `sends[endpoint] < 8` counted after `sent` even when cancelled, refused while a session is live. | Interfaces "Rust state" |
| F-4 / W-04 | Closed in design: `get_mut` only at finish, dropped sender = cancel, no lock across await, `end_window` by prefix; manual connects too. | Interfaces |
| F-5, F-6, F-7 | Closed in design (ServerInit inside 45 s; probe rules; redacting `Debug`). | Changes table |
| F-8, F-9 | Accepted residuals, recorded. | ADR-003 Consequences |

**The CLI call.** Fixed arguments (`status --json --peers=false`, fallback `--json`), argument array,
no shell, no input from the webview or the network, `CREATE_NO_WINDOW`, 3 s with `kill_on_drop`, only
two fields read. Sound. Notes below.

**Mobile choice: agreed.** Without a CLI, Rust can't tell a phone's Tailscale VPN from a carrier's
CGNAT address in the same range, and phones are the devices most often on hostile Wi-Fi and
cellular CGNAT. Never Confirmed means phone → Mac (ARD) reconnects stop at "Check before
reconnecting": a UX cost, never a send. Relaxing to "both ends in range" should be the owner's
explicit choice with a W-03 residual.

### R-1 The CLI path falls back to `PATH` (Low)
`tailscale_exe` uses fixed install paths, then bare `tailscale` from `PATH` (Windows: only
`Program Files`). A fake `tailscale` earlier in `PATH` could print `Running` and any IPs, turning F-1
back into the range test. It needs local write access to the user's `PATH`, which already beats
Glance. Accept; recommended: for `self_status` use only the fixed paths and treat "not found" as
Unknown. No test required.

### R-2 Address comparison must be normalised (Low)
`local_addr()` may be an IPv4-mapped IPv6 (`::ffff:100.x`) on a dual-stack socket, or carry a scope;
`TailscaleIPs` are strings. A naive string compare fails closed (Unknown/NotCarried), never open,
but a lenient parse (prefix match, ignoring errors) could fail open. Condition SEC-10: parse each
entry as `IpAddr`, compare `to_canonical()` forms exactly; unparsable entries are ignored, and an
empty list is NotCarried. (test: `carriage_rules` adds a mapped local address → Confirmed, and
`"100.64.0.1x"` / prefix look-alikes → not Confirmed.)

### R-3 Check-then-use window (Low, residual)
Confirmation is taken once after the TCP connect. If Tailscale stops during the handshake, the
established socket's packets (source 100.x) follow the default route, where an on-path attacker
could inject into the plaintext TCP stream. Seconds-wide, needs an active on-path attacker at
that moment; ARD's anonymous DH is the exposure either way. Accepted; recorded.

### Conditions

SEC-1 to SEC-9 stand, now with the design's named tests (`carriage_rules`,
`nothing_after_credentials_is_retryable`, `tab_state_*`, `stalled_server_init_times_out`, ...).
Added: **SEC-10** (R-2). The step-1 early review checks SEC-1, SEC-2, SEC-3 and SEC-10 before
the UI is built.

Gate line updated: PASS WITH CONDITIONS.

## Code review

Mode: code, 2026-12-16. Commit `cab1c6a` (`git diff 77a17f4 cab1c6a`). Read: `lib.rs` `Tabs`/
`connect`/`disconnect`/`forget_server_identity`; `rfb/mod.rs` `ConnectOptions`, `FailKind`,
`kind_of`, `Phase`, `attempt_failure`, `start`, `tailnet_for`, `start_on_with`, `handshake`,
`end_kind`, `watchdog`, `reader_task`; `rfb/secure.rs`, `io.rs`, `batch.rs`, `trust.rs` diffs;
`tailscale.rs` `self_status`; `src/main.ts` `startSession`, `tryNow`, `resumeRetries`, `withTrust`,
`untrustedFrom`/`unverifiedFrom`, `sessionClosed`; `src/reconnect.ts`. Ran `cargo test --lib`
(67 passed) and `node --test scripts/reconnect.test.mjs` (7 passed).

| Cond. | Status | Code | Test (passes) |
|---|---|---|---|
| SEC-1 | Met | `mod.rs:370-388` `tailnet_for` (automatic + in range → `carriage`; Unknown → `tailnet=false`; NotCarried → `unreachable` before any RFB byte); `trust.rs:417-418` both `acked` and `resumed` need `tailnet` | `automatic_try_needs_tailscale_to_carry_the_socket` (server gets nothing / only the version; phone and acked arms ask) |
| SEC-2 | Met | `mark_sent` before the write at `mod.rs:597` (type 2), `:614` (30), `secure.rs:281` (RSA-AES creds), `:398` X509_VNC, `:406` X509_PLAIN; `attempt_failure` (`mod.rs:232`) maps every error and the 45 s timeout while `sent && !accepted` to `loginFailed` | `nothing_after_credentials_is_retryable`, `..._rsa_aes`, `eof_before_hello_is_dropped` |
| SEC-3 | Met, Low gap C-1 | `lib.rs:98` cap, `:124` count (also when cancelled), `:168-186` clearing (endpoint-wide for the four kinds), `:666` Forget identity | `tab_state_stops_resuming` |
| SEC-4 | Met | `#[serde(skip)]` `tailnet`/`resume` (`mod.rs:66-71`); `automatic_opts` `lib.rs:201`; `begin` refuses without a same-endpoint record, while live | `automatic_try_drops_page_approvals`, `resume_only_when_confirmed`, `tab_state_stops_resuming` |
| SEC-5 / W-04 | Met | `begin` drops old session; `finish` `get_mut(..).filter(gen)` only (`lib.rs:129`), never `entry()`; `select!` on the receiver (`:521`, dropped sender = cancel); no lock across await; `end_window` by prefix | `tab_state_cancel` |
| SEC-6 | Met | `kind_of` (`mod.rs:172`) `Failure` → `Untrusted` → `Unverified` → io, default `Other`; `read_reason` strips both markers; page `untrustedFrom`/`unverifiedFrom` (`main.ts:1606,1672`) need kind and prefix; `CLOSED` retry bit from Rust | `server_words_dont_change_kind`, `retryable_kinds`, `session_end_kinds` |
| SEC-7 | Met | ClientInit/ServerInit inside `limits.handshake` (`start_on_with`) | `stalled_server_init_times_out` |
| SEC-8 | Met | redacting `Debug` (`mod.rs:75`, username too); `TabState`/`Resume` hold no credentials; `Failure` messages never from `opts`; no new log line | `connect_options_debug_hides_password`, `no_secret_in_errors` |
| SEC-9 | Met | `tryNow` → `startSession(.., {}, true)`; `opts` literal with `trust:null, unverified:null, automatic:true` (`main.ts:565`); `afterFailure` → `check` for untrusted/unverified, no dialog, no further try | `reconnect.test.mjs`; preview recorded in `05-implementation.md` (not re-run here) |
| SEC-10 | Met | `parse_self_status` parses each entry as `IpAddr` (look-alikes dropped, wrong shape → `None` = Unknown), `carriage` compares `to_canonical()` exactly (`trust.rs:336-379`) | `carriage_rules` |

Owner decision (phones never auto-resend ARD/VNC): met. `MOBILE` skips the probe and `carriage`
returns Unknown/NotCarried for phones (`trust.rs:365`), so `tailnet=false`, `acked`/`resumed`
false, and the login stops with `unverified` after the version only (test: phone arm above).

R-1: adopted; `tailscale_exe_fixed` (`tailscale.rs:38`), argument array, no shell, stdin/stderr
null, `kill_on_drop`, one 3 s limit over both calls (`:78`). Note: the macOS fallbacks
`/opt/homebrew/bin` and `/usr/local/bin` are usually user-writable, so R-1's residual remains there
when the app bundle is absent; same standing as R-1 (local write access already beats Glance).

Tried and held: page-set `tailnet`/`resume` (skipped by serde); `automatic` with `trust`/
`unverified` (dropped); another endpoint or case/port on a record (refused); a changed key or
downgrade on an automatic try (`untrusted`/`downgrade`, endpoint-wide clear); a server's reason
text forging a kind or marker; ARD/RSA-AES close or stall after credentials (not retryable);
CIDR/zone/garbage in `TailscaleIPs` (ignored, fails closed); Running without addresses (`None`);
a try finishing after close, a newer try or window close (dropped, no record); `tampered` set
before the plaintext side closes, checked first in `end_kind` and `attempt_failure`; watchdog
decided on the reader side, one probe outstanding, `silent` aborts writer and crypto tasks.

### C-1 The 8-send cap is checked, not reserved (Low)
`begin` reads `sends` but the count rises only in `finish`. `resumeRetries` (`main.ts:1517`)
starts every waiting tab at once, so N tabs on one endpoint at 7 sends make up to 7+N sends.
Bounded by tabs open to one machine; one tab is serial. Fix (follow-up): count automatic tries in
flight per endpoint in `begin` and refuse when `sends + in_flight >= 8`. Test: two `begin`s at 7
→ the second `notResumable`.

### C-2 Notes (Low, no action required)
- A TLS (VeNCrypt) record failure ends as `other`, not `tampered` (deviation 4): this tab's grant
  is cleared but not other tabs'; their next try re-checks the pin before any credential.
- `reader_task` may finish before `others` is filled (`start_on_with`), leaving writer/stats
  tasks until the `Session` is dropped (next try or tab close). No credential exposure.

### Threat model
B1, W-03 and W-04 edits are accurate. B4 and B5 say "at most 8" sends per endpoint: true per
tab, 7+N with concurrent tabs (C-1). B4 could also list the new `tailscale status` process (fixed
path, fixed arguments). R-3 and F-9 residuals are recorded in ADR-003, not in the threat model.

Security code gate: PASS

Code gate: PASS (security code review of cab1c6a above: "Security code gate: PASS"; C-1 and C-2 fixed in 375f88e and rechecked by the code reviewer)
