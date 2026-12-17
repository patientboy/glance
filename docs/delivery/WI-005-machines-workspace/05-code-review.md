# WI-005 Code review: Machines workspace

First review (b5acbe6): FAIL. See the recheck at the end.

## What I reviewed

- Commit `b5acbe6` on `wi-005-machines-workspace`, read through `git diff 3e2b3f9 b5acbe6` (14 files, +4211 / -570).
  I read every hunk of `src/main.ts`, `src/machines.ts`, `src/wsview.ts`, `src/wsmenu.ts`, `src/settings.ts` and
  `src-tauri/src/tailscale.rs`, plus the `index.html` home markup and the test list in `scripts/machines.test.mjs`.
- Checked against `02-design.md`, `01-requirements.md` (including "Must not change"), with `05-implementation.md`
  treated as claims to verify. I also checked the callers of the changed code in `main.ts`:
  `openLogin`, `checkMachine`, `renderTabs`, `showHome`, `closeTab`, `openInNewWindow`, `windowTarget`, boot,
  `wakeMachine` and `saveMachine`.
- I checked that every `$("id")` in `wsview.ts`, `main.ts`, `settings.ts` and `diagui.ts` exists in `index.html`.
  All of them do except `g-new`, which `wsview.ts` creates itself. No `.menu` selector is left outside
  `wsmenu.ts`. This matters because the static `#app-menu` now always has class `menu`.

Commands run (Windows, this machine):

| Command | Result |
|---|---|
| `npm run typecheck` | pass (`tsc --noEmit`, no output) |
| `npm run test:machines` | 18 tests, 18 pass, 0 fail, 140.6 ms |
| `cargo clippy --all-targets` (src-tauri) | 0 errors; 16 lib warnings, 19 lib-test warnings (16 duplicates). The only one in `tailscale.rs` is at :191 (`sort_by` on lowercase), on a line this commit didn't change. |
| `cargo test --lib` (src-tauri) | 114 passed, 0 failed |

## Findings

### R-1 The home screen in a session window is dead: `+` and Ctrl+Alt+Shift+T show an empty workspace (blocking)

**Where:** `src/main.ts:2305-2309` (the boot `return` for `windowTarget`, before `initWorkspace` at :2321), and
`src/main.ts:522-535` / `:634` (`showHome`, `tab-new`).

**What happens:** A window opened by "Connect in a new window" has a `windowTarget`, and boot returns before
`initWorkspace` runs, so `ws` stays `null`. That window still shows the tab bar with `+` once a tab exists
(`renderTabs`: class `tabbed` when there are tabs). `+` and Ctrl+Alt+Shift+T both call `showHome`.

`showHome` shows `#home`, but `ws?.shown()` does nothing. The result is an empty `#list`, an empty sidebar, and
controls with no listeners: Add machine…, the ☰ app menu, the sort control, the view toggle and search.

Before this commit the same screen worked. The `#search`, `#refresh` and `#manual-form` listeners were attached at
module level, so the person could refresh the tailnet or type an address and connect.

**Scenario:** Connect to A in a new window, press `+` to open B in the same window. You get a blank pane and buttons
that do nothing. This breaks "Must not change: new-window behaviour".

**Fix:** Either start the workspace lazily the first time `showHome` runs in a `windowTarget` window, or hide `+`
and ignore KeyT in `windowTarget` windows. Add a preview check for it.

### R-2 Add machine silently changes the port of an existing machine on the same host (should fix)

**Where:** `src/machines.ts:544-547` (`findExisting` matches an address machine only when host and port both
match) and `src/wsview.ts:1040-1042`.

**What happens:** `glance.hosts` is keyed by host alone. Adding `nas:5901` when `nas` (port 5900) is already
listed doesn't count as "already in your list". It writes `{saved: true, port: 5901}` over the existing entry, and
the toast says "Added nas". The original :5900 machine is gone, and its label and username now belong to :5901.

**Scenario:** A Linux box with two VNC displays (:5900 and :5901).

**Fix:** Treat a host match as existing, or warn that the address replaces the port of the existing machine.

### R-3 A `storage` event re-probes every machine (should fix)

**Where:** `src/wsview.ts:1326-1333`, which calls `probeAll(false)`. At `src/wsview.ts:206-211` that re-requests
every machine whose result is already known.

**What happens:** Any write to `glance.hosts` in another window fires this. That includes `saveView` on every scale,
view-only or screen toggle in a session (`main.ts:129`), each login, and each pin or group change. So does any sort,
view or scope change written to `glance.workspace`. Each time, this window sends up to about 100 probes again
(8 at a time, up to 1.5 s each).

The same handler also takes the other window's `scope`, filters and sort (`store = M.loadStore(...)`), so the list
this person is looking at changes scope under them.

**Fix:**
- Re-probe only keys that have no result yet.
- Keep this window's `prefs` on a hosts or groups event, as `reread()` already does.

### R-4 A changed port stays "Checking…" for up to 60 s (should fix)

**Where:** `src/wsview.ts:1380-1383` (`reload()` re-reads and renders but never probes). It is called from
`saveMachine` (`main.ts:1916`) and after login (`main.ts:283`).

**What happens:** When Machine settings changes a machine's port, the new `host:port` key has no probe. The item
reads "Checking…" until the 60 s timer or the next `shown()`.

**Fix:** After a reload, call `probeAll(false)` for keys that have no probe entry.

### R-5 At boot, saved tailnet machines are probed and shown as address machines (should fix)

**Where:** `src/wsview.ts:1373-1376` (`remerge`, `render` and `probeAll(false)` run with `peersState`
"loading"), and `merge(null, …)` at `src/machines.ts:207`.

**What happens:** Every v0.6.0 tailnet entry has `saved: true`. Until `list_peers` answers, each one is rendered with
the "Address" tag. Each one is also queued for a probe, including offline peers, which each hold a slot for the full
1.5 s Rust timeout.

**Scenario:** 20 saved peers that are offline. They delay real peers' "Screen sharing" status by up to about 4 s,
and the "Address" marker flashes on and off.

**Fix:** Don't probe until the first `loadPeers` settles. Alternatively, while loading, skip saved hosts in
Tailscale's 100.64.0.0/10 range.

### R-6 The "no storage write on load" test cannot fail (nit)

**Where:** `scripts/machines.test.mjs:217`.

**What happens:** The test exercises only `loadStore`, which by construction has only `getItem`. The real risk is
`initWorkspace` boot, `syncCompact` and `render`. By reading the code I confirmed that none of them writes
`savePrefs`, `saveGroups` or `patch`, so the behaviour is right today. The test just doesn't guard it.

### R-7 A deleted group's id is reused by the next new group (nit)

**Where:** `src/machines.ts:480-486` and `src/wsview.ts:719`.

**What happens:** `nextGroupId` takes the lowest free id. `toggleGroup` builds its patch from in-memory
`store.hosts`, where `newGroupDialog` reads fresh. If a stale write puts back an old id (another window, a write in
the same tick), the machine silently joins the new group. Using a monotonic counter avoids this.

### R-8 Pressing the star in Favorites leaves focus on nothing (nit)

**Where:** `src/wsview.ts:611`. `hadFocus` only counts focus on the item root.

**What happens:** Un-starring in the Favorites scope removes the item while focus is on its star button, so focus
falls to `body`.

### R-9 A tailnet peer can be added again by name (nit)

**Where:** `src/machines.ts:544-547`.

**What happens:** `findExisting` compares only against `host`, which for a peer is its IP. Adding a peer by its
MagicDNS or host name creates a second item for the same machine. This was already true before WI-005, but FR-1
says each machine appears once.

### Verified, no finding

- **Connect and tabs.** Click, Enter, Ctrl/⌘ and middle-click go to `openLogin` or `openInNewWindow`. `openLogin`
  still switches to an open tab, and the menu reads "Show its tab". The WI-003 badges come from `tabState`
  (`main.ts:625-633`, uses `rc.isLooping` and `phase === "check"`), re-rendered from `renderTabs`.
- **WI-004 check.** It is hidden only when `tab === "open"`, the same rule as `!tabFor(t)?.connected`. It calls
  `checkMachine(t, item)` and focus returns to the item. The overlay and dialog guards now use `anyMenuOpen()`.
- **Merge.** Peers are keyed by IP and de-duplicated in `readPeers`. A saved entry whose host is a peer IP is
  hidden (`machines.ts:231`). A renamed peer shows its live name in the sub line and `aria-label`. At login a peer
  under its live name stores no label.
- **Stored data.**
  - `readHosts`, `parseGroups` and `parseWorkspace` validate every field and fall back to defaults. Nothing is
    written on load.
  - `applyPatch` spreads and keeps unknown fields, and `undefined` drops a field. `prefs.forget` changes only
    `saved`.
  - Remove doesn't touch credentials, so the saved password is kept, as the dialog text says.
  - Group delete patches the hosts first, then rewrites `glance.groups`, then falls back to All.
- **Probe queue.** A rejected or throwing probe frees its slot (`machines.ts:619-634`). The limit is 8, and
  results from an older generation are dropped. The 60 s timer skips while `#home` is hidden, the document isn't
  visible, or a refresh is in flight.
- **Listeners.**
  - The list and sidebar each use one delegated listener. Items, menus and empty states add none per render.
  - Dynamic menus carry their own listeners and are removed with them.
  - Window, document and storage listeners are added once.
- **Roving tabindex.** There is exactly one tab stop. Focus comes back after a reorder (`wsview.ts:666-670`).
  Remove moves focus to the next item, else the previous, else the empty state.
- **Rust.**
  - `parse_tags` keeps only `^tag:[A-Za-z0-9-]{1,63}$` (length in bytes, ASCII only), then sorts, removes
    duplicates and caps at 16.
  - `clean_text` drops control and bidi characters and caps at 255 characters. The name falls back to the DNS
    label, then the IP.
  - It has three tests. No `cfg`, and no change to the `list_peers` command.
- **Performance at 100 machines.** The model takes under 10 ms (test). Rendering is keyed and only writes what
  changed, probe bursts are coalesced into one animation frame, and the O(n·m) passes stay in the low thousands.

## Requirements check

| Id | Met? | Evidence |
|---|---|---|
| FR-1 | Partly | `merge` (`machines.ts:207`), test `merge one list…`. R-2 and R-9 are gaps when adding. |
| FR-2 / FR-13 | Yes | `index.html` `#side`, toolbar, static `#app-menu`; `renderSide` |
| FR-3 / FR-4 | Yes | `pinPatch`, `recentKeys`, `clearRecentPatch`; tests `recent…`, `remove and clear-from-recent…` |
| FR-5 | Yes | `newGroup`, `groupNameError`, `removeGroupPatches`; `wsview.ts:903-1016`; test `group create, rename, delete…` |
| FR-6 | Yes | `parse_tags` and its tests; `readPeers`; Tags sidebar |
| FR-7 / FR-8 / FR-9 / FR-10 | Yes | `setView`, `chip`, `matches`, `sortMachines`; tests |
| FR-11 | Yes | `wsview.ts:659-670`, `:1162-1241` (preview claims only; not exercised by a test) |
| FR-12 | Yes | `machineMenu` (`wsview.ts:732-762`); Remove only for address machines |
| FR-14 | Not verified here | CSS and `syncCompact`; preview claims only |
| FR-15 | Yes | `showBanner`, `setEmpty`, `merge(null)` |
| FR-16 | Yes | `tabState`, `TAB_BADGE`, `renderTabs` → `ws.render()`, 60 s timer |
| FR-17 | Yes | parsers, `applyPatch`, no write on boot (verified by reading the code; see R-6) |
| NFR-1 | Yes (model) | test `model on 100 machines under 10 ms`; keyed render. R-3 and R-5 add avoidable probe load. |
| Must not change: new-window behaviour | **No** | R-1 |

## Recheck (2026-12-17)

**What I checked:**
- Commit `b6c20d9`, read through `git diff b5acbe6 HEAD`: `src/main.ts`, `src/machines.ts`, `src/wsview.ts`,
  `src/wsmenu.ts`, `src/style.css`, `src-tauri/src/tailscale.rs` and `scripts/machines.test.mjs`.
- `npm run typecheck` passes.
- `npm run test:machines`: 18 tests, 18 pass, 0 fail.
- `cargo test --lib`: 114 passed, 0 failed.

| Finding | Status | Evidence |
|---|---|---|
| R-1 | Fixed | `showHome` calls `startWorkspace()` when `ws` is null (`main.ts:534`). `startWorkspace` returns early if one already exists, so the workspace starts once and its listeners are added once. The link and guide handlers are module-level (`main.ts:1739`), so they work in this window. Settings and the separator before it are hidden here (main window only, as before). Session keys are untouched: `/` and Ctrl+F check `homeShown()`, and `renderTabs` → `ws.render` only schedules a frame. |
| R-2 | Fixed | `addError` refuses the same host at another port with a clear message (`machines.ts` `addError`, and `check` in `addMachine`). Tested. |
| R-3 | Fixed | The storage handler reacts only to the hosts and groups keys, calls `reread()` (which keeps this window's prefs), and probes only keys with no result (`probeAll(false, true)`). |
| R-4 | Fixed | `reload()` now calls `probeAll(false, true)`. |
| R-5 | Fixed | No probes while `peersState === "loading"`. Saved 100.64.0.0/10 hosts are held back until the peer list answers. `isTailnetIp` is tested. Phones (`none`) are unaffected. |
| R-6 | Improved | The test now merges and computes over messy stored data and counts 0 writes. It still doesn't run `initWorkspace`. I re-read its boot path and it doesn't write. Accepted as a nit. |
| R-7 | Fixed | Group ids now come from the clock, so a deleted id isn't reused. They still match `GROUP_ID_RE`: 8 base-36 characters, within the limit of 12. `toggleGroup` reads storage fresh. |
| R-8 | Fixed | Focus on the star or ⋯ inside an item counts as focus on that item. When the item goes away, focus moves to the item now at the same position. |
| R-9 | Fixed | `findExisting` also matches a peer's MagicDNS name and its name. Tested. |

**Side effects of the fixes:**
- **Glance menu.** `closeMenus(true)` now runs in the capture phase. Focus is back on ☰ before the
  `data-settings`, `data-guide`, `data-ext` and `data-app` handlers run, so `#ask` and the dialogs return focus
  there. No problems found.
- **Resize hook.** `syncCompact` returns early unless the compact state changes. It closes menus only on a real
  layout switch, and `wsmenu` already closes them on resize. No duplicate render on every resize.
- **Cross-window storage.** Covered under R-3.
- **Card height.** `height` became `min-height` and the tag row now wraps. That's a layout change only; I didn't
  verify it visually here.

**New nit (R-10):** `findExisting` matches a peer's short name. Adding an unrelated machine on the local network
whose host name equals a tailnet peer's name (for example `nas`) is treated as already listed, so that peer gets
focus. The workaround is to add it by IP address.

Review gate: PASS
