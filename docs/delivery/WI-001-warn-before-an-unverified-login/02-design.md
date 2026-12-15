# WI-001 Design: Warn before an unverified login

Gate: READY
Architecture change: NO (a second marker and a second small app-data file next to the existing
trust store; no new command, capability, plugin or IPC channel. Decision recorded in ADR-001.)

## Summary of the design

Rust decides and enforces, exactly as `trust.rs` does for encrypted logins. In `rfb::handshake`,
once the login kind is chosen and before the security-type byte is written (3.7+) or anything is
read past the imposed type (3.3), an ARD (30) or VNC-password (2) login to an endpoint that is not
acknowledged stops with a new error `UNVERIFIED_LOGIN {json}`. Rust records what it offered
(endpoint + login kind) in memory. The app shows the warning; "Connect anyway" reconnects with
`ConnectOptions.unverified = { login, remember }`, which Rust honours only if it matches what it
offered for that endpoint and the server again picks that kind (one-shot, like `offered` today).
"Remember" writes the acknowledgement to a new file `unverified-logins.json`;
`trusted-servers.json` is untouched. Forget server identity clears both. RSA-AES moves ahead of ARD
when a password is entered (FR-7). Q1-Q3 / A1-A6 stand; no technical reason against them was found
(one caveat on A2 under Failure).

## Alternatives considered

- **Store acknowledgements in `trusted-servers.json`** (e.g. new `Kind::Ard`/`Kind::Vnc` pins).
  Rejected: changes the meaning of a pin (pinned endpoints refuse ARD/VNC, `secure.rs` matches on
  `Kind`), breaks NFR-2, and a downgraded older Glance reading such a file would fail to parse it
  and set it aside as damaged, losing real pins. A separate file keeps the two concepts and their
  failure modes apart.
- **Reuse `UNTRUSTED_SERVER` with a new `kind`.** Rejected: `Untrusted` carries a fingerprint, the
  app's `untrustedFrom` would have to loosen its check, and `Kind` is the stored pin type. A second
  marker is one more string to scrub, which `read_reason` does in one place.
- **Rust-side per-tab grant for Reconnect (FR-9)** keyed by `window:sid`. Rejected for now: needs
  the session label plumbed into `rfb::start` and its own lifetime rules. Instead Reconnect does a
  normal attempt, gets the marker, and the tab answers it with the approval it already holds (one
  extra TCP connect that sends only the version). Rust still accepts only what it offered.
- **Ask before connecting at all** (UI only, from the saved OS/port). Rejected: the login kind is
  only known from the server's type list; the trust rule says Rust decides.

## Components and files

| Component | File (file:line) | Change |
|---|---|---|
| Login rule, marker, store | `src-tauri/src/rfb/trust.rs` | Add `Login {Ard, Vnc}`, `Unverified {endpoint, login}` + `LOGIN_MARKER = "UNVERIFIED_LOGIN "` (Display like `Untrusted`, 45-59), `Proceed {login, remember}`, pure `decide_login`, `check_login`, `set_ack_store`, `ack_for_test`; `Store` (97-104) gains `acks`, `acks_file`, `offered_login`; `load`/`save` (126-163) made generic over the map type, same atomic write and damaged/unreadable rules; `forget` (202) also clears acks and the pending offer. |
| Handshake | `src-tauri/src/rfb/mod.rs:184-212` | Reorder preference: RA2_256, RA2 (password entered) before ARD (username set). After `chosen` is decided and before `w.write_all(&[chosen])` (204), call `trust::check_login` for 30/2. 3.3 branch (209): same check for imposed type 2 before returning it. |
| Options | `src-tauri/src/rfb/mod.rs:44-57` | `ConnectOptions.unverified: Option<trust::Proceed>` (`#[serde(default)]`). |
| Reason scrub | `src-tauri/src/rfb/mod.rs:264-268` | `read_reason` removes both `MARKER` and `LOGIN_MARKER` words. |
| Setup / forget | `src-tauri/src/lib.rs:352`, `:317-323` | `rfb::trust::set_ack_store(dir.join("unverified-logins.json"))`; forget command unchanged in signature, now clears both via `trust::forget`. |
| Connect flow | `src/main.ts:1190-1240` | `Unverified` type, `LOGIN_MARKER`, strict `unverifiedFrom` (mirrors `untrustedFrom` 1204-1213: must start with the marker, `login` must be `ard`/`vnc`). `withTrust` handles both markers in one bounded loop (3 attempts) and passes `unverified` to `startSession`. |
| Session start | `src/main.ts:525-540` | `startSession(..., trust?, unverified?)` sends `unverified ?? null`; `lastConnect` records the approved `login` (not `remember`). |
| Reconnect | `src/main.ts:1176-1186` | Passes `tab.lastConnect.unverified` so a marker for the same endpoint and login is answered without the dialog (`remember: false`); a different login kind shows the dialog. |
| Warning dialog | `index.html` after 444; `src/main.ts` new `askUnverified` | New `<dialog id="unverified">` reusing `dlg-head`/`dlg-icon`/`dlg-actions` classes, inline warning SVG, a checkbox "Don't warn me again for this machine" (unticked), buttons "Don't connect" (focused) and "Connect anyway". `#trust`/`askTrust` untouched (SEC-01 must not change). |
| Login submit | `src/main.ts:419-447` | No structural change: declining throws `"Not connected: your password wasn't sent."` from `withTrust`, before prefs/password are saved (430-440). |
| Forget wording | `src/main.ts:1479` | Message also mentions the warning returning. |

## Interfaces and data

**Command `connect`** (unchanged name, no capability change). `opts` gains
`unverified: { login: "ard" | "vnc", remember: boolean } | null`. Rust validates by type (serde
rejects any other `login`) and by state: it counts only if `offered_login[endpoint] == login` and the
server's chosen kind is that login. An unknown field shape fails deserialisation as today.

**Rule (pure, tested on its own):**

```rust
pub enum LoginDecision { Go, GoAndRemember, Ask }
pub fn decide_login(acked: bool, login: Login, offered: Option<Login>, p: Option<&Proceed>) -> LoginDecision
// acked                                         -> Go
// p.login == login && offered == Some(login)    -> Go / GoAndRemember (p.remember)
// otherwise                                     -> Ask
```

`check_login(endpoint, login, p)`: on `Ask` records `offered_login[endpoint] = login` and returns
`Err(Unverified)`; on `Go*` removes the offer (one-shot), and on `GoAndRemember` inserts the ack and
saves. `acked` means `acks[endpoint]` contains `login`. Only called when the endpoint is not pinned
(pinned endpoints already refuse 30/2 at `mod.rs:170-180`).

**Error to the app:** `UNVERIFIED_LOGIN {"endpoint":"host:port","login":"ard"}`, only ever at the
start of the error string, produced only by `Unverified`'s `Display`. `start_on` adds no context
around handshake errors, so `format!("{e:#}")` (lib.rs:182) keeps it first.

**New file** `<app data>/unverified-logins.json`, written atomically like `trusted-servers.json`:

```json
{ "mac.example:5900": { "ard": 1765800000 } }
```

`HashMap<String, HashMap<Login, u64>>` (endpoint as `trust::endpoint`, value = seconds since 1970
when acknowledged). Missing: empty (warn). Damaged: renamed to `.json.damaged`, empty (warn).
Unreadable: empty in memory, never overwritten this run (warn; a ticked box lasts until quit).
`trusted-servers.json`: shape, path and contents unchanged; `glance.hosts` unchanged; no migration.
No password or username is stored in either file.

## Failure, limits and recovery

- **No socket held while the person decides.** Rust returns the marker and the connection is
  dropped (the error path drops `rd`/`w`); the dialog waits in the UI with nothing open, so no new
  timeout is needed. Existing 10 s connect and 45 s handshake bounds are unchanged.
- **Window closed mid-dialog**: the offer stays in memory (one entry per endpoint, overwritten or
  removed by the next attempt or by forget); nothing was sent.
- **Server changes its offer between attempts** (ARD, then VNC on the retry, or an encrypted type):
  the approval doesn't match, Rust asks again with the new kind; the app's loop stops after 3
  attempts with "Not connected: this server keeps changing how it logs in."
- **Two tabs to the same endpoint at once**: the single offer slot holds the same kind; worst case
  one tab is asked twice. Never sends without a matching offer.
- **Ack can't be saved**: the connection still goes ahead (the person chose), remembered until quit,
  logged to stderr without credentials, as `trust::check` does.
- **Garbage from the server**: reasons are scrubbed of both markers; a server can't choose a login
  for us on 3.7+, and on 3.3 an imposed type 2 is checked the same way.
- **A2 caveat (not a reason against it):** with RSA-AES now first, a server whose RSA-AES password
  differs from the ARD one fails with "Login failed" and there is no automatic fall back to ARD
  (a fallback after failure would be a downgrade path). macOS's own server doesn't offer RSA-AES,
  so ordinary Macs are unaffected.

## Platforms

Identical on Windows, macOS, Linux, Android and iOS: pure Rust and TypeScript, no `cfg` gates, app
data dir from Tauri as today. The dialog must work with touch (checkbox label is a tap target) and
keyboard. CI runs the Rust tests on all build targets; the UI is proven only in the browser preview
(no TS test runner, QA-01). Real-machine: Windows client against a Mac (ARD) and a VNC-password
server; other clients untested unless named.

## Test plan

| Test (file :: name) | Proves | Acceptance criterion |
|---|---|---|
| `rfb/trust.rs :: login_decisions` | Pure rule: acked goes; approval only for the offered kind; remember flag honoured | FR-3, FR-5 |
| `rfb/trust.rs :: login_approval_counts_only_for_what_glance_offered` | Made-up approval (no offer, other kind, reused after use) is refused; offered one goes once | FR-3 |
| `rfb/trust.rs :: acknowledgement_round_trips_per_endpoint_and_kind` | Saved ack survives reload; other port, host, kind still asks | FR-5, NFR-2 |
| `rfb/trust.rs :: damaged_or_unreadable_ack_file_acknowledges_nothing` | Damaged file set aside and empty; unreadable not overwritten; missing = warn | NFR-1, NFR-2 |
| `rfb/trust.rs :: forget_clears_identity_and_acknowledgement` | After `forget`, ack and pending offer are gone | FR-6 |
| `rfb/trust.rs :: the_file_round_trips_and_a_damaged_one_trusts_nothing` (existing, unchanged assertions) | `trusted-servers.json` shape unchanged | NFR-2 |
| `rfb/mod.rs :: unverified_login_sends_nothing` | ARD 3.889 `[30]`, VNC 3.8 `[2]`, VNC 3.3 type 2: error starts with `LOGIN_MARKER`, server received only `RFB 003.00x\n` (no type byte) | FR-1 |
| `rfb/mod.rs :: connect_anyway_sends_only_for_offered_kind` | After the offer, `Proceed{ard}` against `[30]` writes 30 and the ARD reply; `Proceed{ard}` against `[2]` asks again, nothing sent | FR-3 |
| `rfb/mod.rs :: encrypted_login_preferred_over_ard` | `[30, RA2]` and `[30, RA2_256]` with username and password: first byte after the version is the RSA-AES type | FR-7 |
| `rfb/mod.rs :: none_login_never_warns` | `[1]`: no marker, type 1 written | FR-8 |
| `rfb/mod.rs :: pinned_server_refuses_downgrade` (existing) | Pinned servers still refuse 30/2/1 | FR-8, must-not-change |
| `rfb/mod.rs :: server_reasons_cannot_carry_the_trust_marker` (extended) | A refusal reason containing `UNVERIFIED_LOGIN {...}` comes out scrubbed and not at the start | NFR-1 |
| `rfb/mod.rs :: session_against_fake_ard_server` (existing) | ARD still works end to end; the test acknowledges its endpoint first with `trust::ack_for_test` (a needed precondition, not a weakened assertion) | must-not-change |

`handshake_against` gains an `opts` parameter (or a builder) so tests can set `unverified` and
username/password; endpoints in tests use distinct host names since the store is process-global.

**Browser preview (mocked `connect`):** ARD and VNC variants of the dialog in System/Light/Dark;
focus on "Don't connect", Escape declines, Tab order, touch-size targets; decline shows the FR-4
message and no `save_password`/`forget_password`/prefs write; ticked box sends `remember: true`;
overlay Reconnect answers silently for the same login, shows the dialog for a different one; a
mocked error `"Server refused the connection: UNVERIFIED_LOGIN {...}"` shows as plain text.
**Real machine (Windows client):** Mac with ARD and a VNC-password server: warn, decline, connect
anyway, tick and restart Glance (silent), Forget server identity (warns again).

## Implementation plan

1. **Riskiest first: the Rust stop and its approval binding.** `trust.rs` rule, `check_login`,
   offer bookkeeping, marker; call sites in `handshake` for both the 3.7+ and 3.3 branches, before
   the type byte; `read_reason` scrub. Tests: `unverified_login_sends_nothing`,
   `connect_anyway_sends_only_for_offered_kind`, the extended marker test. Ask for the security
   review of this step before going on.
2. Preference reorder (FR-7) and its test; fix `session_against_fake_ard_server` precondition.
3. Ack file: generic `load`/`save`, `set_ack_store`, `forget`; file tests; `lib.rs` setup line.
4. UI: dialog markup, `askUnverified`, `unverifiedFrom`, `withTrust` loop, `startSession` and
   Reconnect plumbing, forget message. Browser preview.
5. `cargo clippy --all-targets`, `cargo test --lib`, `npm run typecheck`, real-machine checks.

## Traceability

| Requirement | Satisfied by |
|---|---|
| FR-1 | `check_login` before the type byte in `handshake` (3.7+ and 3.3); `unverified_login_sends_nothing` |
| FR-2 | `#unverified` dialog + `askUnverified` text from `endpoint`/`login`; preview |
| FR-3 | `offered_login` one-shot binding, `decide_login`; trust + handshake tests |
| FR-4 | `withTrust` throws before prefs/password save; preview |
| FR-5 | `Proceed.remember`, `unverified-logins.json`; round-trip test |
| FR-6 | `trust::forget` clears acks; forget test |
| FR-7 | preference reorder at `mod.rs:185-192`; `encrypted_login_preferred_over_ard` |
| FR-8 | check only for 30/2 and unpinned; `none_login_never_warns`, existing downgrade test |
| FR-9 | Reconnect re-answers with `lastConnect.unverified`; Rust still requires its own offer; preview. Future CORE-05 must not pass `unverified` (noted in ADR-001) |
| NFR-1 | marker only from `Display`, `read_reason` scrub, strict `unverifiedFrom`, damaged file = empty |
| NFR-2 | separate file; `trusted-servers.json` untouched; missing file = warn |
| NFR-3 | dialog uses existing classes/tokens, inline SVG; preview in three themes, keyboard, touch |

## For the security review

- **Look first:** `rfb/mod.rs` `handshake` insertion points (before line 204 and the 3.3 arm at
  209) and `trust::check_login`/`decide_login`: is any path to `auth::vnc_response` or
  `auth::ard_response` reachable without `Go`? Is the offer truly one-shot and per endpoint+kind?
- **New input from outside:** none from the network beyond the existing type list; the marker is
  Rust-made. Check `read_reason` covers every place server text reaches an error string.
- **Webview to Rust:** `opts.unverified` (serde-typed). The webview answering on Reconnect is
  trusted UI behaviour, as `withTrust` already is; Rust's offer check stops made-up approvals.
- **Stored data:** `unverified-logins.json` (endpoints and timestamps, no secrets); damaged or
  unreadable means warn.
- **Accepted residual risk (A1/A6):** a remembered endpoint is silent if a different server later
  answers there, mainly non-tailnet addresses. Update THREAT-MODEL W-03 accordingly.

## For the UX review

- New dialog `#unverified`: title, machine name and `host[:port]`, body saying a macOS password
  (ARD) or a VNC password (type 2) would be sent, that Glance can't confirm the server is that
  machine and nothing has been sent yet; checkbox "Don't warn me again for this machine"
  (unticked); "Don't connect" (focused, Escape) and "Connect anyway". Wording is the UX reviewer's.
- Login dialog error after declining: "Not connected: your password wasn't sent."
- New loop-limit message: "Not connected: this server keeps changing how it logs in."
- Forget server identity confirmation mentions the warning coming back.
- Overlay Reconnect: no dialog when the tab already approved the same login.
