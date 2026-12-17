# WI-004 Implementation: Connection diagnostics

Gate: READY

Checks: PASS

Built to `02-design.md`, ADR-004, `03-security-review.md` (SEC-1 to SEC-10), `04-ux-review.md`
(UX-1 to UX-8, the "Connection check" section of `docs/design/ux-guide.md`) and the owner's
decisions in `00-request.md` (server text on screen only, never in "Copy details"; no automatic
check after Stop; the step list starts closed), on branch `wi-004-connection-diagnostics`.
Nothing committed. No new npm or Rust dependency, no capability change. Two new Tauri commands
(`diagnose`, `diagnose_cancel`). Real-machine checks are still to do (see "Not tested here").

## What was built, file by file

| File | Change |
|---|---|
| `src-tauri/src/rfb/probe.rs` (new) | The only code that talks to the server. One deadline (`timeout_at`) over the whole probe (5 s). Reads 12 bytes; writes `RFB 003.00x\n` only after a strict `RFB ddd.ddd\n` hello (nothing for anything else); reads the type count and types (3.7/3.8) or the 3.3 `u32` type; a zero count or type reads the reason (length then at most 1 KiB, cut at `REASON_MAX`). Never chooses a type. Ends: `ClosedBeforeHello`, `NotVnc`, `Types`, `Refused`, `Closed`, `TimedOut`; shutdown bounded by the deadline and 500 ms. |
| `src-tauri/src/rfb/mod.rs` | `mod probe`; `secure` made `pub(crate)` (type constants); `FailKind` also `Deserialize` (the `prior` argument). The handshake's version mapping moved into `client_version()` (returns `Version {major, minor, speak, reply}`), shared with the probe; `is_strict_hello()`. Behaviour of `connect` unchanged. |
| `src-tauri/src/tailscale.rs` | `status_full(limit)`: fixed install paths only, fixed `STATUS_ARGS` (`status --json`), stdin/stderr null, stdout piped, `kill_on_drop`, no console window, 5 s; stdout read through `read_capped` (`take(cap + 1)`, 8 MiB) so an endless writer is cut and killed. `CliOutcome {NoCli, Failed, TimedOut, Ok}`. Phones: `NoCli` (never runs). |
| `src-tauri/src/rfb/trust.rs` | Test-only `snapshot_for_test(endpoint)` (pin, offered identity, offered login, acknowledgements in memory). No other change; `diag` uses `pinned`, `endpoint`, `carriage`, `is_tailnet` only. |
| `src-tauri/src/diag.rs` (new) | The check. `Ask::validated` (host trimmed, 1-255 bytes, no control or whitespace; port non-zero). `DiagEnv` (CLI, lookup holding a run permit inside `spawn_blocking`, connect) with `RealEnv` and a test fake. `gather`: CLI and lookup in parallel, D4 (no TCP when S1-S3 fail), one TCP connection to the first address with a 7 s limit, carriage from that socket, then the probe on the same socket, `trust::pinned` read. Pure `evaluate(&Evidence)` → nine `StageEvent`s (rules in 02-design, S8 only `info`/`failed`, `prior` marks stages `earlier`); `finish` turns open rows into `tookTooLong` after 20 s. `parse_status` / `DiagStatus::find` (by the connected IP, else MagicDNS name, first label or host name). `Known` + `ServerText::clean` (whitespace, control and invisible characters, markers → `[removed]`, every known name char-wise and case-insensitively, IPv4/IPv6 with brackets/zones/ports/prefixes, e-mail and DNS-like runs, 200 chars). `export_text` renders "Copy details" in Rust from the typed fields only; no server text. `Registry`: at most 4 runs (`Semaphore`, permits held by the run and its resolver thread), one per window and endpoint (a new one replaces the older), cancel by window and run id, `end_window`. `diagnose()` = validate, register, `select!` against cancel. |
| `src-tauri/src/lib.rs` | `mod diag`; `AppState.diags`; commands `diagnose(run, host, port, username_set, prior, on_stage: Channel<StageEvent>) -> Result<Report, DiagError>` (window label from the webview, version from the package info) and `diagnose_cancel(run)`; registered; `Destroyed` also ends the window's checks. Tests `diagnose_leaves_tabs`, `diagnose_cancel_scoped_to_window`. |
| `src/diagnose.ts` (new) | DOM-free wording: `Code` type mirroring Rust, `WORDS: Record<Code, …>` (typecheck proves every code has words), stage names, type names, FR-6 sentence, "When you connected:", `summarize` (States table), `announcement`, hidden words, glyph per result, copy fallback text, `autoCheck` (FR-1), `isStageEvent` (only well-formed events from the channel). |
| `src/diagui.ts` (new) | The check block (`mountBlock`/`render`, updates in place so focus stays put), glyphs built with `createElementNS` from constant shapes, the existing `.spinner` for Running, `runCheck`/`cancelCheck` (run id + state drop late events), `#diag` dialog (FR-7 wait for a try in flight), `#diag-copy` preview (copies exactly `Report.export`; fallback selects the text). Every string reaches the page with `textContent` or an attribute; no HTML sink in the file. |
| `src/main.ts` | Triggers: failed manual connect (connect errors only, not `cancelled`/`notResumable`/`unverified`; "Don't connect" is not a connect error), `gaveUp`, `failed`, the `overlay-retry` failure, a non-retryable drop; `stopped` only offers "Check connection" (O-1). Per-tab `check`, dropped on a new try, Reconnect, connect, close; background tabs run silently and show the result when switched to. `setOverlay` clears the block; `renderOverlay` puts it back in the end states. Card menu: "Check connection" after "Connect in a new window" (after "Connect" on phones), hidden while that machine's tab is connected; UX-4 keyboard (ContextMenu / Shift+F10, `role="menu"`, arrows, Home/End, Escape/Tab return focus). `Retry.tryPromise` for FR-7. Wake link only where a wake can be sent (desktop, or a phone with a relay). |
| `index.html` | `#login-diag` after `#login-error` (outside its `role="alert"`), `#overlay-diag` between `#overlay-detail` and `#overlay-actions`, `<dialog id="diag">`, `<dialog id="diag-copy">`. |
| `src/style.css` | `.diag*` rules with existing tokens only (`--text`, `--body`, `--muted`, `--ok`, `--err`, `--border`, `--field` via `.fp`); `.overlay-card.has-diag` width/max-height; 24 px link targets, 44 px on `.mobile`. |
| `scripts/diagnose.test.mjs` (new), `package.json`, `.github/workflows/checks.yml` | `npm run test:diagnose` (`node --experimental-strip-types --test`), CI step after the reconnect tests. Also checks the Rust `Code` and `FailKind` variants against the page's lists. |
| `docs/security/THREAT-MODEL.md` | B1 and B4 WI-004 notes changed from "designed" to "built" (content was written by the security review). |

## Conditions and tests

| Condition | Code | Test |
|---|---|---|
| SEC-1 cleaner | `diag.rs` `ServerText::clean`, `Known`, `replace_addresses`, `replace_name_runs` | `diag.rs :: server_text_cleaning`, `rfb::probe :: refusal_reason_cleaned` |
| SEC-2 no private values | `Data`, `Report`, `export_text` (typed, names replaced) | `diag.rs :: report_has_no_private_values` (plants host, tailnet, self name, peer host name, `CurAddr`, LAN address, a pinned fingerprint; serialises every `StageEvent`, the `Report` and `export`, with and without a reason holding them all), `export_format` |
| SEC-3 text only, copy = export | `diagui.ts` (`textContent` only), `openCopy` | `diagnose.test.mjs` "wording never formats markup" (no HTML sink in `diagui.ts`); preview with an HTML reason (below) |
| SEC-4 trust unchanged | `diag.rs` reads `trust::pinned` only | `diag.rs :: trust_state_unchanged` (in-memory pin, offered identity, offered login, acknowledgements, with a pending approval), `trust_readers_only` (source allowlist) |
| SEC-5 S8 never passed | `evaluate` S8 rules | `diag.rs :: evaluate_rows` (S8 cases), `diagnose.test.mjs` "remembered identity is information" |
| SEC-6 probe bounds, one socket | `probe.rs`, `gather` | `probe :: bytes_sent_are_only_the_version`, `no_bytes_to_non_rfb`, `not_vnc`, `closed_before_hello`, `huge_reason_capped`, `huge_reason_length`, `rfb33_type_over_255`, `trickle_hits_deadline`, `closed_after_hello`; `diag.rs :: one_connection` (S3 matched on the connected address), `never_answers`, `cancel_drops_socket` |
| SEC-7 CLI | `tailscale.rs` `status_full`, `read_capped`, `STATUS_ARGS` | `tailscale :: status_args_fixed`, `read_capped` (9 MiB, exactly 8 MiB, endless), `read_capped_piped_child` (a real piped child process cut by `take`) |
| SEC-8 run limits, cancel scope | `Registry` | `diag.rs :: runs_capped_including_resolvers`, `same_endpoint_replaces_older_run`; `lib.rs :: diagnose_cancel_scoped_to_window` |
| SEC-9 no logging | no `println!`/`eprintln!`/`dbg!` in `diag.rs`/`probe.rs`; no `console.*` in `diagnose.ts`/`diagui.ts`; `Ask` has one `String` (`host`) | `trust_readers_only` bans the print macros; code read |
| SEC-10 tabs untouched | `diag` has no access to `Tabs`; `prior` is only evidence | `lib.rs :: diagnose_leaves_tabs` (gens, records, `sends`, `in_flight` unchanged for `tampered`, `loginFailed`, `untrusted`, none) |
| UX-1 compact | `mountBlock` (list closed per new check; `#diag` always open) | preview |
| UX-2 card | `setOverlay`/`renderOverlay`/`showsCheck`, `.has-diag` | preview (Disconnected card, focus stayed on Reconnect) |
| UX-3 glyphs | `SHAPES`, `.diag-glyph.*`, hidden words | `diagnose.test.mjs` "hidden words"; `check:style` |
| UX-4 keyboard menu | `wireCard`, `cardMenu` | preview (Shift+F10 and ContextMenu → focus on "Connect", arrows) |
| UX-5 announce once | `Block.announce`, `aria-busy` | `diagnose.test.mjs` summary tests; preview |
| UX-6 `needsApproval` | `Code::NeedsApproval`, `WORDS.needsApproval` | `diag.rs :: parse_status_states`, `evaluate_rows` |
| UX-7 wording | `diagnose.ts` | `diagnose.test.mjs` (every Rust code has words; stage names; FR-6; earlier) |
| UX-8 export preview | `#diag-copy`, `openCopy`, `copyFallback` | `diagnose.test.mjs` "copy fallback"; preview (success toast and fallback) |

## Results (run on Windows, 2026-12-16)

| Command | Result |
|---|---|
| `npm run typecheck` | passed |
| `npm run check:style` | passed |
| `npm run test:style` | 17 tests, 17 pass, 0 fail |
| `npm run test:pipeline` | 8 tests, 8 pass, 0 fail |
| `npm run test:reconnect` | 7 tests, 7 pass, 0 fail |
| `npm run test:diagnose` (new) | 15 tests, 15 pass, 0 fail |
| `npm run build` | passed |
| `cargo clippy --all-targets` | 0 errors; lib 16 warnings, lib test 19 warnings (same as before; none in new code) |
| `cargo test --lib` | 107 passed, 0 failed (71 before; 36 new), run 3 times without a failure |

Browser preview (Vite on port 1432 because 1431 was taken by another process, mocked
`__TAURI_INTERNALS__` with scripted `connect`, `diagnose` streaming over a mocked channel, made-up
machine names; Windows platform): a refused login → `#login-error` unchanged, block Running
("Path (4 of 9)") then "Login methods: refused the connection"; the reason
`<img src=x onerror="window.__x=1">Too many viewers` shown literally after "The server said:", no
`img` element created, `window.__x` unset; focus stayed in the password field; Show all steps /
Hide steps with `aria-expanded`; `aria-busy` true while running; Cancel → "Check cancelled." and one
`diagnose_cancel`; Copy details → preview with Copy focused, text without the server's words;
clipboard refused → text selected and "Couldn't copy. The text is selected: press Ctrl+C.";
clipboard allowed → copied text equal to the preview, toast shown. Card menu by Shift+F10 /
ContextMenu with focus on the first item, arrows to "Check connection"; `#diag` focused Close,
steps shown, Cancel/Check again swapping, offline result with "Wake studio-mac", announcement
"Connection check: studio-mac on your tailnet failed. …". A non-retryable drop (`protocol`) →
"Disconnected" card with the block, Reconnect kept focus, `prior: "protocol"` sent. A retryable
drop → Waiting card with no block; Stop → only "Check connection", no `diagnose` until pressed,
then the result with "The connection worked, then was lost. Checked again now." (`prior:
"dropped"`). FR-7: with the tab's automatic try in flight, `#diag` showed "Waiting for the current
reconnect try to finish…" and called `diagnose` only after the try failed. Dark at desktop size and
Light at 375 × 700 looked as designed; the action buttons wrapped at 375 px, so `#diag`'s actions
now wrap and don't break their labels (not re-checked in the preview after that CSS change).
Screenshots were not saved.

Preview limits: the hidden preview pane ran no animation frames and fired no `close` event for
dialogs, so `announce()` was checked with `requestAnimationFrame` replaced by a timer, and
cancel-on-close by dispatching the `close` event by hand (one `diagnose_cancel` sent). Menu
Escape/Tab focus return and the menu entry being hidden for a connected machine were not walked.

## Not tested here

- Real servers: macOS Screen Sharing (including whether it closes early after a probe, or logs
  anything, A3), TigerVNC, RealVNC, a server that refuses with a reason, a non-VNC port.
- The real `tailscale status --json` on each OS (states, `NeedsMachineAuth`, `CurAddr`, relay),
  Tailscale stopped, MagicDNS off; the fixed install paths on macOS and Linux.
- Android and iOS (the `device` path, 44 px targets, press-and-hold copy), a real screen reader,
  WebView2's clipboard behaviour, real keyboard Menu key.
- The sharing side's prompt after a check from another person's device (WI-004 F-9, accepted).

## Deviations

1. NFR-2 "files unchanged": the global trust store is shared by parallel tests, so attaching a
   file store in a test would race the trust tests. `trust_state_unchanged` compares the in-memory
   state (pin, offered identity, offered login, acknowledgements) before and after, and
   `trust_readers_only` allows only read functions in `diag.rs`/`probe.rs`.
2. Time-based tests use scaled-down real limits (tokio `test-util` is not enabled and no feature
   was added), e.g. the trickle test at 500 ms.
3. S7 has an extra code `closed` (the server closes after its hello, before listing types), worded
   like `closedBeforeHello`.
4. The export holds no server text at all (owner's decision), so F-1's export label is not needed.
5. S8 `remembered` reads "A remembered identity (RSA key); the check doesn't re-check it" (F-4)
   instead of the UX table's "Matches the identity Glance remembers"; it is `info`, never passed.
6. S3 also matches the target by its MagicDNS first label; every other peer's names are replaced
   with "another machine" in server text.
7. An unexpected `diagnose` error (not `busy`/`invalid`/`cancelled`) shows "Glance couldn't run the
   check." / "Try again in a moment." (no wording was specified).
8. Rust keeps one run per window and endpoint: a card-menu check for a machine whose tab is also
   running its own check replaces it, and that tab's block reads "Check cancelled." with Check again.
9. A manual connect that ends with `withTrust`'s own "keeps showing a different identity / keeps
   changing how it logs in" errors (not connect errors) gets no automatic check.
10. `client_version()` returns a struct and is shared by `connect` and the probe (refactor only).

## Review fixes (round 1)

Fixes for `05-code-review.md` (R-1 to R-8), `04-ux-verify.md` (F-1, F-2) and the code-review
findings in `03-security-review.md` (C-1, C-3, C-4), on top of e89cfcb.

| Finding | Fix | Test / evidence |
|---|---|---|
| R-1 (blocking) run cap only covered the lookup | `gather` gives the resolver `slot.clone()` and keeps its own until the run ends; the registry entry also holds the place until the run finishes or is cancelled. A cancelled run's resolver thread still holds its clone (F-7 unchanged). | `diag.rs :: runs_capped_through_connect_and_probe` (new): two runs stuck in the TCP connect, two in the probe, every lookup returned; a fifth `begin` is `busy` and cancels nothing; places come back once the runs end. `runs_capped_including_resolvers` kept. Either change alone makes the new test pass, so it pins the behaviour rather than which line provides it. |
| R-2 / C-3 replacing at the cap returned `busy` after cancelling | `Registry::begin` checks capacity first: a run replacing one for the same window and endpoint takes over that run's place; otherwise a free place or `busy`, with nothing cancelled. | `diag.rs :: replacing_at_the_cap_is_not_busy` (new) |
| R-3 FR-7 path ended in "Check cancelled." | One check per machine: a tab whose failure check would start while the card-menu dialog's check for that machine is waiting or running shows the dialog's check instead (`adoptCheck`); opening the dialog for a tab that is showing a check does the same. An adopted check keeps running when the dialog closes and its result stays on the tab. | Preview: try in flight → dialog waiting → the try fails (`failed`) → exactly one `diagnose` call; the dialog and then the tab's card both show the same result. |
| R-4 earlier `protocol` blamed S6 | S6 is marked from an earlier `protocol` only when this run finds nothing wrong at S6 or S7; otherwise S7's reproduced failure is shown. | `diag.rs :: protocol_and_rfb33_types` (new) |
| R-5 idle peers read "relayed" | `relayed` needs `Active: true`, no `CurAddr` and a `Relay`; an idle peer (or one without `Active`) reads "Not known yet". Fixture peers now carry `Active`. | `diag.rs :: parse_status_peers` (idle and missing `Active` cases added) |
| R-6 3.3 types `connect` refuses | For a 3.x server below 3.7, S7 passes only types 1 and 2 (what `connect` accepts from a 3.3 server). | `diag.rs :: protocol_and_rfb33_types` |
| R-7 reopening `#diag` cancelled the new check | Opening cancels the old check itself; the `close` listener does nothing if the dialog is already open again. | code read (the dialog is modal, so this cannot happen from the UI) |
| R-8 / F-2 focus after `#diag` | "Check connection" from a card's menu gives the card focus before the dialog opens, so closing the dialog returns focus to the card. | Preview: after closing, `document.activeElement` was the card. |
| F-1 (blocking) wrong `.overlay-card` | `setOverlay`, `renderCheck` and the WI-003 `no-detail` toggle now use `#overlay .overlay-card`. This also fixes a WI-003 bug already on main: `no-detail` was being set on the hidden "Updating Glance…" card instead of the session card, so the session card's message spacing for states without a reason line was never applied. | Preview: session card `has-diag`, 440 px wide, `max-height: calc(100% - 24px)`; `#updating .overlay-card` stays `overlay-card`. |
| C-1 | `invisible()` also drops U+0600-0605, U+06DD, U+070F, U+08E2, U+110BD, U+110CD, U+13430-1343F, U+1BCA0-1BCA3, U+1D173-1D17A. | `server_text_cleaning` still passes |
| C-2 | Not changed: accepted in the review (screen only). | |
| C-4 | THREAT-MODEL B1 now says server text is shown on screen as text only and never exported. | |

### Results after the fixes (Windows, 2026-12-16)

| Command | Result |
|---|---|
| `npm run typecheck` | passed |
| `npm run check:style` | passed |
| `npm run test:style` | 17 tests, 17 pass, 0 fail |
| `npm run test:pipeline` | 8 tests, 8 pass, 0 fail |
| `npm run test:reconnect` | 7 tests, 7 pass, 0 fail |
| `npm run test:diagnose` | 15 tests, 15 pass, 0 fail |
| `npm run build` | passed |
| `cargo clippy --all-targets` | 0 errors; lib 16 warnings, lib test 19 warnings (unchanged) |
| `cargo test --lib` | 110 passed, 0 failed (3 new), run 3 times without a failure |

Preview (same mocked setup as before, made-up names, no screenshots saved): the FR-7/R-3 flow,
focus back on the card, and the session card's width and class, as in the table. Escape/Tab
focus return in the card menu was not walked again.

## Review fixes (round 2)

Fixes for the "Code recheck" in `03-security-review.md` (SEC-8 / F-7 through replacement) and the
"Recheck" in `05-code-review.md` (R-9, R-10), on top of 79f239b.

| Finding | Fix | Test / evidence |
|---|---|---|
| SEC-8 / F-7: replacements piled up resolver threads on one place | Each run has a `Place` (its permit plus a "resolving" token). The run gives the token to its resolver (`Hold`), and the registry keeps a clone. `Registry::begin` reuses a replaced run's place only when the registry holds the only copy of the token, meaning that run's lookup is over. Otherwise it takes a free place, or returns `busy` without cancelling anything. | `diag.rs :: replacing_during_slow_lookup_is_capped` (new): 6 checks of one slow name in one window, with new run ids. At most 4 resolvers are blocked at once (counter in the fake) and only 4 lookups start. The 5th and 6th checks and a later start are `busy`, and the 4th run stays live. Every place comes back when the gate opens. With the old reuse rule put back, the test fails with 6 blocked resolvers. The test opens the gate when it is dropped, so a failure can't hang on blocked threads. `runs_capped_including_resolvers`, `runs_capped_through_connect_and_probe` and `replacing_at_the_cap_is_not_busy` all still pass (the last now drops its tickets' tokens, i.e. lookups that have finished). |
| R-9: a shared check outlived its tab and dialog | `Check.holders` counts the surfaces showing the check (the dialog, and a tab that adopted it). The dialog closing (`releaseCheck`) and the tab letting go (`dropTabCheck` → `releaseCheck`) each count down. The last one cancels the run. | Preview: dialog closed first: no cancel; then the tab closed: one `diagnose_cancel`. Tab closed first while the dialog was open: no cancel; then the dialog closed: one `diagnose_cancel`. |
| R-10: the shared check lost the tab's kind and announcement | Opening the dialog for a tab that shows a failure passes the tab's kind as `prior`. Adopting a check that is still waiting for a try (FR-7) gives it the tab's kind before it starts. The shared check announces once: through the dialog while it is open, otherwise through the tab's card. | Preview: the FR-7 flow sent one `diagnose` with `prior: "loginFailed"`; the card-menu check of a "Disconnected" tab sent `prior: "protocol"`. The announcement path is covered by code read only. |

### Results after round 2 (Windows, 2026-12-16)

| Command | Result |
|---|---|
| `npm run typecheck` | passed |
| `npm run check:style` | passed |
| `npm run test:style` | 17 tests, 17 pass, 0 fail |
| `npm run test:pipeline` | 8 tests, 8 pass, 0 fail |
| `npm run test:reconnect` | 7 tests, 7 pass, 0 fail |
| `npm run test:diagnose` | 15 tests, 15 pass, 0 fail |
| `npm run build` | passed |
| `cargo clippy --all-targets` | 0 errors; lib 16 warnings, lib test 19 warnings (unchanged) |
| `cargo test --lib` | 111 passed, 0 failed (1 new), run 3 times without a failure |
