# WI-002 Security review: Genome palette, extra colours and new icons

Gate: PASS WITH CONDITIONS

Mode: design. Reviewed 2026-12-15 against `01-requirements.md`, `02-design.md`, ADR-002,
`docs/security/THREAT-MODEL.md`, `.github/workflows/build.yml`, `.github/workflows/checks.yml`,
`package.json` / `package-lock.json`, `src/main.ts` (`toast()` and its callers),
`src-tauri/tauri.conf.json`. Proportionate: this is CSS, markup, PNG/SVG files, one Node script
and three CI steps. No Rust, command, capability, stored data or credential path changes.

## What the design leans on, checked

- **No new dependency (NFR-3).** True as designed. `@tauri-apps/cli` is already a devDependency,
  locked at 2.13.1 with an integrity hash (`package-lock.json:877-880`), the same version the
  architect used to confirm `tauri icon` behaviour. `check-style.mjs` is specified to import only
  `node:fs`/`node:path`; its test uses `node --test` (built in). Nothing remote is loaded.
- **`npx tauri icon` downloads nothing.** It runs after `npm ci` in both phone jobs, so `npx`
  resolves `node_modules/.bin/tauri` from the lockfile, as the existing `npx tauri android init`
  and `ios init` steps already do. If the local bin were missing `npx` could fall back to the
  unrelated registry package `tauri`; that would need `npm ci` to have failed first, which fails
  the job. Same exposure as the existing steps, not new.
- **No secrets in the new steps.** True. In `build.yml` the Android secrets are scoped to the
  `Sign APK` step's `env` (`:191-194`), which runs after the icon step; the iOS job has no
  secrets. The updater signing secrets are in the Windows/macOS jobs, which the design doesn't
  change. Fork pull requests get no secrets anyway.
- **`checks.yml` stays read-only.** True: `permissions: contents: read`, `persist-credentials:
  false`, pinned actions, no secrets (`checks.yml:11-12, 24-29`). Two `npm run` steps that read
  repository files and print a table add nothing to that job's reach.
- **Toast text.** `toast()` sets `textContent` (`main.ts:1440-1446`), never HTML.

## What this change exposes

1. **Toast live region (`#toast-live`).** A second sink for exactly the strings already passed
   to `toast()`. Sources today: fixed wording; peer labels (`t.label`, from Tailscale peer names
   or the person's own labels); local OS errors (credential store, start at sign-in, Screen
   Sharing, window creation); `tailscale file cp` errors; and the **wake relay's reply text**
   (`r.error`, `main.ts:1590`), which comes from another tailnet machine (B3). Clipboard text is
   never passed to `toast()`. VNC server refusal reasons go to the connect dialog's error path,
   not to `toast()`. No password reaches any toast (`:1772` says only "Password saved."). So the
   region announces nothing not already shown on screen; the only new property is that the last
   message stays in the DOM after the visual toast hides.
2. **CI: `tauri icon` after `init --ci`.** Runs the locked CLI on SVG/JSON from the repository,
   writing into the ignored `gen/` projects that are then built and (Android) signed. Input is
   repository content, same trust as the code the job already compiles.
3. **CI: `check:style` / `test:style`.** A repository script run under the read-only token.
4. **Bundled images.** New `.ico`/`.icns`/PNGs and `public/app-icon.svg` (shown via `<img>`, in
   which an SVG cannot run script). `icon.icns` added to `bundle.icon`: no effect on updater
   signing, which signs the bundle, not individual icons.

STRIDE over these: Spoofing (a toast can't pass for the trust prompt: markers are parsed only by
`untrustedFrom`, not by `toast()`; unchanged), Tampering (repo-controlled inputs only), Repudiation
(n/a), Information disclosure (live region: same text as visual toast; see F-2), DoS (a bad SVG
fails the phone job loudly, by design), Elevation (no new token scope, no secret in reach).

## Vectors

| Vector | Touched? | Attack considered | Severity | Answered by the design? |
|---|---|---|---|---|
| Hostile servers | Not touched | No decoder or protocol code changes; server text does not gain a new sink (refusal reasons don't reach `toast()`) | — | — |
| Server identity | Not touched | `#trust` and `#unverified` keep markup, focus and wording; only colours. `--warn` must stay distinct from `--err` and signal | — | Yes: script rule 5 |
| Credentials | Not touched | No toast carries a password or anything derived from one; live region holds only toast text | — | Yes |
| Who connects to this computer | Not touched | Share banner restyled only; sharing approval prompt unchanged | — | — |
| Webview to native | Not touched | No command, capability or process call; `csp: null` is unchanged by this item (pre-existing, inline SVG adds no script) | — | — |
| Local privilege | Not touched | No elevation, firewall or sign-in change | — | — |
| Wake relay and Taildrop | Touched (display only) | Relay reply text and peer labels are announced by the live region as well as shown | Low | Yes, if set with `textContent` (SEC-1) |
| Updates and supply chain | Touched | New CI steps; no new package; locked CLI; icon rasteriser input | Low | Yes, with SEC-2 |
| Logs and privacy | Touched (lightly) | Last toast remains in the hidden live region after the toast hides | Low | Partly (F-2) |

## Findings

### F-1 Icon source SVGs could reference files on the runner (Low)
Attack: a change to `src-tauri/icons/source/*.svg` with `<image href="...">` or another external
reference makes the rasteriser read a file from the CI runner and bake it into the shipped icon.
Impact: small. The author of such a change already controls code the job compiles, and the signing
keystore is written only later in a different step and deleted; but a silently fetched or embedded
external resource is exactly what "nothing loaded from another site" forbids, and `<text>` also
silently renders wrong (no fonts). Fix: have `check-style.mjs` reject `<image`, `<text`,
`<script`, `<foreignObject` and any `href`/`xlink:href` not starting with `#` in
`src-tauri/icons/source/*.svg` and `public/app-icon.svg` (the design leaves this to code review
only). Test: `scripts/check-style.test.mjs :: fails on external reference in icon source`,
asserting a fixture SVG with `<image href="file:///etc/hostname">` fails and a clean one passes.

### F-2 Live region keeps the last message after the toast hides (Low)
Attack: someone later reading the DOM or using a screen reader's virtual cursor finds the last
toast (for example a wake relay error or a peer name) after it disappeared visually. Impact:
minimal (local, same person, same text they were shown). Fix: when the toast timer hides the
visual toast, clear `#toast-live` too. Test: preview DOM check that `#toast-live` is empty after
the timeout (recorded in `05-implementation.md`; `main.ts` has no unit tests yet, QA-01).

No Critical, High or Medium findings.

## Conditions for the build

SEC-1 `#toast-live` is written only with `textContent` (never `innerHTML`/`insertAdjacentHTML`)
and only from `toast()`'s `msg` argument, so no new source of text is introduced and remote text
(wake relay replies, peer labels) can't become markup. (test: code review of the `toast()` diff +
preview DOM check that a message containing `<b>x</b>` shows literally; recorded in
`05-implementation.md`.)

SEC-2 The `tauri icon` steps in `build.yml` take no `env` secrets, use the locked CLI from
`npm ci` (no `@latest`, no `npx -y` of another package, no download), and fail the job on error
(no `|| true`); `check-style.mjs` imports only `node:` built-ins; `package.json` and
`package-lock.json` gain no packages. (test: code-stage review of the workflow and lockfile diff;
`checks.yml` green; Android and iOS job logs show `gen/...` icon paths.)

SEC-3 Fix F-1 in `check-style.mjs`. (test: `scripts/check-style.test.mjs :: fails on external
reference in icon source`.)

SEC-4 Fix F-2 (clear the live region on hide). (test: preview DOM check, as in F-2.)

## Already released / outside this item (not conditions)

`build.yml` (which this item edits) still uses tag-pinned actions (`actions/checkout@v4`,
`dtolnay/rust-toolchain@stable`, `gradle/actions/setup-gradle@v4`, ...), has no top-level
`permissions:` block, and checks out with persisted credentials in jobs that later hold signing
secrets. Pre-existing and tracked as REL-01; this item does not make it worse. Recommend widening
REL-01 to add `permissions: contents: read` at workflow level (release job keeps `contents: write`)
and `persist-credentials: false`.

## Threat model updated

No. No trust boundary, protection or open risk moves: the change adds no input, command, stored
data or secret path. The CI hygiene above is already REL-01.

## Code review (2026-12-15)

Mode: code, against the staged diff on `wi-002-genome-palette-icons`. Proportionate: CSS, markup,
icon files, one Node script and its test, three CI steps; no Rust, capability or command change.

- **SEC-1 Met.** `#toast-live` (`index.html:110`, `role="status"`, empty) is referenced only in
  `toast()` (`src/main.ts:1450-1456`), written with `textContent = msg` and nothing else; no
  `innerHTML` path to it. The literal-markup preview check is the implementer's (05).
- **SEC-2 Met.** `build.yml` "Generate Android app icons" (`:177-180`) and "Generate iOS app
  icons" run `npx tauri icon src-tauri/icons/source/icon.json` after `npm ci`, with no `env`, no
  `@latest`/`-y`, no `|| true`; Android secrets stay scoped to `Sign APK` (`:197-199`), the job
  `env` holds only `NDK_VERSION`. `checks.yml` adds two `npm run` steps under the existing
  read-only token. `package.json` adds only two scripts; `package-lock.json` is not in the diff.
  `scripts/check-style.mjs` and its test import only `node:fs`, `node:path`, `node:url`,
  `node:os`, `node:test`, `node:assert`.
- **SEC-3 Met.** `SVG_RULES` (`check-style.mjs:242-252`) reject `<image`, `<text`, `<script`,
  `<foreignObject`, `xlink:href`, non-fragment `href`, non-fragment `url()`, `@import`,
  `DOCTYPE`/`ENTITY`; `checkIconSources` scans `src-tauri/icons/source/` and `public/*.svg`.
  Test `scripts/check-style.test.mjs :: fails on external reference in icon source` passes
  (15/15 via `npm run test:style`); `npm run check:style` exits 0 on the tree.
- **SEC-4 Met.** The hide timer clears `live.textContent` with the visual toast
  (`main.ts:1453-1456`); DOM check is in 05.
- **Icon sources.** `icon.svg`, `icon-bg.svg`, `icon-fg.svg`, `icon-mono.svg`, `public/app-icon.svg`:
  plain `rect`/`circle`/`g`, literal fills, no references. `icon.json` names only sibling files.
- **Other.** New inline SVGs in `index.html` and `main.ts` constants are static strings, no
  interpolated data. `tauri.conf.json` only adds `icons/icon.icns` to `bundle.icon`. No new
  findings.

Code gate: PASS
