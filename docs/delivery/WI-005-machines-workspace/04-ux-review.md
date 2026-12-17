# WI-005 UX review: Machines workspace

Gate: APPROVED WITH CHANGES

Mode: design (paper review). Reviewed `02-design.md` and `ADR-005-machines-workspace-data.md`
against the owner-approved `mockup.html` (decisions 1-11 in `mockup-notes.md`) and
`01-requirements.md`. The design builds the approved layout faithfully: same top bar, sidebar,
toolbar, chips, grid and rows, menus, phone scope selector and sheet, status words and tab badges.
It drifts in no flow. What it lacks is the words, several dialogs and a few focus and state rules
that the mockup showed and the design does not carry over. UX-1 to UX-9 below close those gaps;
none changes the approved layout.

## What people will notice

One machines screen: lists on the left (All, Favorites, Recent, Online, your groups, Tailscale
tags), one list of every machine as cards or rows, a ☰ menu at the top right for everything that
used to sit in the footer and top bar, and Settings in three labelled parts. "Add machine…" now
adds a machine to the list instead of opening the login straight away.

## Owner decisions D1-D4

| | Decision | Against the mockup | Verdict |
|---|---|---|---|
| D1 | "Add machine…" adds without connecting | Mockup does exactly this ("Glance checks the address and adds the machine to your list.") | Agree. Needs the dialog spec in UX-2. |
| D2 | "Clear from Recent" drops `used`; Last used reads "Never" | Mockup sets `used` to null and shows "Never" | Agree. No extra field is worth it. |
| D3 | "Source on GitHub" joins the Settings links row | Mockup's app menu has no such item; FR-13 says the footer links move to the app menu | Agree: keeps the approved menu as approved, and the link stays one click from Settings. Placement in UX-5. "Built for Tailscale" goes with the footer and is not kept; that is fine. |
| D4 | Light olive `--g3` `#61660f` instead of `#5f6a12` | Mockup values were marked approximate, pending this check | Agree. Re-measured below: `#5f6a12` is 0.072 OKLab from Light `--ok` (fails 0.075); `#61660f` is 0.080 and 0.012 from the mockup value, so it looks the same. |

## Interface specification

### Where it lives and the flow

As `02-design.md` "Markup" and the mockup. Additions:

- **Boot and loading.** Address machines render at once. While the first `list_peers` is in
  flight, `#list` has `aria-busy="true"`, the sidebar counts for Online and Tags are not shown yet,
  and if there is nothing to list yet the list shows the muted line "Looking for machines on your
  tailnet…" instead of an empty state. "No machines yet" appears only after `list_peers` has
  answered (or failed) and the merged list is empty. (UX-7)
- **Refresh machines** (app menu) sets every probed machine to "Checking…" and, when the reload
  finishes, announces "Machines refreshed." once. The 60 s timer announces nothing. (UX-7)
- **Right-click** on an item opens its machine menu at the pointer, as in the mockup; the
  keyboard equivalent stays Menu / Shift+F10. (UX-6)

### Components

- **Item** (card or row): one focusable element, `role="listitem"`, inside `role="list"` named
  by the scope ("All machines", "Favorites", "Lab", "Tag: server"). Star, ⋯ and Wake are sibling
  `<button>`s with `tabindex="-1"` (mockup decision 6). The Wake chip is 20 px high; it passes
  WCAG 2.5.8 through the equivalent ⋯ › Wake item, so keep that item always present.
- **Tab badge**: "Open" (`.tag.ok`), "Reconnecting" (sync glyph, neutral), "Needs a check"
  (warning glyph, `.tag.warn`), and the new **"Disconnected"** (UX-3).
- **Group dot**: class `gdot g0`-`g3` (never an inline style), always followed by the group's name.
- **`#ask` dialog**: one or two text fields, or a confirm (UX-2).
- **App menu**: static `#app-menu` (UX-4). **Settings**: three headed sections (UX-5).

### States

| State | What shows |
|---|---|
| Loading (first `list_peers`) | Address machines, `aria-busy`, "Looking for machines on your tailnet…" if nothing yet (UX-7) |
| No machines, desktop | "No machines yet" / "Add a machine by its address, or set up Tailscale to see every machine on your tailnet here." / [Add machine…] (primary) [Tailscale setup guide] |
| No machines, phone | "No machines yet" / "Add machines by address. Glance on a phone can't list your tailnet by itself." / [Add machine…] |
| Tailscale not running or not installed (desktop) | `#ws-banner` with warning glyph: Rust's message, then "Your tailnet can't be listed. Machines added by address still work." and the link "Open the setup guide". Address machines listed and working. Never shown on phones (UX-8). |
| Search, no match | "No machines match '{q}' in {scope}." [Clear search] |
| Filters, no match | "No machines match these filters." [Clear all filters] |
| Favorites empty | "No favorites yet. Use ⋯ › Add to Favorites, or the star on a machine." |
| Recent empty | "Nothing here yet. Machines you connect to appear here, newest first." |
| Online empty | "No machines are online right now. Offline machines are under All, with Wake." |
| Group empty | "No machines in {group} yet. Use ⋯ › Groups on a machine to add it." |
| No groups (sidebar) | "No groups yet. Use + or ⋯ › Groups on a machine." |
| Offline peer | Dimmed, "Offline", Wake chip; ⋯ › Wake |
| Address machine not answering | Dimmed, "Not answering"; ⋯ › Wake |
| Probe in flight | "Checking…" (fixed width; no layout jump) |
| Open in a tab | Badge per UX-3; click, Enter and "Show its tab" switch to the tab |
| Corrupt groups / workspace data | Defaults, silently; nothing announced |

### Wording

Binding (UX-1). Sentence case, curly apostrophes as in the app, `…` on items that open a dialog.

| Where | Words |
|---|---|
| Search placeholder / label | "Search machines" (visible `/` hint) |
| Toolbar count | "{n} machines" ("1 machine"); with filters or search "{n} of {total}" |
| Phone scope button | "{scope} ▾ {count}"; its menu is labelled "Show" |
| Filter button | name "Filter and sort"; badge = number of active filters |
| Chips | Online, Screen sharing (exclusive); macOS, Windows, Linux, Other; "Clear all". Phone sheet: "Filter and sort", headings Status / Operating system / Sort, an "Any" chip, [Clear all] [Done] |
| Sort | label "Sort": Smart, Name, Last used, Status |
| View toggle | group "View": Grid, List (`aria-pressed`) |
| Toolbar add | "Add machine…" (visible text is the name; no separate `aria-label`) |
| Status words | Screen sharing, No screen sharing, Checking…, Offline, Not answering |
| Tab badges | Open, Reconnecting, Needs a check, Disconnected |
| Markers | "Address" on address machines; tags show a tag glyph, title "Tailscale tag" |
| Star | name "Favorite {name}", `aria-pressed`; title "Add to Favorites" / "Remove from Favorites" |
| ⋯ | name "More for {name}", title "More (Shift+F10)"; group ⋯ "More for group {name}" |
| Item name (screen readers) | "{name}, {OS or 'added by address'}, {status}[, {tab words}][, favorite][, in {group}, {group}]" where tab words are "open in a tab", "reconnecting", "needs a check", "tab disconnected" |
| Machine menu | Connect / Show its tab · Connect in a new window (Ctrl+Enter) · Check connection — Add to Favorites / Remove from Favorites · Groups ▸ (checkable groups, then "New group…") · Rename… · Copy address — Wake / Wake (if it goes to sleep) · Machine settings… · Clear from Recent · Remove machine… |
| Group menu | Rename group… · Delete group… |
| App menu (name "Glance menu") | See UX-4 |
| Add machine dialog | See UX-2 |
| New group | Title "New group"; text "{name} will be added to it." (only from a machine's menu); field "Name", placeholder "e.g. Office"; [Cancel] [Create] |
| Rename machine | Title "Rename {name}"; field "Name"; hint "Leave empty to use {peer name or address}."; [Cancel] [Save] |
| Rename group | Title "Rename group"; field "Name"; [Cancel] [Save] |
| Group name errors | "You already have a group called {name}." (case-insensitive); field `maxlength="40"`; Create/Save disabled while empty |
| Delete group | Title "Delete the group {name}?"; text "Its {k} machines stay in your list; only the group goes." or "No machines are in it; only the group goes."; [Cancel] (focused) [Delete group] (danger) |
| Remove machine | Title "Remove {name}?"; text "It leaves your machine list. Its name, username and settings stay on this device, so adding {address} again brings them back."; [Cancel] (focused) [Remove] (danger) |
| Toasts (also announced) | "{name} added to Favorites." / "{name} removed from Favorites." / "{name} added to {group}." / "{name} removed from {group}." / "Created the group {group}." / "Deleted the group {group}." / "Copied {address}." / "{name} cleared from Recent." / "Removed {name}." / "Added {name}." / "{name} is already in your list." |
| Errors | Clipboard refused: "Couldn't copy the address." (error toast) |
| Announcements | "{n} machines shown" after scope, filter or search changes (debounced, UX-9); "Machines refreshed." after Refresh machines |
| Settings headings | Appearance · This computer · Updates |
| Shortcuts dialog, new section | "Machines": `/` or Ctrl+F Search; Esc Clear search; arrows Move between machines; Home / End First / last machine; Enter Connect; Ctrl+Enter Connect in a new window; Shift+F10 Machine menu |

"Copy address" copies the address the item shows: the tailnet IP for a peer, the typed host
(with `:port` if any) for an address machine.

## Usability and accessibility check

- **Status never colour alone**: every status has a word; tab badges have word plus glyph or
  tint; group dots have the name; Disconnected has the word (UX-3). Pass.
- **Destructive actions**: Remove and Delete group confirm with Cancel focused and Escape = Cancel;
  both say what is kept. Pass once UX-1 wording is in the design.
- **Group colours (measured; this review's check):**

  | Token | Light | 3:1 on card / field / selected | Closest status or signal | Dark | 3:1 on card / field / selected | Closest |
  |---|---|---|---|---|---|---|
  | `--g0` violet | `#6a4fb0` | 6.25 / 5.64 / 5.34 | info 0.112 | `#b0a0f2` | 7.82 / 6.60 / 5.92 | g2 0.087, info 0.089 |
  | `--g1` teal | `#087a7f` | 5.12 / 4.62 / 4.37 | info 0.076 | `#4fc6c6` | 8.73 / 7.37 / 6.61 | info 0.084 |
  | `--g2` magenta | `#95407f` | 6.33 / 5.70 / 5.41 | g0 0.111 | `#e19bd0` | 8.37 / 7.06 / 6.34 | g0 0.087 |
  | `--g3` olive | `#61660f` | 6.15 / 5.54 / 5.25 | ok 0.080 | `#b8c36a` | 9.44 / 7.96 / 7.15 | ok 0.087, warn 0.088 |

  "Selected" is the sidebar's `--tint-strong` fill over panel. All pass the 3:1 marker rule and
  the 0.075 distance rule; the design's own figures agree. The fifth and later groups reuse g0-g3,
  which is acceptable because the name always shows.
- **Keyboard**: one tab stop for the list and one for the sidebar (roving tabindex), arrows by
  geometry, Home/End, Enter, Ctrl/⌘+Enter, Menu/Shift+F10, `/` and Ctrl/⌘+F only while `#home`
  is shown, so no remote-session key is taken. Pass with UX-6 (focus after menus, removals and
  group deletion; partial last row).
- **Screen readers**: a focusable `listitem` with a full name is the right pattern here (a
  `listbox` cannot hold the star and ⋯ buttons; a `grid` is heavier than the job). The name must
  carry everything a sighted person reads from the card, including groups, and update quietly on
  probe results (never announced). The count announcement must not fire per keystroke (UX-9).
  Settings headings must be real headings (UX-5).
- **Targets**: desktop ≥ 24 px (sidebar group ⋯ is exactly 24); phone 44 px, except the mockup's
  view toggle at 38 px high, which must be 44 (UX-8).
- **Reduced motion**: menus and sheet follow the guide (fade only). No spinner on Refresh any more.
- **Phone, 375 px**: no horizontal scroll, ⋯ and star always visible, Refresh and New window not
  offered, no banner, no Tags. Pass with UX-8.

## Changes required

UX-1 **Carry the words into the design.** `02-design.md` names states and dialogs but gives none
of their words. The Wording and States tables above (taken from the approved mockup, plus the
additions in UX-2 to UX-9) are binding for the build.

UX-2 **Add machine dialog (D1), fully specified.** `#ask` is described as "one text field or a
confirm"; Add machine needs two:
- Title "Add machine"; text "Glance checks the address and adds the machine to your list.";
  field "Address", placeholder "hostname, MagicDNS name or IP (optionally :port)"; field
  "Name (optional)", placeholder "Shown instead of the address"; [Cancel] [Add]. Add is disabled
  while Address is empty.
- An address that does not parse: inline under the field, "Enter a hostname, MagicDNS name or IP
  address, optionally with :port." Focus stays in the field.
- An address already in the list (including a tailnet peer's IP): the dialog closes, that item is
  focused, toast "{name} is already in your list."
- An address removed earlier: Add brings back its entry (`saved: true`), keeping the stored label,
  username and settings, as the Remove dialog promises. An empty Name field never clears a stored
  label.
- After adding: if the new machine would be hidden by the scope, filters or search, switch to All
  and clear search and filters; focus the new item; toast "Added {name}."; it shows "Checking…"
  until its probe answers.
- On phones this dialog replaces today's "Add a machine" form the same way.

UX-3 **"Disconnected" badge.** Agree with adding it (FR-16 needs it, and it matches the tab
strip's `off` rule exactly, since a tab only exists after a first successful connect). Show it as
`.tag.err` with the word "Disconnected" and no new glyph; screen-reader words "tab disconnected".
Click and Enter switch to the tab (whose card offers Reconnect); the menu shows "Show its tab" and
"Check connection". A WI-003 "waiting for a network" tab reads "Reconnecting", like the tab
strip's sync glyph.

UX-4 **App menu, exactly.** Button name "Glance menu" (menu glyph, inline SVG original). Items:
Add machine by address… · Refresh machines · New window — Keyboard shortcuts · Tailscale setup
guide · Screen sharing setup · Release notes — Settings…. Phones omit Refresh machines and New
window. Do not show the mockup's "Ctrl+," hint: there is no such shortcut, and adding one would
take a key from the remote session. "Keyboard shortcuts" opens the existing `#shortcuts` dialog,
which gains the "Machines" section above the session shortcuts; its subtitle becomes "In a
session, everything else goes to the remote machine."

UX-5 **Settings headings.** Use real headings (`<h4 class="eyebrow">`) with each `<section>`
`aria-labelledby` its heading. The links row (Tailscale setup guide · Screen sharing setup ·
Release notes · Source on GitHub, D3) sits after the Updates section, outside it, with no heading:
it is not about updates. Phones hide "This computer" and its heading together, as designed.

UX-6 **Focus rules the design leaves open.**
- Closing any machine menu or dialog opened from an item (Escape, Cancel, or an action that keeps
  the item) returns focus to the item, not to ⋯ (⋯ is out of the tab order).
- After Remove, focus moves to the next item, else the previous, else the empty state's first
  button.
- Deleting the group that is the current scope switches to All and focuses "All" in the sidebar;
  renaming keeps focus on the group's entry.
- Right-click on an item opens its menu at the pointer (mockup behaviour, missing from the design).
- Grid Down on a row with no item directly below goes to the last item; Up from the first row and
  Down from the last row do nothing.

UX-7 **Loading and refresh states** as in "Where it lives and the flow": no "No machines yet"
flash before `list_peers` answers; `aria-busy` while loading; "Machines refreshed." after the menu
Refresh (the old spinning button is gone, so this is the only feedback).

UX-8 **Phone and banner.**
- No `#ws-banner` on phones: `list_peers` failing there is expected, not news.
- Desktop banner text: Rust's message, then "Your tailnet can't be listed. Machines added by
  address still work." and "Open the setup guide" (keeps today's distinction between not installed
  and not running, and adds the approved mockup's reassurance).
- View toggle buttons 44 × 44 px on phones (the mockup has 38 px high).

UX-9 **Screen-reader details.** Item names follow the pattern in Wording, including groups, and are
updated on change without being announced. The "{n} machines shown" announcement fires once, 500 ms
after the last search keystroke, and at once after a scope or filter change, only when the count
changed. Group names are checked for duplicates (case-insensitive) as in Wording.

## Improvements proposed

| Id | Improvement | Now or later | Why |
|---|---|---|---|
| later | Long-press on an item opens its menu on phones | later (for `docs/delivery/BACKLOG.md`; not added by this paper review) | ⋯ is always visible, so nothing is missing now |
| later | "Add machine…" from a group scope offers to add the new machine to that group | later | Saves a step for people who group everything; beyond the approved mockup |
Verification gate: PASS
