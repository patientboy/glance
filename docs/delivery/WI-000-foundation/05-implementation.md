# WI-000 Implementation: operating model, server identity, VNC-password saving

Gate: READY

Bootstrap work item: made before the pipeline existed (see `docs/process/operating-model.md`,
"How this change itself was made"). Requirements are the backlog entries ENG-01, ENG-02, SEC-01
and SEC-02. The reviews in this folder were written by separate agents that didn't write the code.

## What was built

- `.claude/`: agents, the `deliver` and `check` skills, the pipeline tool with its hooks and tests.
- `.github/workflows/checks.yml`: type-check, pipeline tests, frontend build, clippy, Rust tests.
- SEC-01: trust on first use for VeNCrypt X.509 certificates and RSA-AES server keys
  (`src-tauri/src/rfb/trust.rs`, `secure.rs`, `mod.rs`), the trust prompt and "Forget server
  identity" (`index.html`, `src/main.ts`, `src/style.css`).
- SEC-02: VNC passwords saved and filled in without a username; save failures shown (`src/main.ts`).

## Review findings and how they were handled

| Finding | Severity | Handling |
|---|---|---|
| Security F-1: pinned server downgraded to ARD / VNC auth / none | High | Fixed: a pinned endpoint only accepts its login family. Test `rfb::tests::pinned_server_refuses_downgrade` |
| Security F-2: server refusal text could forge a mild trust prompt | Medium | Fixed: Rust accepts only approvals of what it offered; server text loses the marker; the UI requires the marker at the start. Tests `approval_counts_only_for_what_glance_offered`, `server_reasons_cannot_carry_the_trust_marker` |
| Security F-3: unreadable trust file overwritten; no fsync | Low | Fixed: only "not found" means empty; unreadable means memory only; sync before rename. Test `the_file_round_trips_and_a_damaged_one_trusts_nothing` |
| Security F-4: webview could approve without asking | Info | Closed by the F-2 fix |
| Code R-1: no identity for VNC-auth logins | Should fix | Pinned servers: fixed by F-1. Unpinned: recorded as W-03 / SEC-07 (needs an owner decision) |
| Code R-2: one identity per endpoint | Should fix | False warnings removed by F-1 (a pinned server stays in its family); the rest is SEC-08 |
| Code R-3: damaged-file handling untested | Should fix | Fixed (test above) |
| Code R-4: SEC-02 has no test that fails without it | Should fix | Not fixed: the change is in `main.ts`, which has no unit test runner (QA-01). Verified in the browser preview with a mocked store |
| Code R-5: raw marker shown if identity changes on retry | Should fix | Fixed: `withTrust` asks again, up to three times |
| Code R-6: edit-gate tests skipped when state exists | Should fix | Fixed: tests use their own state folder; every stage, bypass and its expiry tested |
| Code R-7: edit gate case-sensitive on Windows | Nit | Fixed, with a test |
| Code R-8: deprecation warning in a test | Nit | Fixed (same allowance and reason as the client code) |
| Code R-9: failed save fails the connection | Nit | Fixed: logged, kept in memory |
| Code R-10: `forget_server_identity` unvalidated | Nit | Fixed: host checked |

## Tests

`cargo test --lib` 37 passed; `npm run test:pipeline` 7 passed; `npm run typecheck` and
`npm run build` pass; clippy 0 errors, 20 warnings (21 before). Windows only; other platforms are
built by CI, not tested. Not tried against a real TigerVNC or wayvnc server, or the real
credential stores.
