# How Glance is built: operating model and CI

Glance's development process was adapted in December 2026 from the engineering practices of
another of the owner's projects: its agent roles, skills, delivery pipeline, hooks and CI. Only the
reusable engineering intent was carried over. Everything specific to that product (its domain,
hosting, deployment, data, customers, names, integrations and scripts) was left behind. This page
records what was taken, how it was adapted, and what is and isn't enforced.

## How this change itself was made

The change that introduced this process could not go through it: the pipeline tool, hooks and
agents didn't exist yet. It was made on a branch and checked with the same gates (`check` skill)
plus two independent reviews by separate agents that hadn't written the code: a code review
(PASS, with should-fix items, fixed) and a security review (FAIL on a downgrade to logins
without server identity, and on a trust prompt a server's text could forge; both fixed with tests
and rechecked). The review records are in `docs/delivery/WI-000-foundation/`. There are no
requirements or design documents for it beyond the backlog entries ENG-01, ENG-02, SEC-01 and
SEC-02. Every change after it goes through the pipeline.

## What the source contained

5 agent definitions (analyst, architect, security reviewer, UX designer, release engineer), 3
skills (a delivery pipeline, a package build, and a product-specific user-guide refresher with
media scripts), a pipeline state tool (Python) wired to 2 hooks, a dev-server launch file, and in
its repository a pull-request CI workflow and a merge-ready notifier. Deployment and production
workflows were deliberately not read. Nothing from the source was executed.

## Practice mapping

| ID | Practice (generalized) | Disposition | In Glance | Why | Validation |
|---|---|---|---|---|---|
| OM-01 | One work item per change, moving through fixed stages, each handing a written document to the next | Adopt | `.claude/skills/deliver/SKILL.md`, `docs/delivery/` | The stage order is what stopped "building the wrong thing well" | Skill reviewed against the tool's stage list |
| OM-02 | A stage is left only when its document carries an exact gate line, checked by a tool | Adapt | `.claude/pipeline/pipeline.mjs` (Node port; stages end in a pull request instead of a deploy package) | Python isn't part of Glance's toolchain; Node is | `npm run test:pipeline`: 5 tests pass (gate parsing, stage exits, hook decisions) |
| OM-03 | A hook reminds the session of the open work item on every message | Adopt | `.claude/settings.json` → `hook-prompt` | Keeps long sessions on the process | Test: hook always returns context JSON |
| OM-04 | A hook refuses product-source edits before the implement stage; the owner can skip it, with their words recorded, for 4 hours | Adapt | `hook-gate`; product source = `src/`, `src-tauri/`, `index.html`, `public/`, `.github/`, package/build config | Same intent; Glance's layout | Test: denies `src/main.ts` with no work item, allows `docs/`, paths outside the repo, and broken input |
| OM-05 | Role separation: analyst, architect, security reviewer (design / early / code), UX designer (design / verify), release engineer | Adapt | `.claude/agents/` (`product-analyst`, `systems-architect`, `security-reviewer`, `ux-designer`, `release-engineer`) | Rewritten for Tauri/Rust/TypeScript, Tailscale, VNC, sharing, updater signing | Frontmatter uses only `name`, `description`, `tools`, `model` |
| OM-06 | Reviewers write documents, never product code; reports are short with a fixed first line | Adopt | Every agent's closing rules | Keeps reviews independent and the record honest | In each agent file |
| OM-07 | Independent review of the actual diff | Adapt (strengthened) | New `code-reviewer` agent; `Review gate` in `05-code-review.md` checked by the tool | The source relied on security and UX sign-off; the brief asks for an explicit correctness reviewer | Tool test: verify stage blocks without `Review gate: PASS` |
| OM-08 | Risk-based tracks: a fast track for small contained changes; anything touching sensitive areas is standard however small | Adapt | `deliver` skill, `product-analyst` | Sensitive areas redefined: credentials, server identity, sharing, stored data, capabilities, dependencies, CI/release | — |
| OM-09 | Riskiest part built first and security-reviewed as soon as it works | Adopt | `deliver` stage 5, `security-reviewer` mode early | — | — |
| OM-10 | Scoped tests while fixing; one full run at the end; never record a failing run as a pass | Adopt | `deliver`, `check` skill | — | — |
| OM-11 | Blocking questions only for the owner's decisions, worded for a non-developer with a recommendation | Adopt | `product-analyst` | — | — |
| OM-12 | Checkpoint for the owner's go-ahead before building risky changes | Adapt | `deliver` checkpoint list | Glance's risks (who can connect, credentials, signing) | — |
| OM-13 | Specialist briefs that can't stall (heading first, save per section, continue rather than restart) | Adopt | `deliver` | — | — |
| OM-14 | Time estimates quoted from real runs with a worst case | Adopt | `deliver` | — | — |
| OM-15 | Standing documents kept short; replace, don't append | Adapt | `docs/security/THREAT-MODEL.md`, `docs/design/ux-guide.md` | Started small here | — |
| OM-16 | Pull-request CI: read-only token, pinned actions, `persist-credentials: false`, timeouts, quick deterministic checks | Adopt | `.github/workflows/checks.yml` | — | Runs on this change's pull request (see below) |
| OM-17 | Package checks that refuse to ship secrets or personal data | Adapt | `CLAUDE.md` rule; `release-engineer` checks workflows read signing secrets only on tag builds | Glance has no deploy package; releases are CI-built | — |
| OM-18 | Release notes and exact commands for the owner; the owner alone deploys | Adapt | `release-engineer`, `06-release.md` | Here: the owner merges and tags | — |
| OM-19 | Drafting the next queued item while the current one is in verify; a request queue | Defer | — | Useful once there's a steady queue; adds tool surface now | — |
| OM-20 | Merge-ready notice to a chat channel | Omit | — | External integration with no Glance need | — |
| OM-21 | Product-specific skills (user guide video, package build for a hosting target) | Omit | — | Domain-specific | — |
| OM-22 | Dev-server launch configuration | Defer | — | The `check` skill documents the preview; add a launch file when a second person needs it | — |
| OM-23 | Dependency pin and licence checks in CI | Defer | Backlog `REL-02` | Lockfiles pin today; a licence check needs a tool choice | — |

No permissions, bypasses, credentials, environment names, service accounts or deploy commands were
carried over. The hooks run only the local pipeline tool.

## CI: what runs, what's enforced

| Gate | Where | Runs | Enforced? |
|---|---|---|---|
| TypeScript type-check | `checks.yml` / web | every PR, push to main | Runs; **merge enforcement needs branch protection (below)** |
| Pipeline tool tests | `checks.yml` / web | same | same |
| Frontend build | `checks.yml` / web | same | same |
| Clippy (errors) | `checks.yml` / rust (Windows) | same | same; warnings don't fail yet |
| Rust unit/integration tests | `checks.yml` / rust, and `build.yml` / Windows | same | same |
| Platform builds: Windows, macOS, Android, iOS | `build.yml` | every PR, push to main, tags | same |
| Signed release, `latest.json` | `build.yml` / release | `v*` tags only | Owner-triggered; signing secrets only on tag builds |
| Independent review | `code-reviewer`, `security-reviewer`, `ux-designer` | each work item | Process (pipeline tool + hooks), not a GitHub check |

### Gaps, in priority order

1. **Branch protection is not configured by this change** (it needs repository admin). To make
   the checks binding, in GitHub → Settings → Rules → New branch ruleset for `main`: require a pull
   request before merging; require status checks `TypeScript and pipeline`,
   `Rust lint and tests (Windows)`, `Windows (installer)`, `macOS (universal .dmg)`,
   `Android (.apk)`, `iOS (unsigned .ipa)`; block force pushes. Until then the checks are visible
   but not enforced.
2. **`cargo fmt` isn't a gate**: 203 formatting differences today. Formatting the codebase in one
   pull request, then adding `cargo fmt --check`, is backlog `REL-03`.
3. **Clippy warnings don't fail** (21 today, all style). Fix them, then add `-D warnings`.
4. **`build.yml` uses unpinned action tags** (`@v4`); `checks.yml` pins by commit. Pinning
   `build.yml` too is backlog `REL-01`.
5. **No TypeScript unit tests.** UI logic is checked by type-checking and the browser preview with
   mocked commands. A test runner is a dependency decision (backlog `QA-01`).
6. **Rust tests run on Windows only.** macOS, Linux, Android and iOS are built, not tested; the
   sharing server's capture and input code is Windows-only and needs a real desktop to test.
7. **No decoder fuzzing** of the RFB client against hostile servers (backlog `SEC-05`).
