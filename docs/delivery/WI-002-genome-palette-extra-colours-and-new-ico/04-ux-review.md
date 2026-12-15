# WI-002 UX review: Genome palette, extra colours and new icons

Gate: APPROVED WITH CHANGES

## What people will notice
Glance turns black, white and grey, with one orange-red highlight that marks where the keyboard
is, which tab is open and the app itself. Green, amber, red and a quiet blue appear only next to
words that say "connected", "caution", "failed" or "new". Primary buttons are black (Light) or
near-white (Dark). Every icon is redrawn in one thin rounded line, and the app icon becomes a
white screen with an orange-red dot on a black tile. Pressing Tab always shows a ring; animations
calm down when the OS asks.

## Interface specification

### Where it lives and the flow
No screen, flow, step or word changes. The change is the token blocks in `src/style.css`, the
rules that use them, the inline SVGs in `index.html` and `src/main.ts`, and the app icon. The
remote screen (`#session` canvas) stays black and chromeless.

### Components

**Final colour set** (supersedes the status rows of the `02-design.md` table; neutrals as there).
Values were computed (WCAG 2.x relative luminance; OKLab for distance; one-off Node script).
Tints are the status colour at 12 % alpha (Light) / 14 % (Dark) over `--panel`.

| Token | Light | oklch | Dark | oklch |
|---|---|---|---|---|
| `--bg` / `--panel`, `--card` | `#ffffff` / `#ffffff` | 1 0 0 | `#0a0a0a` / `#171717` | 0.145 / 0.205 0 0 |
| `--field`, `--card-hover` | `#f3f3f3` | 0.965 0 0 | `#262626` | 0.269 0 0 |
| `--text` / `--body` / `--muted` | `#161616` / `#2e2e2e` / `#555555` | 0.2 / 0.3 / 0.45 | `#fafafa` / `#d4d4d4` / `#a1a1a1` | 0.985 / 0.87 / 0.708 |
| `--tint` / `--tint-strong` | `rgba(0,0,0,.04)` / `.07` | | `rgba(255,255,255,.06)` / `.10` | |
| `--offline` (status dot) | `#8f8f8f` | 0.65 0 0 | `#737373` | 0.556 0 0 |
| `--faint` (separators only, never text) | `#b5b5b5` | | `#525252` | |
| `--primary` / `--primary-text` | `#000000` / `#ffffff` | | `#e5e5e5` / `#171717` | 0.922 / 0.205 |
| `--accent` (signal) | `#fa3603` | 0.64 0.235 33 | `#fa3603` | same |
| `--ok` | `#12773d` | 0.50 0.125 152 | `#67cd87` | 0.77 0.14 152 |
| `--warn` | `#955e00` | 0.53 0.115 70 | `#f2b33d` (WI-001, kept) | 0.806 0.147 79 |
| `--err` / `--on-err` | `#c30839` / `#ffffff` | 0.52 0.205 18 | `#f67082` / `#0a0a0a` | 0.71 0.165 14 |
| `--info` | `#2b6ea1` | 0.52 0.105 245 | `#7cb8ea` | 0.76 0.095 245 |
| `--overlay` | `rgba(0,0,0,.35)` | | `rgba(0,0,0,.6)` | |

Why these: the four status colours sit at one lightness and a moderate chroma per theme
(Light L 0.50-0.53, Dark L 0.71-0.81, C about 0.10-0.15, err a little higher as Genome's
destructive is), so they read as one family beside zero-chroma neutrals and below the signal's
0.235 chroma. Hues are spread: err 14-18 (crimson), signal 33 (orange-red), warn 70-79 (amber),
ok 152 (green), info 245 (blue). Signal is the most saturated colour on screen, so it stays the
one highlight.

**Decision on Light `--err`** (`02-design.md` asked): deviate from Genome's `#e7000b`, yes, and
further than proposed. `#c90d23` is hue 25, only 8 degrees from signal (33), so the two would be
told apart mostly by lightness, against FR-3. `#c30839` (hue 18) is 15 degrees away, 0.136 OKLab
from signal, 6.15:1 on white. Dark `--err` moves from Genome `#ff6467` (hue 22) to `#f67082`
(hue 14) for the same reason (0.119 from signal; it was 0.087).

**Light `--warn` changes** from WI-001's `#b45309` (hue 49, reads orange beside signal) to
`#955e00` (hue 70, amber, matching Dark's hue 79). `--warn` meaning, the `#unverified` and
`#trust` wording and focus are untouched; this only makes "caution" look less like "signal".

**Contrast table** (ratio : 1; text needs 4.5, icons/markers/focus 3.0)

| Pair | Light | Dark |
|---|---|---|
| `--text` on bg / panel / field / tint-strong | 18.1 / 18.1 / 16.3 / 15.5 | 19.0 / 17.2 / 14.5 / 13.0 |
| `--body` on bg / panel / field | 13.6 / 13.6 / 12.2 | 13.4 / 12.1 / 10.2 |
| `--muted` on bg / panel / field / tint-strong | 7.5 / 7.5 / 6.7 / 6.4 | 7.7 / 6.9 / 5.9 / 5.2 |
| `--primary-text` on `--primary` | 21.0 | 14.2 (was 3.1, closes UX-06) |
| `--on-err` on `--err` | 6.15 | 7.13 |
| `--ok` on panel / field / own tint | 5.63 / 5.07 / 4.75 | 9.10 / 7.68 / 6.97 |
| `--warn` on panel / field / own tint | 5.41 / 4.88 / 4.60 | 9.64 / 8.14 / 7.31 |
| `--err` on panel / field / own tint | 6.15 / 5.54 / 4.96 | 6.45 / 5.45 / 5.28 |
| `--info` on panel / field / own tint | 5.46 / 4.92 / 4.64 | 8.45 / 7.14 / 6.54 |
| `--text` on any status tint | 14.6-15.4 | 13.0-14.1 |
| signal on bg / panel / field / tint-strong (non-text only) | 3.75 / 3.75 / 3.38 / 3.21 | 5.27 / 4.78 / 4.03 / 3.61 |
| `--offline` dot on panel | 3.23 | 3.78 |

**Distinctness** (OKLab distance; script floor 0.075): signal-err 0.136 / 0.119, signal-warn
0.193 / 0.237, warn-err 0.163 / 0.194, ok-info 0.169 / 0.174, every other pair above 0.22
(Light / Dark). Every status still carries a word or icon (ux-guide).

**Where signal goes, and where today's `color: var(--accent)` goes.** `02-design.md` says
"Glance has no signal-coloured text"; it has ten such rules today. Each is remapped (UX-2):

| Rule (style.css) | Today | Becomes |
|---|---|---|
| `input:focus` border `:168` | signal border | removed; the app-wide `:focus-visible` ring covers it |
| `.card-icon.mac` `:285` | blue tile, signal glyph | same as other card icons: `--tint` tile, `--muted` glyph (OS told by glyph and text) |
| `.dlg-icon` `:413` | blue tile, signal glyph | `--field` tile, `--text` glyph |
| `#trust.changed .dlg-icon` `:1427` | `--err` | `--warn` on `--warn-tint` (ux-guide: identity caution is warn, not err), with the shield-alert glyph |
| `.check input` accent-color `:468` | signal | `--primary` |
| `.tb-btn.toggle.on`, `#tb-kbd.on` `:563, :665` | signal glyph | `--text` on `--tint-strong`, plus `aria-pressed` (UX-3) |
| `#kbd-bar button.on` `:645` (latched modifier) | signal border | `--primary` fill, `--primary-text` |
| `.spinner` `:719` | signal arc | `--text` arc on `--tint-strong` ring |
| `button.link` `:760` | signal text | `--text`, 1 px underline, offset 2 px; hover `--muted` |
| `.guide-body .step` `:816` | signal on blue | `--text` on `--field` |
| `.upd-status.new` `:930`, `.update-banner > svg` `:960` | signal | `--info` (banner on `--info-tint`) |
| `.progress > div` `:992` | signal fill | `--text` fill on `--tint-strong` track |
| `.tag.wake` `:1086` | signal text, blue fill | neutral tag: `--text` on `--tint-strong`, hover `--field` (it is an action, not a status) |
| `.drop-card svg` `:1164` | signal | `--text` |

Signal stays on: the focus ring; the active tab marker (`.tab.active::after`, a 2 px bar at the
bottom, inset 10 px each side, radius 1 px); the drop-zone dashed border (the live drop target);
the bell flash on `#stage`; the app mark. The script's role allowlist should name exactly these.
Share banner: `--ok-tint` with `--ok` eye glyph and `--text` words (as designed). Update banner:
`--info-tint`, `--info` glyph, primary "Update now".

**Focus ring.** `:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px }`
everywhere, with two exceptions: `#screen:focus-visible { outline: none }` (the remote screen
has `tabindex="0"`; a ring there would frame the other machine's desktop), and controls inside a
clipping container (`#tabs` strip, scrolling lists) use `outline-offset: -2px` so the ring is not
cut off.

**Reduced motion** (`prefers-reduced-motion: reduce`): `pop` becomes a 120 ms opacity fade, no
scale; the refresh icon and `.spinner` stop rotating and pulse opacity 1 to 0.45 over 1.6 s
(approved: busy is still shown, nothing moves); `bell` keeps a static 4 px signal inset ring for
0.3 s with no easing (`steps(1)`), so the remote bell is still visible.

### App icon concept (for the owner's approval)
File: `docs/delivery/WI-002-genome-palette-extra-colours-and-new-ico/app-icon-concept.svg`.

- **Idea.** A glance at another screen: a white screen frame with a short stand, and one
  orange-red disc inside it, the point you are looking at on the other machine. Original
  geometry; nothing from Genome's or Tailscale's marks (no dot grid).
- **Tile.** 824 x 824 at (100,100), corner radius 184, `#0a0a0a`, with an 8 px `#2e2e2e` inner
  edge so it does not vanish on dark taskbars and docks. This is the macOS rounded-square grid;
  Windows and Linux use the same file.
- **Mark.** Frame: 600 x 420 centre-line, radius 72, stroke 72 white (outer 672 x 492). Stand:
  240 x 64, radius 32. Disc: radius 100, `#fa3603`, centred in the frame (5.3:1 on the tile).
  Mark centred on 512.
- **16 px (tray, taskbar small, title bar).** Frame stroke 1.1 px, disc 3.1 px across, stand
  1 px: reads as "white box with an orange dot". The 24 and 32 px sizes keep all three parts.
  Not rasterised here (the preview pane cannot open local files); the implementer checks the
  `tauri icon` 16 and 32 px PNGs before committing.
- **Android adaptive.** Foreground `app-icon-fg.svg` = the `mark` group alone on a transparent
  canvas at scale 0.72 about the centre (or `android_fg_scale 0.72`), `bg_color #0a0a0a`. The
  farthest point is then 295 px from centre, inside the 313 px (66 of 108 dp) safe circle, so no
  launcher mask clips it. Themed (monochrome) icon: the same group in one colour; the disc still
  reads as a solid dot.
- **iOS.** No transparency: rasterise on `#0a0a0a`; the OS applies its own corner mask.
- **macOS menu bar.** The colour 32 px PNG is used (as designed); a template glyph is "later".
- **Header** `public/app-icon.svg` is the same file.
- **Alternative if the owner prefers.** Drop the stand (frame and disc only): a little bolder at
  16 px, less obviously "a screen".

### In-app icon style rules (binding for FR-6)
- **Grid.** 24 x 24 `viewBox`; live area 2-22 (2 px padding); main shapes centred on 12; round
  rects radius 2 (1.5 for small parts); circles on whole or half units.
- **Stroke.** `stroke-width: 2` in grid units, `stroke="currentColor"`, `fill="none"`,
  `stroke-linecap: round`, `stroke-linejoin: round`. Dots are zero-length round-capped lines
  (`h.01`), not filled circles. No fills, no second colour, no gradients, no `<text>`.
- **Display sizes and rendered stroke** (target 1.4-1.8 px): 18 px default (1.5 px), 22 px
  dialog and card icons (1.8 px), 14 px tab icons (set `stroke-width: 2.4`, renders 1.4 px;
  today 1.17 px), 12 px tab close (`stroke-width: 2.6` on the 24 grid if moved, else 12 grid
  stroke 1.4).
- **Title-bar caption glyphs** (minimise, maximise, restore, close): 12 x 12 grid at 11 px,
  **keep stroke 1.1** (renders 1.0 px, like Windows' own caption glyphs; the design's 1.25
  would render 1.15 px and blur at 100 % scale); lines on half-pixel centres.
- **One glyph per meaning.** The same thing uses the same icon everywhere; two meanings never
  share one.
- Each icon keeps its button's `title` / `aria-label`; decorative icons next to words get
  `aria-hidden="true"`.

**Each icon and its replacement** (32 in `index.html`, 5 in `main.ts`):

| Where (index.html line) | Today | Replacement depicts |
|---|---|---|
| `#tab-new` :14 | plus | plus (two 14 px strokes) |
| Window buttons :19/:49, :22/:52, :23/:53, :26/:56 (12 grid) | minimise, maximise, restore, close | same four, Windows 11 caption proportions |
| Search :38 | magnifier | magnifier, lens r 7, handle at 45 degrees |
| `#refresh` :42 | open circular arrow | circular arrow, one head, gap at top-right |
| Settings button :45 | gear | gear, 6 teeth, rounded, centre hole |
| `#settings` dialog head :204 | sliders | **gear, the same as the button** (one glyph per meaning) |
| Share banner :62, `#share-ask` head :168, `#tb-view` :492 | eye | eye (almond, pupil r 3) |
| Update banner :67 | arrow into tray | arrow down into tray |
| Drop zone :507 | arrow down into tray | **arrow up out of tray** (sending a file to the other machine, not downloading) |
| Close X :72, :194, :211, :308 | X | X, 12 px strokes |
| `#shortcuts` head :187 | keyboard | **keycap with command loop** (one rounded key with a small chord mark): shortcuts, not the soft keyboard |
| `#tb-kbd` :495 | keyboard | keyboard (soft keyboard) |
| `#guide` head :301 | "share" three nodes | **three nodes in a closed triangle** (a mesh network, not "share") |
| `#trust` head :423 | shield with check | **plain shield** for first connection; **shield with exclamation** for `#trust.changed` (both SVGs in the tile, CSS shows one by `.changed`; a check mark said "verified" while asking to verify) |
| `#unverified` head :450 | warning triangle | triangle with rounded corners, exclamation |
| `#tb-close` :475 ("Disconnect") | chevron left | chevron left (back to the list) |
| `#tb-scale` :484 | four corner brackets | **frame with a diagonal two-headed arrow** (fit vs actual size); today it is almost the same glyph as full screen |
| `#tb-screen` :488 | two monitors | two monitors on one base |
| `#tb-full` :498 | four corner brackets | four corner brackets (full screen) |
| `#tb-help` :501 | circled question mark | circled question mark |
| `main.ts` laptop / desktop / server / phone :124-127 | device outlines | same four devices; server dots as `h.01` points |
| `main.ts` `X_ICON` :667 (tab close) | 12-grid X | X, same as window close glyph |

### States
Hover: `--card-hover` or `--tint` (never signal). Pressed toggles: `--tint-strong` with `--text`
and `aria-pressed="true"`. Selected tab: `--tint-strong`, `--text`, signal bar. Focus: signal
ring (exceptions above). Disabled: 0.6 opacity (unchanged). Busy: neutral spinner, or the pulse
under reduced motion. Offline card: `--offline` dot plus the existing "Offline" word and dimming.
Errors: `--err` text or `--err-tint` with a word. Caution: `--warn` with icon. Update available:
`--info`. Light, Dark and System follow the same table. Phone (375 px): same colours and icons;
touch targets stay 44 px; the soft keyboard bar's latched modifiers use the primary fill.

### Wording
No words change. Titles and accessible names of every icon button stay as they are.

## Usability and accessibility check
- Contrast: every text pair at or above 4.5 in both themes (table); signal never text and at
  least 3.0 where it marks something; primary Dark text 14.2 (UX-06 finding closed).
- Status never colour alone: tags, hints and banners all carry words; toggles gain
  `aria-pressed` (UX-3) so their state is not only a fill.
- Focus visible on every control, not on the remote screen; keyboard order unchanged.
- Reduced motion handled without hiding busy or bell. Toast live region as designed (polite,
  cleared before each message).
- Dark control borders (`--border-strong` 10-16 % white) are below 3:1 against the panel, as in
  Genome; acceptable because every field has a visible label and the focus ring meets 3:1. Noted,
  not blocking.
- Trust dialogs: wording, safe button focus and Escape unchanged; caution now amber in both
  states of `#trust` per the ux-guide rule.

## Changes required
UX-1 Use the final colour set above (status colours both themes, Light `--warn` `#955e00`,
Light `--err` `#c30839`, Dark `--err` `#f67082`, `--offline`, `--faint`), and put the oklch
source beside each hex as designed.
UX-2 Remap every current signal use as in the table; signal only on focus ring, active tab bar,
drop-zone border, bell flash and app mark; `#trust.changed` uses `--warn`; `#screen` gets no
ring; clipped containers use an inset ring.
UX-3 Toggle buttons (`#tb-cmd`, `#tb-view`, `#tb-kbd`, soft keyboard modifiers) set
`aria-pressed` alongside the `.on` class (`main.ts:1095-1096` and the kbd bar).
UX-4 Icons follow the style rules and the replacement table, including the five meaning fixes
(settings gear, drop zone up-arrow, shortcuts keycap, guide mesh, trust shield pair, fit glyph).
Title-bar glyph stroke stays 1.1; tab icons get stroke 2.4.
UX-5 The app icon is built from `app-icon-concept.svg` once the owner approves it (or its
no-stand alternative); the 16 and 32 px outputs are looked at before commit.

## Improvements proposed
| Id | Improvement | Now or later | Why |
|---|---|---|---|
| UX-3 | `aria-pressed` on toggles | now | state was colour only, and colour is being taken away |
| UX-07 | macOS menu-bar template glyph (frame and disc as a one-colour template image) | later | a colour tile in the menu bar is off-convention on macOS |
| UX-08 | Categorical colours for tags or groups, derived at the status lightness band | later (A3) | nothing uses them yet |

## Verification

Looked at on 2026-12-15 in the built-in browser preview: Vite dev server on port 5197 (5199 was
already held by another Vite process of this repo, left running), `window.__TAURI_INTERNALS__`
mocked (`platform`, `list_peers` with four made-up machines, `probe`), then
`import('/src/main.ts?mock=1')`. Separate origin, so no saved machines of the owner's appeared.
Screenshots stayed in the tool's temporary folder, none in the repository. A mocked preview proves
look and UI logic, not the native window, real servers or high-DPI rendering.

- **UX-1 colours.** Computed tokens match the table exactly in Dark and Light (all neutrals,
  `--primary`/`--primary-text`, `--ok`/`--warn`/`--err`/`--info`, `--on-err`, `--offline`,
  `--faint`, tints at 12 % / 14 %). On screen the status colours read as one quiet family beside
  grey: green "Screen Sharing" tags, amber caution, neutral "No VNC", "Offline" and "Wake" tags.
  Primary buttons black (Light) and near-white with dark text (Dark).
- **UX-2 signal.** In `style.css` signal is used only by the `:focus-visible` ring, the active
  tab bar, the drop-zone dashed border and the bell keyframe; plus the app mark. The macOS card
  icon, dialog icons, checkbox, links ("Tailscale setup guide" etc., underlined `--text`) are
  neutral. `#trust` shows the plain shield on a neutral tile; with `.changed` it shows the shield
  with "!" in `--warn` on `--warn-tint` (amber in both themes); `#unverified` icon is amber.
- **Focus and keyboard.** Tab moves through the cards in reading order (three presses from the
  list reached the third card); the order is DOM order (unchanged markup order); ring is 2 px solid signal, offset 2 px, clearly visible on cards, buttons, inputs and
  dialog close buttons in both themes. No positive `tabindex`. `#trust` opens with "Don't
  connect" focused. Inset ring and `#screen` exception present in the stylesheet (session view
  not opened).
- **Reduced motion.** The `prefers-reduced-motion: reduce` block is parsed and covers dialogs,
  menus and toasts (fade), refresh and spinner (pulse), bell (`steps(1)`), card transforms and the
  toolbar. Not emulated in the browser (no media emulation available); read from the live sheet.
- **UX-3 aria-pressed.** `#tb-cmd`, `#tb-view` and the four soft-keyboard modifiers carry
  `aria-pressed` and it flips with `.on` when clicked (true/false checked). `#tb-kbd` is
  phone-only and was not exercised; `softkbd.ts` sets it on show and hide.
- **Toast.** "Wake" on the offline card showed the toast and wrote the same text into
  `#toast-live` (`role="status"`, `aria-live="polite"`, visually hidden).
- **UX-4 icons.** All 38 page SVGs laid out side by side: one thin rounded line style, 24 grid
  with stroke 2, caption glyphs 12 grid with stroke 1.1, all `aria-hidden`. Meaning fixes are in:
  settings head gear = settings button gear, drop zone arrow up out of tray, shortcuts keycap,
  guide closed-triangle mesh, trust shield pair, fit glyph distinct from full screen.
- **UX-5 app icon.** `public/app-icon.svg` is owner's variant B (corner light): white screen frame
  and stand on the black tile, small signal dot in the lower-right of the screen, no centred dot.
  At 128 px it reads clearly; at 26-32 px (header, 32 px PNG) it reads as a white screen with an
  orange speck. In the Dark header the black tile merges with the header, so the mark reads as a
  white screen outline; acceptable, it is still the app's mark.
- **375 px**, Dark and Light: cards stack in one column, tags and colours as on desktop, search
  collapses to an icon button; `#trust.changed` fits with both buttons on one row.
- **Console.** Only errors from the mock (no Tauri window object on the first load, `null`
  answers to relay and wake); none from this change.

Not checked here: the session toolbar, tab strip and drop zone in a live session; the soft
keyboard on a real phone; the native title bar and tray icon.

Verification gate: PASS
