# WI-002 Code review: Genome palette, extra colours and new icons

Review gate: PASS

## What I reviewed
Staged change on `wi-002-genome-palette-icons` (`git diff --cached` against `e9c9314`, which sits on
WI-001): 47 files. Read every hunk of `src/style.css`, `index.html`, `src/main.ts`, `src/softkbd.ts`,
`scripts/check-style.mjs`, `scripts/check-style.test.mjs`, `package.json`, `.gitignore`,
`.github/workflows/build.yml`, `.github/workflows/checks.yml`, `src-tauri/tauri.conf.json`,
`src-tauri/icons/source/*`, `public/app-icon.svg`; checked against 01-04, ADR-002 and `CLAUDE.md`.
`05-implementation.md` treated as claims.

Commands run (Windows, 2026-12-15):
- `npm run typecheck`: clean.
- `npm run check:style`: passed (all pairs, distinctness, 5 icon sources).
- `npm run test:style`: 15/15 pass.
- `npm run build`: built (tsc + vite), no warnings.
- `check-style.mjs` against the previous `src/style.css` (`git show HEAD:src/style.css`, in a scratch
  copy): 113 failures, matching the implementation's claim.
- `npx tauri icon src-tauri/icons/source/icon.json -o <scratch>`: `32x32.png`, `128x128.png`,
  `icon.png`, `icon.ico`, `icon.icns` byte-identical to the committed files, so the outputs are
  reproducible from the one source (FR-7, ADR-002).
- About 20 mutations of `style.css`, `main.ts` and the SVGs in a scratch copy (never in the repository)
  to see whether `check:style` can pass while a rule is broken. Results are in R-1, R-3, R-4 and R-5.
  Caught correctly: literals inside `@media` and nested rules, `hsl()`, `var(--accent,#fff)`,
  signal as a fill on non-allowlisted selectors, signal inside a nested rule, `--ring: var(--accent)`
  in a token block, `.x{color:var(--offline);background:var(--card)}` (3.23:1), TS hex in template
  strings, `<feImage href>`, `href = "http..."` with spaces, `url( http://... )` in a style attribute.

Also checked:
- CI: both `tauri icon` steps run after `npm ci` and `init --ci`, with no `env`, no `|| true`, no
  `@latest` (SEC-2). `checks.yml` adds two `npm run` steps under the existing read-only job.
  `check-style.mjs` imports only `node:` modules. No package is added (NFR-3).
- WI-001: `#unverified` and `#trust` keep their markup, wording and focus. `main.ts:1362` still
  focuses Cancel when the identity changed. `#trust.changed` now uses `--warn` on `--warn-tint`,
  with the shield-with-"!" glyph. The CSS show/hide specificity is correct (`style.css:1473-1483`).
  The generalised `:focus-visible` covers both dialogs.
- Remote screen: `#session` keeps `#000`, `#screen` keeps `outline: none` (and gets no
  focus ring), the cursor image is unchanged, and the canvas fills are untouched.
- Icon SVGs: there are no external references, `<text>`, `<image>` or scripts in any source,
  `public/app-icon.svg` or inline icon. I found no recognisable Lucide, Tabler or Feather path data.
  The gear is computed geometry, the warning triangle uses `Q` corners, the eye is two arcs, and the
  help, shortcuts, mesh, fit and upload glyphs differ from the libraries' versions. The plus
  (`12,5-12,19 / 5,12-19,12`) and the two-line X share coordinates with Feather/Lucide. These are
  trivial primitives, and the previous icons had the same ones. No action needed.
- Android foreground: the farthest point of the mark at 72 % is about 294 px from the centre,
  inside the 313 px safe circle.
- `aria-pressed`: set in markup (`index.html` `#tb-cmd`, `#tb-view`, `#tb-kbd`, the four
  `data-mod` buttons) and kept in step with `.on` in `setPressed` (`main.ts:1440`) and in
  `softkbd.ts:74-78, 117-125`. No other `.on` toggles exist.
- `#toast-live`: `role="status"` (implicitly atomic), `aria-live="polite"`, written only by
  `toast()` with `textContent`, and cleared when the toast hides (SEC-1, SEC-4). See R-2.

## Findings

### R-1 A second top-level `:root` block bypasses every style gate (should fix)
Where: `scripts/check-style.mjs:259` (`rules.find`, so only the first block is read), `:299`, `:337`,
`:361` (every rule whose selector is `:root` or `:root[data-theme="light"]` is skipped).
What happens: a later block with the same selector is neither read as tokens nor checked for
literals or signal.
Scenario: appending `:root { --accent: #0047ff; --err: #fa3a10; }` or
`:root[data-theme="light"] { --muted: #cccccc; --text: #eeeeee; }` to `src/style.css` still prints
"check:style passed". The browser applies those overrides, which break FR-2, FR-3 and NFR-1.
Fix: fail when either token selector appears more than once at top level (or merge all of them in
source order and check the merged set). Add a test with a duplicate block.

### R-2 The live region is not cleared before each message, and `#toast` is not hidden from AT (should fix)
Where: `src/main.ts:1450-1451`, `index.html:109`.
What happens: `02-design.md` (Components, Toast) specifies "`toast()` clears then sets its text"
and "visual `#toast` gets `aria-hidden=\"true\"`". The design's failure section relies on the clear
so that a repeated identical message is announced again. The code assigns `live.textContent = msg`
directly, and `#toast` has no `aria-hidden`.
Scenario: "Password saved." twice within 3.5 s. The second assignment leaves the accessible text
unchanged, and Chromium/WebView2 may not raise a new live-region event. In browse mode a screen
reader also finds the message twice (visual toast plus live region).
Fix: `live.textContent = ""` and then set it (for example in a `requestAnimationFrame`). Add
`aria-hidden="true"` to `#toast`. Repeat the preview DOM check.

### R-3 Signal check matches only the exact spelling `var(--accent)` (nit)
Where: `scripts/check-style.mjs:340-344`.
Scenario: `.x { color: var( --accent ); }` is valid CSS, renders signal as text, and passes.
Fix: match `var\(\s*--accent\s*[,)]`.

### R-4 Literal allowlist and TS scan are looser than FR-5's wording (nit)
Where: `scripts/check-style.mjs:184-189, 204, 207`.
Scenario: the CSS allowlist keys on selector and property, not the value, so
`#session { background: red }` passes. `el.style.color = "red"` in `src/*.ts` passes because the TS
regex has no named colours. `color-mix(...)` is not treated as a literal.
Fix: pin each allowlist entry to its value, add named colours to the TS regex (in quotes only),
and add `color-mix(` to `LITERAL_RE`.

### R-5 Contrast is only derived from rules that set both `color` and `background` (nit)
Where: `scripts/check-style.mjs:296-306`.
Scenario: `.x { color: var(--offline) }` on an inherited `--card` surface passes, although that pair
is 3.23:1. The design chose this method and the hand list covers today's uses, so this is a known
limit rather than a defect.
Fix: also check every `color: var(--t)` against `bg`, `panel` and `card` unless the token is
non-text (`faint`, `offline`, `accent`).

Counts: blocking 0, should fix 2, nit 3.

## Requirements check
| Id | Met? | Evidence (file:line or test) |
|---|---|---|
| FR-1 | Yes | `src/style.css:4-79` neutral hex in both themes; `check:style` contrast rows |
| FR-2 | Yes | `--accent-2`/gradient gone; signal at `style.css:761, 1181, 1381, 1516` only; script rule 3 (but see R-1, R-3) |
| FR-3 | Yes | `--ok/--warn/--err/--info` + tints `style.css:24-32, 66-74`; distinctness rows all at or above 0.119 |
| FR-4 | Yes | `.btn.primary` uses `--primary`/`--primary-text` (Dark 14.2:1); `.btn.danger` uses `--on-err` |
| FR-5 | Yes | `checkCssLiterals`/`checkTsLiterals` pass; the old CSS fails 113 times (gaps: R-1, R-4) |
| FR-6 | Yes | 33 SVGs in `index.html`, 5 in `main.ts:124-127, 667`: 24 grid, stroke 2, round, `currentColor`, `aria-hidden`; titles unchanged; meaning fixes per UX-4 |
| FR-7 | Partly (code yes; phone and macOS/Linux pending CI or device) | `src-tauri/icons/source/*`, outputs reproducible byte for byte, `icon.icns` in `tauri.conf.json:41`, `build.yml` steps after `init --ci` |
| FR-8 | Yes | `style.css:1515-1528` app-wide ring, inset in clipping strips, none on `#screen`; no other `outline: none` |
| FR-9 | Yes | `style.css:1532+` fade instead of pop, pulse instead of spin, bell `steps(1)` |
| FR-10 | Yes, with R-2 | `index.html:110` `#toast-live` `role="status"`; `main.ts:1450-1456` |
| NFR-1 | Yes | `check:style` contrast table, both themes, in CI (`checks.yml`) |
| NFR-2 | Yes | font stack unchanged (`style.css:40`) |
| NFR-3 | Yes | no package change; script uses `node:` only; no remote reference |
| NFR-4 | Yes | token values only; icons drawn as originals (see above) |
| UX-1..UX-5 | Yes | values match the UX table; UX-2 remaps present; `aria-pressed`; icon table; app icon from the concept (owner choice B) |
| SEC-1..SEC-4 | Yes | `textContent` only; CI steps without secrets or `|| true`; SVG rules plus test; live region cleared on hide |
