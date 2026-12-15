# Backlog

Priorities: **P0** blocks trust or reliability, or is foundational; **P1** the next milestone of
value; **P2** later. Status: not started · in progress · implemented (code and tests, not yet
merged) · validated (merged with CI green, and checked on the platforms named) · blocked.
"Finding" says whether a suspected defect was confirmed in the source, at runtime, or not yet
checked. Evidence names tests, commands or work items.

## Foundation and trust

| ID | P | Item | Acceptance | Status | Finding | Evidence |
|---|---|---|---|---|---|---|
| ENG-01 | P0 | Adopt an engineering operating model (roles, skills, pipeline, CI gates) | Agents, skills, pipeline tool and hooks in `.claude/`; mapping and CI gap assessment in `docs/process/operating-model.md` | implemented | — | `npm run test:pipeline` 7/7 (gate parsing, stage exits, edit gate at every stage, bypass and its expiry, Windows path case); branch `foundation/operating-model-and-trust` |
| ENG-02 | P0 | Baseline: commands, CI inventory, current features | Real commands in `CLAUDE.md`; CI inventory in the operating model | implemented | — | `cargo test --lib` 32 passed; clippy 0 errors, 21 warnings; rustfmt 203 diffs (Windows, Dec 2026) |
| SEC-01 | P0 | Server identity for encrypted logins (VeNCrypt certificates were accepted unchecked; RSA-AES server keys too) | Trust on first use; unknown or changed identity stops the login before any credential is sent; the person sees the fingerprint(s) and approves; approval counts only for the identity Glance offered; a pinned server can't be downgraded to a login without identity; server text can't forge the prompt; a damaged or unreadable trust file never trusts anything; "Forget server identity" in machine settings | implemented | source-confirmed (`rfb/secure.rs` accepted any certificate) | `rfb::trust::tests::*` (incl. `approval_counts_only_for_what_glance_offered`, `the_file_round_trips_and_a_damaged_one_trusts_nothing`), `rfb::secure::tests::vencrypt_trust_on_first_use`, `rsa_aes_trust_on_first_use`, `rfb::tests::pinned_server_refuses_downgrade`, `server_reasons_cannot_carry_the_trust_marker` (fake servers assert nothing is sent before trust); independent code review PASS, security review FAIL → fixed → recheck; browser preview of both prompts. Not yet tried against a real TigerVNC / wayvnc server |
| SEC-02 | P0 | VNC passwords with no username were never remembered (the box was shown and ignored) | Saved and filled in with or without a username; save failures shown; existing `user@host` entries keep working | implemented | source-confirmed (`main.ts` required a username to save or look up) | `credential_tests::names` pins the stored name format (it would also pass before this change: the fix itself is in `main.ts`, which has no unit tests yet, QA-01); browser preview (mocked store). Not yet tried against the real Windows Credential Manager / Keychain |
| SEC-03 | P0 | Sharing: consent, denial, firewall failure, Tailscale loss, stopping share | Each verified on a real Windows machine; active-sharing indicator; no bypass | not started | not yet checked | — |
| SEC-04 | P0 | Credential lifecycle: clear secrets from UI and reconnect state after explicit disconnect; actionable keychain errors; redacted logs | — | in progress | save errors now shown (part of SEC-02); the rest not yet checked | — |
| SEC-05 | P0 | Threat model; decoder fuzzing plan; release signing status | `docs/security/THREAT-MODEL.md` current; fuzz targets for the decoders | in progress | — | Threat model started in this change |
| UX-01 | P0 | Visual system derived from the Genome reference | Token mapping recorded; shared primitives; light/dark/system; contrast checked; before/after screenshots | in progress | — | Reference inspected; mapping proposed in `docs/design/ux-guide.md`; not applied to the app yet |
| SEC-07 | P0 | Server identity for Apple ARD and VNC-password logins (W-03): warn before sending credentials to an unpinned server over these, or prefer encrypted logins when offered; decide with the owner (it changes what Mac users see) | Design and owner decision first | not started | source-confirmed by the security review | — |
| SEC-08 | P2 | Remember one identity per login family per server (a server offering both RSA-AES and VeNCrypt), and tell the person once when the trust file couldn't be read | — | not started | review finding (R-2, F-3) | — |
| REL-01 | P1 | Harden `build.yml`: pin actions by commit, a top-level `permissions: contents: read` (write only where the release job needs it), `persist-credentials: false` in jobs that later hold signing secrets | All `uses:` pinned with a version comment; least-privilege token; no persisted credentials (from the WI-002 security review) | not started | — | — |
| REL-02 | P3 | Build Linux in CI | A Linux job builds the AppImage/deb so the Linux icon and app are checked (owner accepted Linux untested in WI-002) |
| REL-02 | P2 | Dependency licence and advisory checks in CI | `cargo deny` or equivalent, `npm audit` policy | not started | — | — |
| REL-03 | P1 | Format the Rust code and gate `cargo fmt --check`; then `clippy -D warnings` | Both in `checks.yml` | not started | — | — |
| QA-01 | P1 | TypeScript unit tests for UI logic (trust prompt, credential flow, prefs) | A test runner in CI; tests for the flows named | not started | — | Needs a dependency decision |

## Device experience and core

| ID | P | Item | Status |
|---|---|---|---|
| CORE-01 | P1 | Stable device/endpoint identity (Tailscale node ID; manual endpoints separate) with an idempotent migration of saved machines and credentials | not started |
| CORE-02 | P1 | Aliases used everywhere; probes respect custom ports; host/port validation | not started |
| CORE-03 | P1 | Discovery updates without jitter or focus loss; stale status expires | not started |
| CORE-04 | P0 | Connection diagnostics: staged evidence (Tailscale, peer, direct/relay, port, auth, certificate) and next steps; safe export | not started |
| CORE-05 | P0 | Automatic reconnect: bounded backoff, cancellable, no retry on bad credentials or a refused identity | not started |
| UX-02 | P1 | Device workspace: favorites, recent, groups, grid/list, filters, keyboard | not started |
| UX-03 | P1 | Onboarding: Tailscale state, host setup per OS, first-frame activation | not started |
| UX-04 | P1 | Session toolbar: pin, quality, clipboard and transfer controls, discoverable shortcuts | not started |
| UX-05 | P1 | Tabs and detached windows: preferences and focus preserved; background rendering measured | not started (tabs shipped in 0.4.1) |
| UX-06 | P1 | Accessibility basics app-wide: `:focus-visible` ring on every control, `prefers-reduced-motion` for dialog/overlay/spinner animations, live region for toasts, Dark primary-button text contrast (white on `#6d8bff` is 3.1:1); fold into WI-002 (from WI-001 UX review) | not started |
| UX-07 | P3 | macOS menu-bar template glyph (app mark as a one-colour template image) instead of the colour tile (from WI-002 UX review) | not started |
| UX-08 | P3 | Categorical colours for tags or groups at the status lightness band, if UX-02 needs them (from WI-002 UX review) | not started |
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
