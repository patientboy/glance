# WI-003 Code review: Automatic reconnect

Review gate: PASS

## What I reviewed

Commit `cab1c6a` on `wi-003-automatic-reconnect`, `git diff 77a17f4 cab1c6a` (19 files, +2484 / -197),
against `01-requirements.md`, `02-design.md` (revision 2) and ADR-003. Every hunk of `src/main.ts`,
`src/reconnect.ts`, `src-tauri/src/lib.rs`, `rfb/mod.rs`, `rfb/secure.rs`, `rfb/trust.rs`,
`rfb/io.rs`, `rfb/batch.rs`, `tailscale.rs`, `host/tests.rs`, plus the callers of `connect`,
`disconnect`, `closeTab`, `startSession` and the `CLOSED` handlers. `05-implementation.md` was
checked against the code, not taken as given.

Commands run here (Windows 11, 2026-12-16):

| Command | Result |
|---|---|
| `npm run typecheck` | passed (`tsc --noEmit`, no output) |
| `npm run test:reconnect` | 7 tests, 7 pass, 0 fail |
| `cargo clippy --all-targets` (src-tauri) | 0 errors; lib 16 warnings, lib test 19 (16 duplicates); the ones shown are pre-existing (`chunks_exact` in `host/tests.rs`, `decode.rs`) |
| `cargo test --lib` (src-tauri) | 67 passed, 0 failed, 0 ignored |

These match the numbers in `05-implementation.md`.

Scope: `rfb/batch.rs` (the `CLOSED` layout), `rfb/io.rs` (`Activity`, the watchdog's clock) and
`host/tests.rs` (two new `ConnectOptions` fields in a struct literal) are all named in the design.
None of them is out of scope. `pipeline-state.json` moves WI-003 to `verify`.

Checked and found correct:
- **Rust cancel and generation (`lib.rs` `Tabs::begin` / `finish`)**: the lock is never held across
  an await. `get_mut` only runs at finish. A missing record or a newer `gen` drops the session as
  `cancelled`. Dropping the sender (Stop, tab close, `end_window`, a newer `begin`) resolves the
  `select!` cancel arm. Sends that happened during a cancelled try are still counted.
- **Page (`main.ts`)**: `startSession` re-checks `gone`/`gen` after `await invoke("connect")`. The
  `tryNow` catch drops a result if the tab is gone, `retry` was replaced, or the phase has left
  `trying`. Stop does `++gen` + `disconnect`. `closeTab` clears the timer before `disconnect`. Only
  one try runs per tab: the `trying` guard, plus `clearTimeout` on every path into `tryNow`.
  `pauseRetries` touches only waiting tabs, and a try in flight that then fails goes to `offline`
  through `schedule`.
- **Login phase (F-2)**: `mark_sent` runs right before each password-derived write: type 2,
  type 30, the RSA-AES credentials, and VeNCrypt X509_VNC / X509_PLAIN. `attempt_failure` turns any
  error or timeout between `sent` and `accepted` into `loginFailed`. ServerInit now sits inside the
  45 s limit.
- **Tailscale check (F-1)**: `tailnet_for` runs after TCP connect and before any read or write, for
  automatic tries to in-range peers. NotCarried gives a retryable `unreachable` and sends nothing.
  Unknown gives `tailnet = false`, so the `acked` and `resumed` arms both fail closed. The parser
  needs `BackendState`; when running, a null or missing `TailscaleIPs` is treated as Unknown. IPs
  are compared canonically. The CLI is called only from fixed paths, with a 3 s limit and
  `kill_on_drop`.
- **Watchdog**: it reads the socket clock through `Activity`, keeps at most one probe outstanding,
  ends the session as `silent` after 25 s, and is detected within 27 s. A writer that dies (its
  errors are ignored) is still caught, because the probe never gets answered.
- **Manual Reconnect** still uses `withTrust` and resets `tries` on success; `lastConnect` is only
  updated by manual connects. **First connects** are never retried, because the error goes back to
  the login flow. **Markers** are honoured only when the `kind` matches.

## Findings

### R-1 Some mid-session socket errors are `other`, so no reconnect (should fix)
Where: `src-tauri/src/rfb/mod.rs:152-158` (`kind_of`), used by `end_kind` (`mod.rs:~823`) and
`attempt_failure`.
What happens: only UnexpectedEof, ConnectionReset, ConnectionAborted, BrokenPipe, TimedOut and
NotConnected map to `dropped`. Any other `io::Error` from the socket falls through to `other`, which
is not retryable. That includes `HostUnreachable`, `NetworkUnreachable`, `NetworkDown`,
`AddrNotAvailable`, and Windows `WSAENETRESET` (an uncategorised error). `after_failure` then also
clears the tab's `resume`.
Scenario: the network changes under a plain VNC, ARD or VeNCrypt/TLS session, and the read
returns `EHOSTUNREACH` / `ENETDOWN` instead of hanging. The tab shows the plain "Disconnected" card
and never tries again. FR-1's retryable table says "I/O error mid-session" is retryable.
RSA-AES sessions behave differently for the same fault: `decrypt_pump` swallows the raw read error
(`secure.rs:132`, `Err(_) => return Ok(())`), so the session ends as `closed`, which is retryable.
The six kinds match the design's list, so this is a design narrowing, not a deviation.
Fix: once the handshake has been accepted, treat any `io::Error` from the transport as `dropped`
(or add the network-loss kinds to the list). Add a `session_end_kinds` case for
`HostUnreachable`.

### R-2 An RSA-AES connection reset reads "The connection was closed." (nit)
Where: `rfb/secure.rs:130-133`, `rfb/mod.rs:845` (`read_loop` treats EOF at a message boundary as
`Ok`).
What happens: a reset or other read error on the raw socket closes the plaintext side cleanly. The
end is therefore `closed` ("The connection was closed."), not `dropped` ("The machine closed the
connection."). It is retryable either way; only the reason text and kind byte are wrong.

### R-3 Failed first connects leave Rust records behind (nit)
Where: `lib.rs` `Tabs::begin` (`self.tabs.entry(label).or_default()`); `main.ts:430` / `:555`
(`startSession(.., undefined, ..)` → `newTab`, a fresh `sid` on every attempt).
What happens: each first-connect attempt that fails creates a `TabState` under a new sid. This
covers every login error and every identity or unverified question round trip. The page never
calls `disconnect` for that sid, so the entry stays until the window is destroyed. The entries are
small and hold no secrets: `gen`, and `resume = None` after a non-retryable failure. A retryable
failure, though, does not clear the record either.
Fix: in the `startSession` catch, `invoke("disconnect", { sid })` when `!tab`; or have `finish`
remove a record that never had a session.

### R-4 The key grace isn't re-armed when switching to a tab that is mid-retry (nit)
Where: `main.ts` `switchTo` (`renderOverlay(t, true)` moves focus to Stop); `graceUntil` is only set
in `startRetry`. Listed as Deviation 9.
Scenario: Ctrl+Tab to a tab that is reconnecting, then type Enter for the remote within 1 s. Enter
activates the focused Stop button. UX-4 asks for the grace "for 1 s after the card appears".
Fix: set `t.retry.graceUntil = Date.now() + KEY_GRACE_MS` in `switchTo` when `t.retry` is set.

### R-5 The session's other tasks are registered after the reader starts (nit)
Where: `rfb/mod.rs:~466-481`. The reader is spawned first, and `others` is filled afterwards.
What happens: if the reader ends at once (the server closes right after ServerInit), the drain
finds `others` empty. The writer and crypto pumps then keep the write half open until the tab's
`Session` is dropped by the next `begin` or `disconnect`. The session is still cleaned up; only the
socket close is delayed.
Fix: fill `others` before spawning the reader, or have the reader re-check after draining.

## Requirements check

| Id | Met? | Evidence |
|---|---|---|
| FR-1 | Partly (R-1) | `main.ts` `sessionClosed` (only `retryable` and a connected tab with `lastConnect`); `lib.rs` `begin` refuses without a record; first connects are not retried |
| FR-2 | Yes | `kind_of`, typed sites; `rfb::tests::server_words_dont_change_kind`, `retryable_kinds` |
| FR-3 | Yes | `reconnect.ts` `WAITS_S`, `waitBefore`, `afterFailure`; `MAX_AUTOMATIC_SENDS`; `test:reconnect` (96-144 s, give up after 8) |
| FR-4 | Yes | `triesAfterDrop`; `connectedAt` set on success |
| FR-5 | Yes (R-4 nit) | `cardFor`, `overlay-stop` / `overlay-now`, `overlayKey` |
| FR-6 | Yes | `closeTab` → `clearRetry` + `disconnect`; `Tabs::finish` drops late results; `tab_state_cancel` |
| FR-7 | Yes | `automatic_opts`; `tailnet_for` / `carriage`; `check` phase without `withTrust`; `automatic_try_needs_tailscale_to_carry_the_socket` |
| FR-8 | Yes (preview of background toasts not exercised, per 05) | per-tab `retry`; `renderTabs` glyphs; `setPhase` toasts |
| FR-9 | Yes | `watchdog`, `reader_task`; `silent_server_is_noticed`, `answering_server_stays_up` |
| FR-10 | Yes | `pauseRetries` / `resumeRetries`, 5 s guard; Rust send cap |
| SEC-1..SEC-10 | Yes | as mapped in `05-implementation.md`; spot-checked in code above |
| NFR-1 | Yes | redacting `Debug`; no credentials in `TabState` / `Resume`; `no_secret_in_errors` |
| NFR-2 | Yes | no new command or capability; `connect` error is now an object (single reader `errText`) |

Real-machine checks (Windows: unplug, sleep/wake, stopping Tailscale during an ARD session, the
real CLI call) and the probe against real servers have not been run. They belong to the verify
stage and are not covered by this gate.

## Recheck (2026-12-16)

Review gate: PASS

Reviewed `git diff cab1c6a 375f88e`: `lib.rs`, `rfb/mod.rs`, `rfb/secure.rs`, `main.ts`. Commands
run here: `cargo test --lib` 71 passed, 0 failed (4 new); `cargo clippy --all-targets` 0 errors,
16 / 19 warnings, unchanged; `npm run typecheck` passed; `npm run test:reconnect` 7 / 7 pass.

| Item | Status | Evidence |
|---|---|---|
| R-1 | Fixed | `end_kind` now turns any `io::Error` in the chain (`transport_failed`), or `phase.lost`, into `dropped`, but only for a live session. `end_kind` runs only from `reader_task`, after the handshake was accepted. `kind_of` itself is unchanged, so pre-session tries keep the six kinds (test asserts `HostUnreachable` there is still `other`). `attempt_failure` still turns anything between `sent` and `accepted` into `loginFailed` (asserted). A `Failure` kind (for example `protocol`) and a non-I/O error (zlib's `anyhow!`) keep their own kinds. `mid_session_socket_errors_are_dropped` covers HostUnreachable, NetworkUnreachable, NetworkDown, AddrNotAvailable and an uncategorised error. |
| R-2 | Fixed | `decrypt_pump` treats only UnexpectedEof between messages as a clean end. Any other socket error sets `phase.lost`, so the session ends `dropped`. Test: `rsa_aes_socket_failure_is_dropped`. |
| C-1 | Fixed | `begin` increments `in_flight` only after every refusal check has passed. In `connect` there is no `?` or early return between `begin` and `finish`. `rfb::start` races cancel inside `select!`, and `finish` always runs afterwards. `finish` decrements before the `gen` / missing-record check, so cancelled tries, late results and removed tabs all give their slot back. Manual connects never take one. Test: `parallel_tries_share_the_limit`. |
| C-2 | Fixed | `tls_record_failed` downcasts `io::Error::get_ref()` to `rustls::Error` and matches `DecryptError` or `AlertReceived(BadRecordMac \| DecryptError)` by type. It is checked before the I/O kinds and before `transport_failed`. An `InvalidData` error carrying the same words stays `other`. Test: `tls_record_tampering_is_told_apart`, which flips a bit through a relay to a real rustls session. |
| R-3 | Fixed, safe | The `disconnect` runs only when `!tab`, meaning `s` came from `newTab` with a fresh `nextSid++`. No other try can share that sid, and `withTrust` retries create a new tab each time. A manual or automatic reconnect of an existing tab never takes this path. |
| R-4 | Fixed | `switchTo` re-arms `graceUntil` whenever `t.retry` is set. |
| R-5 | Fixed | `others` is filled with writer, ticker and crypto handles before the reader is spawned. |

New notes (nit, not blocking):
- **N-1:** if `rfb::start` panics, the tokio task unwinds before `finish`. That leaks one `in_flight` slot for the endpoint until the app restarts. No panic path is known, so this is a note only.
- **N-2:** mid-session, a non-tamper rustls error (a protocol violation, or a close_notify missing at EOF) now counts as `dropped` and is retried. That is acceptable: every retry re-runs the pin check.
