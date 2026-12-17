# WI-005 Implementation: Machines workspace

Gate: READY

Checks: PASS

Built to the owner-approved `mockup.html`, `02-design.md`, ADR-005, `03-security-review.md`
(SEC-1 to SEC-7), `04-ux-review.md` (UX-1 to UX-9) and the WI-005 sections of
`docs/design/ux-guide.md`, on branch `wi-005-machines-workspace`. Nothing committed. No new npm or
Rust dependency, no capability change, no new Tauri command (`list_peers` gains `tags`). Existing
`glance.hosts` entries load unchanged and are never rewritten on read. Real-machine checks are
still to do (see "Not tested here").

## What was built, file by file

| File | Change |
|---|---|
| `src/machines.ts` (new, pure, no DOM) | The model: `parseHosts`/`rootOf`/`applyPatch` (hostile-safe, own keys only, `defineProperty`), `readPeers` (drops `tag:`), `merge` (peers keyed by IP, address machines by stored host), `statusOf` words, scopes (All, Favorites, Recent, Online, `g:id`, `t:tag`), `applyFilters` (AND), `matches` (search), `sortMachines` (Smart, Name, Last used, Status), `compute`, `countText`, `ago`; `glance.groups` and `glance.workspace` parse/serialize (versioned, corrupt reads as default); group create/rename/delete patches, `groupNameError` (case-insensitive duplicates); `validHost`/`parseAddress`/`findExisting`; `itemLabel`/`subText` (live name when the label differs); `probeQueue` (limit 8, generation, rejection frees the slot). |
| `src/wsmenu.ts` (new) | `ICONS` and `iconFor` (moved from `main.ts`); the one menu system: `openMenu` (createElement/textContent only, checkbox items, group dots, Groups ▸ submenu, arrows/Home/End/Escape/←/Tab, back-focus before the action), `closeMenus`, `anyMenuOpen`, `initAppMenu` for the static `#app-menu`. |
| `src/wsview.ts` (new) | `initWorkspace(deps)`: keyed sidebar, toolbar, chips, grid and rows (one Map per view, roving tabindex, event delegation), empty and loading states, tab badges, machine/group/scope menus, `#ask` dialog (`check` runs with the dialog open, `act` after it closes so focus moves correctly), filters sheet, search (`/`, Ctrl/⌘+F, Esc), grid geometry keys, right-click menu at the pointer, `storage` event reload, compact layout under 720 px or on phones, 60 s status refresh, tailnet banner. |
| `src/main.ts` | Old home (`loadPeers`, `renderPeers`, `renderSaved`, `wireCard`, `cardMenu`, `makeCard`, `parseAddress`, `refreshSaved`, icons) removed; `prefs` hardened through `rootOf`/`applyPatch`; boot wires `initWorkspace`; `tabState` feeds the badges; `renderTabs` → `ws.render()`, `showHome` → `ws.shown()`, Machine settings save → `ws.reload()`, wake re-looks → `ws.refresh(false)`; login save reloads the workspace (Recent, Last used) and does not store a peer's live name as its label (F-5); `.menu` checks → `anyMenuOpen()`; Shortcuts gains the desktop "Machines" section. |
| `index.html` | Top bar (search with `/` hint, "Glance menu" button, static `#app-menu`), `#ws-banner`, `nav#side`, `main.pane` toolbar, `#chips`, `#list`; footer, refresh button, Settings icon, old sections and manual form removed; new `#ask` and `#filters` dialogs; Shortcuts subtitle; Settings in three `section.set-sec` with `h4.eyebrow` headings and `aria-labelledby`, links row adds "Source on GitHub". |
| `src/style.css` | `--g0..--g3` in both token blocks; old home/card/footer/manual rules replaced by the workspace styles (sidebar, toolbar, segmented toggle, chips, cards, rows with 1100/900 px breakpoints, tags and badges, empty states, menus with check marks/hints/submenu chevrons, banner, `#ask`, bottom sheet, `.compact` phone layout with 44 px targets). Tokens only. |
| `src/settings.ts` | Hides "This computer" with its heading when all its fields are hidden (phones). |
| `src-tauri/src/tailscale.rs` | `Peer.tags`; `to_peer` cleans DNS name, host name and OS (controls and bidi formatting removed, 255 chars), name falls back to the DNS label then the IP; `parse_tags` (allowlist `^tag:[A-Za-z0-9-]{1,63}$`, dedupe, sort, at most 16). Three tests. |
| `scripts/machines.test.mjs` (new), `package.json`, `.github/workflows/checks.yml` | 18 node tests for `src/machines.ts`; `npm run test:machines`; CI step "Machines workspace tests". |
| `scripts/check-style.mjs`, `scripts/check-style.test.mjs` | Group tokens: contrast (3:1 on card, panel, field, hover, tint) and distinctness; new gate `checkNoHtml`: in `machines.ts`, `wsview.ts`, `wsmenu.ts` HTML may only be set from `ICONS`/`iconFor`. Two tests. |

## Conditions → code → test

| Id | Code | Test |
|---|---|---|
| SEC-1 | textContent/attributes only; `paint()` in `wsview.ts`, `ICONS` in `wsmenu.ts` | `workspace modules set HTML only from ICONS (WI-005 SEC-1)` (test:style) and the `check:style` gate; preview: names `<img src=x onerror=…>`, `"><svg onload=1>`, `<i>x</i>`, groups `<b>x</b>` and `<script>…</script>` render as text, no element created |
| SEC-2 | items/sidebar found through Maps keyed by host/scope | preview: host `a"]b` listed, focusable, menu works |
| SEC-3 | `parseHosts`, `rootOf`, `applyPatch`; `prefs` in `main.ts` | `hostile glance.hosts shapes load without throwing`, `v0.6.0 fixture loads intact twice` |
| SEC-4 | `merge`; connect passes IP/stored host; `renamePatch` sets `label` only; Remove text names the secret store | `merge keys: peer by IP, address by stored host`, `remove and clear-from-recent patch only saved / used` |
| SEC-5 | `itemLabel`, `subText`, title; login keeps no label equal to the live name | `peer label differs from live name: live name exposed`; preview: renamed peer reads "renamed-box, Tailscale name machine-09, …" |
| SEC-6 | `clean_text`, `parse_tags`, `is_tag` | `peer_text_cleaned_and_capped`, `peer_tags_absent_empty_present`, `peer_tags_invalid_dropped_and_capped` |
| SEC-7 | `probeQueue`, `validHost`, `parseAddress` | `probe queue: never more than 8…`, `probe queue: rejected probe frees its slot`, `add address: invalid host or port refused` |
| UX-1 | words from the Wording/States tables in `wsview.ts`, `index.html` | `status words` test; preview |
| UX-2 | `addDialog` | preview: bad address error inline with focus kept; existing address focuses the item and toasts "garage-pc is already in your list."; new address added with name and port |
| UX-3 | `TAB_BADGE`, `tabState` | preview: Open, Reconnecting (WI-003 retry), Needs a check (untrusted identity), Disconnected (not retryable) |
| UX-4 | static `#app-menu`, `initAppMenu`; Shortcuts "Machines" section | preview: 8 items, focus on first, Escape returns to the button |
| UX-5 | `index.html` Settings sections, `settings.ts` | inspected |
| UX-6 | `back` focus in menus/dialogs, Remove next/previous/empty, `focusScope`, `contextmenu`, grid keys | preview: Shift+F10 menu, submenu, Enter returns to the item; Down ×3 lands on the right column |
| UX-7 | loading line, `aria-busy`, "Machines refreshed." | inspected |
| UX-8 | banner hidden on phones, banner text, 44 px compact targets | preview: banner text with mocked failure; phone mode no `list_peers` call; no control under 44 px at 375 px except desktop window buttons |
| UX-9 | item names, debounced count announcement, duplicate check | preview: "You already have a group called Lab." for "lab" |

## Command results (Windows, this machine)

| Command | Result |
|---|---|
| `npm run typecheck` | pass |
| `npm run check:style` | pass ("contrast, signal roles, literals, distinctness, icon sources, workspace HTML") |
| `npm run test:style` | 19 pass, 0 fail |
| `npm run test:pipeline` | 8 pass, 0 fail |
| `npm run test:reconnect` | 7 pass, 0 fail |
| `npm run test:diagnose` | 15 pass, 0 fail |
| `npm run test:machines` | 18 pass, 0 fail (100 machines modelled in under 10 ms) |
| `npm run build` | pass |
| `cargo test --lib` | 114 passed, 0 failed |
| `cargo clippy --all-targets` | 0 errors; 16 lib / 19 test warnings (unchanged) |

## Browser preview

Vite on port 1437 (1431 was in use by another process, left alone) with mocked Tauri commands and
100 made-up peers plus address machines (documentation IP ranges). Walked: Dark and Light, grid
and list, sidebar scopes and an empty group, search, chips, sort, saved workspace prefs, machine
menu and Groups submenu by keyboard, new group, rename, add machine, a connect and its tab, the
four tab badges, Check connection (WI-004 dialog opens), the app menu, `/`, 375 px desktop
window and phone mode (scope menu "Show", filters sheet, focus back to the filter button), the
tailnet banner. Fixed during the walk: Recent did not update after a connect; focus after an
`#ask` action was lost to the dialog's own focus restore; sidebar focus fell to nothing when
the sidebar is hidden. Console: only the expected load-order errors from the page's own module
before the mock, and the relay mock returning null (not WI-005). Saved browser data for
`localhost:1437` was empty before and cleared after; the tab was closed; no screenshots saved.

## Not tested here

- Real Tailscale peers, tags from a real tailnet, real probes and connects (mocked only).
- macOS, Linux, Android and iOS (built by the Build workflow only); a real phone's touch.
- Screen readers (names and announcements were read from the DOM, not heard).
- Several windows sharing storage (the `storage` handler is in place, not exercised).

## Deviations

- Rename of a peer back to its live name stores no label only at login; Rename with an empty
  field clears it (as designed).
- "Its 1 machine stays…" style singular wording in group delete.
- Settings' Appearance field label reads "Theme".
- `validHost` is stricter than Rust: brackets, slashes and backslashes are refused.
- An address machine's port is its stored port, else 5900.
- The Shortcuts "Machines" section is desktop only (phones have no keyboard list).
- `#ask` options split into `check` (dialog open) and `act` (after close) instead of one
  `submit`, so actions can move focus.

## Review fixes (round 1)

Against `05-code-review.md` (R-1 to R-9), `04-ux-verify.md` (1 to 5) and the "Code review"
section of `03-security-review.md` (C-1, C-2), on top of `b5acbe6`. Nothing committed.

| Finding | Fix | Checked by |
|---|---|---|
| R-1 (blocking) | `main.ts`: `startWorkspace()`; a one-machine window starts the workspace the first time `showHome` runs (`+` or Ctrl+Alt+Shift+T). That window still skips Settings and update checks as before, so its menu hides "Settings…" and the separator before it. | Preview with `?session=…`: login first, no `list_peers` until `+`; then the full list (34 items, sidebar, Open badge), app menu, search, and a second machine connected from it into a second tab |
| UX verify 1 (blocking) | `wsmenu.ts`: the app menu closes and focuses "Glance menu" in the capture phase, before the item's own listener (`data-settings`, `data-guide`, `data-ext`) | Preview: Settings… then close, focus on `app-menu-btn` |
| UX verify 2 (blocking) | `style.css`: in `.compact` the status word doesn't shrink (`flex: none`) and the address shrinks and ellipsizes after it; `wsview.ts` also syncs the compact class on `resize` (a `change` wasn't always delivered) | Preview 375 px: 34 rows, no overlap; a long host ellipsized after "Not answering" |
| UX verify 3 (blocking) | `style.css`: cards `min-height` instead of a fixed height; `.tags` wraps with no max-height or overflow, as in the mockup | Preview: a card with 4 groups and 3 tags shows all 7 |
| R-2 | `machines.ts` `findExisting(ms, host)` matches the host at any port; `addError` refuses an address machine's host at another port: "{name} is already in your list at port {p}. To use port {q}, change it in Machine settings." Nothing written; credential keys unchanged | Test `add address…`; preview: stored port stays 5901 |
| R-3 | `storage` events for hosts/groups use `reread()` (this window keeps its scope, filters, sort and view); a `glance.workspace` event is ignored; only machines with no result are probed (`probeAll(false, true)`) | Preview: in Lab, another window's write probes only the new machine and the title stays "Lab" |
| R-4 | `reload()` probes keys with no result | Preview: port changed to 5902 is probed at once and answers |
| R-5 | `probeAll` does nothing while the tailnet is loading; saved hosts in 100.64.0.0/10 are left out of the list until it answers (`isTailnetIp`) | Test `add address…` (isTailnetIp cases); preview: at 300 ms only the 2 address machines, 0 probes; the first probe after `list_peers` answered |
| R-6 | `Store` includes `setItem`/`removeItem`; the no-write test also loads messy hosts, groups and workspace data and runs `merge`/`compute` | Test fails (3 fail) when a write is added to `loadStore`, passes without it |
| R-7 | Group ids come from the clock (`nextGroupId(gs, now)`), so a deleted id isn't reused; `toggleGroup` reads `glance.hosts` fresh | Test `group create, rename, delete…` |
| R-8 | `renderList` counts focus inside an item (star, ⋯); when that item leaves, focus and the tab stop go to the item now at its place | Preview: un-starring in Favorites focuses the next favorite |
| R-9 | `findExisting` also matches a peer's MagicDNS name and name | Test; preview: adding a peer's MagicDNS name focuses the peer, nothing written |
| UX verify 4 | "Clear all filters" focuses the first machine | Preview |
| UX verify 5 | Remove no longer announces the count; only the toast is spoken | Read |
| C-1 | Gate adds `setHTMLUnsafe`, `parseHTMLUnsafe` and quoted `"innerHTML"`/`"inner"`/`"HTML"` names; covers `main.ts` and `settings.ts`, with main.ts's two fixed-markup lines allowlisted with reasons (`HTML_ALLOW`) | Test `workspace modules set HTML only from ICONS` (new cases, all five files) |
| C-2 | `clean_text` also drops U+200B-200D, U+2060, U+FEFF, U+00AD | `peer_text_cleaned_and_capped` (new case) |

Not changed: R-7's stale-write window beyond the id (writes stay per field); UX verify notes 6-8 (as designed).

### Command results (round 1, Windows)

| Command | Result |
|---|---|
| `npm run typecheck` | pass |
| `npm run check:style` | pass (all five files under the HTML gate) |
| `npm run test:style` | 19 pass, 0 fail |
| `npm run test:pipeline` | 8 pass, 0 fail |
| `npm run test:reconnect` | 7 pass, 0 fail |
| `npm run test:diagnose` | 15 pass, 0 fail |
| `npm run test:machines` | 18 pass, 0 fail |
| `npm run build` | pass |
| `cargo test --lib` | 114 passed, 0 failed |
| `cargo clippy --all-targets` | 0 errors; 16 lib / 19 test warnings (unchanged; the one in `tailscale.rs` is the old :191) |

Preview: Vite on port 1441 (1431 and 1437 were used by processes I didn't start; left alone),
made-up machines only; storage for `localhost:1441` was empty before and cleared after; tab
closed; server stopped; no screenshots saved.
