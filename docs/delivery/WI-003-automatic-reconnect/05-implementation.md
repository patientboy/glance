# WI-003 Implementation: Automatic reconnect

Gate: READY

Built to `02-design.md` revision 2, ADR-003, `03-security-review.md` (SEC-1 to SEC-10),
`04-ux-review.md` (UX-1 to UX-6) and the owner's decisions in `00-request.md`, on branch
`wi-003-automatic-reconnect`. Nothing committed. No new npm or Rust dependency, no new Tauri
command or capability, no stored-data change. Real-machine checks are still to do (see "Not tested
here"); no independent review has run yet.

## What was built, file by file

| File | Change |
|---|---|
| `src-tauri/src/rfb/mod.rs` | `FailKind` (16 kinds, wire bytes as designed, `retryable()`), `Failure {kind, message}`, `fail()`, `kind_of()` (Failure, then `Untrusted`, `Unverified`, then io kinds UnexpectedEof/ConnectionReset/ConnectionAborted/BrokenPipe/TimedOut/NotConnected → `dropped`, else `other`; never text). Every former `bail!`/`anyhow!` site in the handshake and session loop now returns a typed `Failure` (`unreachable`, `protocol`, `downgrade`, `refused`, `needsLogin`, `unverified`, `loginFailed`). `Phase {sent, accepted, tampered}`: `sent` set immediately before the type 2 / type 30 writes; `accepted` after a zero SecurityResult; `attempt_failure` maps anything between `sent` and `accepted` (including the timeout) to `loginFailed` ("The machine stopped answering after your password was sent." unless it already was a login failure). ClientInit/ServerInit moved inside the 45 s limit (`Limits`). `ConnectOptions`: `automatic` (serde default), `#[serde(skip)] resume`, hand-written `Debug` hiding password and username. `start` takes `OnEnd`, a `&dyn TailscaleProbe` and `Arc<Phase>`; TCP connect + Tailscale check share the 10 s; `tailnet_for` applies the carriage rule on automatic tries to in-range peers before any byte. `Session` gains `once` (the login of a one-time "Connect anyway") and `ended()`. Watchdog (`Liveness` 2 s tick / 12 s probe / 25 s silent): reader-side `select!` between `read_loop` and `watchdog`, at most one 1×1 non-incremental probe outstanding; at the end the reader aborts every other task of the session, calls `on_end(kind)`, then sends one `CLOSED`. `end_kind` replaces the text match ("The machine closed the connection." for `dropped`). |
| `src-tauri/src/rfb/trust.rs` | `decide_login(.., resumed)`, `check_login(.., tailnet, resume)`: `resumed = tailnet && resume == Some(login)` → Go, never remembers; `LoginGrant.once` marks an explicit answer. `SelfStatus`, `parse_self_status` (BackendState + Self.TailscaleIPs only; entries parsed as `IpAddr`, unparsable entries dropped; unexpected shape → `None`), `Carriage`, pure `carriage(peer, local, status, mobile)` comparing `to_canonical()` IPs. |
| `src-tauri/src/rfb/secure.rs` | `Expect.phase`; `sent` before the RSA-AES credential write and the X509_VNC / X509_PLAIN writes; key-check failure → `tampered`; `decrypt_pump` sets `tampered` on a bad tag and now **always** shuts the plaintext side (see Deviations 3); `needsLogin` typed. |
| `src-tauri/src/rfb/io.rs` | `Activity<R>`: AsyncRead wrapper storing ms-since-start whenever a read returns bytes. |
| `src-tauri/src/rfb/batch.rs` | `closed_event(kind, reason)` → `[5][retryable][kind][reason]`. |
| `src-tauri/src/tailscale.rs` | `self_status()`: fixed install paths only (R-1), `status --json --peers=false` then plain `--json`, 3 s overall, `kill_on_drop`, no stdin/stderr, `CREATE_NO_WINDOW`; phones → `None`. `CliProbe` implements `rfb::TailscaleProbe`. |
| `src-tauri/src/lib.rs` | `AppState.tabs: Mutex<Tabs>` replaces `sessions`. `Tabs {tabs, sends}`, `TabState {gen, cancel, session, resume}`, `Resume {endpoint, once_login}`. `begin` (refuses automatic tries with `notResumable` without touching anything unless a record exists for the same endpoint, the session has ended and `sends < 8`; then bumps `gen`, replaces the cancel sender, drops the old session), `finish` (counts `sent` automatic tries even when cancelled; `get_mut` only, newer `gen` or missing record → session dropped, `cancelled`; success installs, sets `resume` for manual connects, keeps it for automatic, resets `sends`; non-retryable clears `resume`, endpoint-wide for `loginFailed`/`untrusted`/`downgrade`/`tampered`), `ended` (same clearing from `on_end`), `forget_endpoint`, `end_window`. `connect` returns `ConnectError {kind, retryable, message}`, drops `trust`/`unverified` and sets `resume` for automatic tries (`automatic_opts`), runs `select!{ rfb::start, cancel }`; the lock is never held across an await. `forget_server_identity` clears `resume` for the endpoint. |
| `src-tauri/src/host/tests.rs` | New `ConnectOptions` fields in the test literal. |
| `src/reconnect.ts` (new) | Pure rules, erasable TS: `MAX_TRIES`, `WAITS_S`, `JITTER`, `RESET_AFTER_MS`, `RESUME_GUARD_MS`, `KEY_GRACE_MS`, `waitBefore`, `triesAfterDrop`, `afterFailure`, `mayResume`, `secondsLeft`, `isLooping`. |
| `scripts/reconnect.test.mjs` (new), `package.json`, `.github/workflows/checks.yml` | `npm run test:reconnect` (`node --experimental-strip-types --test`), CI step after the style tests. No dependency. |
| `src/main.ts` | `Tab` gains `retry`, `tries`, `connectedAt`, `resumedAt`. `startSession(.., automatic)`: automatic sends `automatic: true, trust: null, unverified: null`, keeps `lastConnect`; re-checks `gone`/`gen` after `await invoke("connect")`. `sessionClosed` reads `[5][retryable][kind][reason]` for shown and background tabs. Scheduler: `startRetry`, `schedule`, `tryNow` (never `withTrust`), `stopRetry` (`++gen`, `disconnect`), `resumeRetries`/`pauseRetries` on `online`/`offline` and mobile `visibilitychange`; `closeTab` clears the timer first. `setOverlay(Card)` replaces `showOverlay`; `cardFor` holds the States table; `announce()`; `overlayKey` (Escape = Stop while retrying, 1 s key grace, repeats ignored) in the capture keydown/keyup; `SYNC_ICON`, `WARN_ICON`, `.retrying` / `.ask` tabs with per-phase tooltips; background toasts for gave up / failed / check. `errText` reads `{message}`; `untrustedFrom` / `unverifiedFrom` accept a marker only with the matching `kind`. Manual Reconnect unchanged apart from clearing the retry state. |
| `index.html` | Overlay markup as UX-1 (`overlay-warn`, `overlay-detail`, `overlay-stop`, `overlay-now`, `role="group"`). |
| `src/style.css` | UX-1 styles (card `min(380px, calc(100vw - 24px))`, status/detail lines, warning tile, wrapping actions, 44 px on `.mobile`), `.no-detail` spacing, `.tab.retrying` / `.tab.ask`. Tokens only. |
| `docs/security/THREAT-MODEL.md` | W-04 marked fixed (implemented, unreleased, not yet verified); B1, B4, B5, W-03 updated as the review asked. |

## Conditions and the code and tests that meet them

| Condition | Code | Test |
|---|---|---|
| SEC-1 Tailscale confirmed per automatic try (resumed and acked arms) | `rfb/mod.rs` `tailnet_for`; `trust.rs` `carriage`, `check_login_in` (`acked` and `resumed` both need `tailnet`) | `rfb::tests::automatic_try_needs_tailscale_to_carry_the_socket` (not carried → `unreachable`, server got nothing; unknown / acked / phone → `unverified`, nothing past the version; confirmed → ARD sent), `trust::tests::carriage_rules` |
| SEC-2 nothing after `sent` retryable | `Phase`, `attempt_failure`; `sent` sites in `handshake` and `secure.rs` | `rfb::tests::nothing_after_credentials_is_retryable` (ARD close / silent, VNC silent), `rfb::secure::tests::nothing_after_credentials_is_retryable_rsa_aes` (close / silent), `rfb::tests::eof_before_hello_is_dropped` |
| SEC-3 Rust backstops: clearing, 8-send cap | `lib.rs` `Tabs::begin`, `finish`, `ended`, `after_failure` | `tab_state_tests::tab_state_stops_resuming` |
| SEC-4 automatic: approvals dropped, `resume` skip, `notResumable` without a record | `automatic_opts`, `#[serde(skip)] resume`/`tailnet`, `Tabs::begin` | `tab_state_tests::automatic_try_drops_page_approvals`, `tab_state_stops_resuming`, `trust::tests::resume_only_when_confirmed` |
| SEC-5 cancel / W-04 | `Tabs::begin`/`finish` (`get_mut` only), `select!` on the cancel receiver, `end_window` | `tab_state_tests::tab_state_cancel` |
| SEC-6 kinds from sites; marker needs the kind | `kind_of`, typed sites, `end_kind`; page `untrustedFrom`/`unverifiedFrom` | `rfb::tests::server_words_dont_change_kind`, `retryable_kinds`, `session_end_kinds` |
| SEC-7 ServerInit bounded | `start_on_with` (setup inside `limits.handshake`) | `rfb::tests::stalled_server_init_times_out` |
| SEC-8 no secret in records, errors, Debug | `Debug for ConnectOptions`; `TabState`/`Resume` hold no credentials; messages never from `opts` | `rfb::tests::connect_options_debug_hides_password`, `rfb::tests::no_secret_in_errors` |
| SEC-9 scheduler `automatic: true` only, never `withTrust` | `main.ts` `tryNow` → `startSession(.., {}, true)` | Browser preview (below): every automatic `connect` carried `automatic: true, trust: null, unverified: null`; a `check` result opened no dialog and made no further `connect` |
| SEC-10 IP comparison normalised | `carriage` (`to_canonical()`), `parse_self_status` | `trust::tests::carriage_rules` (mapped local → Confirmed; `"100.101.1.2x"`, prefixes, non-IPs ignored; empty list → NotCarried) |
| F-6 watchdog | `watchdog`, `reader_task` | `rfb::tests::silent_server_is_noticed` (one probe, one `CLOSED` `silent`, socket closed), `answering_server_stays_up` |
| Tampered stream | `decrypt_pump`, `end_kind` | `rfb::secure::tests::tampered_stream_is_not_retried` |
| UX-1 markup, styles, one state function, `soft.hide()` | `index.html`, `style.css`, `setOverlay`, `cardFor` | Preview at desktop and 375 px, Dark and Light |
| UX-2 words | `cardFor`, `setPhase`, toasts | Preview: every state's text read back |
| UX-3 button roles and focus | `cardFor` (`buttons`, `nowDisabled`, `focus`), `setOverlay` | Preview: Stop focused in waiting/trying/offline, Reconnect focused in end states, Reconnect now disabled while trying |
| UX-4 Escape and key grace | `overlayKey` in the capture listeners | Preview: Escape inside 1 s ignored; after it → "Reconnecting stopped.", one `disconnect`, no further `connect`; a second Escape did nothing (tab stayed) |
| UX-5 announcements | `announce()`, `setPhase`, `startRetry`, `startSession` | Preview: `#toast-live` read "Connection to studio-mac lost. Reconnecting.", "Reconnected to studio-mac.", "Check before reconnecting. …", "Couldn't reconnect to studio-mac. …" |
| UX-6 tab strip and background toasts | `renderTabs`, `SYNC_ICON`, `WARN_ICON`, `setPhase` | Preview: `.retrying` / `.ask` / `.off` with the tooltips; background toasts not exercised (see below) |
| Q1 phones ("Check before reconnecting") | `carriage(.., mobile=true)` never Confirmed; `MOBILE` in `start` | `automatic_try_needs_tailscale_to_carry_the_socket` (phone case) |

## Command results (Windows 11, this machine, 2026-12-16)

| Command | Result |
|---|---|
| `npm run typecheck` | passed (exit 0) |
| `npm run check:style` | passed ("check:style passed: contrast, signal roles, literals, distinctness, icon sources.") |
| `npm run test:style` | 17 tests, 17 pass, 0 fail |
| `npm run test:pipeline` | 8 tests, 8 pass, 0 fail |
| `npm run test:reconnect` (new) | 7 tests, 7 pass, 0 fail |
| `npm run build` | passed |
| `cargo clippy --all-targets` | 0 errors; lib 16 warnings, lib test 19 warnings (before: 17 and 20; none of the remaining ones is in new code) |
| `cargo test --lib` | 67 passed, 0 failed (18 new; 49 before), run 3 times without a failure |

Browser preview (Vite on port 1431, mocked `__TAURI_INTERNALS__` with a scripted `connect` and
`CLOSED` events; one tab, Windows platform mock): drop → waiting (try 1) → automatic success; drop
within 60 s → count carried on (try 2), unreachable → try 3, `unverified` → Check card with no
dialog and no further `connect`; Reconnect → `#unverified` dialog → "Connect anyway" sent
`unverified: {login: "ard", remember: false}` as before; offline → "Waiting for a network
connection." with no `connect` for 2 s, `online` → an immediate try; budget run to "Couldn't
reconnect / Glance tried 8 times." with exactly 8 automatic `connect`s (clock sped up); a
non-retryable `CLOSED` → today's "Disconnected" card and no try; closing the tab mid-try → one
`disconnect`, no further `connect` for 6 s, home shown. Screenshots: Dark desktop (Check card),
Light at 375 × 700 (waiting card, sync glyph in the tab). Console: only the expected error from
the page's first, unmocked load.

## Not tested here

- **Real servers and networks**: macOS Screen Sharing, TigerVNC, RealVNC, Glance's own host
  against the 1×1 probe (false `silent` risk); unplugging the network, sleep/wake, stopping and
  starting a VNC server; the design's required Windows checks, including **stopping Tailscale
  during an ARD session with "Connect anyway"** (tries must end `unreachable` with nothing reaching
  a LAN listener) and a wrong password after a server change (one send, no retry).
- **The Tailscale CLI** (`status --json --peers=false` and the fallback) on Windows, macOS (app
  bundle CLI and Homebrew) and Linux: only the parser and the rule are tested, with fixtures; the
  real call was not run.
- **Phones** (Android, iOS): not built or run here; the mobile rules are unit-tested only, and
  the `visibilitychange` pause was not exercised.
- **Preview gaps**: two tabs with a background reconnect and its toasts (FR-8), `hidden-to-tray`,
  the keyboard-only walk of every state and the mobile 44 px buttons were not exercised in the
  preview; the offline announcement was not observed in `#toast-live` (read too early or rAF
  throttled in a hidden pane; it uses the same mechanism as the other announcements, which were).
- macOS, Linux, Android, iOS builds: compiled only by CI's `Build` workflow, not here.

## Deviations from the design, and why

1. **`Activity` wraps the raw socket from the start of `start_on_with`** rather than the
   post-handshake reader, and `chain` stays in `secure.rs`. It sees every socket read (the crypto
   pumps read through it) with no re-wrapping; the watchdog only runs after the handshake anyway.
2. **The probe counts as answered when a byte arrived at or after the probe's millisecond**
   (`>=`). With `>` a same-millisecond answer was missed and a working server was dropped as
   `silent` (caught by `answering_server_stays_up`).
3. **`decrypt_pump` always shuts its plaintext side**, also after a bad tag or a broken frame.
   Before, the session's reader waited forever after an integrity failure (a released defect found
   while writing `tampered_stream_is_not_retried`); now it ends as `tampered`.
4. **Some `secure.rs` failures stay `other`** (RSA key size, VeNCrypt version, TLS start, invalid
   session key): not retryable either way; only the sites the design names are typed.
5. **"Not connected: this login wasn't approved"** (the fail-closed guard) is `unverified`, so the
   page shows "Check before reconnecting", which is true.
6. **Endpoint-wide clearing clears `resume`** (the reuse grant) in every tab on that endpoint; the
   records and live sessions stay. This is what F-3 asks for.
7. **`ConnectOptions` Debug also hides the username** (half a login).
8. **Coming back online / to the foreground restarts only tabs that are waiting or paused**, not
   ones that gave up, failed, stopped or need a check: those wait for the person. FR-10 says "a
   dropped tab"; this keeps Stop and the Check card meaningful.
9. **Key grace also applies to `keyup`**, so a Space released after the card appears can't press
   a button; the grace is not re-armed when switching to a tab that is mid-retry.
10. **"Reconnect now" after 8 tries this drop** goes straight to "Couldn't reconnect" rather than
    a ninth page try (Rust would refuse it anyway with `notResumable`).
11. **`tailscale::self_status` uses only the fixed install paths** (R-1's recommendation adopted);
    a CLI only on `PATH` is "can't tell".
12. **Test names**: the review's SEC-4 names (`automatic_try_sends_nothing_off_tailnet`,
    `resume_only_on_tailnet`) are the design's later ones (`automatic_try_needs_tailscale_to_carry_the_socket`,
    `resume_only_when_confirmed`), plus `automatic_try_drops_page_approvals`; where they differ, the
    design revision (after the review) was followed. The RSA-AES half of SEC-2's test lives in
    `secure.rs` (it needs that module's fake server).
13. **The carriage test drives the handshake through `start_over`** with made-up peer and local
    addresses: a test socket can't have 100.x addresses. `start` uses the same `tailnet_for`.

QA-01: `src/reconnect.ts` holds the pure rules and is tested with `node --test` (Node 22+ strips
the types), no dependency added.
