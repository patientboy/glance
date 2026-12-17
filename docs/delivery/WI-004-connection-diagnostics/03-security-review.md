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
