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

## Genome reference: token mapping (proposed, not yet applied)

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

Open decision for the owner (UX-01): this moves Glance from its blue accent to a monochrome palette
with one orange-red signal colour. The current app icon and header are blue.
