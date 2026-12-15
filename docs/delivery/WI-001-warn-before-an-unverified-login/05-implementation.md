# WI-001 Implementation: Warn before an unverified login

Gate: READY
Checks: PASS (typecheck; pipeline tests 8/8; build; clippy 0 errors, 20 pre-existing warnings; cargo test --lib 49/49; Windows, 2026-12-15)

## What was built

Before Glance sends an Apple (Screen Sharing, type 30) or VNC-password (type 2) login to a
server that never proved an identity, Rust stops after the version string, before even naming the
login type, and the app warns. "Connect anyway" counts once, only for the endpoint and login Rust
offered. "Don't warn me again" is offered and honoured only while the connected address is a
Tailscale one (owner's decision). RSA-AES is preferred over Apple's login when both are offered.
Forget server identity also forgets the choice.

## Files changed

- `src-tauri/src/rfb/trust.rs`: `Login`, `Proceed`, `Unverified` + `UNVERIFIED_LOGIN` marker,
  `decide_login`, `LoginGrant` (only `check_login` makes one), `is_tailnet`, `check_login`,
  `set_ack_store`, generic `load` / `save_map`, `forget` clears pins, choices and offers first.
- `src-tauri/src/rfb/mod.rs`: `ConnectOptions.unverified`, `#[serde(skip)] tailnet` set in
  `start` from the socket's peer address; RSA-AES before Apple's login; `weak_login_grant` before
  the type byte (3.7+) and in the 3.3 branch; arms 2 and 30 refuse without a grant; `read_reason`
  scrubs both markers.
- `src-tauri/src/lib.rs`: loads `unverified-logins.json` at start-up.
- `index.html`, `src/main.ts`, `src/style.css`: the `#unverified` dialog, `askUnverified`,
  `unverifiedFrom`, `withTrust` handling both questions, `startSession` answers, Reconnect reuse,
  `--warn` / `--warn-tint` tokens, a focus ring in both identity dialogs, `#login-error`
  `role="alert"` and focus back to the password, the Forget message.
- `vite.config.ts`: Vite no longer watches `src-tauri/` (deviation, below).
- `.claude/pipeline/`: `start` without `--track` dropped the title's first word (found opening
  this work item); fixed with a test.

## Requirements

| Id | Done | How it was checked |
|---|---|---|
| FR-1 | yes | `rfb::tests::unverified_login_sends_nothing` (3.889 Apple, 3.8 VNC, VNC with no username, 3.3, 3.5): only the version reaches the server |
| FR-2 | yes | Browser preview: title, address, message per login, hint, focus on "Don't connect", Escape declines |
| FR-3 | yes | `trust::tests::login_approval_counts_only_for_what_glance_offered`, `login_decisions`, `rfb::tests::connect_anyway_sends_only_for_offered_kind` |
| FR-4 | yes | Preview: decline shows "Not connected: your password wasn't sent.", no `save_password` / `forget_password`, nothing saved for the machine, focus on the password |
| FR-5 | yes, Tailscale only | `remembering_only_on_tailscale_addresses` (incl. the same name off the tailnet asks again); preview: box hidden for a non-Tailscale address, `remember: true` sent when ticked |
| FR-6 | yes | `forget_clears_identity_and_acknowledgement` |
| FR-7 | yes | `encrypted_login_preferred_over_ard` (129 and 5) |
| FR-8 | yes | `none_login_never_warns`; existing `pinned_server_refuses_downgrade` |
| FR-9 | yes | Preview: Reconnect with the same login answers silently with `remember: false`; a different login asks |
| NFR-1 | yes | `server_reasons_cannot_carry_the_trust_marker` (refusal and 3.8 login-failure reasons, split markers); preview: marker inside other text or not at the start shows as plain text |
| NFR-2 | yes | `acknowledging_never_touches_the_pin_file`, existing `the_file_round_trips_and_a_damaged_one_trusts_nothing` |
| NFR-3 | yes | Preview in Dark and Light, 375 px (no overflow, 36 px buttons), tab order box → Don't connect → Connect anyway |

## Deviations from the design

- Owner decision at the checkpoint: "Don't warn me again" only for Tailscale addresses. Rust
  decides from the connected socket's address (`tailnet`, not settable by the app) and adds
  `can_remember` to the marker so the box is shown only then.
- Early security review E-1: a remembered choice is honoured only while `tailnet` is true.
  E-3: `forget` clears everything before saving. E-2 (carrier-grade NAT range) recorded in W-03.
- Two existing tests that connect with an acknowledged login now say their peer is a Tailscale
  one (`session_against_fake_ard_server`, `host::tests` rig): a precondition, no assertion changed.
- `vite.config.ts` ignores `src-tauri/`: a stale Rust build folder crashed Vite's watcher during the
  preview. Matches Tauri's own template.

## Tests

`cargo test --lib`: 49 passed (12 new). After the security code review: `acknowledging_never_touches_the_pin_file`
now goes through `check_login` / `forget` with real files and an unwritable acknowledgement file;
`forget_clears_identity_and_acknowledgement` covers an unwritable pin file (E-3);
`secure::tests::failed_rsa_aes_login_never_falls_back_to_ard` (SEC-7). Reconnect now reuses only
what the last successful connection answered (security Low note). `npm run test:pipeline` 8 passed.
Browser preview with mocked commands (here and by the UX verifier); no real Mac or VNC server tried.
