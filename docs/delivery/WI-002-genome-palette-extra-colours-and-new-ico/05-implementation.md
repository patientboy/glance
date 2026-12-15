# WI-002 Implementation

Gate: READY
Checks: PASS (typecheck; check:style; style tests 17/17; pipeline tests 8/8; build; clippy 0 errors, 20 pre-existing warnings; cargo test --lib 49/49; Windows, 2026-12-15)

Built to `02-design.md` with the UX review's UX-1 to UX-5 and the security conditions SEC-1 to SEC-4.

## What changed

- `src/style.css`: both theme blocks rewritten to the UX-1 values (hex, oklch source in comments).
  New tokens `--primary`/`--primary-text`, `--on-err`, `--info`, four status tints, `--overlay`,
  plus `--overlay-strong`/`--on-overlay` (session overlay and drop zone over the remote screen)
  and `--raised` (selected segment). `--accent-2` and the blue gradient removed; primary buttons
  monochrome. Every UX-2 remap; signal only on the focus ring, active tab bar, drop-zone border,
  bell flash and app mark. App-wide `:focus-visible` (none on `#screen`, inset in clipping strips),
  `prefers-reduced-motion`, `.sr-only`. Stroke 2 for icons, 2.4 tabs, 1.1 title bar, 1.4 tab close.
- `index.html`, `src/main.ts`: 37 in-app icons redrawn as originals (38 SVGs: the trust dialog
  has a plain shield and a shield with "!"). Six changed meaning per UX-4. `#toast-live` status
  region, written only by `toast()` with `textContent` and cleared when the toast hides (SEC-1,
  SEC-4). `aria-pressed` on Ctrl→⌘, View only, Keyboard and the soft-keyboard modifiers (UX-3,
  also `src/softkbd.ts`).
- App icon (owner choice B, corner light): `src-tauri/icons/source/` (`icon.svg`, `icon-fg.svg`,
  `icon-mono.svg`, `icon-bg.svg`, `icon.json`, Android foreground scale 72%). All desktop icons
  regenerated with `npx tauri icon src-tauri/icons/source/icon.json`; `public/app-icon.svg` is the
  same drawing. `icon.icns` listed in `tauri.conf.json`. The 32 px PNG and the Android launcher
  were looked at before commit.
- `.github/workflows/build.yml`: the same `tauri icon` command right after each mobile
  `init --ci` (ADR-002). `checks.yml`: `check:style` and `test:style` in the `web` job.
- `scripts/check-style.mjs` (+ tests, Node built-ins only): contrast of every token pair in both
  themes, signal never as text, no stray colour literals (allowlist with reasons), status colours
  apart from signal and each other, and icon sources free of external references, scripts,
  `<text>` and entities (SEC-3). Fails with 113 errors on the previous stylesheet.
- `.claude/skills/check/SKILL.md`: the two new gates.

## Deviations

- Light `--float` 0.94 (not 0.9): at 0.9 the focus ring on the toolbar over a black remote screen
  was 2.98:1.
- `tauri icon` writes `icons/android` and `icons/ios` when the phone projects don't exist; nothing
  reads them, so they're git-ignored rather than committed (CI writes the real ones into `gen/`).
- Source files are named `icon*.svg`, not `app-icon*.svg`.

## After review

- R-1: the style check now fails on a second token block, a token block inside an at-rule, or a
  custom property set anywhere else (test added).
- R-2: `#toast-live` is cleared before each message so a repeat is announced again; the visual
  `#toast` is `aria-hidden`.
- R-3: `var( --accent )` with spaces is caught (test added).
- R-4, R-5 left as known limits of the script (value-level allowlist, named colours and
  `color-mix` in TypeScript, contrast only where a rule sets both colours); none is used today.
- UX verification note: in the Dark header the black tile blends in, so the mark reads as a white
  screen outline, and the corner light is a speck at 26 to 32 px (owner's choice B).

## Not verified

The phone icon step only runs in a full Build workflow (not on this pull request's checks); no
device or emulator. Linux icons generated but untested (owner accepted; REL-02). Not tried in the
real Tauri window or at high DPI.
