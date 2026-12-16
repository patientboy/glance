# Glance

The native remote access workspace for Tailscale: discover, connect, control. Tauri 2 with a Rust
core (`src-tauri/`) and a TypeScript UI without a framework (`index.html`, `src/`). Windows, macOS,
Linux, Android and iOS. `README.md` has the features and layout; `docs/` the guides and designs.

## Every change goes through the delivery pipeline

A message that asks for any change to Glance (a feature, behaviour, the look or wording, the
build or CI, a bug fix) is a requirement. Run the `deliver` skill before touching product source.
Each stage hands a written document to the next, in `docs/delivery/WI-nnn-title/`:

| # | Stage | Who | Document |
|---|---|---|---|
| 1 | requirements | `product-analyst` | `01-requirements.md` |
| 2 | design | `systems-architect` | `02-design.md` (+ ADRs in `docs/design/`) |
| 3 | security | `security-reviewer` | `03-security-review.md` (+ `docs/security/THREAT-MODEL.md`) |
| 4 | ux | `ux-designer` | `04-ux-review.md` |
| 5 | implement | the main session | the change, its tests, `05-implementation.md` |
| 6 | verify | `check` skill, `code-reviewer`, `security-reviewer`, `ux-designer` | `05-code-review.md`, sign-offs in 03, 04, 05 |
| 7 | release | `release-engineer` | pull request with green CI, `06-release.md` |

`node .claude/pipeline/pipeline.mjs status` says where a work item stands; `advance` moves it on
once its checks pass. Hooks remind you of the open work item on every message and refuse edits to
product source (`src/`, `src-tauri/`, `index.html`, `public/`, `.github/`, package and build
config) until the work item reaches implement. Questions, diagnosis, and changes to `docs/`,
`.claude/`, `CLAUDE.md` and `README.md` need no work item. The process is skipped only when the
owner says so: `node .claude/pipeline/pipeline.mjs bypass "<their words>"` (lapses after 4 hours).

## Rules that hold for every change

- **Branches and pull requests.** `main` changes only through a reviewed pull request with the
  `Checks` and `Build` workflows green. Never push to `main`, tag, publish a release, or touch
  signing keys or repository secrets: the owner does those.
- **Independent review is real or it is reported missing.** A reviewer never reviews its own
  work; if no independent reviewer ran, say so rather than presenting your own reading as one.
- **Tests prove behaviour.** Reproduce a defect first; a fix comes with a test that fails without
  it. Never skip, weaken or delete a failing test to get a pass.
- **Trust and credentials.** Passwords live only in the OS credential store (never localStorage,
  logs or errors). Encrypted logins check the server's identity before anything derived from the
  password is sent (`src-tauri/src/rfb/trust.rs`); a new or changed identity needs the person's
  approval. Sharing this computer stays Tailscale-only, checked with `tailscale whois`, with
  consent for anyone but the owner's own devices.
- **Narrow native surface.** Every Tauri command validates its input in Rust; capabilities in
  `src-tauri/capabilities/` stay as narrow as the feature; nothing runs a shell with input from the
  webview or the network.
- **Existing users' data stays readable.** Saved machines (localStorage `glance.hosts`), app-data
  files and credential names keep working, or come with an idempotent migration.
- **Every platform or say which.** Code behind `cfg` gates must compile everywhere Glance ships.
  Report what was tested on which platform; simulation is not a real machine.
- **The interface** uses CSS custom properties (tokens) only, in System, Light and Dark themes;
  inline SVG icons; nothing loaded from another site; keyboard and touch both work.
- **No personal data in the repository**: no personal paths, emails, machine names or addresses
  from the owner's tailnet in code, docs, tests or fixtures.

## Commands

```sh
npm ci                          # install
npm run typecheck               # TypeScript
npm run test:pipeline           # the pipeline tool's tests
npm run build                   # frontend (tsc + vite) into dist/
cd src-tauri && cargo clippy --all-targets && cargo test --lib
npm run tauri dev               # run the app
npm run tauri build             # installer for this OS
```

The `check` skill runs the gates in CI's order and covers the browser preview with mocked Tauri
commands. CI: `.github/workflows/checks.yml` (fast gates, every pull request) and `build.yml` (all
platforms; on a `v*` tag it publishes the signed release). How this process was adapted and what
CI does and doesn't enforce: `docs/process/operating-model.md`. Open work: `docs/delivery/BACKLOG.md`.
