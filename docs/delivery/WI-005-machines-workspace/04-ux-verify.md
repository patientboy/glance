# WI-005 UX verification: Machines workspace

Verification gate: PASS

Mode: verify. Build: commit `b5acbe6` on `wi-005-machines-workspace`. Compared against the
owner-approved `mockup.html` and `04-ux-review.md` (UX-1 to UX-9).

## How

- `npx vite --port 1439 --strictPort` (1431 and 1437 were already in use by processes I did not
  start; left alone). Browser preview, desktop pane width (about 1280 px), the compact layout at
  708 px, 375 px desktop window, and phone mode (`mobile: true`, mobile viewport preset).
- `window.__TAURI_INTERNALS__` mocked for `platform`, `list_peers` (delayed, failing or empty on
  demand), `probe`, `connect` (Channel messages INIT and CLOSED sent through the mocked
  `transformCallback`), `plugin:app|version`, `plugin:event|listen`, `relay_status`,
  `autostart_get`; then `import('/src/main.ts?mock=N')`. Made-up machines only: peers on
  100.64.0.x, address machines on documentation addresses and `*.example.test`.
- The mockup served from the same server in a second tab, compared item by item (grid, list,
  phone 375, menus from its source).
- Keyboard through real key presses (arrows, Home/End, Shift+F10, Enter, Escape, Tab, `/`,
  Ctrl+F); right-click with the pointer; names, roles, `aria-*` and the `toast-live` region read
  from the DOM (a MutationObserver logged every announcement). No screen reader was run.
- Privacy: storage for `localhost:1439` was empty before; it held only made-up data during the
  walk and was cleared after. No screenshots were saved anywhere. Both tabs closed; the Vite
  server I started was stopped.

## What matches the approved mockup and UX-1 to UX-9

- **Layout**: top bar (brand, "Search machines" with `/` hint, "Glance menu"), sidebar (All,
  Favorites, Recent, Online with counts; Groups with + and group dots; Tags "from Tailscale"),
  toolbar (title, count "{n} machines" / "{n} of {total}", Sort, View group Grid/List with
  `aria-pressed`, "Add machine…"), chips (Online, Screen sharing exclusive; macOS, Windows,
  Linux, Other; Clear all). Grid and list view match the mockup side by side in Dark and Light.
- **Scopes**: counts right; Recent newest first; group and tag scopes; list named by scope ("All
  machines", "Favorites", "Tag: dev"); `aria-current` on the sidebar entry.
- **Search**: by name, IP, DNS name, tag and group name; "No machines match ‘…’ in All
  machines." with Clear search (focus to the field); Escape clears; `/` and Ctrl+F focus it.
- **Filters and sort**: AND filters, exclusive status chips, Clear all; Smart, Name, Last used,
  Status orders correct.
- **Cards and rows**: star (`Favorite {name}`, `aria-pressed`, titles Add/Remove from
  Favorites), status words (Screen sharing, No screen sharing, Checking…, Offline, Not
  answering), "Address" marker, Wake chip on offline peers, live name shown for a renamed peer.
- **Tab badges (UX-3)**: Open, Reconnecting (sync glyph, after a retryable CLOSED), Disconnected
  (`.tag.err`, after a non-retryable CLOSED; item name "tab disconnected"); clicking a
  Disconnected item shows its tab with the Reconnect card. Needs a check: code path read
  (`TAB_BADGE.check`), not reproduced in this walk.
- **⋯ menu**: three groups exactly as the mockup; Show its tab when open; Check connection
  hidden while open; Wake / Wake (if it goes to sleep); Clear from Recent only in Recent;
  Remove machine… only on address machines. Groups ▸ submenu with checkboxes and New group…,
  ArrowRight opens it, Enter toggles, toast "{name} added to Lab.", focus back on the item.
- **Remove**: "Remove {name}?", Cancel focused, Escape = Cancel with focus back on the item;
  Remove moves focus to the next item, toasts "Removed {name}."; adding the address again
  restores label, port and `saved: true`.
- **Add machine (UX-2)**: words, placeholders, Add disabled while empty, inline error with
  `aria-invalid` and focus kept, existing address focuses that item with "{name} is already in
  your list.", from a group scope it switches to All and focuses the new item with "Added {name}."
- **Groups**: New group (placeholder "e.g. Office", maxlength 40, Create disabled while empty,
  "You already have a group called Lab." for "lab"), Rename group, Delete group with Cancel
  focused; deleting the current scope switches to All and focuses All; toasts as specified.
- **App menu (UX-4)**: exactly the 8 items in three groups; phones omit Refresh machines and New
  window; Refresh sets items to Checking… and announces "Machines refreshed." once; Keyboard
  shortcuts shows the "Machines" section and the new subtitle, and focus returns to the button.
- **Settings (UX-5)**: three sections with `h4` headings Appearance, This computer, Updates,
  each `aria-labelledby`; links row after Updates with Source on GitHub.
- **States (UX-7, UX-8)**: loading shows `aria-busy="true"` and "Looking for machines on your
  tailnet…", Online/Tags counts hidden until `list_peers` answers; "No machines yet" with
  [Add machine…] [Tailscale setup guide] only after; Favorites, Recent, Online (all offline),
  empty group and filters-no-match texts exact; Tailscale not running shows the banner with
  Rust's message, the reassurance line and "Open the setup guide"; phone mode never calls
  `list_peers` and shows no banner.
- **Keyboard (UX-6)**: one tab stop per list (roving tabindex); arrows by geometry, Down with no
  item below goes to the last item, Up from the first row does nothing; Home/End; Shift+F10 and
  right-click open the menu (right-click at the pointer); Escape returns focus to the item.
- **Screen reader (UX-9)**: item names follow the pattern ("renamed-box, Tailscale name
  echo-box, Linux, No screen sharing"; "…, favorite, in Lab, Office"); count announced after
  scope, filter and search changes, debounced, only when it changes.
- **Phone 375 px**: no horizontal scroll; scope button "All ▾ 3" with a menu labelled "Show";
  Filter and sort sheet (Status / Operating system / Sort, Any, Clear all, Done; badge "1",
  name "Filter and sort, 1 on"; focus back to the button); view toggle 44 × 44.
- **Connect**: Enter on an item opens the login dialog; connect is called with the peer's IP and
  port 5900; INIT makes the tab; Recent and the Open badge update.
- **Console**: only the expected error from the page's own module loading before the mock.

## Findings

1. **Must fix: focus is lost after Settings opened from the app menu.** Glance menu → Settings…
   → Escape (or close) leaves focus on `<body>`; the next Enter does nothing. The Settings item
   has its own `data-settings` click listener (`settings.ts:251`), which runs before the menu's
   bubbling listener (`wsmenu.ts:249`) moves focus back to the button, so the dialog remembers
   the hidden menu item as the element to return to. Keyboard shortcuts and Add machine by
   address… return focus to "Glance menu" correctly. Fix: close the menu and focus the button
   before the item's own action runs (for example a capture-phase listener on `#app-menu`), and
   check Tailscale setup guide, Screen sharing setup and Release notes the same way.
   (WCAG 2.4.3; UX-6.)
2. **Must fix (differs from the mockup): status and address overlap in the compact layout.**
   Under 720 px and on phones, rows whose address is long and ellipsized (for example
   `nas.example.test:5901`) draw "· address" over the status word: measured "Screen sharing"
   at x 76–154 and the address starting at x 136 at 375 px. Short addresses are fine. The
   mockup's phone rows never overlap. The address must shrink and ellipsize after the status
   word, never under it.
3. **Must fix (differs from the mockup): extra groups and tags are cut off in cards.** `.tags`
   has `max-height: 20px; overflow: hidden`, so a card with a badge plus several groups and tags
   silently drops the rest (a Disconnected peer in Lab and Office with tags dev and server shows
   only "Lab" at the default pane width). The approved mockup wraps them onto a second line
   (build-box shows "ci" below). Allow the wrap as in the mockup, or show a "+n" that the item's
   name already explains. A group the person assigned must not disappear from view.
4. Minor: "Clear all filters" in the filters-no-match state removes the focused button and
   leaves focus on `<body>`; move it to the first item (or the chips), as Clear search does for
   the search field. (The mockup has the same gap.)
5. Minor: Remove machine announces "{n} machines shown" and then "Removed {name}." in the same
   live region on the next frame, so the second replaces the first. The count announcement is
   specified only for scope, filter and search changes; drop it here.
6. Note, not a defect: with Tailscale not running, peers connected to earlier (stored with
   `saved: true`) appear as address machines under their IP, because F-5 keeps no label. This
   is what `02-design.md` (FR-15) specifies; the mockup's "Tailscale not running" state shows
   only machines added by address.
7. Note: the phone search field is 40 px high (other phone controls are 44). It passes WCAG
   2.5.8; consider 44 for consistency.
8. Note: the Remove dialog adds "Any password saved for it stays in Windows Credential
   Manager." (SEC-4). Accepted wording beyond the mockup.

## Not covered

Real Tailscale peers and probes, real connects, macOS/Linux/Android/iOS, a real phone's touch,
and a real screen reader. "Needs a check" was not reproduced (code read only). Copy address hit
the error path only (clipboard refused in the preview).

## To pass

Fix findings 1, 2 and 3; 4 and 5 are small and should go in the same change.

## Recheck (commit `b6c20d9`)

Same method: Vite on port 1443 (1431, 1437 and 1441 were in use by other processes, left
alone), mocked Tauri commands, made-up machines; storage empty before, cleared after; no
screenshots saved; tab closed and my server stopped.

| # | Finding | Result |
|---|---|---|
| 1 | Focus after Settings from the Glance menu | Fixed. Keyboard (Enter, End, Enter, Escape) and mouse both return focus to "Glance menu"; Tailscale setup guide does too. |
| 2 | Long address vs status word | Fixed. At 700 px (compact) and 375 px no row overlaps: the status word keeps its width and the address starts after it and ellipsizes (e.g. "Screen sharing" 76–154, address from 160). No horizontal scroll. |
| 3 | Cards cut off groups and tags | Fixed. A card with three groups and three tags wraps onto a second line inside the card, as in the mockup; cards in that row grow together. |
| 4 | Focus after "Clear all filters" | Fixed. Focus moves to the first machine, which becomes the list's tab stop; "7 machines shown" is announced. |
| 5 | Remove announcement | Fixed. Only "Removed {name}." is spoken; focus moves to the next item; Cancel still focused first. |

Regression look against the mockup: desktop grid layout, sidebar, toolbar, chips and cards
unchanged. A "Connect in a new window" window (simulated with `?session=` and a non-main window
label) opens straight to the login, does not call `list_peers` until its home is first shown,
then shows the full workspace (scopes, groups, tags, Open badge on its own machine); its app
menu hides Settings and the separator before it, as in v0.6.0. Console: only the expected
errors from the page's own module loading before the mock.

Findings 6 to 8 above are notes and stand. Not covered, as before: real Tailscale, real
connects, other platforms, a real screen reader.

Recheck verdict: PASS.
