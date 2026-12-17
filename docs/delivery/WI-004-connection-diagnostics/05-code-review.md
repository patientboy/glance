# WI-004 Code review: Connection diagnostics

First review (e89cfcb): FAIL. The current gate is in "Recheck (2026-12-16)" at the end.

## What I reviewed

Commit `e89cfcb` on `wi-004-connection-diagnostics` (`git diff bbe8acc e89cfcb`, 16 files, +4415/-20).
I read the change against `00-request.md` (owner decisions), `01-requirements.md`, `02-design.md`,
`03-security-review.md` (SEC-1..SEC-10) and checked what `05-implementation.md` claims.
Files: `src-tauri/src/diag.rs`, `rfb/probe.rs`, `rfb/mod.rs`, `rfb/trust.rs`, `tailscale.rs`, `lib.rs`,
`src/diagnose.ts`, `src/diagui.ts`, `src/main.ts`, `index.html`, `src/style.css`.

Commands I ran (Windows, 2026-12-16):

| Command | Result |
|---|---|
| `npm run typecheck` | passed (no output from `tsc --noEmit`) |
| `npm run test:diagnose` | 15 tests, 15 pass, 0 fail |
| `npm run test:reconnect` | 7 tests, 7 pass, 0 fail |
| `npm run check:style` | passed |
| `cargo clippy --all-targets` (src-tauri) | 0 errors; lib 16 warnings, lib test 19 (16 duplicates). They are all in files this change didn't add or in lines it didn't touch (`rfb/mod.rs:980-1125`, `decode.rs`, `host/*`, `tailscale.rs:188` `peers`, `wake.rs`, `secure.rs:76`) |
| `cargo test --lib` (src-tauri) | 107 passed, 0 failed, 0 ignored (36 new: 21 `diag`, 10 `probe`, 3 `tailscale`, 2 `diagnose_tests`) |

The account's numbers match these results. One claim does not hold: "at most 4 runs" / SEC-8 Met (R-1).

What I checked and found sound: the probe writes nothing before a strict `RFB ddd.ddd\n` and only
the 12-byte version after it. The probe has one deadline over reads, write and FIN. It reads 3.7/3.8
type lists and the 3.3 `u32` type correctly, including `n = 0` / type 0 with a bounded reason.
`client_version` keeps the handshake's mapping (3.889 → 3.8). D4: after the CLI and lookup,
`stopped()` returns before any TCP connect when S1 or S3 failed (`diag.rs:1119`). S2 is taken only
from the connected socket. Cancel drops the socket and the CLI child (`kill_on_drop`), and window
`Destroyed` ends that window's runs. `parse_status` handles `"Peer": null`, a missing `Online`
(cantCheck), `Expired` and region validation. Server text reaches the page through `textContent`
only and is never in the export. `diag` doesn't touch `Tabs`.

## Findings

### R-1 The run cap only counts lookups, not live runs (blocking)
Where: `src-tauri/src/diag.rs:1085` (with `:354-361`, `:1167`, `:1386-1388`).
What happens: `gather` moves the run's only `Slot` into `env.lookup(...)`, and `RealEnv::lookup`
moves it into the `spawn_blocking` closure, which drops it when the resolver returns. Nothing else
holds a clone. So once a run's lookup finishes (milliseconds for an IP literal), its semaphore permit
is released while the run goes on through connect (≤ 7 s) and probe (≤ 5 s).
Scenario: the page starts runs with different run ids or endpoints. Every one is accepted, with no
limit on concurrent TCP connections. The design ("at most 4 live runs in the app (else error
`busy`)") and SEC-8 ("Run limits include resolver threads") are not met. Both the implementation
account and the security review's code check record SEC-8 as met.
`runs_capped_including_resolvers` blocks every run inside the fake lookup, so it can't see this.
Fix: pass `slot.clone()` to `lookup` and keep `slot` alive until `run` ends. Add a test with
`Server::Hangs` and an IP literal: with 4 runs in the probe, a 5th `begin` is `busy`.

### R-2 A replacing run cancels the old one even when it then gets `busy` (should fix)
Where: `diag.rs:1335-1337`.
What happens: `begin` removes the replaced entries for the same key or endpoint (and so cancels them)
before `try_acquire_owned`. If no slot is free, it returns `busy` and both checks are lost. After
R-1's fix this happens every time a replacement is made at the cap, because the old run's permit is
only released after its future is dropped, which is later than the synchronous `try_acquire`.
Fix: acquire first and remove only on success, or count the replaced runs' permits as free.

### R-3 The FR-7 path itself ends in "Check cancelled." (should fix)
Where: `src/main.ts:1658-1668` (`tryNow`), `src/diagui.ts:48-53` (dialog waits on `tryPromise`),
`diag.rs:1335` (one run per window and endpoint).
Scenario: the person opens "Check connection" from the card while that tab's try is in flight, so the
dialog waits for the try. The try fails as the last one (`gaveUp`) or non-retryably (`failed`).
`tryNow`'s catch runs first: `setPhase` → `startTabCheck` → `diagnose`. Then the dialog's own
`diagnose` starts for the same endpoint, and Rust cancels the tab's run. When the dialog closes,
the overlay shows "Check cancelled." (or the dialog does, if the IPC order flips). The same happens
when a dialog check runs during `waiting` and the scheduled try ends in `gaveUp`. Deviation 8
discloses the replacement, but not that the designed FR-7 flow triggers it.
Fix: one check per tab and target. The dialog could adopt `t.check` when it is live, or
`startTabCheck` could skip and later show the dialog's result. Or Rust could replace only within
the same surface.

### R-4 An earlier `protocol` failure blames S6 even when the check reproduces an S7 failure (should fix)
Where: `diag.rs:707-715`.
What happens: `FailKind::Protocol` is also raised for "No supported login method"
(`rfb/mod.rs:618`), "Unsupported security type" (`:630`), the ARD key length (`:666`), the desktop
name (`:469`) and mid-session messages and encodings (`:959`, `:1033`).
Scenario: a server offers only type 16. `connect` fails with `protocol`, and the automatic check
reads a valid hello and types `[16]`, so it could report S7 `noneSupported` with the types. Instead
it marks S6 "VNC server: failed (when you connected)" with "Restart the VNC server", and S7-S9 read
"not checked". The wrong stage is blamed and the next step is wrong.
Fix: use the earlier `protocol` for S6 only when this run found no failure at S6 or S7.

### R-5 S4 reads "relayed" for any idle peer (should fix)
Where: `diag.rs:439-446`, `:641-643`.
What happens: in real `tailscale status --json`, a peer's `Relay` is its home DERP region and is set
for nearly every peer. `CurAddr` is empty whenever there has been no recent traffic. The snapshot
is taken before S5 (D2), so checking an idle machine (the normal case) shows "Relayed (DERP):
slower than direct", and `unknown` ("not known yet", A2) is almost never reached. The fixtures set
`Relay` by hand, so this doesn't show.
Fix: also read `Active`. A peer that isn't active, with empty `CurAddr`, reads `unknown`. Show
`relayed` only when the peer is active and `CurAddr` is empty.

### R-6 S7 passes 3.3 types that `connect` refuses (nit)
Where: `diag.rs:729` against `rfb/mod.rs:627-631`. A 3.3 server that picks 5, 19, 30 or 129 passes S7
(`SUPPORTED`), but `connect`'s 3.3 path accepts only 1 and 2 and fails with `protocol`.

### R-7 Reopening `#diag` cancels the new check (nit)
Where: `src/diagui.ts` `openCheckDialog` (`if (dlg.open) dlg.close()`) and the `close` listener.
The `close` event is queued, so it fires after the new check has been set, and it cancels and nulls
that check. Today this is unreachable because `#diag` is modal, but it is fragile.

### R-8 Focus after a keyboard-opened menu item (nit)
Where: `src/main.ts` `cardMenu` item click. The menu is removed before the dialog opens, so when the
dialog closes, focus goes back to a removed element (the body) instead of the card (UX-4).

## Requirements check

| Id | Met? | Evidence |
|---|---|---|
| FR-1 | Yes (R-3 caveat) | `main.ts` login catch, `sessionClosed`, `setPhase` gaveUp/failed, `overlay-retry` catch; `autoCheck` excludes cancelled/notResumable/unverified |
| FR-2 | Yes | `cardMenu` "Check connection" hidden while `tabFor(t)?.connected`; block "Check again" |
| FR-3 | Mostly (R-4, R-5) | `evaluate` `diag.rs:578-793`; `evaluate_rows` |
| FR-4 | Partly (R-4) | `stage_of`, `earlier()`; `prior_kind_marks_stage` |
| FR-5 | Yes | `Ts::Device`/`NoCli`; `phone_and_no_cli` |
| FR-6 | Yes | `AddrClass`, S1 info; `outside_tailnet` |
| FR-7 | Partly (R-3) | `diagnose_leaves_tabs`; `tryPromise` wait |
| FR-8 | Yes, except the cap (R-1) | limits 5/3/7/5/20 s; `never_answers`, `cancel_drops_socket` |
| FR-9 | Yes | `export_text` typed only, no server text; `report_has_no_private_values`, `export_format` |
| NFR-1 | Yes | `probe.rs:84-97`; `bytes_sent_are_only_the_version`, `no_bytes_to_non_rfb` |
| NFR-2 | Yes | `trust::pinned` only; `trust_state_unchanged`, `trust_readers_only` |
| NFR-3 | Yes | one lookup, first address, one connect; `one_connection`, `status_args_fixed` |
| NFR-4 | Yes | `Ask::validated`; `input_validated` |
| NFR-5 | Yes | no print macros or `console.*` in new files |
| SEC-8 | **No** (R-1) | slot released after the lookup |

## Recheck (2026-12-16)

Recheck (79f239b): PASS. The current gate is in "Second recheck" at the end.

Commit `79f239b` (`git diff e89cfcb 79f239b`): `diag.rs`, `diagui.ts`, `main.ts`, plus docs.
Commands run on Windows: `cargo test --lib` gave 110 passed, 0 failed (3 new tests);
`npm run test:diagnose` gave 15 pass, 0 fail; `npm run typecheck` passed.

| Finding | Status | Evidence |
|---|---|---|
| R-1 | Fixed | `gather` hands the resolver `slot.clone()` and keeps its own (`diag.rs:1101`). The registry `Entry` holds a clone until `finish`, `cancel`, `end_window` or replacement. Every exit drops it: success and cancel go through `select!` then `finish`; validation errors return before `begin`; a refused `begin` takes no place. `runs_capped_through_connect_and_probe` really does hold runs past the lookup: the fake records each `connect` before it hangs (`:1571`), the test waits until all 4 connects and 4 lookups are done, then asserts that a 5th is `busy`. |
| R-2 | Fixed | `begin` checks capacity first; a replacement takes over the old entry's `Slot`; a refused run cancels nothing. Test: `replacing_at_the_cap_is_not_busy`. |
| R-3 | Fixed, but see R-9 | `startTabCheck` adopts a live dialog check for the same target, and `checkMachine` adopts into a tab that is showing a check. In the FR-7 flow, gaveUp/failed now leads to one `diagnose` instead of two runs replacing each other. |
| R-4 | Fixed | An earlier `protocol` marks S6 only when this run finds nothing wrong at S6/S7 (`s7_fails_here`). Test: `protocol_and_rfb33_types`. |
| R-5 | Fixed | `relayed` requires `Active: true`; an idle peer, or one with no `Active` field, reads `unknown`. Tests cover both cases. |
| R-6 | Fixed | For 3.3, S7 passes only types 1 and 2. |
| R-7 | Fixed | Opening the dialog cancels the old check itself, and the `close` listener returns early when `dlg.open`. |
| R-8 | Fixed | The card gets focus before `showModal`, so the dialog returns focus to the card when it closes. |
| `#overlay .overlay-card` | Correct | `index.html:290` (`#updating`) is the first `.overlay-card`, so the old selector put `no-detail` / `has-diag` on the update card. The new selector targets the session card at `:567`. The WI-003 `no-detail` spacing (`style.css:744`) now applies to the reconnect card as originally intended. That is a visible change for WI-003 states with no detail line. It is correct, but it hasn't been checked on screen beyond the implementer's preview. |

### R-9 An adopted check can outlive its tab and dialog (should fix)
Where: `src/main.ts` `dropTabCheck` (`if (!t.check?.shared) ...`) and `src/diagui.ts` `close` listener (`if (!dialogCheck?.shared) ...`).
What happens: once a check is `shared`, neither owner cancels it.
Scenario: a tab shows its "Couldn't reconnect" card, and the person opens "Check connection" for that machine. The dialog's check is adopted. The person closes the dialog while the check runs (not cancelled, because it is shared), then closes the tab, or presses Reconnect. `dropTabCheck` lets go without cancelling, so the Rust run keeps its socket and its place for up to 20 s, results go nowhere, and with Reconnect it overlaps a real connection attempt. FR-8 ("closing the dialog or tab stops it") is not met on this path. The damage is bounded by the 20 s limit, and the run still counts toward the cap, so this is not blocking.
Fix: count owners. Cancel when the last owner lets go: the dialog closing after the tab dropped it, or the tab dropping it after the dialog closed.

### R-10 An adopted check loses the tab's earlier failure and its announcement (nit)
The dialog's check is created with `prior: null`, so after `gaveUp` / `failed` the tab card shows no "When you connected" marks (FR-4) for the original kind. `adoptCheck` also sets no `done`, so the card never announces the result through `#toast-live`.

## Second recheck (2026-12-16)

Commit `257dddf` (`git diff 79f239b HEAD`): `diag.rs`, `diagui.ts`, `main.ts`.
Commands run on Windows: `cargo test --lib` gave 111 passed, 0 failed; `npm run test:diagnose` gave 15 pass, 0 fail; `npm run typecheck` exited 0.

| Finding | Status | Evidence |
|---|---|---|
| R-9 | Fixed | A check starts with `holders: 1`, and `adoptCheck` adds 1 (it returns early if the tab already holds it, so a tab is never counted twice). `releaseCheck` cancels only at 0, and only if the check is live. The dialog releases once: on `close`, after which `dialogCheck` is null; or on reopen, where it releases and nulls before `close()`, and the late `close` event returns because `dlg.open`. The tab releases once in `dropTabCheck`, then sets `t.check` to null. Unshared tab checks are cancelled directly, as before. Both orders work: dialog then tab, and tab then dialog. Closing a tab while the dialog is open leaves the dialog's run alone. |
| R-10 | Fixed | `checkMachine` passes the tab's kind as `prior` when it adopts. `adoptCheck` fills `prior` only while the check is still `waiting`, which is correct: a running check is never changed. The `done` wrapper announces from the tab card only when the dialog is closed, so the result is announced once. Remaining gap: a dialog check that was already running when `gaveUp` arrives keeps `prior: null`. That is acceptable. |
| Registry (F-7 / SEC-8) | Correct | `begin` reuses a replaced run's place only when `strong_count(resolving) == 1`, meaning no lookup is pending. Otherwise it takes a free place or returns `busy`, and nothing is removed before capacity is settled. The token goes to the resolver inside `Hold` and is dropped when the OS returns, including after a lookup timeout or cancel. Before `gather` starts, the ticket's `Place` holds the token, so it counts as resolving. This is conservative: "Check again" at the cap right after a start can get `busy`, with nothing cancelled. Places are still released on every exit: the entry is removed by `finish`, `cancel`, `end_window` or replacement, and the run's and resolver's clones are dropped. `replacing_during_slow_lookup_is_capped` blocks real resolver threads and asserts at most 4 lookups ever start, with the 5th and 6th `busy`. |

No new findings. No blocking findings remain open.

Review gate: PASS
