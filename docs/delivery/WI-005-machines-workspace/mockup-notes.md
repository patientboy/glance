# WI-005 mockup notes: Machines workspace

`mockup.html` is a single offline file (about 55 KB, no network). Open it in any browser. It is a
mockup for the owner to approve before any code; nothing in it is the app. The machines are made
up: 100.64.0.x are tailnet peers; 192.0.2.x and one typed 100.64 address were added by address.

Mockup controls (bottom right, dashed box; not part of the design): Theme Dark/Light, Width
Desktop/Phone 375, State Normal / All offline / Tailscale not running / No machines.

## What it shows, and which requirement each part answers

| Part | What to try | FR |
|---|---|---|
| One list of tailnet and address machines, with an "Address" marker on the second kind | All shows 15 | FR-1 |
| Sidebar: All, Favorites, Recent, Online; Groups (+ to create, ⋯ on hover to rename/delete); Tags "from Tailscale" (read-only); counts on each | Click an entry; Up/Down inside the sidebar | FR-2, FR-5, FR-6 |
| Star on cards and rows; favorites first in Smart sort | Click a star | FR-3 |
| Recent: 8 newest by last use; connecting moves a machine to the top; "Clear from Recent" in ⋯ | Open Recent, click a machine | FR-4 |
| Group colour dot plus the group's name on cards and rows; tags with a tag glyph | | FR-5, FR-6 |
| Grid/list toggle in the list toolbar; list has Status, Name, Address, OS, Groups and tags, Last used (columns drop as the window narrows) | Toggle | FR-7 |
| Filter chips (Online, Screen sharing; macOS, Windows, Linux, Other) that show a ×, plus "Clear all" | Combine with a group scope | FR-8 |
| Search in the top bar narrows the current scope; `/` or Ctrl+F focuses it, Escape clears it; no-match message with "Clear search" | Type "lab" | FR-9 |
| Sort: Smart, Name, Last used, Status | | FR-10 |
| The list is one tab stop; arrow keys follow the grid's geometry; Home/End; Enter connects; Ctrl+Enter opens a new window; Shift+F10/Menu opens ⋯; focus stays on the same machine after re-render | Tab into the list | FR-11 |
| ⋯ menu in three groups: Connect / new window / Check connection; Favorites / Groups ▸ / Rename… / Copy address; Wake / Machine settings… / Clear from Recent / Remove machine… (address machines only, confirms with Cancel focused, says settings are kept) | | FR-12, Q6 |
| App menu (☰ at the right of the top bar): Add machine by address…, Refresh machines, New window, Keyboard shortcuts, Tailscale setup guide, Screen sharing setup, Release notes, Settings… (a sketch with the three headings) | | FR-13 |
| Phone 375: scope selector "All ▾" with counts, Filters sheet (status, OS, sort), list by default, 44 px targets, ⋯ and star always visible | Width → Phone 375 | FR-14, Q4 |
| No machines; Tailscale not running (banner, address machines still listed); empty scopes; all offline (dimmed, "Offline" word, Wake) | State selector | FR-15 |
| "Open", "Reconnecting" and "Needs a check" badges; the tab strip above shows the same three tabs; clicking such a machine switches to its tab | studio-mac, lab-pc, build-box | FR-16 |

Not shown: storage and migration (FR-17), refresh every 60 s, and the real dialogs (Machine
settings and Settings are only sketched or announced by a toast).

## Decisions beyond the requirements, for the owner to look at

1. **Search stays in the top bar** and narrows the current scope. The list toolbar holds the
   title, count, sort, view toggle and "Add machine…".
2. **Status words are the same for every machine**: "Screen sharing", "No screen sharing"
   (replacing "No VNC"), "Checking…", "Offline". An address machine that does not answer reads
   "Not answering", because Glance can't tell whether it is off or simply not sharing.
   "Reachable" and "Unreachable" are dropped.
3. **Tab badge words**: "Open", "Reconnecting", "Needs a check". In ⋯, Connect becomes "Show its
   tab" when the machine is already open.
4. **The status filter has two chips, Online and Screen sharing, and they exclude each other**
   ("Any" means neither chip is on). On a phone the sheet shows Any as a third chip.
5. **Star**: a filled star in `--text`. There is no yellow, because the palette allows no new
   hue without a meaning. On desktop cards an empty star shows only on hover or focus. A filled
   star, and every star on phones, is always visible. ⋯ is always visible.
6. **Keyboard reach for the star, ⋯ and Wake on a card**: these stay out of the tab order to keep
   the list a single tab stop (FR-11). Keyboard users reach the same actions through
   Shift+F10/Menu. The ⋯ button still has a label for screen readers.
7. **Recent with Smart sort is ordered newest first**. Any other sort choice overrides it.
8. **Phones list only machines added by address** (they can't discover the tailnet), so the
   phone view shows four machines and no Tags section.
9. **Group colours (UX-08 is pulled forward)**: four proposed hues at the status lightness band:
   violet, teal, magenta and olive. The values are approximate. They need the ux-guide contrast
   and distance check before they are built.
10. **Windows narrower than about 1100 px**: the list view drops the OS and Groups columns, and
    below about 900 px it also drops Last used. The phone layout (below 720 px) is shown only
    through the phone switch.
11. **Selection in the sidebar is shown in neutral fills**. The signal colour stays reserved
    for focus and the active tab marker.
