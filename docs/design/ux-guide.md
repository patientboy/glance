# UX guide

How Glance looks and behaves, for anyone changing the interface. Short on purpose: patterns a
review settles get a line here.

## Principles

- A dense, frequently used native utility: tight type and spacing, clear action hierarchy, the
  remote screen near chromeless.
- Status is never ambiguous and never colour alone: a word or icon goes with every colour.
- Plain words, sentence case: what happened, then what to do next. The same word for the same
  thing everywhere.
- Security-sensitive choices are explicit, explained, and have the safe option focused.
- Security warnings (`#trust` changed identity, `#unverified`): the safe choice is the focused
  button and Escape means it; a caution uses `--warn` with an icon, never `--err` (that is for
  failures) or `--accent`. Say what would be sent, to where, and that nothing has been sent yet.
- Keyboard and touch both work; Glance's own shortcuts use a chord (Ctrl+Alt+Shift) so the remote
  machine keeps its own.

## Tokens (as built)

`src/style.css` defines the tokens on `:root` (Dark) and `:root[data-theme="light"]`: `--bg`,
`--panel`, `--field`, `--tint`, `--tint-strong`, `--border`, `--border-strong`, `--text`,
`--body`, `--muted`, `--faint`, `--accent`, `--ok`, `--err`, `--offline`, `--float`,
`--shadow-color`. Components use tokens only.

## Genome reference: token mapping (adopted by WI-002; final values in "Palette" below)

Inspected read-only from the `genome-site` repository at commit `941132f` (`src/index.css`,
`components.json`, `src/components/ui/button.tsx`, `badge.tsx`, `site/layout.tsx`). It is shadcn/ui
on the *neutral* base with one contrast colour. No licence file is present, so only token values
are reused, no assets or code.

| Glance token | Genome source | Light | Dark | Adaptation |
|---|---|---|---|---|
| `--bg` | `--background` | `oklch(1 0 0)` | `oklch(0.145 0 0)` | as is |
| `--panel` | `--card` | `oklch(1 0 0)` | `oklch(0.205 0 0)` | as is |
| `--field` / `--tint` | `--muted` / `--secondary` | `oklch(0.965 0 0)` | `oklch(0.269 0 0)` | as is |
| `--border` | `--border` | `oklch(0.9 0 0)` | `oklch(1 0 0 / 10%)` | as is |
| `--text` | `--foreground` | `oklch(0 0 0)` | `oklch(0.985 0 0)` | Light softened to `oklch(0.2 0 0)` for long sessions (to check) |
| `--muted` | `--muted-foreground` | `oklch(0.45 0 0)` | `oklch(0.708 0 0)` | contrast to verify ≥ 4.5:1 on `--panel` |
| primary action | `--primary` | `oklch(0 0 0)` | `oklch(0.922 0 0)` | monochrome primary buttons |
| `--accent` (focus, selection, the one highlight) | `--signal` | `oklch(0.64 0.235 33)` | same | "use sparingly": focus ring, selection, active tab marker |
| `--err` | `--destructive` | `oklch(0.577 0.245 27.3)` | `oklch(0.704 0.191 22.2)` | as is |
| `--ok`, warning, info | none (Genome has no status colours) | — | — | Glance-specific, to choose with contrast checks. `--warn` / `--warn-tint` arrive with WI-001 (Dark `#f2b33d`, Light `#b45309`); keep them distinct from `--signal` and `--err` |
| radius | `--radius: 0.375rem` | 6 px | | buttons and inputs 6 px; dialogs about 10 px (`radius-xl`) |
| font | Geist Variable / Geist Mono Variable | | | OFL-licensed; bundling it is a dependency decision; system UI font until then |
| focus | `:focus-visible { outline: 2px solid var(--signal); outline-offset: 3px }` | | | as is |
| control sizes | buttons `h-8` (32 px), small `h-7`, icon `size-8` | | | matches a dense native tool |
| labels | `.eyebrow`: mono, 11 px, uppercase, 0.14em tracking, muted | | | section labels in lists and settings |

The owner chose to switch (WI-002). Where this table and "Palette" differ, "Palette" wins
(focus offset 2 px, not 3; Light and Dark `--err` and Light `--warn` adjusted for hue distance).

## Palette (settled in the WI-002 UX review; "as built" once WI-002 ships)

Neutrals are Genome's (zero chroma). One signal colour, `--accent` `#fa3603`
(oklch 0.64 0.235 33), the same in both themes. Four status colours, each with a `-tint` token
(12 % alpha Light, 14 % Dark), sit at one lightness band per theme and below the signal's chroma
so they read as one family; hues are spread so warn, signal and err differ by hue, not only
lightness.

| Token | Light | Dark | Use |
|---|---|---|---|
| `--ok` | `#12773d` (0.50 0.125 152) | `#67cd87` (0.77 0.14 152) | connected, done, sharing |
| `--warn` | `#955e00` (0.53 0.115 70) | `#f2b33d` (0.806 0.147 79) | caution, identity questions |
| `--err` / `--on-err` | `#c30839` (0.52 0.205 18) / `#ffffff` | `#f67082` (0.71 0.165 14) / `#0a0a0a` | failures, destructive buttons |
| `--info` | `#2b6ea1` (0.52 0.105 245) | `#7cb8ea` (0.76 0.095 245) | update available, neutral notices |
| `--primary` / `--primary-text` | `#000000` / `#ffffff` | `#e5e5e5` / `#171717` | primary buttons, latched modifiers, checkboxes |

Rules: every status colour meets 4.5:1 on panel, field and its own tint; signal is never text
(3.75:1 on white) and appears only as the focus ring, the active tab bar, the drop-zone border,
the remote bell flash and the app mark. Hover, selection fills, toggles, links, spinners and
progress are neutral. A new hue is added only for a meaning, at the same lightness band, at least
0.075 OKLab from every status colour and from signal. Contrast table:
`docs/delivery/WI-002-genome-palette-extra-colours-and-new-ico/04-ux-review.md`.

### Group colours (settled in the WI-005 UX review; UX-08)

Categorical markers for user-made groups, `--g0`-`--g3`, cycling for a fifth group and beyond.
Always a dot followed by the group's name, never colour alone; applied by class (`gdot g0`), never
an inline style. Rule: 3:1 on card, field and the selected fill (`--tint-strong` over panel), and
at least 0.075 OKLab from signal, every status colour and each other (enforced by
`check-style.mjs`).

| Token | Light | Dark | Lowest contrast / closest pair |
|---|---|---|---|
| `--g0` violet | `#6a4fb0` | `#b0a0f2` | 5.34:1 L; Dark g2 0.087 |
| `--g1` teal | `#087a7f` | `#4fc6c6` | 4.37:1 L; Light info 0.076 |
| `--g2` magenta | `#95407f` | `#e19bd0` | 5.41:1 L; Dark g0 0.087 |
| `--g3` olive | `#61660f` | `#b8c36a` | 5.25:1 L; Light ok 0.080 |

## Machines workspace (settled in the WI-005 UX review)

- Layout: top bar (brand, search with `/` hint, ☰ "Glance menu"); sidebar (All, Favorites,
  Recent, Online; Groups with +; Tags "from Tailscale", read-only); list pane with a toolbar
  (title, count, filter, sort, Grid/List, "Add machine…"), removable filter chips with "Clear all",
  then cards or rows. Below 720 px the sidebar becomes a scope button ("All ▾ n") and filters move
  to a "Filter and sort" sheet; list view, 44 px targets, star and ⋯ always shown.
- One word per state, everywhere: "Screen sharing", "No screen sharing", "Checking…", "Offline",
  "Not answering" (an address machine that doesn't answer). Tab badges on items: "Open",
  "Reconnecting", "Needs a check", "Disconnected" (same rule as the tab strip). An address machine
  carries an "Address" marker.
- An item is one focusable `listitem` (never a button wrapping buttons) with a full name: name,
  OS or "added by address", status, tab state, favorite, groups. Star, ⋯ and Wake are sibling
  buttons out of the tab order; their actions are all in the ⋯ menu.
- Keyboard: each list (sidebar, items) is one tab stop with roving tabindex; arrows by grid
  geometry, Home/End, Enter connects, Ctrl/⌘+Enter new window, Menu/Shift+F10 or right-click opens
  the menu; `/` and Ctrl/⌘+F only while the home screen shows, so no remote key is taken. Closing
  a menu or dialog returns focus to the item; after a removal focus goes to the next item.
- Menus: three groups separated by lines (act on it / organise it / maintain it); the
  destructive item is last, ends with "…", and confirms with Cancel focused, saying what is kept.
  App-wide actions and help links live in the app menu, not in a footer. No shortcut hint is shown
  for a shortcut that doesn't exist.
- Empty states say why it's empty and what to do, with the action as a button. Never show "No
  machines yet" before discovery has answered; mark the list `aria-busy` while it loads.
- Announce the shown count once per scope, filter or debounced search change ("{n} machines
  shown"); probe results are never announced.
- Settings sections use real headings styled as `.eyebrow`: Appearance, This computer, Updates;
  links sit after the sections with no heading.

## Focus and motion

- `:focus-visible`: 2 px signal outline, offset 2 px, on every control; inset (offset -2 px)
  inside clipping containers; never on the remote screen canvas.
- Toggle buttons expose `aria-pressed` as well as the pressed fill.
- `prefers-reduced-motion: reduce`: no scaling or rotation; dialogs fade; spinners pulse
  opacity; the remote bell shows a static flash.

## Session status (settled in the WI-003 UX review)

- The session overlay card has one state at a time: icon (spinner, warning tile or none), title,
  status line (`--body`, tabular numbers), detail (`--muted`, the reason), buttons. Set them all
  together; never leave a stale line from the previous state.
- While Glance retries by itself there is no primary button (Stop first and focused, Reconnect
  now plain, disabled in place while a try runs); `.primary` returns on the end state's Reconnect.
- Escape means Stop only while retrying, never Back. Key activation is ignored for 1 s after the
  card appears, so typing meant for the remote doesn't press it.
- A security question met by something automatic never opens a dialog: the card (or tab) says
  "Check before reconnecting" with the warning tile, and Reconnect asks the question.
- Announce phase changes once (lost, offline, reconnected, gave up, check) via `#toast-live`;
  never a countdown or each try. Focus moves only in the shown tab and only with no dialog open.
- Tab strip status replaces the OS icon: two-arrow sync glyph (muted, never animated) = reconnecting
  or waiting for a network; warning triangle in `--warn` = needs the person; OS icon in `--err`
  with strikethrough (`.off`) = disconnected. A tooltip names the state. Only outcomes that need the
  person raise a toast for a background tab: Check ("{machine} needs you to check something before
  it can reconnect."), gave up, and any other failure that stops the retrying, such as a wrong
  password (both "Couldn't reconnect to {machine}.", error style). Never one for a try or a success.
  (The last case was added in the WI-003 build, beyond the UX review's list; see its
  `05-implementation.md`.)

## Connection check (settled in the WI-004 UX review)

- A failure gets one finding and one next step: the first failed step ("Port 5900: nothing is
  listening") and what to do, in a neutral block under the existing error (no second red box).
  The full step list is behind "Show all steps", except in the on-demand "Check connection"
  dialog, where it is always shown.
- Step results: check (`--ok`) passed, cross (`--err`) failed, slashed circle (`--muted`) can't
  check, "i" circle (`--muted`) info, dash (`--muted`) not checked or skipped; each with a hidden
  result word. Never `--faint` or the caution "!" for these.
- Results taken from the original failure rather than re-checked start "When you connected:".
- The block joins the WI-003 card without changing its buttons or focus, and is cleared with every
  other card state. It never takes focus; Connect, Reconnect, Back or closing cancels a run.
- Announce once when the run finishes ("Connection check: {step} failed. {next step}"), never per
  step; `aria-busy` on the list while running.
- Anything copied for support is shown first in a read-only preview with Copy focused, and the
  preview says what is left out.

## Icons

- In-app: inline SVG, 24 x 24 grid, 2 px padding, stroke 2, round caps and joins,
  `currentColor`, no fill, no `<text>`. Rendered stroke 1.4-1.8 px: raise `stroke-width` for
  icons shown below 16 px (2.4 at 14 px). Refresh (one arc, reload a list) and sync (two arcs,
  reconnecting) are different glyphs for different meanings. Title-bar caption glyphs: 12 grid at 11 px, stroke 1.1
  (renders 1 px). One glyph per meaning, one meaning per glyph. Drawn as originals in a
  Lucide-like style; no copied path data.
- App icon: near-black rounded tile (macOS grid: 824 at 100, radius 184), white screen frame
  with stand, one signal disc. Android foreground: the mark at 0.72 scale inside the 66 dp safe
  circle on `#0a0a0a`. Concept:
  `docs/delivery/WI-002-genome-palette-extra-colours-and-new-ico/app-icon-concept.svg`.
