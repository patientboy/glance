# WI-004 Security review: Connection diagnostics

Gate: PASS WITH CONDITIONS

Mode: design, 2026-12-16. Read 00-02, ADR-004, ADR-003, THREAT-MODEL, WI-003's review; code:
`lib.rs`, `rfb/mod.rs` (`FailKind`, `start`, `handshake`, `read_reason`), `rfb/io.rs`,
`rfb/trust.rs` (store, `pinned`, `check`, `carriage`), `tailscale.rs`, `share.rs` (accept path),
`src/main.ts` (DOM sinks), `tauri.conf.json`, `capabilities/`.

## What the design leans on, checked

- **`trust::pinned` is read-only.** It reads the in-memory `Store` under its mutex
  (`trust.rs:151`); files are loaded once in `setup` (`set_store`, `set_ack_store`) and `load`'s
  rename-aside of a damaged file happens only there. Holds. But `trust::check` and
  `check_login` mutate the in-memory `offered` / `offered_login` maps that make an approval count
  only for what Rust showed; the NFR-2 test (files and mtime) would not see that (F-3).
- **The fixed-path CLI exists.** `tailscale_exe_fixed()` (`tailscale.rs:37`) never falls back to
  `PATH` (R-1 closed for this call). `self_status` uses `cmd.output()`, which reads stdout without
  a bound: the design's 8 MiB cap needs a piped child and `take`, not a copy of `self_status` (F-6).
- **`carriage` never passes S2 on the range alone.** Desktop needs `running` and the local
  address in `Self.TailscaleIPs` (canonical compare); `mobile` never returns `Confirmed`
  (`trust.rs:361-380`). Holds (FR-5, E-2). Note: on a phone with a non-100.x local address it
  returns `NotCarried`, which the design must map to cantCheck, not failed (FR-5 wording).
- **The page can already reach any host and port.** `probe` (`lib.rs:686`) connects to any
  `host:port` with no validation or rate limit; `connect` likewise. `diagnose` does not widen
  network reach (F-8).
- **No CSP.** `tauri.conf.json` has `"csp": null` and the page holds `get_saved_password`: any
  HTML injection in the page is credential theft. Today server text goes to the DOM by
  `textContent` (`showLoginError`, `toast`); the design adds a new place server text is shown and
  says nothing about how (F-2).
- **Glance's own sharing server asks before it says hello.** `share.rs:215-228` runs `whois` and
  the approval prompt before `serve` sends `RFB 003.008`; the ask is not withdrawn when the socket
  closes (F-9).
- **`Tabs` is unreachable from `diag`.** The new registry sits beside it; `prior` only changes
  wording. Holds if `diag` never calls `after_failure` / `forget_endpoint` (SEC-10).

## What this change exposes

| Flow | Crosses | New? | STRIDE |
|---|---|---|---|
| Page → `diagnose{run, host, port, usernameSet, prior}` | B4 | Yes | **E/D**: network reach and load from the page (F-7, F-8); `prior` forging wording only |
| Rust → server: 12 bytes out, hello + types + ≤1 KiB reason in | B1 | Yes | **D/T**: malformed, huge or slow replies (F-5); server text to screen and export (F-1, F-2) |
| Rust → `tailscale status --json` (full, peers) | B4 (process) | Yes | **I/D**: tailnet names, `CurAddr`, LAN addresses in memory; output size (F-6) |
| `Report` / `StageEvent` → page; `export` → clipboard | B4 → outside | Yes | **I**: names, addresses, fingerprints leaving the machine (F-1, F-10) |
| Reads of the pin store | Rust memory | Yes | **T/E**: approval state changed by a check (F-3); identity overstated (F-4) |

## Vectors

| Vector | Touched? | Attack considered | Severity | Answered by the design? |
|---|---|---|---|---|
| Hostile servers | Touched | Huge reason length, 3.3 type > 255, trickled bytes, garbage hello, never answering | Low (F-5) | Mostly: fixed reads and timeouts; absolute deadline and no-write-before-hello to state |
| Server identity | Touched (read) | Check writing pins/acks or the in-memory `offered` maps; "Passed" read as "verified" before a changed-key prompt | Low (F-3, F-4) | Files yes; memory and wording no |
| Credentials | Touched (by absence) | Probe sending a type choice, username or anything derived | — | Yes: input has no credential field; probe writes only the version (NFR-1 test) |
| Who connects to this computer | Touched (indirect) | A check against a Glance sharing host raises a consent prompt for a viewer who isn't coming | Low (F-9) | No; residual |
| Webview to native | Touched | Port scanning, banner grabbing, localhost/LAN, DNS rebinding, concurrency, cancel leaks | Low (F-7, F-8) | Mostly; resolver threads outlive cancel |
| Local privilege | Not touched | No elevation, firewall or sign-in change | — | — |
| Wake relay and Taildrop | Not touched | "Try Wake" is a link to the existing flow; no `wake.rs` change | — | — |
| Updates and supply chain | Not touched | No new crate (date code hand-written), no CI change | — | — |
| Logs and privacy | **Touched (core)** | Names, tailnet, IPs, `CurAddr`, LAN, fingerprints in export or webview; free server text; HTML into the page | **Medium** (F-1, F-2), Low (F-10) | Typed `Report` yes; `ServerText` and rendering partly |

## Findings

### F-1 `ServerText::clean` is a scrubber, and fails open (Medium)
Attack: the typed `Report` closes every channel except the server's words, which reach both the
screen and the export. A VNC server's refusal text (or anything answering at the address) can hold
`from 100.101.102.103.` or `[fd7a:115c:a1e0::5]:5900` or `host.tail1234.ts.net,` (tokens with
punctuation do not "parse as an IP" or "end with .ts.net"), the Mac's Bonjour name
(`Bens-MacBook-Pro.local`), an email, or another peer's name: none are in `Known`. `char::is_control`
is category Cc only: U+2028/2029 (line breaks in many viewers), U+200B-200F, U+061C, U+2060-2064,
U+FEFF and tag characters U+E0000-E007F survive; a server can then forge lines such as
`S8 Server identity: passed (remembered)` inside the export a helper reads, or hide text. Dropping
invisibles *after* the marker replace can re-form `UNTRUSTED_SERVER`.
Impact: private names or addresses in text people paste to support; a misleading export. The
person sees the text before copying, so Medium, not High.
Fix: (1) order: lossy decode → drop Cc, Cf (the list above, plus U+00AD, U+180E, U+FFF9-FFFB) and
U+E0000-E007F → map every `is_whitespace` to one space → remove markers (non-empty replacement) →
names → addresses → truncate; (2) addresses found by scanning for IPv4 dotted quads and IPv6
hex-colon runs (with `[..]`, `%zone`, `:port`, `/prefix`) anywhere, not by whitespace tokens;
(3) beyond `Known`, replace any `label.label` DNS-like run and any `x@y` with "a name"; (4) `Known`
names matched char-wise case-insensitively without byte-index reuse after `to_lowercase`
(non-ASCII `HostName` must not panic), empty names skipped; (5) in the export the line is
prefixed `Server said (not checked for names):`, quoted, on one line.
Test: `diag.rs :: server_text_cleaning` (each case above, a reassembling marker
`UNTRUSTED\u{200B}_SERVER`, a non-ASCII host name, 1 KiB of combining marks; asserts output,
no panic, ≤ 200 chars, no `\n`/U+2028).

### F-2 Server text into a page with no CSP (Medium; Critical if built wrong)
Attack: a server puts `<img src=x onerror=...>` in its refusal reason; if the stage list renders
`reason` with `innerHTML` or a template string, script runs in the webview, which can call
`get_saved_password` and `connect` (`csp: null`).
Impact: every saved password. The design is silent on rendering, and `main.ts` already uses
`innerHTML` for tab and icon markup.
Fix: `reason` (and any `data` field) reaches the DOM only through `textContent` /
`createTextNode`; `diagnose.ts` uses no `innerHTML`, `insertAdjacentHTML` or `outerHTML` except
for its own constant SVG glyphs. Adding a CSP is a separate item (B4 open risk).
Test: browser preview with a mocked reason `<img src=x onerror="window.__x=1">` (asserts the text
shows literally and `window.__x` is unset); code review greps `diagnose.ts`.

### F-3 The NFR-2 test misses in-memory approval state (Low)
Attack: an implementation that reuses `trust::check`, `check_login` or `weak_login_grant` would
overwrite `offered` / `offered_login` (or, through `check` with an approval, pin), so an open trust
prompt's approval no longer matches, or matches what the check saw at a different address.
Fix: `diag.rs` and `probe.rs` call only `trust::pinned`, `trust::endpoint`, `trust::carriage`,
`trust::is_tailnet`, `parse_self_status` and the marker constants.
Test: `diag.rs :: trust_state_unchanged`: files and mtime unchanged (as designed) **and** after a
connect leaves an `untrusted` offer for fingerprint A, a diagnose run against a fake offering B,
then `trust::check(endpoint, kind, A, Some(A))` still returns `Approved`.

### F-4 S8 "Passed: remembered" overstates identity (Low)
Attack: the check never reads the key or certificate (Q6), so whatever answers and offers
RSA-AES gets a tick under "Server identity". The person then connects, sees the changed-identity
prompt, and approves because "the check said identity passed".
Fix: pinned and a matching type offered → **info** `remembered` ("A remembered identity; the check
doesn't re-check it"), never passed, never "verified". S8 can only be info or failed.
Test: `diag.rs :: evaluate_rows` S8 cases assert no `passed` result.

### F-5 Probe bounds (Low)
Fix, all in `probe.rs`: no byte written unless all 12 hello bytes match `RFB ddd.ddd\n`; one
absolute deadline for S6-S7 and close (not per-read timeouts a trickling server can renew); reason
length read as `u32` and at most 1 KiB read, never `vec![0; len]`; a 3.3 type > 255 is
`noneSupported` with the number kept as `u32` (never `as u8`: 286 must not read as 30); `notVnc` and
`closedBeforeHello` carry no bytes from the server. No ClientInit is sent, so a probe never kicks an
existing viewer off a non-shared server (good).
Tests: `probe.rs :: no_bytes_to_non_rfb` (`SSH-2.0-x\r\n` hello; fake receives zero bytes),
`trickle_hits_deadline` (1 byte per 900 ms; ends by 5 s), `huge_reason_length` (`u32::MAX`, 10 bytes,
then silence: bounded time and allocation), `rfb33_type_over_255`, and the designed
`bytes_sent_are_only_the_version`.

### F-6 CLI output cap and child handling (Low)
Fix: `status_full` spawns with `stdout(piped)`, `stdin`/`stderr` null, reads through
`take(8 MiB + 1)`; more than 8 MiB → kill and cantCheck; wait bounded by the same 5 s;
`kill_on_drop`. `parse_status` keeps only booleans, parsed IPs, `Online`/`Expired`, "`CurAddr`
non-empty" and the region code; names go only into `Known`.
Test: `tailscale.rs :: read_capped` (pure reader over a 9 MiB fake → `None`), `status_args_fixed`.

### F-7 Cancelled runs leave resolver threads (Low)
Attack: the page starts and cancels runs against a slow-resolving name in a loop; each dropped
`lookup_host` leaves a blocking-pool thread for the OS resolver timeout, and the 4-run cap counts
only live futures. The blocking pool is shared with `connect`'s lookups.
Fix: do the lookup in our own `spawn_blocking` holding a permit from a 4-slot semaphore; a run that
can't get one returns `busy`. Registry keyed by `window label:run` (as `key_for`), so
`diagnose_cancel` from one window can't end another's; `Destroyed` drops the window's runs.
Test: `diag.rs :: runs_capped_including_resolvers` (fake resolver that blocks; 5th start is `busy`
until a resolver returns, even after cancel); `lib.rs :: diagnose_cancel_scoped_to_window`.

### F-8 Network reach from the page: no new primitive (Low, accepted)
A compromised page could aim `diagnose` at any host and port, including `localhost` and the LAN
(FR-6 needs both). It gains nothing over `probe` (any target, unvalidated, unlimited) and `connect`:
it writes only the fixed 12 bytes and only to something that first sent a valid RFB hello (not a
write primitive against HTTP, SMTP or Redis), and returns codes, an RFB version, type numbers and
cleaned text, never raw bytes (not a banner grabber for non-VNC services). DNS rebinding: one
resolution, first address (D3), and all S2/S3/S8 evidence must come from that socket's
`peer_addr`/`local_addr`, never a second lookup (SEC-6). Restricting `diagnose` alone would not
reduce exposure while `probe` is open; recorded in B4.

### F-9 A check against a Glance sharing host raises a consent prompt (Low, residual)
`share.rs` asks the owner before the hello and doesn't withdraw the ask when the socket closes, so
an automatic check (FR-1) from a non-owner device shows "X wants to see your screen" for a viewer
who has left; "Deny" also lists the address for `DENIED_FOR`. No screen is sent (no ClientInit).
Follow-up outside this item: `share.rs` withdraws an ask when the peer closes. Recorded in B2.

### F-10 Relay region code (Low, accepted Q3)
`^[a-z0-9]{1,8}$` admits a custom DERP region code an admin chose (`acmehq`). Accepted: coarse,
shown before copying.

### D1-D4
- **D1** (no earlier login reason in the export): agreed; it keeps `connect`'s raw message, which
  can hold the host and server text, out of the export.
- **D2** (one CLI snapshot): agreed; one bounded process.
- **D3** (one TCP to the first address): agreed; fewer connections, and evidence from that socket.
- **D4** (S1-S3 failure → no TCP): agreed, and safer: with Tailscale stopped, a 100.x address
  follows the default route (the WI-003 F-1 network), so nothing is sent there at all.

## Conditions for the build

SEC-1 `ServerText::clean` as F-1 (order, invisibles, address scan, DNS-like and email runs,
char-wise names, export label). (test: `diag.rs :: server_text_cleaning`)
SEC-2 Leak test against the typed output, not the cleaner: plant host `secret-host.example-tail.ts.net`, tailnet `example-tail.ts.net`, self
name, peer `HostName`, `CurAddr` 203.0.113.7:41641, LAN 192.168.1.20 and a fingerprint in the pin
store; serialise **every `StageEvent`, the `Report` JSON and `export`**; assert none appear (host only
as "machine"), first with no server text, then with a reason holding them all. (test:
`diag.rs :: report_has_no_private_values`, extends `export_has_no_secrets`)
SEC-3 Server text and `data` reach the DOM only via `textContent`; no HTML sinks in `diagnose.ts`;
"Copy" copies exactly `Report.export`, nothing appended by the page. (test: preview with an HTML
reason, F-2)
SEC-4 Trust state, files and memory, unchanged; only the read functions in F-3 used. (test:
`diag.rs :: trust_state_unchanged`)
SEC-5 S8 never `passed`. (test: `evaluate_rows` S8 cases)
SEC-6 Probe bounds and evidence from the one socket. (tests: F-5 list; `one_connection` also
asserts S3 matched on the connected `peer_addr`)
SEC-7 CLI: fixed path and args, piped with cap, kill on cap/timeout. (tests: `read_capped`,
`status_args_fixed`)
SEC-8 Run limits include resolver threads; cancel scoped to window. (tests: F-7)
SEC-9 No `eprintln!`/`println!`/`dbg!` in `diag.rs`/`probe.rs`, no `console.*` of results in
`diagnose.ts`; `DiagInput` has no `String` but `host`. (code review)
SEC-10 `diag` never touches `Tabs` and `prior` never reaches `after_failure`/`forget_endpoint`.
(test: `lib.rs :: diagnose_leaves_tabs`, with `prior: tampered` and `loginFailed`)

## Threat model updated

B1: the diagnostic probe (writes only the version after a valid hello; bounded reads; cleaned
server text). B2: F-9 residual. B4: `diagnose` / `diagnose_cancel`, the full-status CLI call, page
network reach through `probe`/`connect`/`diagnose`, and `csp: null` as an open risk. Review log
line added.

## Code review

Mode: code, 2026-12-16, commit `e89cfcb` (`git diff bbe8acc e89cfcb`). Read `probe.rs` in full;
`diag.rs` (types, `Ask`, `RealEnv`, `parse_status`, `find`, S8 rules, cleaner, `gather`, `run`,
`export_text`, `Registry`, `diagnose`, security tests); `tailscale.rs` `status_full`/`read_capped`;
`lib.rs` commands, `Destroyed`, tests; `diagui.ts` render/copy; new `main.ts` sinks; `index.html`.
Ran `cargo test --lib`: 107 passed, 0 failed. `npm run test:diagnose`: 15 passed, 0 failed.

### Conditions

| | Verdict | Code | Test (ran, passing) |
|---|---|---|---|
| SEC-1 | Met | `diag.rs:1002-1033` order: lossy decode → drop Cc and `invisible` (`:892`, incl. U+00AD, U+061C, U+180E, U+200B-200F, bidi, U+2060-2064, U+FEFF, U+FFF9-FFFB, tags) → all `is_whitespace` (U+2028/2029) to one space → markers looped out → names (char-wise `fold`, `:857-890`) → address scan (`:905-956`) → e-mail/DNS runs → 200 chars | `server_text_cleaning`, `probe::refusal_reason_cleaned` |
| SEC-2 | Met | `Data`/`TargetInfo`/`Report` (`diag.rs:197-262`) carry only codes, numbers, `AddrClass`, `trust::Kind`, `Region`, cleaned `reason`; `parse_status` drops `CurAddr` value (`:444`); export from typed fields only, `reason` never written (`:1231-1298`, owner's decision) | `report_has_no_private_values` (every event, `Report` JSON, export; with and without a planted reason), `export_format` |
| SEC-3 | Met | `diagui.ts:290` `textContent`; no HTML sink in `diagui.ts`/`diagnose.ts`; the one new `innerHTML` (`main.ts:2539`) is `iconFor`'s constant SVG; `announcement` excludes server text; copy = `Report.export` exactly (`diagui.ts:359`) | `diagnose.test.mjs` "wording never formats markup" (source grep) + recorded preview with `<img onerror>` reason |
| SEC-4 | Met | only `trust::pinned`/`endpoint`/`carriage` (`diag.rs:1141,1152`) | `trust_state_unchanged` (memory incl. `offered`/`offered_login`, approvals still accepted), `trust_readers_only`. Files: deviation 1 accepted (no writer is reachable) |
| SEC-5 | Met | `diag.rs:755-781`: S8 only Info/Failed/CantCheck | `evaluate_rows` (`assert_ne!(.., Passed)`) |
| SEC-6 | Met | `probe.rs:79-97` write only after `is_strict_hello`; one `timeout_at` deadline over every read, the write and the FIN; reason `u32` len, `min(1024)` alloc (`:132-145`); 3.3 type kept as `u32` (`:120`); `NotVnc`/`ClosedBeforeHello` carry no bytes; S2 from `conn.peer`/`conn.local` (`diag.rs:1141`), one lookup | `bytes_sent_are_only_the_version`, `no_bytes_to_non_rfb`, `trickle_hits_deadline`, `huge_reason_length`, `huge_reason_capped`, `rfb33_type_over_255`, `one_connection`, `cancel_drops_socket` |
| SEC-7 | Met | `tailscale.rs:77-110`: fixed path only, `STATUS_ARGS`, stdin/stderr null, stdout piped, `take(cap+1)`, `start_kill` on cap/error, `kill_on_drop` on timeout/cancel, no window; phones never spawn | `status_args_fixed`, `read_capped`, `read_capped_piped_child` |
| SEC-8 | Met | `Registry` semaphore of 4; the `Slot` moves into our own `spawn_blocking` (`diag.rs:354-362`); keys `window:run`; `diagnose_cancel` and `Destroyed` take the label from the webview (`lib.rs:801,882`) | `runs_capped_including_resolvers`, `same_endpoint_replaces_older_run`, `diagnose_cancel_scoped_to_window` |
| SEC-9 | Met | no print macros in `diag.rs`/`probe.rs`/`status_full`, no `console.*` in `diagui.ts`/`diagnose.ts` or new `main.ts` lines; `Ask` has one `String` | `trust_readers_only` bans the macros; grep |
| SEC-10 | Met | `diag` has no handle on `Tabs`; `prior` only feeds `evaluate`/export | `lib.rs :: diagnose_leaves_tabs` (gens, records, `sends`, `in_flight`) |

### Attacks tried (all held)

Non-RFB greetings (SSH, HTTP, SMTP, `RFB 003.008\r`): zero bytes written. `u32::MAX` reason
length: 1 KiB buffer, ends at deadline. 255 types: `vec![0; 255]` max. 3.3 type 286: stays 286.
Byte-per-90 ms drip, before and after hello: one absolute deadline ends it. Invalid UTF-8: lossy,
no panic; non-ASCII host names fold char-wise, no byte-index reuse. Reassembled
`UNTRUSTED\u{200B}_SERVER`: removed (invisibles dropped before markers). No ClientInit, no type
choice, nothing credential-derived; `diagnose` takes no credential. WI-003 records untouched.

### Findings (none blocking)

- **C-1 (Low).** `invisible()` omits some Cf characters (U+0600-0605, U+06DD, U+070F, U+08E2,
  U+110BD, U+13430-1343F, U+1D173-1D17A). Screen only now (one `textContent` element, whitespace
  collapsed, never exported), so no forged export lines; hardening: drop
  `GeneralCategory::Format` generally if a Unicode-table crate is ever added.
- **C-2 (Low).** `Known::add_whole` skips names under 3 chars, so a bare 2-letter peer name in a
  reason survives on screen (dotted forms are still caught by the DNS-run rule). Accepted: screen
  only, the server could say any name it knows anyway.
- **C-3 (Low, not security).** `Registry::begin` cancels an older same-endpoint run before
  taking a slot; if all 4 are held it returns `busy` with the older run already cancelled.
- **C-4 (doc).** THREAT-MODEL B1 says server text is "shown or exported only as cleaned
  `ServerText`"; since the owner's decision it is never exported. Should read "shown on screen
  only, as text, as cleaned `ServerText`; never in the export". The B4 WI-004 text is accurate.

Not touched, confirmed: no capability change, no new dependency, no `share.rs`/`wake.rs` change
(F-9 residual stays as recorded), CSP still `null` (B4 open risk, unchanged).

Verdict on `e89cfcb` (superseded by the recheck below): pass, wrongly; see the recheck.

## Code recheck (2026-12-16)

Commit `79f239b` (`git diff e89cfcb 79f239b`). `cargo test --lib`: 110 passed, 0 failed (incl.
`runs_capped_through_connect_and_probe`, `replacing_at_the_cap_is_not_busy`,
`runs_capped_including_resolvers`). `npm run test:diagnose`: 15 passed.

**Earlier miss.** The code review above marked SEC-8 met on `e89cfcb`. It was not: `gather`
moved the run's only `Slot` into `env.lookup`, so the place was released when the resolver
returned and any number of checks could then sit in connect and probe. I checked that the
resolver held the slot but not that the run kept it. The code reviewer found it (R-1).

### SEC-8 now

- **Fixed for distinct runs.** `begin` gives the slot to the `Entry` and the `Ticket`
  (`diag.rs:1349-1368`); `gather` gives the resolver a clone (`:1101`). The permit is released
  once, when the last `Arc` drops: the entry (finish, cancel, `end_window`, replacement), the
  run future (done, `whole` timeout, cancel `select!`) and the resolver thread. No run starts
  without a place. A refused start now cancels nothing (C-3 fixed). The tests prove it.
- **New gap (Low; SEC-8 not met).** A replacement takes over the old entry's `Arc`
  (`:1357-1360`), but the old run's resolver thread still holds a clone of that same `Arc`.
  Attack: script in the page calls `diagnose` again and again for one slow-resolving name in
  one window, with a new run id each time. Each call cancels the previous run and starts a new
  lookup thread on the same place. Blocked resolver threads are then limited only by tokio's
  blocking pool, which `connect` also uses for its lookups. That is F-7, back through
  replacement. No test covers it: `runs_capped_including_resolvers` uses distinct endpoints.
  **Fix:** reuse an old place only when that run has no resolver still running. For example,
  the resolver holds a token, and `begin` checks it under the lock. Otherwise take a free
  permit, or return `busy` without cancelling anything. **Test:**
  `diag.rs :: replacing_during_slow_lookup_is_capped`. With `Lookup::Blocks`, replace one
  endpoint's run 6 times. Assert that at most `MAX_RUNS` resolvers are blocked at once (a
  counter in the fake), that a later start is `busy`, and that places come back when the gate
  opens.

### C-1, C-4, rest of the diff

- **C-1 fixed.** The listed Cf characters were added to `invisible` (`:908-909`), plus U+110CD
  and U+1BCA0-1BCA3.
- **C-4 fixed.** B1 now says the text is "shown on screen as text and never in the export".
- **Rest of the diff.** The `Active` gate on `relayed`, the R-4 and R-6 changes to S6 and S7,
  and the dialog/card changes in `diagui.ts` and `main.ts` add no HTML sink, no logging and no
  new data to events or the export. S8 is untouched. SEC-1 to SEC-7, SEC-9 and SEC-10 still
  hold.

To pass: fix the replacement gap above and add `replacing_during_slow_lookup_is_capped`; nothing
else.

Verdict on `79f239b` (superseded by the second recheck below): fail.

## Second code recheck (2026-12-16)

Commit `257dddf` (`git diff 79f239b HEAD`). `cargo test --lib`: 111 passed, 0 failed.
`npm run test:diagnose`: 15 passed.

### SEC-8, every path (`diag.rs` `Place`, `Hold`, `Registry::begin`, `gather`)

A run's place is an `Arc<OwnedSemaphorePermit>`, plus a `resolving` token. The entry holds a
clone of the token, and the run hands its own to the resolver inside `Hold`. Nothing copies
the token after `begin`, so its count only goes down. Checking it under the lock is therefore
safe: a stale read only takes a fresh permit, which is the conservative side.

- **New run.** `begin` takes a free permit, or returns `busy` before anything is removed. The
  entry, the run and the resolver hold the place. The permit goes back once, when the last
  `Arc` drops.
- **Replace, lookup finished.** The token count is 1, so the new run takes over the old place
  and the old run is cancelled. There is never more than one live run and no resolver on that
  place (`replacing_at_the_cap_is_not_busy`).
- **Replace, lookup blocked.** The count is above 1 (the thread holds `Hold`, even after
  `limits.lookup` drops the join handle). The old place is not reused: the new run needs a free
  permit, or gets `busy` and nothing is cancelled. A blocked resolver keeps its own permit, so
  at most 4 threads.
- **`replacing_during_slow_lookup_is_capped` exercises this path.** It uses one window, one
  endpoint, new run ids and `Lookup::Blocks`. It asserts 4 lookups (not 6), at most 4 blocked
  at once, starts 5 and 6 `busy` with run 4 still live, and places freed when the gate opens.
  On `79f239b` this test would fail (6 lookups).
- **Cancel, window close, `whole` timeout, errors.** The entry is removed and the run future
  dropped. A failed or finished lookup drops `Hold`. A run cancelled before `gather` starts
  drops its `Place`: no resolver exists, and the place is reusable.
- **Shared-owner cancel (R-9, page).** `holders` is counted in `diagui.ts`/`main.ts`, and
  the last `releaseCheck` cancels. This is wording and lifetime only: the Rust cap above does
  not depend on the page.

### Rest of the diff

- **R-10.** `prior` passes through `priorFor` (`FAIL_KINDS` allowlist), and Rust deserializes
  it as `FailKind`. It only affects wording, never `Tabs` (SEC-10).
- **Front end.** No new HTML sink or `console.*`.
- **`evaluate`, cleaner, probe, CLI, export.** Unchanged.

SEC-1 to SEC-10 are all met. C-1, C-3 and C-4 stay fixed.

Code gate: PASS
