# Code review: SEC-01 server identity (TOFU), SEC-02 VNC-password saving, operating-model port

Review gate: PASS

## What I reviewed

- Uncommitted working tree on `foundation/operating-model-and-trust` against `origin/main`
  (`git diff origin/main`, plus untracked files read in full: `src-tauri/src/rfb/trust.rs`,
  `.claude/pipeline/pipeline.mjs`, `.claude/pipeline/pipeline.test.mjs`, `.claude/settings.json`,
  `.github/workflows/checks.yml`, `CLAUDE.md`). Changed: `index.html`, `package.json`, `Cargo.toml/lock`
  (rcgen dev-dep only), `host/tests.rs`, `lib.rs`, `rfb/mod.rs`, `rfb/secure.rs`, `src/main.ts`, `src/style.css`.
  No work item folder; requirements taken from the brief.
- Commands run:
  - `npm run typecheck`: clean.
  - `npm run test:pipeline`: 5 pass, 0 skipped (no `pipeline-state.json` exists, so the hook test ran).
  - `cargo test --lib trust credential secure rfb::tests`: 7 pass, incl. `vencrypt_trust_on_first_use`,
    `rsa_aes_trust_on_first_use`, `store_round_trip_and_error_format`, `credential_tests::names`.
  - `cargo test --lib` (full): 33 pass, 0 fail.
  - `cargo clippy --all-targets`: no errors; one new warning (R-8).
  - Hook probes: `hook-gate` with `...\vnc\SRC\main.ts` -> allowed (R-7); lower-cased drive/path and
    `src-tauri/../src/main.ts` -> denied (correct).

## Findings

### R-1 A pinned server can be bypassed by downgrade to unencrypted VNC auth (should fix)
Where: `src-tauri/src/rfb/mod.rs:159-175` (security type preference, unchanged) with `trust.rs` pins.
What happens: the pin is only consulted when type 5/129/19 is chosen. Nothing records that an endpoint
was previously encrypted. Scenario: a machine pinned via RSA-AES; an on-path attacker answers offering
only type 2 (VncAuth). `has(2) && pw` picks it and the DES challenge-response (offline-crackable from the
password) is sent with no identity check and no warning. The brief's "must not change other types" makes
this out of scope for this diff, and it is not a stated SEC-01 criterion, so not blocking; but it is not
recorded in `docs/security/THREAT-MODEL.md` or `docs/delivery/BACKLOG.md` (grep for downgrade: nothing).
Fix: at least record it as a known gap/backlog item; better, when an endpoint has a pin, refuse a
handshake that offers no encrypted type (or ask) before sending type 2/30 credentials.

### R-2 One pin per endpoint: servers offering both RSA-AES and VeNCrypt can flip-flop into false "changed" warnings (should fix)
Where: `trust.rs:98` (`HashMap<String, Pin>` keyed by `host:port`), `trust.rs:89` (kind mismatch = Changed),
`trust.rs:144` (approval overwrites), with `mod.rs:163-169` choosing RA2 only when a password is given and
VeNCrypt otherwise. Scenario: a server offering RA2 + VeNCrypt X509None and not None; connecting once with
a password pins `rsa`, once without pins `tls` after a red "identity has changed ... someone may be
intercepting" dialog, and every alternation repeats it. That trains people to click through the warning.
Fix: key pins by endpoint + kind (keep the "kind switched" warning only when the old kind is no longer offered),
or keep a pin per kind in the stored value.

### R-3 Damaged-store behaviour has no test (should fix)
Where: `trust.rs:109-121` (`set_store`). The requirement "a damaged file must not lead to trusting everything"
is implemented (unparsable file is renamed to `.json.damaged`, pins start empty, so every server asks again),
but no test exercises `set_store` or the file at all; `store_round_trip_and_error_format` runs with no file
(in-memory). A regression (e.g. `unwrap_or_default` on parse, or a future "accept all" fallback) would pass CI.
Fix: a test that writes garbage to a temp `trusted-servers.json`, calls the load path, and asserts `check`
returns the untrusted marker and the file was moved aside. (The store is a process-global `OnceLock`; factor
the load into a function taking the path and returning a `Store` so the test needn't touch the global.)

### R-4 SEC-02 has no test that fails without the change (should fix)
Where: `lib.rs:84-96`. `credential_name(host, "")` yields `@host`, which is exactly what the old
`format!("{user}@{host}")` produced, so `credential_tests::names` would pass on `origin/main`. The actual
SEC-02 change is in `src/main.ts:386-405, 431-439` (lookup and save no longer gated on a username; save
failure toasted), and no TS test or recorded preview run covers it. Behaviour reads correct; it is just unproven.
Fix: cover it in the `check` skill's mocked preview (open login with empty username and a mocked saved
password -> filled and "Remember" ticked; mocked `save_password` rejection -> toast), and record the run.
Note also `credential_name` now trims host/user where the old code did not; harmless because the UI already
trims usernames and hosts on save, but it is a credential-name change worth noting against the
"credential names keep working" rule.

### R-5 A second untrusted result on the approved retry shows a raw JSON blob (should fix)
Where: `src/main.ts:1215-1229` (`withTrust`). If the identity differs between the first attempt and the
retry (server regenerated, or an attacker rotating keys), `connect(u.fingerprint)` throws an
`UNTRUSTED_SERVER {"endpoint":...}` error that is not caught by `untrustedFrom`, and `errText` shows it
verbatim in the login error/overlay. Safe (nothing is sent; backend enforces exact match), but the person
sees an unreadable error exactly when something suspicious happened. Fix: on a second untrusted result,
show a plain message ("The server showed a different identity again; not connected.") or ask again.

### R-6 Edit-gate test is skipped whenever a work item exists, and nothing tests the allow path (should fix)
Where: `.claude/pipeline/pipeline.test.mjs:50`. The only hook-gate test is skipped as soon as
`docs/delivery/pipeline-state.json` exists, i.e. in normal use once the first work item is opened, and CI
(fresh checkout, state file committed or not) may or may not run it. There is no test that edits are allowed
at implement/verify/release or under bypass, or denied at e.g. design. Fix: let the tool take the root (or
the state path) from an env var so the test runs against a temp state for each stage.

### R-7 Edit gate is case-sensitive on Windows (nit)
Where: `pipeline.mjs:263-266`. `SRC\main.ts` resolves to the real `src/main.ts` on NTFS but `top` is `SRC`,
not in `SOURCE_TOP`, so it is allowed. Verified with a probe. Guard rail only; lower-case `top` on win32.

### R-8 New deprecation warning in test code (nit)
Where: `secure.rs:492`. The server-side `ring::default_provider()` in `tls_login` lacks the
`#[allow(deprecated)]` the production `tls_connector` (`secure.rs:316-318`) has; adds a warning to clippy/test output.

### R-9 Approval that can't be saved still fails the connection (nit)
Where: `trust.rs:144-145`. The pin is inserted in memory, then a save error aborts the login with
"Couldn't remember this server's identity". A retry then succeeds silently (pin in memory) but the pin is lost
on restart. Consider connecting and surfacing the save error as a warning instead.

### R-10 `forget_server_identity` does no input validation (nit)
Where: `lib.rs:315-319`. CLAUDE.md says every command validates input in Rust. Impact is nil (it only removes
a map key), but an empty/oversized host could be rejected for consistency.

## Requirements check

| Id | Met? | Evidence (file:line or test) |
|---|---|---|
| SEC-01 TOFU for VeNCrypt X.509 | Yes | `secure.rs:366-374`: cert from `peer_certificates()` checked by `trust::check` after TLS, before the X509Vnc/X509Plain login; TLS signature still verified (`verify_tls1{2,3}_signature`); test `vencrypt_trust_on_first_use` asserts the fake server received no login when refused |
| SEC-01 TOFU for RSA-AES 5/129 | Yes | `secure.rs:215-216`: check right after reading the server key, before generating/sending the client key; test `rsa_aes_trust_on_first_use` asserts the server read 0 bytes |
| Unknown/changed stops login before password-derived data | Yes | as above; `mod.rs:191-201`; errors propagate via `?` and `{e:#}` (`lib.rs:182`), marker found by `indexOf` (`main.ts:1199-1208`) |
| Show fingerprint, retry only on approval of that exact fp | Yes | `main.ts:1215-1274`; `trust.rs:86-93` (`decide`), tests `decisions`, `vencrypt_trust_on_first_use` (approval of old fp does not admit new cert) |
| Changed identity shows previous | Yes | `trust.rs:91,141`; `main.ts` `trust-prev-row`; tests assert `"previous":"<fp>"` |
| Forget a remembered identity (machine settings) | Yes | `index.html` `m-forget-id`; `main.ts:1464-1473`; `lib.rs:315-319`; `trust.rs` `forget`, tested in `store_round_trip_and_error_format` |
| Persist in app-data JSON; damaged file doesn't trust all | Yes, untested | `lib.rs:348`, `trust.rs:109-132` (atomic tmp+rename save; damaged file moved aside, start empty). No test: R-3 |
| SEC-02 password with no username saved/filled | Yes, untested | `main.ts:386-405, 431-439`; R-4 |
| SEC-02 existing `user@host` entries keep working | Yes | `lib.rs:84-106` same format; trimming only (R-4 note) |
| SEC-02 failed save shown | Yes | `main.ts:434-436` toast |
| Pipeline: deny product source unless implement/verify/release; allow docs/.claude/outside repo; never block on own errors | Yes | `pipeline.mjs:262-293`; tests pass; case gap R-7; test coverage R-6 |
| settings.json, checks.yml, package.json scripts | Yes | hooks wired to `hook-prompt`/`hook-gate`; workflow read-only token, pinned actions (SHAs not verified offline), runs typecheck, pipeline tests, build, clippy, `cargo test --lib`; scripts `typecheck`, `test:pipeline` |
| Must not change: saved passwords | Held | credential names identical for existing entries |
| Must not change: other security types (None, VNC, ARD) | Held | `mod.rs` arms 1/2/30 unchanged; only `Expect` built beforehand; `session_against_fake_ard_server` passes |
| Must not change: tabs/sessions | Held | `startSession` only gains an optional `trust` param; a tab is created only on success, so the retry does not leave a stray tab |
