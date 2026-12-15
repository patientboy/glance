# WI-001 Code review: Warn before an unverified login

Review gate: PASS

## What I reviewed

Uncommitted working tree on `wi-001-warn-unverified-login` against `foundation/operating-model-and-trust`
(PR 8), re-read after the coordinator's stash/restore and the clippy type-alias change:
`src-tauri/src/rfb/trust.rs`, `src-tauri/src/rfb/mod.rs`, `src-tauri/src/lib.rs`,
`src-tauri/src/host/tests.rs`, `src/main.ts`, `index.html`, `src/style.css`, `vite.config.ts`,
`.claude/pipeline/pipeline.mjs` + test, `docs/security/THREAT-MODEL.md`, `docs/design/ux-guide.md`,
`docs/delivery/BACKLOG.md`; untracked ADR-001 and this folder. Read against 00-04; 05 treated as claims.
Callers checked: `lib.rs:182` (`connect`, only caller of `rfb::start`), `start_on` callers (tests, host Rig),
`errText`/`untrustedFrom`, `.hidden` vs `.check` CSS.

Commands (Windows):
- `cargo test --lib`: 48 passed, 0 failed (rfb subset after the alias change: 25 passed).
- `cargo clippy --all-targets`: no warning in any changed hunk (remaining warnings are in untouched
  code: `host/win/mod.rs:9`, `host/fb.rs`, `rfb/decode.rs`, `rfb/mod.rs:508-653` decoders, `host/tests.rs:355`).
- `npm run typecheck`: clean.
- Browser preview and real machines: not run by me (UI items below are from reading the code).

What holds (with evidence):
- Fail closed: arms 2 and 30 `bail!` without a `LoginGrant` of their own kind (`mod.rs` handshake arms
  after `weak_login_grant`); `LoginGrant` has a private field and no constructor outside `check_login`
  (`trust.rs` `LoginGrant`). The check runs before `w.write_all(&[chosen])` (3.7+) and, on 3.3, before the
  challenge is read. `unverified_login_sends_nothing` asserts the server received only the version for
  3.889 `[30]`, 3.8 `[2]`, `[30,2]` without username, 3.3 and 3.5; it would fail without the change.
- One-shot binding by endpoint and kind; replaced by a new kind; made-up/cross-kind/cross-endpoint/replayed
  answers ask (`login_approval_counts_only_for_what_glance_offered`, `connect_anyway_sends_only_for_offered_kind`,
  which also proves the full 144-byte ARD reply is sent exactly once).
- `tailnet` is `#[serde(skip)]`, set only in `start` from `peer_addr()`; acks honoured only when `tailnet`
  (E-1 fixed and tested: same name off the tailnet asks again). `forget` clears all maps before saving (E-3).
- `read_reason` scrubs both marker words with a non-empty token; extended test covers refusal (n == 0) and the
  3.8 login-failure reason with a splice. No `.context()` between `check_login` and `lib.rs:182`.
- Preference reorder is exactly RSA-AES (129, 5) above ARD; the no-encrypted ladder is unchanged.
- UI: `unverifiedFrom` requires the marker at the start, `login` in {ard, vnc}, coerces `can_remember`;
  decline throws in `withTrust` before `prefs.set`/`save_password` (FR-4); `remember` sent only as
  `r.remember && w.can_remember`; Reconnect auto-answers only for the same `login` and with `remember: false`;
  `lastConnect` is written only after `invoke("connect")` resolves. Dialog markup, wording, tokens
  (`--warn`, `--warn-tint` in both themes), focus ring, `role="alert"` and focus to password match 04 (UX-1..3).
- `trusted-servers.json` shape unchanged; acks in a separate file with their own `acks_file` and unreadable rule.

## Findings

No blocking findings.

### R-1 Pin-file separation and the E-3 fix are not proven through the real paths (should fix)
Where: `trust.rs` tests `acknowledging_never_touches_the_pin_file`, `forget_clears_identity_and_acknowledgement`.
What happens: the first test calls `save`/`save_map` directly on a local `Store`; it never goes through
`check_login` (GoAndRemember) or `forget`, and has no case with an unreadable ack file (a directory at that
path) followed by a pin save, as SEC-5/F-2 asked. The forget test runs with the global store's files unset,
so it would pass with the pre-E-3 ordering too (no save can fail). Scenario: a later edit makes `forget` or
`check_login` save the wrong map or return early again; no test fails. Fix: give the store temp file paths
in a test (or a `Store`-level helper), exercise remember + forget of a different endpoint and assert the pin
file bytes are unchanged; make the pin path a directory and assert `forget` errs but the ack is gone from memory.

### R-2 SEC-7 "no way back down" case not tested (should fix, or the security reviewer accepts it)
Where: `mod.rs` `encrypted_login_preferred_over_ard`; 05 "Tests".
What happens: the test proves RSA-AES is chosen, but not the condition's second half (fake server fails the
RSA-AES login; error is a login failure; no `30` was ever sent). Today there is no retry path (I checked
`withTrust`: non-marker errors are rethrown), so this is a regression guard, not a live bug. The
implementer's argument is reasonable; it is SEC-7's call to accept or require it.

### R-3 Real-machine and preview checks are outstanding / unverified here (should fix before merge)
Where: 05 "Tests": "no real Mac or VNC server tried". FR-2, FR-4, FR-9 and NFR-3 rest on a browser preview
I could not re-run. The design's Windows-client run against a Mac (ARD) and a VNC-password server (warn,
decline, connect anyway, Tailscale tick + restart, forget) should be done and recorded, per CLAUDE.md
"report what was tested on which platform".

### R-4 Unrelated tooling change bundled in (nit)
`.claude/pipeline/pipeline.mjs:165` (`start` without `--track` dropped the first title argument, since
`indexOf` = -1 made `ti + 1` = 0 excluded) plus its test. A genuine fix with a test, but not
part of WI-001 and not listed in 05's "Files changed". List it there or move it to its own commit.

### R-5 Small nits (nit)
- `src/main.ts` `unverifiedFrom` doesn't check `endpoint` is a string (F-4 asked); unused by the UI, so harmless.
- `src/main.ts` login submit `catch` calls `setLoginBusy(false)` and `finally` calls it again (needed before
  `focus()`, but the `finally` one is now redundant).
- `trust.rs` `load`: the damaged-file message says "every server will be confirmed again" for the ack file too.
- `docs/security/THREAT-MODEL.md` W-03 still says WI-001 is "in design".

## Requirements check

| Id | Met? | Evidence (file:line or test) |
|---|---|---|
| FR-1 | Yes | `weak_login_grant` before the type byte / 3.3 challenge; grant-guarded arms 2/30; `rfb::tests::unverified_login_sends_nothing` (5 cases, version only) |
| FR-2 | Yes (code read) | `index.html` `#unverified`; `askUnverified` text per kind, subtitle host[:port], `cancel.focus()`, `cancel` event declines; preview not re-run (R-3) |
| FR-3 | Yes | `decide_login`, `check_login` offer removal; `login_decisions`, `login_approval_counts_only_for_what_glance_offered`, `connect_anyway_sends_only_for_offered_kind` |
| FR-4 | Yes (code read) | `withTrust` throws "Not connected: your password wasn't sent." before `prefs.set`/`save_password` in the submit handler; focus to `#login-pass` |
| FR-5 | Yes, Tailscale only (owner decision) | `remembering_only_on_tailscale_addresses`; ack file via `set_ack_store` (`lib.rs:353`); box hidden unless `can_remember` |
| FR-6 | Yes (in memory; R-1) | `trust::forget`; `forget_clears_identity_and_acknowledgement` |
| FR-7 | Yes | preference ladder in `handshake`; `encrypted_login_preferred_over_ard` (129, 5) |
| FR-8 | Yes | `weak_login_grant` returns `None` for other types; `none_login_never_warns`; `pinned_server_refuses_downgrade` |
| FR-9 | Yes (code read) | `overlay-retry` passes `lastConnect.login`; `withTrust` auto-answers same kind with `remember: false`; Rust still requires its own offer |
| NFR-1 | Yes | `read_reason` double scrub; `server_reasons_cannot_carry_the_trust_marker` (n == 0 and 3.8 reason, splice); strict `unverifiedFrom`; damaged ack file = empty |
| NFR-2 | Yes (R-1 for test depth) | separate `unverified-logins.json`; `the_file_round_trips_and_a_damaged_one_trusts_nothing` unchanged; missing file = warn |
| NFR-3 | Yes (code read) | `--warn`/`--warn-tint` in both theme blocks; inline SVG; `.check` label tap target, 44 px on `.mobile`; `:focus-visible` ring |
