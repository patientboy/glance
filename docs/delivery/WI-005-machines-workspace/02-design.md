# WI-005 Design: Machines workspace

Gate: READY
Architecture change: YES (stored data shape: optional `pinned` / `groups` on `glance.hosts`
entries and two new localStorage keys, `glance.groups` and `glance.workspace`, with no rewrite of
existing data; the `list_peers` reply gains `tags: string[]`; the home screen moves out of
`src/main.ts` into three new modules. No new command, capability, plugin, credential name or
app-data file. ADR-005.)

## Summary of the design

The approved mockup (`mockup.html`, decisions 1-11 in `mockup-notes.md`) is built as three new
flat modules beside `diagnose.ts` / `diagui.ts`. `main.ts` keeps connect, tabs, dialogs and
prefs, and calls the workspace through one small bridge:

1. **`src/machines.ts`**: pure, no DOM, erasable TypeScript (no enums or namespaces, no imports),
   so `node --experimental-strip-types --test` can load it like `reconnect.ts`. It holds the
   model: it merges peers and `glance.hosts` into `Machine[]` (FR-1), and computes Recent, scope,
   filters, search, sort, counts and status words. It parses and validates `glance.groups` and
   `glance.workspace`. It also has the probe queue (at most 8 at a time, NFR-1).
2. **`src/wsview.ts`**: DOM. It renders the sidebar, list toolbar, chips, the keyed list (grid or
   rows) and the empty states. It owns the roving tabindex and arrow-key model (FR-11) and puts
   machine data in through `textContent` and attributes only.
3. **`src/wsmenu.ts`**: one menu primitive for the machine ⋯ menu (FR-12), the group menu, the
   phone scope menu and the Groups ▸ submenu. It replaces `cardMenu` (`main.ts:266-315`) and
   keeps its keys: arrows, Home/End, Escape, Tab, Shift+F10 / Menu. It adds ArrowRight/Left for
   the submenu and `menuitemcheckbox`.

The app menu is **static markup** in `index.html`. That way its "Settings…" item keeps
`data-settings`, which four listeners bind to at boot (`settings.ts:248`, `main.ts:2290`, `:2465`
and the settings dialog's open). "Tailscale setup guide" keeps `data-guide`, and the links keep
`data-ext` (both handled by the document listener at `main.ts:1984-1995`).

**Data.** The design adds fields and keys and never rewrites what is already stored. Missing
fields mean "not pinned, no groups". Nothing is migrated on load, so loading twice is identical by
construction. Credentials are keyed by (host, username) in the OS store, and no host key changes,
so every saved password still matches.

**For the owner (not blocking; recommended defaults assumed).**
- D1: "Add machine…" adds the address to the list (and probes it) without connecting, as the
  approved mockup does. Today the form opens the login at once.
- D2: "Clear from Recent" removes the machine's `used` time, so Last used reads "Never". Keeping
  it would need a third field beyond FR-17.
- D3: The footer's "Source on GitHub" joins the Settings links row (FR-13 lists no place for it).
- D4: The Light olive group colour changes from the mockup's `#5f6a12` to `#61660f`. The mockup
  value is 0.072 OKLab from `--ok`, under the 0.075 rule.

## Alternatives considered

- **One `src/workspace/` folder** (as suggested) instead of flat files. Rejected:
  `scripts/check-style.mjs:463` reads `src/*.ts` without recursing, so a subfolder would escape
  the colour-literal gate unless the gate changes too. Flat files follow the `diagnose.ts` +
  `diagui.ts` precedent.
- **Re-render with `innerHTML` as the mockup does.** Rejected: names, tags and group names are
  outside data (NFR, trust), and a full rebuild on every probe result loses focus (FR-11) and
  costs time (NFR-1). The design uses keyed elements instead, created once and then updated.
- **A `glance.hosts` v2 with a one-time migration.** Rejected: v0.6.0 and older builds in other
  windows still read and write the v1 shape. Optional fields cost nothing, and
  `prefs.set`'s spread (`main.ts:84`) already keeps fields it doesn't know.

## Components and files

| Component | File (file:line) | Change |
|---|---|---|
| Tags | `src-tauri/src/tailscale.rs` `Peer` :8-14, `to_peer` :192-209 | `pub tags: Vec<String>`; new pure `fn parse_tags(&Value) -> Vec<String>` (rules below). `peers()` and the command `list_peers` (`lib.rs:763`) unchanged. |
| Model | `src/machines.ts` (new) | Types `Machine`, `Group`, `WsPrefs`, `TabState`; `merge`, `recentIds`, `inScope`, `applyFilters`, `matches`, `sortMachines`, `counts`, `statusOf`, `parseGroups`, `parseWorkspace`, `groupPatch`, `nextGroupId`, `ProbeQueue`. |
| View + keyboard | `src/wsview.ts` (new) | `mountWorkspace(root, deps) -> Ws` with `setPeers`, `render`, `refresh`, `itemFor(host, port)`, `focusSearch`. Event delegation on `#list` and `#side` (one listener each, never per card). |
| Menus | `src/wsmenu.ts` (new) | `openMenu(anchor, items, {fromKeyboard, back, label, level})`, `machineMenu`, `groupMenu`, `scopeMenu`; app-menu open/close and keys over the static markup. |
| Home bridge | `src/main.ts` | Remove `loadPeers`, `rank`, `renderPeers`, `wireCard`, `cardMenu`, `makeCard`, `renderSaved` (:154-393), `refreshSaved` (:2215) and the manual form (:1971-1977). Keep `peers` as `ws.peers()` for the relay list (:2123). Call sites: `saveMachine` :2167, `renderTabs` :834 (adds `ws.render()`), wake :2210 (`ws.refresh()`), boot :2556-2563 (`initWorkspace({discovery})`, after the `windowTarget` return at :2541). `HostPrefs` gains `pinned?`, `groups?`. |
| Markup | `index.html` :31-110 | Top bar: brand, search (with the `/` hint), app menu button and static `#app-menu`; remove `#refresh` and the Settings icon (both move to the menu). Body: `#ws-banner`, `<nav id="side">`, `<main class="pane">` with toolbar (scope button, title, count, filter button, sort `<select>`, view toggle, Add machine…), `#chips`, `#list`. Footer removed. New `<dialog id="ask">` (one text field or a confirm) and `<dialog id="filters">` (phone sheet). |
| Settings | `index.html` :202-288 | Wrap the existing fields, unchanged and with their ids, in three `<section>`s with `.eyebrow` headings: Appearance; This computer (`share-field`, `mac-share-field`, `relay-field`, `autostart-field`); Updates (`upd-mode`, `upd-check`, links). `settings.ts` hides "This computer" when all four are hidden (phones). |
| Styles | `src/style.css` | New `.ws`, `#side`, `.pane`, `.item.card`, `.item.row`, `.chip`, `.gdot.g0`-`.g3`, `.star`, `.more`, menu checks and submenu; `--g0`..`--g3` in the two token blocks only. Old `.card-more`, `.card-remove` and `.home-foot` rules go. |
| Gate | `scripts/check-style.mjs` `HAND_PAIRS` :221, `checkDistinct` :142 | Add `g0`-`g3` on `card`/`panel`/`field`/`card-hover` at 3:1 (marker), and to the distinct set (status, signal and each other ≥ 0.075). Tightens; nothing relaxed. |
| Tests / CI | `scripts/machines.test.mjs` (new), `package.json` `test:machines`, `.github/workflows/checks.yml` (step after `test:diagnose`), `.claude/skills/check/SKILL.md` (mock fixture gains `tags`, 100 machines) | See Test plan. |
| Docs | `docs/design/ADR-005-machines-workspace-data.md`, `docs/design/ux-guide.md` (group colours row after review) | |

## Interfaces and data

**`list_peers`** (no new command). Reply `Peer` = `{name, dnsName, ip, os, online, tags}`. The
`tags` come from the peer's `Tags` array in `tailscale status --json`:
- Keep only strings that match `^tag:[A-Za-z0-9-]{1,63}$`.
- Drop duplicates, sort, and keep at most 16.
- `Tags` absent, `null` or not an array gives `[]`.

Rust sends the `tag:`-prefixed form, and the page strips the prefix for display only. Tags are
labels: nothing uses them to decide access.

**`glance.hosts`** (unchanged key). Per entry, optional `pinned?: true` and
`groups?: string[]` (group ids). Writes go through `prefs.set` (read fresh, spread, write), with
`undefined` for "off", so the field drops out of the JSON. Fields are never added on load.
- A tailnet machine that is pinned or grouped gets an entry without `saved`.
- "Remove machine…" calls the existing `prefs.forget` (`saved: false`; label, username, port and
  settings kept). This replaces × (Q6).
- "Rename…" sets `label`, the same field as Machine settings → Name.
- "Clear from Recent" sets `used: undefined` (D2).
- `used` is still set only on a successful login (`main.ts:533`).

**`glance.groups`**: `{"v":1,"groups":[{"id":"g1a","name":"Lab","color":0,"order":0}]}`.
`parseGroups` accepts only:
- `id`: `^g[0-9a-z]{1,12}$`, unique.
- `name`: a trimmed string, 1-40 characters, no control characters.
- `color`: an integer 0-3, the next free colour cycling.
- `order`: an integer.

It keeps at most 50 groups. Anything else (bad JSON, wrong `v`, a non-array) gives `[]` and
leaves `glance.hosts` untouched (FR-17). The key is rewritten only when the person changes a
group. Group ids in `glance.hosts` that are not in `glance.groups` are ignored when read. Deleting
a group removes its id from each host through `groupPatch` and then rewrites `glance.groups`.

**`glance.workspace`**: `{"v":1,"viewDesktop":"grid","viewPhone":"list","sort":"smart","scope":"all","stat":"","os":[]}`.
Each field is validated against its enum. An invalid field falls back to its default, and so does
a scope that names a missing group or tag. Search text is not stored.

**Merge (FR-1).** One `Machine` per key:
- **Tailnet peer.** Key = the peer's IP. Its prefs come from the entry with the same host.
- **Address machine.** Key = the host. Any `glance.hosts` entry with `saved: true` whose host is
  not a peer IP.
- **When `list_peers` fails or the device has no discovery** (phones), every saved entry is an
  address machine, as today (`renderSaved`, `main.ts:353-359`).

`Machine = {key, host, port, kind: "peer"|"address", name (label or peer name), dnsName, os,
online, tags, pinned, groups, used}`.

**Status (decision 2).** One status map keyed `host:port`:

| Situation | Word |
|---|---|
| Probe in flight | "Checking…" |
| Peer, probe true | "Screen sharing" |
| Peer, probe false | "No screen sharing" |
| Peer offline | "Offline" |
| Address machine, probe true | "Screen sharing" |
| Address machine, probe false | "Not answering" |

"Online" for an address machine means its probe was true.

**Probes.** The `ProbeQueue` has a concurrency of 8, de-duplicates by key and drops stale results
by generation. It probes online peers and all address machines when:
- the home screen is shown,
- Refresh is chosen,
- a timer fires every 60 s while `#home` is visible and `document.visibilityState === "visible"`
  (FR-16), skipped if a refresh is still in flight.

Wake keeps its 15/35/60 s re-looks.

**Tabs (FR-16).** `main.ts` passes `tabState(host, port)`:

| Tab state | Badge |
|---|---|
| `connected` | "Open" (ok) |
| `rc.isLooping(phase)` | "Reconnecting" (sync glyph) |
| `phase === "check"` | "Needs a check" (warn glyph) |
| Not connected, not retrying | "Disconnected" (off style) |
| No tab | none |

`renderTabs` calls `ws.render()`, so the badges follow WI-003 phase changes. A click, Enter or
"Show its tab" (Connect's wording when a tab exists) calls the existing `openLogin`, which
already switches to the open tab (`main.ts:425-428`). "Check connection" keeps the WI-004 rule
(`!tabFor(t)?.connected`) and calls `checkMachine(t, ws.itemFor(host, port))`, so focus returns
to the item.

**Rendering (NFR-1).** `Map<key, ItemEl>` per view mode. An `ItemEl` holds refs to its name, sub,
status, badge, groups and star nodes. The `update` step:
1. Compares each value with the last one written and sets `textContent`, `className`,
   `aria-label` or `aria-pressed` only on change.
2. Reorders by walking the wanted order and calling `insertBefore` only for nodes out of place.
3. If the focused node moved, re-focuses it with `{preventScroll: true}`.

Removed keys are dropped from the map. `innerHTML` is used only for the fixed `ICONS` constants;
group colour is a class (`gdot g2`), not an inline style. The status tag has a fixed min-width
and the card a fixed height, so a probe result causes no layout jump. Search input renders on the
next animation frame (one frame per burst of keys). The list count is announced through
`announce()` (`main.ts:1459`) when a filter, scope or search change alters it (NFR-2).

**Keyboard (FR-11).** Roving tabindex works the same way in the list and the sidebar.
- **Tab stops.** Exactly one item has `tabindex=0` (the remembered `focusKey`, else the first).
  Stars, ⋯ and Wake on items are `tabindex=-1` (decision 6).
- **List keys.** In grid view, Left and Right step by one, and Up and Down move by the column
  count, measured once per key press from `offsetTop` of the first row. In list view, Up and
  Down step by one. Home and End go to the first and last item. Enter connects, and Ctrl/⌘+Enter
  opens a new window (desktop). Menu or Shift+F10 opens `machineMenu` anchored at the item's ⋯.
- **Sidebar keys.** Up, Down, Home and End move between entries, and Shift+F10 on a group opens
  `groupMenu`.
- **Global keys.** `/` (outside fields and dialogs) or Ctrl/⌘+F focuses search; Escape in search
  clears it; ArrowDown in search goes to the list.
- **Session.** None of these keys exist while a session is shown (`#home` hidden), so the
  `Ctrl+Alt+Shift` chords and the remote keyboard path are untouched.

**Phone (< 720 px or `plat.mobile`, FR-14).** A CSS breakpoint hides `#side`. The scope button
("All ▾ n") opens `scopeMenu` with counts, and the filter button opens `#filters` (status Any /
Online / Screen sharing, OS, sort). The default view is list. Star and ⋯ are always shown, with
44 px targets. There is no Tags section, because phones have no peers.

**Group colours (UX-08).** Tokens added to the two token blocks only:
- Dark: `--g0 #b0a0f2`, `--g1 #4fc6c6`, `--g2 #e19bd0`, `--g3 #b8c36a`.
- Light: `--g0 #6a4fb0`, `--g1 #087a7f`, `--g2 #95407f`, `--g3 #61660f`.

Measured with `check-style.mjs`'s own functions:
- **Contrast.** Every dot is ≥ 4.6:1 on card and field (marker rule 3:1).
- **Distance.** Every colour is ≥ 0.076 OKLab from `--accent`, `--ok`, `--warn`, `--err`,
  `--info` and each other, in both themes. The closest pairs are Light g1/info at 0.076 and Dark
  g0/g2 at 0.087.

The group's name is always beside the dot (never colour alone).

## Failure, limits and recovery

- **`list_peers` fails.** `#ws-banner` shows Rust's message plus the guide link, as `main.ts:173-184`
  does today, and saved machines are still listed and still work (FR-15).
- **Corrupt `glance.groups` or `glance.workspace`.** Falls back to defaults and is never
  overwritten until the person changes something. Corrupt `glance.hosts` behaves as today
  (`prefs.all` gives `{}`); this work item never writes it on read.
- **Other windows.** A `storage` event for any of the three keys reloads the model and renders.
  Writes always read fresh first; concurrent edits to the same key are last-writer-wins, as today.
- **Probes.** Bounded by Rust's own `probe` timeout; at most 8 in flight; results from an older
  generation (after Refresh or a scope change) are dropped.
- **Limits.** 100 machines is the design bound; at most 50 groups, 16 tags per peer, names of 40
  characters, tags of 67 characters. The model is O(n log n) per render.

## Platforms

- **Windows, macOS, Linux.** Everything.
- **Android, iOS.** No peers and no tags (Rust already returns an error there). Phone layout.
- **Rust.** `parse_tags` is plain serde_json, with no `cfg`.
- **What CI exercises.** The TS model tests, the Rust tags test, the style gate and typecheck.
  The layout and keyboard are proven in the browser preview with mocks. Real-device phone
  behaviour stays untested unless a device is named.
- **To check on Windows.** Restart persistence, `storage` events between two Glance windows, and
  NFR-1 timing.

## Test plan

| Test (file :: name) | Proves | Acceptance criterion |
|---|---|---|
| `tailscale.rs` :: `peer_tags_absent_empty_present` | absent, null, `[]` and `["tag:server"]` | FR-6 |
| `tailscale.rs` :: `peer_tags_invalid_dropped_and_capped` | non-strings, no prefix, bad characters, too long, duplicates, > 16 | FR-6, trust |
| `machines.test.mjs` :: `merge one list, address marker, peer IP dedupe` | 3 peers + 2 manual = 5; saved peer IP not doubled | FR-1 |
| :: `peers unavailable lists every saved entry` | list_peers failing | FR-15 |
| :: `recent: 8 newest by used, legacy tailnet entry included, cleared one excluded` | | FR-4 |
| :: `group create, rename, delete keeps machines` (pure `groupPatch`) | | FR-5 |
| :: `filters AND with scope; clear all restores scope` | Online + macOS in Lab | FR-8 |
| :: `search: name, address, DNS, OS, group name, tag` | "lab" finds a group member | FR-9 |
| :: `sort smart, name (case-insensitive), last used, status; recent+smart newest first` | | FR-10, decision 7 |
| :: `v0.6.0 fixture loads intact twice; no storage write on load` | fake Storage counts `setItem` = 0; deep-equal input | FR-17 |
| :: `corrupt glance.groups → no groups, hosts untouched`; `workspace bad fields → defaults` | | FR-17 |
| :: `probe queue: never more than 8 in flight; stale generation dropped` | | NFR-1 |
| :: `model on 100 machines under 10 ms` (soft guard) | | NFR-1 |
| `check-style.test.mjs` :: `group tokens: contrast and distinctness enforced` | gate catches a too-close colour | UX-08, NFR-3 |
| `npm run check:style`, `typecheck`, `cargo clippy`, `cargo test --lib` | | NFR-3 |

**Browser preview** (`check` skill, a 100-machine fixture with tags and 5 manual machines):
- FR-2, FR-3, FR-5, FR-7, FR-12, FR-13 by mouse and keyboard.
- FR-11 acceptance: Tab, 3× Down, Enter, with a probe resolving meanwhile.
- FR-14 at the mobile preset, in Light and Dark.
- FR-15, all four states.
- FR-16 with a mocked reconnecting tab.
- NFR-1: `performance.now()` around a search input and the next frame, under 100 ms.
- No horizontal scroll at 375 px.

**Real Windows:** FR-3 restart, two windows, NFR-1.

## Implementation plan

1. **Rust tags and tests.** Small and independent.
2. **`machines.ts` and its tests**, with the v0.6.0 fixture first.
3. **Riskiest: replace the home rendering in `main.ts`.** Do this with `wsview.ts` in grid view,
   with today's actions only (connect, Ctrl-click, middle-click, ⋯ with the old five items, wake,
   machine settings, check). Run the preview through the connect, tab-switch, reconnect-badge and
   check-dialog paths before going on. This is the step that can break connect and tabs.
4. `wsmenu.ts`: the full FR-12 menu, Groups ▸, the `#ask` dialog, Remove, Rename, Copy address.
5. Sidebar, groups, tags, filters, chips, sort, list view, `glance.workspace`.
6. App menu markup, the top bar, footer removal, Settings headings.
7. Phone layout and the filters sheet.
8. Group tokens and the gate change; run `check:style`; UX contrast row.

## Traceability

| Requirement | Satisfied by |
|---|---|
| FR-1 | `merge` in `machines.ts`; "Address" marker in `wsview` |
| FR-2 | `index.html` layout; `wsview` sidebar and counts; Add machine… in toolbar |
| FR-3 | `pinned`; star and menu; smart sort |
| FR-4 | `recentIds` (8, `used`); Clear from Recent (D2) |
| FR-5 | `glance.groups`; `groupPatch`; group menu; Groups ▸; `.gdot` + name |
| FR-6 | `parse_tags`; Tags sidebar; read-only labels |
| FR-7 | `glance.workspace.view*`; two keyed renderers |
| FR-8 | `applyFilters`; chips; Clear all |
| FR-9 | `matches`; `/`, Ctrl/⌘+F, Escape; no-match state |
| FR-10 | `sortMachines`; remembered `sort` |
| FR-11 | roving tabindex; keyed render keeps focus |
| FR-12 | `machineMenu`; real ⋯ button; `prefs.forget` |
| FR-13 | static `#app-menu`; Settings sections |
| FR-14 | breakpoint; scope menu; `#filters` sheet |
| FR-15 | `#ws-banner`; empty states in `wsview` |
| FR-16 | `tabState`; `renderTabs` → `ws.render`; 60 s timer |
| FR-17 | optional fields; `parseGroups` / `parseWorkspace`; no write on load; `storage` event |
| NFR-1 | keyed render; rAF search; `ProbeQueue` (8) |
| NFR-2 | names on every control; word + colour; `announce` count |
| NFR-3 | tokens; gate extension; inline SVG constants |

## For the security review

- **New input from outside.** Tailscale `Tags`, written by the tailnet admin's policy and read
  from the local CLI. The allowlist in `parse_tags` is the boundary (look there first:
  `tailscale.rs` `to_peer`). The page renders tags with `textContent` only.
- **User-typed group names and renamed labels** reach the DOM only through `textContent` or
  `aria-label`. Grep the new modules for `innerHTML`: only `ICONS` constants may appear.
- **No new command or capability.** No credential path changes: Remove and Rename leave the
  OS-store entries alone, and keys stay (host, username).
- **Nothing leaves the device.** Copy address uses `navigator.clipboard.writeText` from a user
  gesture, as `diagui.ts:378` does.

## For the UX review

- **Whole new home screen**, as approved: top bar with app menu, sidebar, toolbar, chips, grid
  and rows, `#ask` dialogs (New group, Rename, Rename group, Delete group, Remove machine, Add
  machine), the phone scope menu and filters sheet.
- **New words:** "Screen sharing", "No screen sharing", "Not answering", "Open", "Reconnecting",
  "Needs a check", "Disconnected" (the last is beyond the mockup, for FR-16's disconnected
  state).
- **Settings:** three headings.
- **Owner decisions to check:** D1-D4.
- **To confirm:** the group colour rows for the contrast table, and the focusable `listitem`
  pattern (as in the mockup) with screen readers.
