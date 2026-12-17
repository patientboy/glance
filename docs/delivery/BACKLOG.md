# Backlog

Priorities: **P0** blocks trust or reliability, or is foundational; **P1** the next milestone of
value; **P2** later. Status: not started · in progress · implemented (code and tests, not yet
merged) · merged (on main with CI green, not yet checked on the platforms named) · validated (merged with CI green, and checked on the platforms named) · blocked.
"Finding" says whether a suspected defect was confirmed in the source, at runtime, or not yet
checked. Evidence names tests, commands or work items.

## Foundation and trust

| ID | P | Item | Acceptance | Status | Finding | Evidence |
|---|---|---|---|---|---|---|
| ENG-01 | P0 | Adopt an engineering operating model (roles, skills, pipeline, CI gates) | Agents, skills, pipeline tool and hooks in `.claude/`; mapping and CI gap assessment in `docs/process/operating-model.md` | merged | — | `npm run test:pipeline` 7/7 (gate parsing, stage exits, edit gate at every stage, bypass and its expiry, Windows path case); branch `foundation/operating-model-and-trust`; merged in #8 (3f698b2) |
| ENG-02 | P0 | Baseline: commands, CI inventory, current features | Real commands in `CLAUDE.md`; CI inventory in the operating model | merged | — | `cargo test --lib` 32 passed; clippy 0 errors, 21 warnings; rustfmt 203 diffs (Windows, Dec 2026); merged in #8 (3f698b2) |
| SEC-01 | P0 | Server identity for encrypted logins (VeNCrypt certificates were accepted unchecked; RSA-AES server keys too) | Trust on first use; unknown or changed identity stops the login before any credential is sent; the person sees the fingerprint(s) and approves; approval counts only for the identity Glance offered; a pinned server can't be downgraded to a login without identity; server text can't forge the prompt; a damaged or unreadable trust file never trusts anything; "Forget server identity" in machine settings | merged | source-confirmed (`rfb/secure.rs` accepted any certificate) | `rfb::trust::tests::*` (incl. `approval_counts_only_for_what_glance_offered`, `the_file_round_trips_and_a_damaged_one_trusts_nothing`), `rfb::secure::tests::vencrypt_trust_on_first_use`, `rsa_aes_trust_on_first_use`, `rfb::tests::pinned_server_refuses_downgrade`, `server_reasons_cannot_carry_the_trust_marker` (fake servers assert nothing is sent before trust); independent code review PASS, security review FAIL → fixed → recheck; browser preview of both prompts. Not yet tried against a real TigerVNC / wayvnc server; merged in #8 (3f698b2), released in v0.5.0 |
| SEC-02 | P0 | VNC passwords with no username were never remembered (the box was shown and ignored) | Saved and filled in with or without a username; save failures shown; existing `user@host` entries keep working | merged | source-confirmed (`main.ts` required a username to save or look up) | `credential_tests::names` pins the stored name format (it would also pass before this change: the fix itself is in `main.ts`, which has no unit tests yet, QA-01); browser preview (mocked store). Not yet tried against the real Windows Credential Manager / Keychain; merged in #8 (3f698b2), released in v0.5.0 |
| SEC-03 | P0 | Sharing: consent, denial, firewall failure, Tailscale loss, stopping share | Each verified on a real Windows machine; active-sharing indicator; no bypass | not started | not yet checked | — |
| SEC-04 | P0 | Credential lifecycle: clear secrets from UI and reconnect state after explicit disconnect; actionable keychain errors; redacted logs | — | in progress | save errors now shown (part of SEC-02); the rest not yet checked | — |
| SEC-05 | P0 | Threat model; decoder fuzzing plan; release signing status | `docs/security/THREAT-MODEL.md` current; fuzz targets for the decoders | in progress | — | Threat model started in this change |
| UX-01 | P0 | Visual system derived from the Genome reference | Token mapping recorded; shared primitives; light/dark/system; contrast checked; before/after screenshots | merged | — | WI-002: tokens applied app-wide, `npm run check:style` gate in CI; merged in #10 (759b451), released in v0.5.0. Not looked at on a real Mac, phone or high-DPI screen |
| SEC-07 | P0 | Server identity for Apple ARD and VNC-password logins (W-03): warn before sending credentials to an unpinned server over these, or prefer encrypted logins when offered; decide with the owner (it changes what Mac users see) | Design and owner decision first | merged | source-confirmed by the security review | WI-001: warn before an unverified login, owner decisions recorded there; merged in #9 (6137c97), released in v0.5.0. Not yet tried against a real Mac (ARD) |
| SEC-08 | P2 | Remember one identity per login family per server (a server offering both RSA-AES and VeNCrypt), and tell the person once when the trust file couldn't be read | — | not started | review finding (R-2, F-3) | — |
| SEC-09 | P2 | Use the stronger Tailscale check (`tailscale status` Running and the socket's local address is one of this machine's Tailscale IPs) for manual connects too, not only automatic reconnects; today manual connects still treat any 100.64/10 peer as a Tailscale machine (E-2) | Same check and tests as WI-003, fail closed | not started | design note (WI-003 02-design.md) | — |
| SEC-10 | P1 | Set a content security policy (`csp` is `null` in `tauri.conf.json`) and narrow which page code can call `get_saved_password`; today any script injected into the page could read saved passwords (not exploitable now: server text is shown with `textContent`) | A CSP that blocks inline and remote script; the app still works on every platform | not started | source-confirmed (WI-004 security review F-2) | — |
| SEC-11 | P3 | A connection check (or any short probe) to a Glance sharing host leaves its consent prompt open after the probe disconnects; close it in `share.rs` when the viewer goes away | — | not started | WI-004 security review F-9 | — |
| REL-01 | P1 | Harden `build.yml`: pin actions by commit, a top-level `permissions: contents: read` (write only where the release job needs it), `persist-credentials: false` in jobs that later hold signing secrets | All `uses:` pinned with a version comment; least-privilege token; no persisted credentials (from the WI-002 security review) | implemented | — | branch `chore/backlog-and-rel-01`: every `uses:` in `build.yml` pinned to the commit its major tag pointed at (same code as before), top-level `permissions: contents: read`, `persist-credentials: false` on every checkout; `checks.yml` already was. The release job can only be exercised by a tag; independent security review PASS (L-1: `dtolnay/rust-toolchain` is pinned to the `stable` branch head, so Rust itself still floats) |
| REL-04 | P3 | Build Linux in CI | A Linux job builds the AppImage/deb so the Linux icon and app are checked (owner accepted Linux untested in WI-002) | not started | — | — |
| REL-02 | P2 | Dependency licence and advisory checks in CI | `cargo deny` or equivalent, `npm audit` policy | not started | — | — |
| REL-03 | P1 | Format the Rust code and gate `cargo fmt --check`; then `clippy -D warnings` | Both in `checks.yml` | not started | — | — |
| REL-05 | P2 | Move CI actions off Node.js 20 (GitHub now forces them onto Node.js 24 and warns): checkout, setup-node, upload/download-artifact, setup-gradle to their Node 24 majors; add a Dependabot config for `github-actions` so the pins get updates (REL-01 review L-2) | Pinned to the new majors; a tag build (the only run of the release job) passes | not started | runtime-confirmed (v0.5.0 build annotations) | — |
| REL-06 | P2 | Keep signing secrets out of pull-request builds: gate the Tauri and Android signing steps on `github.event_name != 'pull_request'` (same-repo branches get the secrets today; forks don't) | Pull-request builds still build and test, unsigned | not started | source-confirmed (REL-01 review L-3) | — |
| QA-01 | P1 | TypeScript unit tests for UI logic (trust prompt, credential flow, prefs) | A test runner in CI; tests for the flows named | not started | — | Needs a dependency decision |

## Device experience and core

| ID | P | Item | Status |
|---|---|---|---|
| CORE-01 | P1 | Stable device/endpoint identity (Tailscale node ID; manual endpoints separate) with an idempotent migration of saved machines and credentials | not started |
| CORE-02 | P1 | Aliases used everywhere; probes respect custom ports; host/port validation | not started |
| CORE-03 | P1 | Discovery updates without jitter or focus loss; stale status expires | not started |
| CORE-04 | P0 | Connection diagnostics: staged evidence (Tailscale, peer, direct/relay, port, auth, certificate) and next steps; safe export | merged (WI-004, #13 as ab9e0da; released in v0.6.0; not yet tried against real servers) |
| CORE-05 | P0 | Automatic reconnect: bounded backoff, cancellable, no retry on bad credentials or a refused identity | merged (WI-003, #12 as d0b7203; released in v0.6.0; not yet tried on a real network drop or server) |
| UX-02 | P1 | Device workspace: favorites, recent, groups, grid/list, filters, keyboard | in progress (WI-005, branch `wi-005-machines-workspace`) |
| UX-03 | P1 | Onboarding: Tailscale state, host setup per OS, first-frame activation | not started |
| UX-04 | P1 | Session toolbar: pin, quality, clipboard and transfer controls, discoverable shortcuts | not started |
| UX-05 | P1 | Tabs and detached windows: preferences and focus preserved; background rendering measured | not started (tabs shipped in 0.4.1) |
| UX-06 | P1 | Accessibility basics app-wide: `:focus-visible` ring on every control, `prefers-reduced-motion` for dialog/overlay/spinner animations, live region for toasts, Dark primary-button text contrast (white on `#6d8bff` is 3.1:1); fold into WI-002 (from WI-001 UX review) | merged (WI-002, #10; released in v0.5.0) |
| UX-07 | P3 | macOS menu-bar template glyph (app mark as a one-colour template image) instead of the colour tile (from WI-002 UX review) | not started |
| UX-08 | P3 | Categorical colours for tags or groups at the status lightness band, if UX-02 needs them (from WI-002 UX review) | not started |
| UX-09 | P2 | Phones: check the session as soon as the app returns to the foreground instead of waiting up to 27 s on a frozen screen (from WI-003 UX review) | not started |
| UX-10 | P2 | After a failed password, offer "Log in…" to type it again instead of only Reconnect, which resends the same one (from WI-003 UX review) | not started |
| UX-11 | P3 | Desktop toolbar overflows a 375 px window when the phone layout is off (pre-existing; found in WI-003 UX verify) | not started |
| SEC-06 | P1 | Clipboard policy (off / manual / both ways); hide vs remove vs forget credentials | not started |

## Expansion

| ID | P | Item | Status |
|---|---|---|---|
| FEAT-01 | P1 | SSH terminal (host-key verification, agent/keys, Tailscale SSH where supported), after an architecture and security review | not started |
| FEAT-02 | P1 | Service bookmarks: manually configured or explicitly advertised endpoints; no scanning | not started |
| FEAT-03 | P1 | Taildrop progress, history, retry and cancel where supported | not started |
| FEAT-04 | P1 | Adaptive quality with hysteresis and manual override, after a baseline | not started |
| FEAT-05 | P1 | Mobile: QR/profile import without secrets; touch and reconnect improvements | not started |
| FEAT-06 | P1 | Unattended Windows access (service): its own ADR, threat model, privileged security review and owner approval | not started |
| FEAT-07 | P2 | Opt-in notifications (wake, availability, incoming share) | not started |
| FEAT-08 | P2 | Command palette | not started |
| FEAT-09 | P2 | Deep links / CLI that can't bypass trust or consent | not started |

Deferred until there's demand and a technical case: a mandatory account or cloud service, AI
features, fleet management, monitoring, full RDP, Linux screen-sharing host.
