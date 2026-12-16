# WI-001 Security review: Warn before an unverified login

Gate: PASS WITH CONDITIONS

Mode: design. Reviewed 2026-12-15 against `01-requirements.md`, `02-design.md`, ADR-001 and the
code as it stands: `rfb/mod.rs` `handshake` (141-260) and `read_reason` (264-268), `rfb/trust.rs`
(whole), `rfb/auth.rs` (whole), `rfb/secure.rs` `vencrypt` (327-399) and its error strings,
`lib.rs` `connect` (182) and `forget_server_identity` (317-323), `src/main.ts` login submit
(419-447), `startSession` (525-540), overlay Reconnect (1176-1186), `untrustedFrom`/`withTrust`/
`askTrust` (1190-1284).

## What the design leans on, checked

- **Every client-side use of the two weak responses is in `handshake`.** `auth::vnc_response` is
  called at `mod.rs:230` (type 2) and `secure.rs:386` (VeNCrypt X509Vnc, *after*
  `trust::check` of the certificate at 376, so identity is proven); `auth::ard_response` only at
  `mod.rs:240`. `host/server.rs:119` uses `vnc_response` to *verify* a viewer, not to send. So
  gating `chosen` ∈ {2, 30} in `handshake` covers every unverified send. Confirmed.
- **Nothing is written between choosing and the match.** On 3.7+ the only write after the version
  is `w.write_all(&[chosen])` (204); on 3.3 the client writes nothing after the version, and the
  challenge is read only inside arm 2 (228-229). A check before 204 and in the 3.3 arm (209) leaves
  only the version string on the wire, as FR-1 asks. Confirmed.
- **Pinned endpoints can't reach 2/30.** `allowed` (170-174) filters them out on 3.7+ and 3.3
  returns `downgrade` (210). So `check_login` only ever runs for unpinned endpoints. Confirmed.
- **The marker arrives first.** Handshake errors are returned without `.context()` through
  `start_on` (105-107) and `lib.rs:182` (`{e:#}`); an `Unverified` with no source prints only its
  own `Display`. Every server-text path into an error goes through `read_reason` (167, 208, 252);
  `secure.rs` errors carry only numbers or fixed text (rustls's own text after "TLS handshake
  failed: "). Confirmed.
- **The approval pattern being copied works.** `trust::check` (166-193) filters the approval by
  `offered[endpoint]`, removes it on use, and has `approval_counts_only_for_what_glance_offered`.
  `decide_login`/`check_login` as specified mirror it, keyed by endpoint, matched on kind.
- **The webview is trusted UI, as today.** The fingerprint approval already relies on it; a
  compromised webview already holds the password. The offer binding protects against server text,
  stale or made-up approvals and other kinds, not against a hostile webview. Stated, not a finding.

## What this change exposes

| Flow | Crosses | New? | STRIDE notes |
|---|---|---|---|
| Server's type list / 3.3 imposed type → `check_login` | B1 | Uses existing input | **S**: a server can't choose the kind on 3.7+ (client picks); on 3.3 it imposes 2, which is checked. **T/E**: the server can't make Rust record an offer for another endpoint (key is the connection's own). |
| `UNVERIFIED_LOGIN {json}` error → webview | B1 → B4 | Yes | **S**: forged prompt via server text: blocked by `read_reason` scrub and strict `unverifiedFrom` (F-4). **I**: JSON holds endpoint and kind only, no username. |
| `opts.unverified {login, remember}` webview → Rust | B4 | Yes (field) | **E**: made-up or replayed approval: refused unless Rust offered that endpoint+kind and it is unused (one-shot). serde rejects other `login` values. |
| In-memory `offered_login[endpoint]` | Rust | Yes | **E**: lifetime unbounded (F-3). One slot per endpoint, overwritten on each Ask. |
| `unverified-logins.json` (endpoints, kinds, times) | B5-adjacent, local disk | Yes | **T**: a local writer can add acks; same standing as `trusted-servers.json` (can already delete pins). **D**: damaged = empty = warn (safe direction). **I**: lists machines connected to, as `glance.hosts` already does. Must not disturb pins (F-2). |
| Reconnect auto-answer from `tab.lastConnect.unverified` | webview | Yes | **R/E**: an unticked "Connect anyway" is reused for the tab's lifetime, even if a different server now answers (F-5, accepted A3). |
| Preference reorder: RSA-AES before ARD | B1 | Yes | Improves W-03: a server offering both now gets the identity-checked login. No new downgrade: no fallback to ARD after RSA-AES fails (design, Failure). |

## Vectors

| Vector | Touched? | Attack considered | Severity | Answered by the design? |
|---|---|---|---|---|
| Hostile servers | Touched (lightly) | No new parsing; type list already bounded (u8 count). A server alternating kinds forces at most 3 prompts (bounded loop). Offer map grows one entry per endpoint the person dials. | — | Yes |
| Server identity | **Touched (core)** | Any path to `vnc_response`/`ard_response` without `Go`; made-up, replayed or cross-kind approval; 3.3 imposed type 2; reorder creating a downgrade; forged marker in reasons. | Medium (F-2); Low (F-1, F-3, F-4, F-5) | Yes, with SEC-1 to SEC-3, SEC-5 to SEC-7 |
| Credentials | Touched | Decline must not save or forget the password or mark the machine used: `withTrust` throws before 430-440. Password reaches Rust on the warned attempt but is dropped with the connection; not in the marker JSON, not in the ack file, not in stderr. | — | Yes (SEC-4 test) |
| Who connects to this computer | Not touched | `host/server.rs` only verifies viewers' VNC responses; no listener, whois or approval change. A Glance viewer dialing a Glance host with a VNC password now sees the warning: UX, not exposure. | — | — |
| Webview to native | Touched | New optional field on `connect`; no new command or capability. `forget_server_identity` keeps its host validation (`lib.rs:319`) and now clears more. | — | Yes |
| Local privilege | Not touched | No elevation, firewall or sign-in change. | — | — |
| Wake relay and Taildrop | Not touched | No change to `wake.rs` or file transfer. | — | — |
| Updates and supply chain | Not touched | No new dependency (serde, serde_json, std already used); no CI change. | — | — |
| Logs and privacy | Touched | Ack save failure logged to stderr: must name the file and error only, never host+username or password (as `trust::check` does). | — | Yes (SEC-4) |

## Findings

No Critical or High. The architect's question answered: as designed, `vnc_response` (`mod.rs:230`)
and `ard_response` (`mod.rs:240`) are reachable only through `chosen` ∈ {2, 30}, which (with the
check before 204 and in the 3.3 arm) passes `check_login` first; the only other client call,
`secure.rs:386`, runs after the certificate is pinned. The offer is one-shot per endpoint and kind
*provided* the implementation removes it on every `Go*` and the approval is filtered by kind as
well as endpoint, which SEC-2 pins down with a test. What remains is keeping it that way.

### F-1 The gate is positional, so a later edit can bypass it silently (Low)
Attack: a future change (a fallback after a failed RSA-AES login, a new branch in the preference
ladder, a reshuffled 3.3 arm) sets `chosen` to 2 or 30 on a path that skips `check_login`; the
match arms at 227-244 still send. Impact: the W-03 exposure returns with no test failing if the new
path isn't one the tests exercise. Fix: `check_login` returns a private, non-`Clone` `LoginGrant`
(only constructible in `trust.rs`); `handshake` holds `grant: Option<LoginGrant>` and arms 2 and 30
start with `let Some(_g) = grant.filter(|g| g.login == ...) else { bail!(...) }` (never
`unreachable!`). A bypass then fails closed. Test: `rfb/mod.rs :: unverified_login_sends_nothing`
covering ARD 3.889 `[30]`, VNC 3.8 `[2]`, `[30, 2]` with no username (VNC chosen), VNC 3.3 type 2,
and an odd version (`RFB 003.005`, handled as 3.3): error starts with `LOGIN_MARKER`, server got
the version string only.

### F-2 Making `load`/`save` generic can damage the pin file (Medium)
Attack: none needed: an implementation slip (one `file` field, a shared `save(&Store)` that
serialises the wrong map, an unreadable ack file disabling pin saves, or `forget` saving acks over
pins) overwrites or empties `trusted-servers.json`. Impact: pins lost means SEC-01's downgrade
refusal disappears for those servers; something at the address can then offer ARD and be met with
a click-through warning instead of a refusal. Fix: separate `acks_file: Option<PathBuf>` with its
own unreadable rule; `save_map(path, &map)` takes the path and map explicitly; `forget` saves each
file only if its own map changed. Test: `rfb/trust.rs :: acknowledging_never_touches_the_pin_file`:
pin an endpoint and save, record the bytes of `trusted-servers.json`; acknowledge (remember) and
forget a *different* endpoint's ack; assert the pin file's bytes are unchanged and the ack file
holds only acks; make the ack file unreadable (a directory at that path) and assert a new pin
still saves.

### F-3 Offers never expire (Low)
Attack: the person is warned and closes the window or declines; the offer stays in memory. Any
later `connect` carrying `unverified` for that endpoint and kind consumes it with no new prompt.
Today only overlay Reconnect sends `unverified` unprompted, and it already holds the person's
approval, so there is no extra exposure now; it becomes one if CORE-05 or another path ever passes
`unverified` (ADR-001 forbids this, but only by rule). Fix (recommended, not a condition): store
the offer with an `Instant` and refuse approvals older than about 5 minutes; pass "now" into
`decide_login` so it stays pure. Test: `rfb/trust.rs :: login_decisions` case with an expired offer
returning `Ask`.

### F-4 Marker scrub must cover both markers on every reason path (Low)
Attack: a server puts `UNVERIFIED_LOGIN {"endpoint":...,"login":"ard"}` in a refusal or in a 3.8
login-failure reason (252) to raise a fake warning whose "Connect anyway" leads the person to
believe a remembered choice was made. Today it would never be first in the string ("Server refused
the connection: " / "Login failed: " prefix), and `unverifiedFrom` requires the prefix, so this is
defence in depth. Fix: `read_reason` replaces both marker words with a non-empty token (an empty
replacement could join fragments into a marker); `unverifiedFrom` accepts only a string that
starts with the marker, parses as JSON, and has `login` exactly `ard`/`vnc` and a string
`endpoint`; no `.context()` is ever added around `handshake`. Test: extend
`server_reasons_cannot_carry_the_trust_marker` to both markers on both the `n == 0` path and the
3.8 failure-reason path, plus a spliced string (`UNVERIFIED_UNTRUSTED_SERVER LOGIN`); assert neither
marker word survives and the error doesn't start with either.

### F-5 Reconnect turns a one-time choice into a per-tab one (Low, accepted)
Attack: after "Connect anyway" (unticked), something else answers at the address; the person
presses Reconnect and the tab answers the new warning by itself, so the ARD password goes to it.
Impact: same as a remembered ack, limited to that tab's life. Accepted (A3). Fix to keep it
bounded: `lastConnect.unverified` is set only after `connect` succeeds (it is, at `main.ts:537`
today), carries `login` and never `remember`, and the auto-answer applies only when the marker's
`login` equals it; anything else shows the dialog. Test: browser preview with mocked `connect`
(same kind: silent; other kind: dialog; first-attempt failure: nothing recorded).

### F-6 A remembered ack trusts a name, not a machine (accepted residual)
On non-tailnet addresses, `.local` (mDNS) and LAN names are spoofable by anyone on the same
network, and a remembered ack makes the ARD/VNC send silent for whoever answers. Tailscale IPs and
MagicDNS names are tied to the machine by Tailscale. Accepted by the owner (A1/A6); recorded in
W-03. Owner option, not a condition: offer the tick box only for Tailscale addresses.

## Conditions for the build

The step-1 early review (design, Implementation plan) checks SEC-1 to SEC-3 before the UI is built.

SEC-1 Sends fail closed: arms 2 and 30 of `handshake` require a `LoginGrant` that only
`trust::check_login` can make, for that kind; without it they return an error, never panic. The
check runs before `w.write_all(&[chosen])` and in the 3.3 arm before anything past the type is read.
(test: `rfb/mod.rs :: unverified_login_sends_nothing`, cases in F-1; server receives exactly the
version string.)

SEC-2 One-shot per endpoint and kind. (test: `rfb/trust.rs ::
login_approval_counts_only_for_what_glance_offered` asserts: approval with no offer → `Ask` and no
ack written even with `remember: true`; offer `ard`, approve `vnc` → `Ask`; offer `ard` at A,
approve `ard` at B → `Ask`; approve `ard` at A → `Go` once, same approval again → `Ask`; an `Ask`
for a new kind replaces the offer. And `rfb/mod.rs :: connect_anyway_sends_only_for_offered_kind`
as in the design: `Proceed{ard}` against `[2]` sends nothing past the version.)

SEC-3 Markers can't be forged by server text: `read_reason` scrubs both marker words with a
non-empty token; no `.context()` around `handshake`; `unverifiedFrom` is as strict as
`untrustedFrom`. (test: extended `rfb/mod.rs :: server_reasons_cannot_carry_the_trust_marker`, as
in F-4.)

SEC-4 Nothing secret leaves on decline or in the new data: the `Unverified` JSON has exactly
`endpoint` and `login`; the ack file holds endpoint, kind, time; the ack-save failure message holds
the path and OS error only. (test: `rfb/trust.rs :: login_error_format` asserting the JSON keys and
that the username/password used in the handshake test appear nowhere in the error; browser
preview: decline issues no `save_password`, `forget_password` or `prefs` write.)

SEC-5 Pins are never disturbed by acknowledgements: separate file field, explicit path+map save,
unreadable ack file doesn't stop pin saves, `forget` clears pin, ack and pending offer. (tests:
`rfb/trust.rs :: acknowledging_never_touches_the_pin_file` as in F-2;
`forget_clears_identity_and_acknowledgement`; existing
`the_file_round_trips_and_a_damaged_one_trusts_nothing` unchanged.)

SEC-6 Reconnect reuses only what this tab successfully used: `lastConnect.unverified` set after a
successful `connect`, `remember` never replayed, auto-answer only for the same `login`. (test:
browser preview, three cases in F-5.)

SEC-7 Encrypted preferred, with no way back down: `[30, RA2]` and `[30, RA2_256]` with username and
password choose RSA-AES; a failed RSA-AES login returns "Login failed" and no attempt (Rust or
`withTrust`) retries with ARD. (test: `rfb/mod.rs :: encrypted_login_preferred_over_ard`, plus a
case where the fake server fails the RSA-AES login and the client sent no `30` byte.)

Recommended, not required: F-3 offer expiry.

## Threat model updated

`docs/security/THREAT-MODEL.md`: B1 row (warning before unverified logins, Rust-offered one-shot
approval, both markers scrubbed; open risk now the remembered-name residual), W-03 status
(reduced by WI-001: told and chose; residual for remembered non-tailnet names and same-tab
Reconnect), review log entry.

## Early review: Rust stop and approval binding (2026-12-15)

Mode: early. Reviewed the uncommitted working tree on `wi-001-warn-unverified-login`:
`rfb/trust.rs` 96-372 and its tests; `rfb/mod.rs` `ConnectOptions` (44-63), `start` (98-109),
`handshake` (149-283), `weak_login_grant` (287-294), `read_reason` (298-302) and the new tests;
`lib.rs` `connect` (164-185) and `set_ack_store` (353); `host/tests.rs` Rig. Includes the owner
decision: "don't warn me again" only on a Tailscale peer address, `can_remember` in the marker.
`cargo test --lib`: 48 passed, 0 failed.

Checked and holding:
- **The webview can't claim to be on the tailnet.** `ConnectOptions` is `Deserialize` only and
  `tailnet` is `#[serde(skip)]` (mod.rs:61-62), so it is always `false` from `connect`; the only
  writer is `start` (106), from `TcpStream::peer_addr()` of the socket actually connected (after
  `connect((host, port))` has picked one of the resolved addresses). `start_on` callers (tests,
  host Rig) leave it `false`: the safe direction. `is_tailnet` covers 100.64.0.0/10,
  fd7a:115c:a1e0::/48 and IPv4-mapped forms; boundaries tested (`tailnet_addresses`).
- **`remember` off the tailnet is ignored**: `GoAndRemember && tailnet` (trust.rs:343); one-shot
  `Go` otherwise; tested (`remembering_only_on_tailscale_addresses`, first half).
- **Grant can't be forged or reused.** `LoginGrant`'s field is private, no `Clone`/`Default`/
  constructor outside `check_login` (trust.rs:300-309). Arms 2 and 30 `bail!` without a grant of
  their own kind (mod.rs:245, 253); no panic path. The check runs before `w.write_all(&[chosen])`
  (217) and in the 3.3 branch before the challenge is read (227).
- **Nothing leaves before the answer**: `unverified_login_sends_nothing` asserts the server got the
  version string only, for 3.889 `[30]`, 3.8 `[2]`, `[30, 2]` without username, 3.3 and 3.5.
- **Offer binding**: endpoint + kind, removed on use, replaced by a new kind; made-up, cross-kind,
  cross-endpoint and replayed answers all `Ask` (`login_approval_counts_only_for_what_glance_offered`,
  `connect_anyway_sends_only_for_offered_kind`).
- **Pin file separation**: `acks_file` is its own field with its own unreadable rule
  (`set_ack_store`, 359-366); `save_map(path, map)` is explicit; `forget` saves each file only if
  its map changed.
- **Marker scrub**: both words replaced by `[removed]`; a splice (`UNVERIFIED_UNTRUSTED_SERVER
  LOGIN`, or the reverse) can't rebuild either, since the token contains neither and is non-empty.
  No `.context()` between `check_login` and `connect`'s `{e:#}`: the test sees the marker first.

### E-1 A remembered choice is honoured off the tailnet (Medium)
Attack: the person ticks "Don't warn me again" for `mac` (MagicDNS short name or tailnet name)
while on the tailnet. Later Tailscale is off, or the name resolves elsewhere (Windows falls back to
LLMNR/mDNS/NetBIOS for single-label names; any attacker on the café LAN can answer, as Responder
does). `check_login` computes `acked` from the endpoint *name* only (trust.rs:333) and
`decide_login` returns `Go` for `acked` before anything else (286), ignoring `tailnet`. The macOS
username and password go by Apple's anonymous-DH login to whoever answered, with no warning.
Impact: exactly the W-03 exposure the owner decision was meant to rule out; credentials for a
Mac's account to a LAN attacker. Fix: honour an ack only when this connection is on the tailnet
(`let acked = tailnet && ...` in `check_login`, or pass `tailnet` into `decide_login` so the rule
stays in the pure function); off the tailnet it `Ask`s with `can_remember: false`. Test:
`rfb/trust.rs :: remembering_only_on_tailscale_addresses` add, after `expect("remembered")`:
`check_login(&ts, ARD, None, false)` is `Err` starting with `LOGIN_MARKER` and `can_remember`
false; and a `decide_login` case `(acked, tailnet = false) -> Ask`.

### E-2 Address-based tailnet test also matches carrier-grade NAT (Low, residual)
100.64.0.0/10 is the RFC 6598 shared space Tailscale borrows; some ISPs and mobile carriers use it
on the outside. With Tailscale down, a dialled 100.x address can reach another subscriber, and
(with E-1 fixed) still counts as tailnet. Narrow (the person must dial a raw 100.x or a name that
now resolves to one, with Tailscale off, behind CGNAT). Owner option, not a condition: also require
that Tailscale is up (the app already queries `tailscale status`), or record it in W-03 as a
residual.

### E-3 `forget` can leave the remembered choice in force (Low)
`forget` returns on a failed pin save (trust.rs:220-222) before removing the ack (223), so "Forget
server identity" with a locked `trusted-servers.json` reports an error and the "don't warn me
again" stays. Fix: remove from all maps first, then save each file and return the first error.
Test: `forget_clears_identity_and_acknowledgement` with the pin file path a directory; assert the
ack is gone from memory.

### Notes (no change asked)
- The F-3 expiry (recommended) isn't done; still no extra exposure until something besides overlay
  Reconnect sends `unverified`.
- `load`'s damaged-file message says "every server will be confirmed again" for the ack file too;
  cosmetic.

### Conditions

- SEC-1 **Met**. mod.rs:217, 227 (check before the type byte / before the 3.3 challenge), 245, 253
  (fail closed); test `unverified_login_sends_nothing` (all five F-1 cases, version only).
- SEC-2 **Met**. trust.rs:284-296, 331-356; tests `login_decisions`,
  `login_approval_counts_only_for_what_glance_offered` (incl. no ack written for an unasked
  `remember`), `connect_anyway_sends_only_for_offered_kind`. Breached for *remembered* choices by
  E-1, which is a new rule rather than SEC-2's.
- SEC-3 **Partly** (Rust part). mod.rs:301 scrubs both words on every `read_reason` path (n == 0 at
  176, the 3.3 refusal at 222 and the 3.8 failure reason at 275); no `.context()` added. Test covers only `LOGIN_MARKER` on
  the n == 0 path: add the 3.8 failure-reason path and the spliced string, as F-4 asked.
  `unverifiedFrom` is UI, not built yet.
- SEC-4 (Rust part) **Met**. JSON keys exactly `can_remember, endpoint, login` (`login_error_format`);
  username and password absent from the error (`unverified_login_sends_nothing`); ack file holds
  endpoint, kind, time; save failure prints the OS error only (trust.rs:349). The UI decline check
  remains.
- SEC-5 **Partly**. Structure met (trust.rs:107, 163, 216-229, 359-366) and `forget` tested in
  memory. `acknowledging_never_touches_the_pin_file` only calls `save`/`save_map` directly: it
  doesn't go through `check_login`/`forget`, and doesn't make the ack file unreadable and show a
  new pin still saves, as F-2 asked. E-3 is a gap in the same function.
- SEC-7 **Partly**. Reorder met (mod.rs:196-201); `encrypted_login_preferred_over_ard` covers
  `[30, RA2_256]`, `[30, RA2]`. Missing: a fake server that fails the RSA-AES login, asserting the
  error is a login failure and no `30` byte was ever sent. No fallback exists in Rust today.
- Owner decision (tailnet-only remember): webview can't set it and the actual connected address is
  used, **but** E-1 lets a remembered choice apply off the tailnet; fix before the UI is built.

## Code review

Mode: code, 2026-12-15. Uncommitted tree on `wi-001-warn-unverified-login` vs
`foundation/operating-model-and-trust` (re-read after the coordinator's stash/restore; the only
later change is the `Case` type alias in `unverified_login_sends_nothing`). Read: `trust.rs`
212-375 and tests, `mod.rs` `start`, `handshake`, `weak_login_grant`, `read_reason` and tests,
`lib.rs:353`, `host/tests.rs` Rig, `main.ts` login submit (419-449), `startSession` (528-550),
Reconnect (1180-1190), `withTrust`, `unverifiedFrom`, `askUnverified` (1224-1318).
`cargo test --lib`: 48 passed, 0 failed.

Early findings: **E-1 fixed** (`let acked = tailnet && ...`, trust.rs:336; tested by
`remembering_only_on_tailscale_addresses`, same name with `tailnet = false` asks with
`can_remember:false`). **E-2** recorded in W-03 as residual. **E-3 fixed in code** (`forget`
removes pins, acks and both offers before saving, returns `pins.and(acks)`), but untested on the
failure path (below).

UI checked (SEC-4, SEC-6, SEC-3 UI part):
- Decline throws "Not connected: your password wasn't sent." inside `withTrust`, before
  `prefs.set` / `save_password` / `forget_password` (main.ts 429-441); on Reconnect nothing is saved.
- `unverifiedFrom` needs the marker at position 0, valid JSON and `login` exactly `ard`/`vnc`;
  `can_remember` coerced to `=== true`, and `remember` sent only as `r.remember && w.can_remember`
  (Rust ignores it off the tailnet anyway). `endpoint` isn't type-checked, but the UI never uses it
  (the dialog shows `t.host`), so no forged text reaches the person.
- `lastConnect` is written only after `invoke("connect")` resolves, holds `login` and never
  `remember`; the auto-answer sends `{login, remember:false}` only when the fresh marker's `login`
  equals it and only once per `withTrust` (`!answer.unverified`), so a second marker or another kind
  shows the dialog. Because it answers a marker Rust has just raised, the offer it consumes is always
  fresh: F-3 (no expiry) still adds no exposure.
- Note (Low, within accepted A3/F-5): `login: answer.unverified?.login ?? tab?.lastConnect?.login`
  carries the tab's "Connect anyway" across reconnects that needed no answer (e.g. a reconnect where
  the server offered RSA-AES), so it lasts the tab's whole life rather than "what the last connect
  used". Acceptable as accepted; drop the `??` fallback if the owner wants the narrower reading.

Looked for and not found: no `.context()` between `check_login` and `connect`'s `{e:#}`; no
`unreachable!`/panic in arms 2 and 30; `tailnet` is `#[serde(skip)]`, set only in `start` from
`peer_addr()`; the `Unverified` JSON and stderr lines carry no username or password; no new
command, capability or dependency; `vite.config.ts` only narrows the dev watcher.

### Conditions

- SEC-1 **Met**. mod.rs 215-217, 227, 244-247, 253-255; `unverified_login_sends_nothing`.
- SEC-2 **Met**. trust.rs 284-296, 331-358; `login_decisions`,
  `login_approval_counts_only_for_what_glance_offered`, `connect_anyway_sends_only_for_offered_kind`.
- SEC-3 **Met**. mod.rs:301 scrubs both words; `server_reasons_cannot_carry_the_trust_marker` now
  covers the login marker on the refusal path and the 3.8 failure reason with a spliced string;
  `unverifiedFrom` as strict as `untrustedFrom` (tested by browser preview, per 05).
- SEC-4 **Met**. `login_error_format`, `unverified_login_sends_nothing` (no `alice`/`s3cret`);
  UI decline path read above.
- SEC-5 **Partly**. Code met. Test not as asked (F-2, early review): `acknowledging_never_touches_the_pin_file`
  is unchanged; it calls `save`/`save_map` directly, never `check_login(..., remember)` or `forget`,
  and never makes the ack file unreadable and shows a pin still saves. E-3 has no test.
- SEC-6 **Met** in code (above); test is browser preview, as the design specified.
- SEC-7 **Partly**. Reorder met, no retry path in Rust or `withTrust` (non-marker errors are
  rethrown). The asked-for case (RSA-AES login fails, no `30` ever sent, error is a login failure)
  is missing; `secure.rs` tests already have a fake RSA-AES server (`login`, 412) to build it on.

No new Critical, High or Medium. Nothing found in already-released code.

Code gate: FAIL

To pass (tests only, no product change expected):
1. `trust.rs :: acknowledging_never_touches_the_pin_file`: use `set_store`/`set_ack_store` on temp
   paths, pin one endpoint, then `check_login(other, ARD, Some(remember), true)` after an offer and
   `forget(other)`; assert the pin file's bytes are unchanged. Then point `set_ack_store` at a
   directory (unreadable) and assert a new pin still saves to the pin file.
2. `trust.rs :: forget_clears_identity_and_acknowledgement` (E-3): with the pin file path a
   directory, `forget` returns `Err` and the ack and offer are still gone from memory.
3. `mod.rs` or `secure.rs` (SEC-7): a server offering `[30, RA2_256]` whose RSA-AES login fails
   (pinned key, security result 1); assert the error is a login failure, not a marker, and the
   bytes the client sent contain no `30` type byte.

## Code recheck (2026-12-15)

Same uncommitted tree. Read: `trust.rs` `forget`/`forget_in` (216-233), `check_login`/
`check_login_in` (335-367) and the two tests; `secure.rs` `serve_rsa` (442-494) and
`failed_rsa_aes_login_never_falls_back_to_ard` (497-550); `main.ts:544`. `cargo test --lib`:
49 passed, 0 failed.

- The refactor only moves the bodies: the public `check_login` and `forget` take the global lock and
  delegate, so the logic is unchanged (E-1's `tailnet &&`, one-shot offer removal, clearing before
  saving). The `_in` functions are private, so tests use them and the webview can't.
- Required test 1 (SEC-5) **done**. `acknowledging_never_touches_the_pin_file` now remembers a login
  through `check_login_in` (offer, then `remember` on the tailnet) and `forget_in` with real temp
  files. It asserts the ack file gains and then loses the endpoint while the pin file's bytes stay
  identical. With the ack file path a folder, a remembered `Go` still returns a grant and a new pin
  still saves.
- Required test 2 (E-3) **done**. A private store whose pin file is a folder: `forget_in` returns
  `Err`, and pin, ack and offer are all gone from memory.
- Required test 3 (SEC-7) **done**. Through `start_on` with `[30, RA2]`, the first attempt stops at
  the key question (`MARKER`, type `RA2` chosen). With the key approved, the full RSA-AES exchange
  runs and the server refuses: the error is exactly "Login failed: Authentication failed" (not a
  marker, so `withTrust` rethrows and doesn't retry) and the only type chosen was `RA2`.
- Low note closed. `lastConnect.login` is now only what the last successful connect answered, so
  Reconnect answers by itself only right after a connect that the person approved.

Conditions: SEC-1 to SEC-7 all **Met** in code and covered by the tests named above and in the code
review. Residuals as recorded in W-03: E-2 (carrier-grade NAT), F-6 (remembered name), F-5
(Reconnect within one tab). F-3 expiry still optional, with no exposure today.

Code gate: PASS
