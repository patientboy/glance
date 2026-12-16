# WI-002 Requirements: Genome palette, extra colours and new icons

Gate: READY
Track: standard (every screen, the app icon in all installers, and the mobile icon pipeline in CI)
Risk flags: release (bundled icons, `build.yml` mobile icon step) · new dependency only if the
owner overrides the font or icon recommendations below

## For the owner (five lines)
1. Glance becomes black, white and greys with one orange-red highlight, as Genome is.
2. Extra colours are added only where meaning needs them: success, caution, error, information.
3. The app icon is redrawn in the same style for Windows, Mac, Linux, Android and iPhone.
4. Every small icon is redrawn in one thin-line style; Glance keeps your system font.
5. Keyboard focus becomes visible everywhere and animations calm down when your OS asks.

## What is being asked, and why
The owner wants Glance to look like Genome: a neutral, monochrome interface with a single
orange-red signal colour instead of today's blue. Three colours alone can't carry status
("connected", "caution", "failed"), so a small set of extra colours that sit well with that
palette is wanted. The icons should match: a new app icon and one consistent line style in the
app. UX-01 (visual system) and UX-06 (accessibility basics) are delivered here.

## Impact
### App behaviour
None to sessions, discovery, sharing, wake, transfers or stored data. `glance.theme`
(System/Light/Dark) keeps its values and meaning. The tray icon follows the window icon
(`background.rs:228`), so it changes with the app icon.
### User experience
Every screen: home list, cards, tags, tabs, toolbar, settings, dialogs (connect, login, trust,
unverified), banners (share, update), toasts, title-bar buttons. Primary buttons become
monochrome. Keyboard focus ring appears on every control. Remote screen unchanged.
### Platforms
Colours and in-app icons: identical on all five (one webview UI). App icon: Windows `.ico`
(taskbar, installer, tray), macOS `.icns` (Dock, menu-bar tray), Linux PNGs, Android launcher
(adaptive icon), iOS home screen. Android and iOS projects are regenerated in CI
(`tauri android init --ci`, `tauri ios init --ci`), and no `icons/android` or `icons/ios` folder
exists today, so the phone builds probably show Tauri's default icon now. Only Windows can be
checked on a real machine here; the others are checked from CI artefacts.
### Trust
None. The trust and unverified-login dialogs keep their wording, buttons, focus order and the
`--warn` caution; only shared tokens under them change.

## Requirements
FR-1 Neutral base from Genome: `--bg`, `--panel`, `--card`, `--field`, `--tint`, `--border`,
`--text`, `--body`, `--muted`, `--faint` take Genome's neutral values (ux-guide mapping) in Dark
and Light; no blue cast remains.
  - Acceptance: Given Light, Dark and System (both OS modes), when any screen is shown, then
    no surface, border or text colour has chroma above 0.01 except the colours of FR-2 and FR-3.
  - Proven with: browser preview screenshots, before/after, all three themes.
FR-2 One signal colour: `--accent` = Genome `--signal` `oklch(0.64 0.235 33)`, used only for the
keyboard focus ring, the active tab marker, the current selection marker and the app mark.
Hover, selection fills and the share/update banners use neutral or status tints, not signal.
  - Acceptance: Given every screen, when inspected, then signal appears only in those roles;
    `--accent-2` and the blue gradient are gone.
  - Proven with: TypeScript/node check over `src/style.css` + preview review.
FR-3 Status colours, each with a tint for backgrounds: `--ok` (green), `--warn` (amber, from
WI-001), `--err` (Genome `--destructive`), `--info` (a low-chroma blue or teal). Hues are chosen
so that warn, signal and err are told apart by hue (not only lightness) and none relies on colour
alone (word or icon always present, per ux-guide).
  - Acceptance: Given the four statuses side by side in both themes, then each is distinct from
    the others and from signal; tints are tokens (`--ok-tint`, `--warn-tint`, `--err-tint`,
    `--info-tint`).
  - Proven with: the contrast script (NFR-1) + UX review of a swatch screenshot.
FR-4 Primary buttons are monochrome (Genome `--primary`): Light black with white text, Dark
near-white `oklch(0.922 0 0)` with dark text. Destructive buttons keep `--err`.
  - Acceptance: Given Dark, when a primary button is shown, then its text contrast is at least
    4.5:1 (closes the UX-06 3.1:1 finding).
  - Proven with: contrast script + preview.
FR-5 No colour literals outside the token blocks, except the black remote-screen background
(`#session`, canvas fills in `main.ts`), the local cursor image, and the Windows close-hover red
`#c42b1c` (platform convention). The 11 hard-coded blue `rgba(109,139,255,..)` and the green
share banner become tokens.
  - Acceptance: a scripted search of `src/style.css` and `src/*.ts` finds no other literal.
  - Proven with: TypeScript/node check run by the `check` skill.
FR-6 In-app icons in one line style: 24 px grid, 2 px stroke (scaled for 12 px title-bar
glyphs), round caps and joins, `currentColor`, inline SVG; covers the 32 icons in `index.html`
and the 5 in `main.ts` (device icons, close X). Each keeps its meaning, title and accessible name.
  - Acceptance: Given each screen, then every icon follows the style and no icon is fetched.
  - Proven with: preview screenshots + code review of the SVG set.
FR-7 New app icon in Genome style: monochrome tile, one signal accent, readable at 16 px; a
single source file in the repo from which every output is generated by `tauri icon`.
  - Acceptance: Given installs from CI, then Windows taskbar/installer/tray, macOS Dock and
    menu bar, Linux launcher, Android launcher (adaptive, no clipped mark) and iOS home screen
    all show the new icon, not the old blue one or Tauri's default; the header brand image
    (`public/app-icon.svg`) matches.
  - Proven with: Windows real machine; macOS, Linux, Android, iOS from CI artefacts (named as
    not tested here unless a device is used).
FR-8 Focus ring on every control: `:focus-visible` 2 px `--accent` outline, offset 2-3 px,
app-wide (generalises the WI-001 rule in `style.css:1460`).
  - Acceptance: Given keyboard-only use, when tabbing through home, settings, every dialog and
    the session toolbar, then the focused control is always visibly ringed.
  - Proven with: preview, keyboard walk-through.
FR-9 Reduced motion: under `prefers-reduced-motion: reduce`, dialog/toast `pop`, the `bell`
and spinners stop or become a fade.
  - Acceptance: with the media feature emulated, no scaling or rotating animation runs; a busy
    state is still shown.
  - Proven with: preview with emulated media.
FR-10 Toasts are announced: `#toast` is a polite live region (errors may be assertive).
  - Acceptance: a screen reader announces each toast once without moving focus.
  - Proven with: DOM check in preview; Narrator on Windows.
NFR-1 WCAG 2.2 AA in Light and Dark: text 4.5:1 (3:1 for 18.66 px bold+), icons, borders of
controls and the focus ring 3:1 against adjacent colours. Signal on white is 3.75:1: allowed for
the focus ring and markers, not for small text; if signal-coloured text is needed in Light, a
darker `--accent-text` is added. Today's Light `--ok` `#1f9d68` is 3.45:1 on white and must be
darkened if used as text.
  - Proven with: a contrast script listing every token pair actually used, both themes.
NFR-2 System font stays (Segoe UI Variable / system-ui; Cascadia Mono / ui-monospace); no font
file bundled; size scale unchanged except where Genome control sizes are adopted.
NFR-3 Nothing loaded from another site; no new npm or Cargo dependency.
NFR-4 No Genome asset or code copied: token values only (no licence file in that repository).

## Must not change
- WI-001's `#unverified` and `#trust` dialogs: wording, safe button focused, Escape cancels,
  `--warn` caution distinct from `--err` and signal.
- The remote screen area: black background, canvas pixels, scaling, the touch/local cursor.
- Keyboard behaviour: Ctrl+Alt+Shift chords, Tab order, Enter/Escape in dialogs, touch targets
  (44 px on mobile).
- Themes: System/Light/Dark choice, `glance.theme` key, native title-bar theme sync.
- Status never by colour alone; sentence-case wording.

## Out of scope
Layout or flow changes, new screens, bundling Geist, Genome's radius and control sizes beyond
what restyling needs (separate item if wanted), store listings and signing.

## Assumptions
- A1 Font: keep the system font (Geist is OFL and fine legally, but it adds a bundled asset for
  a small visual gain and is the owner's call; ux-guide already says "system UI font until then").
- A2 In-app icons: drawn as originals in Lucide's style (no package, no copied path data). If
  matching Lucide exactly matters more, the fallback is copying Lucide path data (ISC) with its
  licence notice in `THIRD_PARTY` or similar; adding the npm package is not recommended
  (build-time dependency for ~40 icons).
- A3 Extra colours: the four status colours with tints. A categorical set (for future groups or
  OS badges, UX-02) is not added now: nothing in the app uses one yet.
- A4 Genome's Dark mode reuses the same signal value; Glance does the same.
- A5 `tauri icon` writes Android and iOS sets that `android init`/`ios init` pick up in CI; the
  architect confirms, otherwise CI copies them in.

## Questions for the owner
### Blocking
None.
### Not blocking (assumed as stated above)
- Font: keep system font (recommended) / bundle Geist.
- Icons: draw originals in Lucide style (recommended) / copy Lucide paths with licence notice.
- Categorical colours: not now (recommended) / add five now for future tags.
- App icon concept: the UX designer proposes one at stage 4 for the owner's approval.

## For the architect
- Tokens: `src/style.css:1-57` (`:root` Dark, `:root[data-theme="light"]`); `--accent-2` and
  gradient at `:118`; blue literals at `:170, 286, 419, 564, 646, 666, 822, 956-957, 1087, 1092`;
  green literals `:323, 360, 1138, 1241-1245`; red `:477-478, 1141`; `#fff` text `:121, 648, 1162`;
  overlays `:399, 688, 979, 1153`; light-only `:999-1004`. Global SVG stroke `:72-79`
  (1.8 today), title-bar glyphs `:1036-1040` (12 px grid, 1.1).
- Focus rule to generalise: `style.css:1459-1464`. Animations: `:154, 396, 519, 720, 723-738,
  1104, 1135`.
- Icons: 32 `<svg>` in `index.html` (24 and 12 px viewBoxes); `src/main.ts:124-127` device
  icons, `:667` close X; `index.html:34` header `<img src="/app-icon.svg">`.
- Toast element `index.html:109`; `toast()` at `src/main.ts:1439`.
- Theme: `src/settings.ts:22-41` (no colour set from code; unchanged).
- App icon: source `public/app-icon.svg` (blue gradients); outputs `src-tauri/icons/*`;
  `tauri.conf.json:37-42` lists 32/128/128@2x/ico (not `icon.icns`; check the macOS bundle);
  tray uses `default_window_icon()` (`background.rs:228`); mobile in `build.yml:174-175, 246`.
- Genome values: `genome-site` `src/index.css:60-128` (signal `:79`); computed: signal `#fa3603`
  3.75:1 on white, 5.28:1 on Dark bg; destructive Light `#e7000b` 4.76:1; muted 7.4:1 / 6.9:1.
- Binding decisions: ux-guide principles and Genome mapping (owner chose "switch"); WI-001 UX
  review on `--warn` vs signal; CLAUDE.md "tokens only, inline SVG, nothing from another site".
  Update `docs/design/ux-guide.md` ("proposed" to "as built") and BACKLOG UX-01/UX-06.
