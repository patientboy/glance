# WI-005 Requirements: Machines workspace

Gate: READY
Track: standard (changes the stored shape of `glance.hosts`, adds a field to the `list_peers` IPC reply, rebuilds the home screen and its menus)
Risk flags: stored data | native surface (read-only Tailscale tags)

## For the owner (five lines)

1. The home screen becomes one machines workspace: a sidebar (All, Favorites, Recent, Online, your groups, Tailscale tags) beside one list you can show as cards or rows.
2. Pin machines to Favorites, see Recent, make your own groups; search, filter, sort, and move through the whole list by keyboard.
3. The ⋯ menu on a machine and a new app menu (top right) hold everything that is scattered today; Settings gets headings.
4. Nothing you saved is lost: existing machines, names, usernames and per-machine settings carry over as they are.
5. Nothing needs you before design. You approve a mockup before any code (UX stage); six choices are assumed as recommended below.

## What is being asked, and why

The owner installed v0.6.0 and saw the same home screen as before with new colours. They want the
reorganisation they expected: a layout that makes a handful to a few dozen machines easy to find
and act on, and menus that put actions where people look. The problem behind it: today's screen is
two stacked lists with different rules, no way to mark what matters, and actions hidden behind
hover-only glyphs.

Who it's for: one person whose tailnet has 3 to ~40 machines (Macs, PCs, Linux boxes, phones),
plus a few machines added by address; on desktop and on a phone (375 px, no tailnet discovery).

### The machines screen today

- **Layout** (`index.html:31-110`): top bar with brand, search, Refresh, Settings and window controls; banners; then "Saved machines" (`#saved-section`, hidden when empty), "Your tailnet" with "n online · n total" (`#tailnet-section`), and a "Connect to an address" form at the bottom; footer with four links.
- **Two lists, two rules.** Tailnet cards come from `list_peers` (`src-tauri/src/tailscale.rs:162-190`; `Peer` = name, dnsName, ip, os, online, `:8-14`; `Tags` and `LastSeen` are in the JSON but not read). They sort by a fixed rank: online, then VNC answering, then Macs first, then name (`src/main.ts:190-199`). "Saved machines" are `glance.hosts` entries with `saved: true` that are *not* tailnet IPs, sorted by last use (`main.ts:353-359`). A tailnet machine you connect to is marked saved and given `used` (`main.ts:533`) but never shown as saved or recent: the "Saved" list is effectively "manual addresses".
- **Status.** Every online peer and every saved machine is probed on port 5900 or its saved port (`main.ts:164-171`, `:385-391`). Tags: OS, then "Screen Sharing" / "Checking…" / "No VNC" / "Offline", or "Reachable" / "Unreachable" for saved ones (`main.ts:210`, `:372`). Peers reload only at start, on Refresh and after Wake (`main.ts:1972`, `:2210`).
- **Search** (`#search`, `main.ts:196-198`, `:355-358`): substring on name, IP, DNS name (tailnet) or host and label (saved). No filters, no sort choice, no view choice.
- **Card** (`makeCard`, `main.ts:337-350`): a `<button>` holding a status dot, OS icon, name, address, tags. Click connects, or switches to the machine's open tab (`main.ts:425-428`); Ctrl/⌘-click or middle-click opens a new window (`main.ts:222-232`). Offline cards get a "Wake" tag (`:234-242`).
- **Card menu** (`cardMenu`, `main.ts:266-315`): Connect; Connect in a new window (desktop); Check connection (unless connected, WI-004); Wake / "Wake (if it goes to sleep)"; Machine settings…. Opened by the ⋯ glyph or Menu / Shift+F10 on a focused card; arrow keys, Home, End, Escape work.
- **Machine settings dialog** (`index.html:113-162`, `main.ts:2116-2186`): name, scaling, Ctrl as ⌘, view only, Wake-on-LAN MAC and relay, forget server identity, Wake now.
- **Settings dialog** (`index.html:202-288`, `src/settings.ts`): appearance, share this computer, Mac screen sharing, wake relay, start at sign-in, updates, three links; one long column, no headings.
- **Phones** (`main.ts:2556-2563`): tailnet section and Refresh hidden; the form becomes "Add a machine"; only saved machines show.

### What is awkward

1. Nothing marks importance: no favorites, no recent, no groups; the order of tailnet machines is fixed by Glance's rank.
2. Machines you use most (tailnet ones) never appear under "Saved"; the two lists overlap in purpose and differ in sort, status words and actions.
3. ⋯ and × are `<span>`s inside the card button (`main.ts:243`, `:375`): not focusable, invisible until hover on desktop, a nested-interactive pattern. "Remove" exists only as ×, only for saved machines, with no undo.
4. Keyboard: Tab walks every card one by one; no arrow keys between cards, no shortcut to search.
5. App actions are split between top bar, footer links and one long Settings dialog; "Connect to an address" sits below a list that can be 40 cards long.
6. A card does not say whether that machine is already open in a tab.
7. Status goes stale: no refresh while the screen is open.

## Impact

### App behaviour
- `glance.hosts` entries gain optional fields (`pinned`, `groups`); new keys for groups and view state (FR-17). Existing fields unchanged.
- `list_peers` reply gains `tags: string[]` (read from status JSON; no new command, no new capability).
- Sessions, reconnect (WI-003), checks (WI-004), wake, sharing, trust, credentials: unchanged, reached from the new menus.

### User experience
- Home screen rebuilt (sidebar, toolbar row, list); card menu reorganised; new app menu; Settings dialog gains section headings. Session toolbar, login, overlay, dialogs unchanged.

### Platforms
- Desktop Windows, macOS, Linux: everything. Testable here: Windows and the browser preview with mocked commands.
- Android, iOS: no discovery and no tags; sidebar collapses (FR-14). Untested unless a real device is named.

### Trust
- No credentials, identities or sharing rules touched. Group names and tags stay local (localStorage); nothing leaves the device. Tags are displayed, never used to decide access.

## Requirements

Proof key: **P** browser preview with mocked `list_peers`/`probe` (fixture: 100 machines, mixed OS, online, tags, 5 manual); **T** TypeScript unit check; **R** Rust test; **W** real Windows machine.

FR-1 One list of machines: tailnet peers and saved addresses together, each once (a saved entry whose host is a tailnet IP is that peer).
  - Acceptance: Given 3 peers and 2 manual machines, "All" shows 5 items; a manual machine shows its address and an "Address" marker, a peer shows its tailnet IP. Proven: P, T.

FR-2 Layout. Desktop ≥ 720 px wide: a sidebar with All, Favorites, Recent, Online, then Groups (user-made), then Tags (from Tailscale), each with a count; the list beside it. "Add machine…" is a button in the list's toolbar, not a form at the bottom.
  - Acceptance: selecting a sidebar entry shows only its machines and highlights the entry; counts match the list. Proven: P.

FR-3 Favorites. "Add to Favorites" / "Remove from Favorites" in the card menu and a star toggle on the card/row; favorites stay first in All in the default sort.
  - Acceptance: pin a machine, restart the app, it is still in Favorites and first in All. Proven: P, W.

FR-4 Recent. The 8 most recently connected machines (any source, by `used`), newest first; a machine leaves Recent only by age or "Clear from Recent" in its menu.
  - Acceptance: after connecting to A then B, Recent starts B, A; a tailnet machine used before this change appears in Recent on first launch. Proven: T, P.

FR-5 Groups (user-made). Create, rename, delete a group; a machine can be in several. From the card menu "Groups ▸" (check items + "New group…") and from the sidebar (rename/delete via its own ⋯). Deleting a group never removes machines. Each group has a categorical colour (UX-08) shown with its name, never colour alone.
  - Acceptance: create "Lab", add two machines, rename to "Office", delete it: both machines remain in All. Proven: T, P.

FR-6 Tailscale tags appear under Tags in the sidebar and as small labels on a card, read-only; a peer without tags shows none.
  - Acceptance: peer with `tag:server` lists under "server"; Rust parses `Tags` absent, empty and present. Proven: R, P.

FR-7 Grid and list views, a toggle in the list toolbar, remembered. Grid: cards as today. List: one row each with status, name, address, OS, groups, last used, and the row's ⋯.
  - Acceptance: switch to list, restart, still list; both views show the same machines in the same order. Proven: P.

FR-8 Filters, combined with AND across kinds: status (Any / Online / Screen sharing answering), OS (any of macOS, Windows, Linux, other), plus the sidebar scope (favorites, recent, group, tag). Active filters show as removable chips with "Clear all".
  - Acceptance: Online + macOS within group "Lab" shows only online Macs in Lab; Clear all restores the scope's full list. Proven: T, P.

FR-9 Search narrows the current scope by name, label, address, DNS name, OS, group name and tag; `/` or Ctrl/⌘+F focuses it, Escape clears it. No match: "No machines match '{q}'" with "Clear search".
  - Acceptance: typing "lab" finds a machine in group "Lab"; Escape empties the field and restores the list. Proven: T, P.

FR-10 Sort: Smart (default: favorites, then online with VNC answering, then online, then offline, then name), Name, Last used, Status. Remembered.
  - Acceptance: Name sort orders A→Z ignoring case regardless of status. Proven: T.

FR-11 Keyboard. The list is one tab stop; arrow keys move between items (Left/Right/Up/Down by grid geometry in grid view, Up/Down in list view), Home/End to first/last; Enter connects; Ctrl/⌘+Enter opens a new window (desktop); Menu or Shift+F10 opens the item's menu; Tab leaves the list. Sidebar is its own tab stop with Up/Down. Focus stays on the same machine when the list re-renders (probe result, refresh).
  - Acceptance: from search, Tab reaches the list, 3× Down and Enter opens the login for the fourth machine; a probe finishing meanwhile does not move focus. Proven: P.

FR-12 Card menu, in order, separated in three groups: **Connect**, Connect in a new window (desktop), Check connection (WI-004 rule kept) | Add to/Remove from Favorites, Groups ▸, Rename…, Copy address | Wake (or "Wake (if it goes to sleep)"), Machine settings…, Clear from Recent (if recent), Remove machine… (manual machines only; confirms; this replaces ×). ⋯ is a real focusable button with a label; the card itself is not a button wrapping other controls.
  - Acceptance: every item works by mouse and keyboard; Remove asks once and the machine's per-machine settings are kept as today (`saved: false`). Proven: P.

FR-13 App menu: one button at the right of the top bar with Add machine by address…, Refresh machines, New window (desktop), Keyboard shortcuts, Tailscale setup guide, Screen sharing setup, Release notes, Settings…. The footer links move here. Settings dialog keeps every control and behaviour, grouped under headings: Appearance; This computer (share, Mac screen sharing, wake relay, start at sign-in); Updates.
  - Acceptance: each footer link and the Refresh button are reachable from the app menu; no setting is lost or changes meaning. Proven: P.

FR-14 Phones (375 px) and narrow windows (< 720 px): sidebar becomes a scope selector (button showing "All ▾") above the list; filters in a sheet; list view is the default; no horizontal scroll; touch targets ≥ 44 px; ⋯ always visible.
  - Acceptance: at 375 × 812 every control is visible and usable with no horizontal scroll, in Light and Dark. Proven: P (mobile preset).

FR-15 Empty and offline states: no machines at all → "No machines yet" with Add machine… and the setup guide; Tailscale not running or not installed → today's message (`main.ts:173-184`) at the top, saved machines still listed; scope empty → e.g. "No favorites yet. Use ⋯ › Add to Favorites."; phone → "Add machines by address" instead of tailnet text. Offline machines stay listed, dimmed, with Wake.
  - Acceptance: with `list_peers` failing, manual machines still show and work. Proven: P.

FR-16 Tabs and earlier states: an item whose machine is open in a tab shows "Open" (connected) or the WI-003 tab state words (reconnecting, check, disconnected) and click switches to that tab (`main.ts:425-428`). Status refreshes while the home screen is visible, at most every 60 s, and on Refresh.
  - Acceptance: with a tab reconnecting, its card says "Reconnecting" and click shows that tab. Proven: P.

FR-17 Storage and migration. Per machine in `glance.hosts`: optional `pinned: boolean`, `groups: string[]` (group ids). New key `glance.groups` (id, name, colour index, order) and `glance.workspace` (view, sort, scope, filters). Local only; no names, addresses or credentials anywhere new. Missing fields mean "not pinned, no groups"; no rewrite on load. A tailnet machine pinned or grouped gets a `glance.hosts` entry (not `saved`, so it never appears as a manual machine). Other windows pick up changes through the `storage` event.
  - Acceptance: a v0.6.0 `glance.hosts` fixture loads with every machine, label, username, port and setting intact, and loading it twice changes nothing; corrupt `glance.groups` falls back to no groups without touching `glance.hosts`. Proven: T.

NFR-1 Performance: with 100 machines, typing in search, changing a filter or view updates within 100 ms on Windows; probes run at most 8 at a time; no full-page layout jump when a probe returns. Proven: P (fixture) with a timing check, W.
NFR-2 Accessibility: every control has a name; status is word plus colour; `:focus-visible` everywhere; group colours meet the UX-08 contrast rule; list has list/listbox semantics with the item count announced on filter change. Proven: P.
NFR-3 Tokens only, inline SVG icons, System/Light/Dark. Proven: P.

## Must not change

Connect, login, trust and credential flows; WI-003 reconnect and WI-004 check behaviour; wake and relay; sharing settings; keys and meaning of existing `glance.*` localStorage values; Ctrl+Alt+Shift shortcuts; new-window behaviour.

## Out of scope

Session toolbar (UX-04), onboarding (UX-03), tabs/windows rework (UX-05), desktop toolbar overflow (UX-11, session screen), drag-to-reorder, syncing favorites/groups between devices, editing Tailscale tags, bulk actions.

## Assumptions

Stated in the questions below as the recommended option; tailnet IPs are stable keys (as today); 100 machines is the upper bound to design for.

## Questions for the owner

### Blocking

None. The owner approves a mockup before code (UX stage), which may revise FR-2, FR-7 and FR-13.

### Not blocking (assumed as stated above)

1. Groups: (a) your own groups plus Tailscale tags shown read-only **(recommended: you decide the grouping; tags cost nothing)**; (b) your own only; (c) tags only.
2. Layout: (a) sidebar on desktop, scope selector on phones **(recommended)**; (b) sections stacked (Favorites, Recent, All) with no sidebar.
3. One combined list instead of "Saved" and "Your tailnet": (a) combined with an "Address" marker **(recommended)**; (b) keep two sections.
4. Default view: (a) grid on desktop, list on phones **(recommended)**; (b) list everywhere.
5. Recent length: (a) 8 **(recommended)**; (b) 5; (c) 12.
6. Remove machine: (a) menu item with a confirmation, settings kept **(recommended, as today's ×)**; (b) also forget username and settings.

## For the architect

- Home rendering: `loadPeers`, `rank`, `renderPeers`, `wireCard`, `cardMenu`, `makeCard`, `renderSaved` (`src/main.ts:154-393`); search/refresh/manual wiring `main.ts:1971-1977`; phone branch `main.ts:2556-2563`; `prefs` and `HostPrefs` (`main.ts:19-93`). `renderPeers` rebuilds the DOM on every probe result: needs keyed updates for FR-11 and NFR-1.
- `Peer` and `to_peer` (`src-tauri/src/tailscale.rs:8-14`, `:192-209`): add `tags` (strip `tag:` for display only); validate as strings, cap count/length.
- Card nesting (`main.ts:243`, `:375`) must become sibling controls (FR-12).
- Tab state for FR-16: `tabs`, `tabFor`, `rc.isLooping` (`main.ts:264`, `:834-869`).
- Settings markup `index.html:202-288`; footer `index.html:102-110`.
- Bound by: CLAUDE.md "Existing users' data stays readable"; `docs/design/ux-guide.md` palette, focus and status rules; UX-08 for group colours.
