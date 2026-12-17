# WI-005 Security review: Machines workspace

Gate: PASS WITH CONDITIONS

Mode: design. Reviewed `00-request.md`, `01-requirements.md`, `02-design.md`, `mockup-notes.md`,
ADR-005, `THREAT-MODEL.md`, and the code the design names: `tailscale.rs` `Peer` / `to_peer` /
`peers`, `lib.rs` `list_peers` / `probe` / password commands, `main.ts` `prefs`, `el`, `toast`,
`announce`, `iconFor`, `renderPeers` / `renderSaved` / `wireCard`, login submit (:520-545).

## What this change exposes

Mostly a UI rebuild. What the design leans on is real: `prefs.set` spreads (`main.ts:83-88`),
`prefs.forget` only sets `saved: false` (`:89-93`), `el`, `toast` and `announce` write
`textContent`, `iconFor` returns only `ICONS` constants, and the OS credential store is keyed by
(host, username) (`lib.rs:806-818`). No new command, capability, process argument or credential
call. New things that matter for security:

1. **More outside text reaches the page.** Tags (new, from `tailscale status --json`), plus the
   peer-reported `HostName`, `DNSName` and `OS` already shown, now also appear in list columns,
   sidebar entries, chips, menus and search. Any tailnet member chooses its own host name and OS
   string; shared-in nodes are controlled by another tailnet.
2. **More stored, user-typed text.** Group names, Rename labels and Add-machine addresses persist in
   localStorage and are re-rendered in every window (`storage` event). The approved mockup
   renders with `innerHTML`; the design rejects that (`02-design.md` Alternatives).
3. **Because `csp: null` and the page can call `get_saved_password` (B4 accepted risk), one HTML
   injection anywhere in the workspace is Critical:** script reads every saved password for each
   (host, username) in `glance.hosts` and can send it anywhere. A stored payload would also fire
   on every launch.
4. **New network activity.** Probes every 60 s while the home screen is visible, and "Add
   machine…" probes a typed address without connecting (D1). A probe is a TCP connect only
   (`lib.rs:769-774`, 1.5 s), nothing is written.
5. **Credential keys.** Unchanged by design: peers stay keyed by IP, address machines by stored
   host; Rename sets `label` only; Remove and Clear from Recent never call the password commands.

## Vectors

| Vector | Touched? | Attack considered | Severity | Answered by the design? |
|---|---|---|---|---|
| Hostile servers | Not touched | Probes only connect; no bytes read; decoders untouched | - | n/a |
| Server identity | Not touched | Connect, login and `trust.rs` paths reached unchanged through `openLogin` | - | n/a |
| Credentials | Touched (indirectly) | HTML injection → `get_saved_password`; Remove leaving the password with the person unaware; a stale label inviting a saved password to the wrong node | Critical if injection; else Low | Partly: F-1, F-4, F-5 |
| Who connects to this computer | Not touched | Tags are display only; `share.rs` tagged-device refusal is separate Rust logic | - | Yes (tags never decide access) |
| Webview to native | Touched | `list_peers` gains `tags`; peer text unbounded; `probe` fed stored/typed host and port | Low | Partly: F-6, F-7 |
| Local privilege | Not touched | No firewall, elevation or autostart change; Settings only regrouped | - | n/a |
| Wake relay and Taildrop | Not touched | Wake keeps its re-looks; relay list reads `ws.peers()` | - | n/a |
| Updates and supply chain | Not touched | No new dependency (pure TS modules, serde_json) | - | n/a |
| Logs and privacy | Touched (lightly) | Group names, favorites and view state are new local data; nothing leaves the device; periodic probes and DNS lookups to typed hosts | Low | Yes (local only); F-7 |

## Findings

### F-1 Peer and stored text reaching the DOM as HTML (Medium as designed; Critical if missed)
Attack: a tailnet peer names itself `<img src=x onerror=...>`, or a group name / label / address
holding markup is stored; any render path that builds HTML from it runs script, which calls
`get_saved_password` for every stored (host, username) and sends the passwords out. Paths to cover:
card and row name, sub line (address, DNS name), OS column and chip, tag labels and sidebar Tags,
group names (sidebar, chips, card labels, Groups ▸ submenu, `#ask` rename / delete titles), Rename
and Add-machine fields, the no-match message with the search text, `#ws-banner` (Rust's error
includes tailscale stderr), toasts ("Copied …"), `announce`, `title` and `aria-label`. Impact:
credentials of every saved machine. Fix: the design's rule, made enforceable: data only through
`textContent`, `setAttribute`/properties, or `el()`; `innerHTML` only with an `ICONS` constant or
`iconFor(...)`; no template string that mixes data into markup (do not copy the tab-strip pattern
at `main.ts:859` with data). Test: `scripts/check-style.mjs` (or a new `scripts/no-html.test.mjs`)
:: `workspace modules set HTML only from ICONS`, failing on `innerHTML`, `outerHTML`,
`insertAdjacentHTML` or `document.write` in `src/machines.ts`, `src/wsview.ts`, `src/wsmenu.ts`
unless the right-hand side is `ICONS.*` / `iconFor(...)`; plus the browser preview fixture gaining a
peer named `<img src=x onerror=alert(1)>`, tag-free name `"><svg onload=1>`, a group named
`<b>x</b>` and a search for `<i>`: each shows literally and no element is created.

### F-2 Selectors or attributes built from data (Low)
Attack: a host or name containing `"]` used in `querySelector(\`[data-key="${k}"]\`)` throws (the
list stops rendering) or matches another item, so an action hits the wrong machine. Fix: find
items through the `Map<key, ItemEl>` and `itemFor`, never by a selector built from data (or
`CSS.escape`). Test: preview fixture host `a"]b` and name with quotes and backslashes: renders,
connect / menu / focus act on that item.

### F-3 Hostile or malformed stored JSON (Low)
Attack: `glance.hosts` written by an older build, a crash, or another window holds `null`, an
array, an entry that is `null`, `label: 5`, `groups: "g1"`, `port: 70000`, `used: "x"`, or a
`__proto__` key. Today `prefs.get` throws on `null`, and `iconFor` throws on a non-string `os`.
Impact: the home screen fails to render (no injection, as long as F-1 holds). Fix: `merge` treats a
non-object root or entry as absent and takes each field only if well-typed (label/os strings ≤ 255,
port integer 1-65535, `used` finite number, `pinned === true`, `groups` filtered to strings matching
the id pattern); use `Map` / own-key checks for host keys; never write on read. `parseGroups` and
`parseWorkspace` as designed. Test: `scripts/machines.test.mjs` :: `hostile glance.hosts shapes
load without throwing` (the cases above): no throw, bad fields ignored, fake Storage `setItem`
count 0.

### F-4 Remove and Clear from Recent versus saved passwords (Low)
Attack: none by a third party; the risk is the person's expectation. "Remove machine…" keeps the
username in `glance.hosts` and the password in the credential store (as × does today); re-adding
the same address later fills and sends it, and there is no other control that forgets it. Clear
from Recent changes only `used`. Neither deletes a credential unexpectedly; the gap is that the
person isn't told. Fix: the Remove confirmation states it plainly, e.g. "Its saved username and
password stay in {secretStore}" (when `plat.savePasswords`); no menu item calls `save_password` or
`forget_password`. A "Forget saved password" control is a backlog follow-up, not this item. Test:
`machines.test.mjs` :: `remove and clear-from-recent patch only saved / used` (patches deep-equal
`{saved:false}` and `{used:undefined}`; host key and `username` unchanged); preview: Remove dialog
text names the store; mocked `invoke` log shows no password command from any menu item.

### F-5 A stored label hides the peer's live name (Low)
Attack: the login writes `label` = the peer's name at that time (`main.ts:533`), and the new merge
shows "label or peer name". Today peer cards show the live `p.name` (`main.ts:206`). If the peer
renames, or its 100.x address is later given to a different node, the workspace shows the old,
trusted name (and its favorite and groups) on the new node; the person connects and the saved
password for that IP is filled in. ARD and VNC-password logins have no identity check (W-03).
Fix: for a peer whose stored label differs from its live name, show the live name too (sub line
and `title`). Test: `machines.test.mjs` :: `peer label differs from live name: live name exposed`
(Machine carries `peerName`; the view's sub line contains it).

### F-6 Peer-reported text is unbounded (Low)
Attack: a tailnet member sets a host name of many kilobytes or with bidi controls (U+202A-202E,
U+2066-2069) to look like another machine, or to slow the list. Fix: in `to_peer`, drop control and
bidi-format characters from `name`, `dns_name` and `os` and cap each at 255 characters, next to
`parse_tags` (whose allowlist `^tag:[A-Za-z0-9-]{1,63}$`, dedupe and cap 16 is sound). Test:
`tailscale.rs` :: `peer_text_cleaned_and_capped`; the design's `peer_tags_absent_empty_present`
and `peer_tags_invalid_dropped_and_capped`.

### F-7 Probe queue and Add machine (Low)
Attack: a stored or typed port outside 1-65535 (or non-integer) makes `invoke("probe")` reject at
IPC deserialisation; if the queue frees its slot only on resolve, 8 such entries stall every probe
("Checking…" forever). Add machine stores the typed host before any connect, and `parseAddress`
does not validate it. Periodic probes add a TCP connect and, for names, a DNS lookup every 60 s to
each address machine: nothing is sent, but it is new background traffic to typed (possibly
public) hosts. Fix: the queue releases on settle and treats a rejection as false; Add machine
rejects a host that is empty, over 255 characters or has whitespace/control characters (the rule
in `lib.rs:824`) and a port outside 1-65535; the 60 s timer runs only while `#home` and the
document are visible, as designed. Test: `machines.test.mjs` :: `probe queue: rejected probe frees
its slot` and the design's `never more than 8 in flight; stale generation dropped`; :: `add
address: invalid host or port refused`.

## Conditions for the build

- SEC-1 Data reaches the DOM only as text or attributes; HTML only from `ICONS`/`iconFor` (F-1).
  Test: `workspace modules set HTML only from ICONS` in CI, and the hostile-name preview fixture.
- SEC-2 No selector built from machine, group or tag data (F-2). Test: preview fixture `a"]b`.
- SEC-3 `merge` survives hostile `glance.hosts` and never writes on read (F-3). Test:
  `hostile glance.hosts shapes load without throwing`; `v0.6.0 fixture loads intact twice`.
- SEC-4 Credential keys and calls unchanged: peers connect with `host` = IP, address machines with
  the stored host, never `dnsName` or name; Rename sets `label` only; no menu item calls a
  password command; Remove's confirmation says the password stays (F-4). Tests: `merge keys: peer
  by IP, address by stored host`, `remove and clear-from-recent patch only saved / used`.
- SEC-5 A peer's live name is shown when the stored label differs (F-5). Test: `peer label differs
  from live name: live name exposed`.
- SEC-6 `to_peer` cleans and caps peer text; tags allowlisted as designed and never used for any
  decision (F-6). Tests: `peer_text_cleaned_and_capped`, `peer_tags_*`.
- SEC-7 Probe queue frees slots on rejection; Add machine validates host and port (F-7). Tests:
  `probe queue: rejected probe frees its slot`, `add address: invalid host or port refused`.

## Threat model updated

B4 row: WI-005 adds `tags` to `list_peers` (allowlisted in Rust) and peer text cleaning; the
workspace's text-only rule recorded against the `csp: null` risk. Review log line added.

## Code review

Mode: code, commit `b5acbe6` (`git diff 3e2b3f9 b5acbe6`). Ran: `npm run test:machines` 18/18,
`npm run check:style` pass, `npm run test:style` 19/19, `cargo test --lib` 114/114. No change to
`lib.rs`, capabilities, password commands or process arguments.

### DOM trace (SEC-1, SEC-2)

Every HTML write in `src/*.ts`: `wsview.ts:80-98` (`ICONS.*`), `:499` (`iconFor(m.os)`),
`wsmenu.ts:197,218` (`ICONS.check/chev`); `main.ts:180,1876,2347` (`iconFor`), `main.ts:610`
(tab strip: icon constants, name set by `textContent` on the next line), `main.ts:2277`
(Shortcuts: fixed text and `chord` only). `iconFor` (`wsmenu.ts:33`) returns only constants.
Data reaches the page only through `el()`/`setText` (`wsview.ts:57-67`): names, sub line, address,
OS, used, group chips and tag chips (`:526-537`, `className` only from `color % 4` validated 0-3),
menu labels (`wsmenu.ts:204`), dialog title/text/fields/values (`wsview.ts:835-857`), Remove and
Rename texts, toasts and `announce` (`main.ts:1805,1811,1225`), `#ws-banner-text` (`wsview.ts:233`).
Attributes from data are only `title`/`aria-label` (`wsview.ts:336-337,505-508,544-546`) and
`dataset.key` (`:645`, read back, never put in a selector). No `href`, `src`, `style` or `on*`
from data; the only `style` writes are numbers (`wsmenu.ts:102-103`, `main.ts:868-872`,
`settings.ts:202`). No selector is built from data: items through `maps[view()]`/`machineOf`
(`wsview.ts:675-676`), sidebar through `sideEls` (`:290`); every `querySelector` is a literal.

### Conditions

- SEC-1 **Met.** Above; gate `check-style.mjs:431-447` runs in CI (`checks.yml` check:style) and
  is tested by `workspace modules set HTML only from ICONS (WI-005 SEC-1)`. Hostile-name fixture is
  a manual preview check (`05-implementation.md:33`), consistent with the trace.
- SEC-2 **Met.** Maps only (above); `a"]b` is a manual preview check (`05-implementation.md:34`).
- SEC-3 **Met.** `readHosts`/`parseHosts` (`machines.ts:110-143`: non-object root/entry dropped,
  typed fields, label/os <= 255, port via `validPort`, Map keys), `parseGroups` (`:409-435`: id
  pattern, name <= 40 without controls, colour 0-3, cap 50), `parseWorkspace` (`:440-461`: scope
  regex, enum picks); writes via `applyPatch` own-property define (`:165-169`, `main.ts` prefs).
  Tests: `hostile glance.hosts shapes…`, `v0.6.0 fixture loads intact twice…` (setItem 0),
  `corrupt glance.groups…`.
- SEC-4 **Met.** Peers keyed and connected by IP, addresses by stored host (`machines.ts:207-250`,
  `wsview.ts:172-176`); patches touch one field (`machines.ts:172-175`); `wsview.ts` has no
  `invoke` (deps give only `list_peers`/`probe`, `main.ts` diff); Remove text
  "Any password saved for it stays in {secretStore}" (`wsview.ts:947-950`). Tests: `merge keys…`,
  `remove and clear-from-recent patch only saved / used`.
- SEC-5 **Met.** `liveNameDiffers` (`machines.ts:253`) feeds sub line, `title` and `aria-label`
  (`:559-576`, `wsview.ts:503-508`); login no longer stores a label equal to the live name
  (`main.ts:281-282`). Test: `peer label differs from live name: live name exposed`.
- SEC-6 **Met.** `clean_text`, `parse_tags`, `is_tag` (`tailscale.rs:195-250`); tags are labels
  only (scope filter); `readPeers` re-checks shape and `TAG_RE` (`machines.ts:178-201`). Tests:
  `peer_text_cleaned_and_capped`, `peer_tags_absent_empty_present`,
  `peer_tags_invalid_dropped_and_capped`.
- SEC-7 **Met.** `probeQueue` frees the slot on reject or throw and never runs an invalid
  host/port (`machines.ts:604-657`); Add machine checks `parseAddress` -> `validHost` (1-255, no
  space/control/brackets/slashes) and `validPort` (`:519-541`, `wsview.ts:1029-1031`). Tests:
  `probe queue: rejected probe frees its slot`, `…never more than 8…`, `add address: invalid host
  or port refused`.

### Findings (none blocking)

- C-1 (Low, gate hardening). The no-HTML gate is a line regex over three files: it misses
  `setHTMLUnsafe`/`parseHTMLUnsafe` (present in the WebView2 Chromium) and computed keys
  (`e[k] = …` with `k = "inner" + "HTML"`), and does not cover `main.ts`/`settings.ts` (whose HTML
  writes are constant today). Not exploitable in this commit. Fix later: add both APIs to
  `HTML_SINK_RE`; consider the gate over all of `src/*.ts` with an allowlist for `main.ts:610,2277`.
- C-2 (Low). `clean_text` drops Cc controls and bidi marks but not other invisible format
  characters (U+200B-200D, U+2060, U+FEFF), so a peer can still pad a lookalike name. Hardening:
  also drop those.
- C-3 (Info). Rust caps at 255 chars, `readPeers` at 255 UTF-16 units: a long non-BMP name or OS
  is dropped (name falls back to the IP). Fails safe; cosmetic.

Code gate: PASS
