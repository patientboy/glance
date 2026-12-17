// The machines workspace's view (WI-005, 02-design.md, 04-ux-review.md): sidebar, toolbar,
// filter chips, the keyed list (cards or rows), empty states, the #ask and #filters dialogs, and
// the roving-tabindex keyboard model. The model lives in machines.ts; connecting, tabs, checks,
// wake and machine settings stay in main.ts and are reached through `Deps`.
//
// Machine, peer, tag, group and address text reaches the DOM only through textContent and
// attributes; HTML only from ICONS / iconFor (SEC-1, enforced by `npm run check:style`). Items are
// found through Maps, never a selector built from data (SEC-2).

import * as M from "./machines";
import { ICONS, iconFor, openMenu, closeMenus, anyMenuOpen, initAppMenu, type Item } from "./wsmenu";

export type Target = { host: string; port: number; label: string; os?: string; peerName?: string };

export type Deps = {
  mobile: boolean;
  /** This device can list the tailnet (desktop). */
  discovery: boolean;
  savePasswords: boolean;
  secretStore: string;
  listPeers: () => Promise<unknown>;
  probe: (host: string, port: number) => Promise<boolean>;
  tabState: (host: string, port: number) => M.TabState;
  connect: (t: Target, newWindow: boolean) => void;
  check: (t: Target, returnTo: HTMLElement) => void;
  wake: (t: Target) => void;
  settings: (t: Target) => void;
  /** prefs.set: read fresh, spread, write. */
  patch: (host: string, p: Record<string, unknown>) => void;
  /** prefs.forget: `saved: false`, everything else kept. */
  forget: (host: string) => void;
  toast: (msg: string, kind?: "" | "ok" | "err") => void;
  announce: (msg: string) => void;
  newWindow: () => void;
  shortcuts: () => void;
  /** The machine list is on show (no session tab). */
  homeShown: () => boolean;
};

export type Ws = {
  /** The last peer list (the relay suggestions in Machine settings use it). */
  peers(): M.Peer[];
  /** Re-reads storage and renders (after Machine settings saves, another window, ...). */
  reload(): void;
  /** Renders on the next frame (tab badges follow WI-003 phases). */
  render(): void;
  /** Lists the tailnet again and re-probes. `byPerson`: Refresh machines (Checking…, announced). */
  refresh(byPerson: boolean): Promise<void>;
  /** The home screen came back into view. */
  shown(): void;
  itemFor(host: string, port: number): HTMLElement | null;
  addMachine(): void;
};

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;

function el<K extends keyof HTMLElementTagNameMap>(tag: K, cls = "", text?: string): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
}

/** Sets text only when it changed (keyed updates, NFR-1). */
function setText(e: HTMLElement, v: string) {
  if (e.textContent !== v) e.textContent = v;
}
function setAttr(e: HTMLElement, name: string, v: string | null) {
  if (v === null) {
    if (e.hasAttribute(name)) e.removeAttribute(name);
  } else if (e.getAttribute(name) !== v) e.setAttribute(name, v);
}
function setClass(e: HTMLElement, v: string) {
  if (e.className !== v) e.className = v;
}
type IconName = "plus" | "more" | "star" | "all" | "clock" | "online" | "tag" | "sync" | "warn" | "desktop";
/** Puts a fixed icon into an element: one line per icon, so the HTML gate can read it (SEC-1). */
function paint(e: HTMLElement, name: IconName) {
  if (name === "plus") {
    e.innerHTML = ICONS.plus;
  } else if (name === "more") {
    e.innerHTML = ICONS.more;
  } else if (name === "star") {
    e.innerHTML = ICONS.star;
  } else if (name === "all") {
    e.innerHTML = ICONS.all;
  } else if (name === "clock") {
    e.innerHTML = ICONS.clock;
  } else if (name === "online") {
    e.innerHTML = ICONS.online;
  } else if (name === "tag") {
    e.innerHTML = ICONS.tag;
  } else if (name === "sync") {
    e.innerHTML = ICONS.sync;
  } else if (name === "warn") {
    e.innerHTML = ICONS.warn;
  } else {
    e.innerHTML = ICONS.desktop;
  }
}
function iconSpan(cls: string, icon: IconName) {
  const s = el("span", cls);
  paint(s, icon);
  return s;
}
function iconButton(cls: string, icon: IconName, act: string) {
  const b = el("button", cls);
  b.type = "button";
  b.tabIndex = -1;
  b.dataset.act = act;
  paint(b, icon);
  return b;
}

/** One item's nodes and the last values written to them. */
type ItemEl = {
  key: string;
  root: HTMLElement;
  ic: HTMLElement;
  name: HTMLElement;
  sub: HTMLElement | null;
  st: HTMLElement;
  stWord: HTMLElement;
  badge: HTMLElement;
  addrTag: HTMLElement;
  wake: HTMLElement | null;
  gp: HTMLElement;
  star: HTMLButtonElement;
  more: HTMLButtonElement;
  ad: HTMLElement | null;
  phAd: HTMLElement | null;
  os: HTMLElement | null;
  used: HTMLElement | null;
  last: Record<string, string>;
};

const TAB_BADGE: Record<Exclude<M.TabState, null>, { cls: string; word: string; icon: IconName | null }> = {
  open: { cls: "tag ok badge-tab", word: "Open", icon: null },
  reconnecting: { cls: "tag badge-tab", word: "Reconnecting", icon: "sync" },
  check: { cls: "tag warn badge-tab", word: "Needs a check", icon: "warn" },
  disconnected: { cls: "tag err badge-tab", word: "Disconnected", icon: null },
};

export function initWorkspace(d: Deps): Ws {
  const list = $("list");
  const side = $("side");
  const search = $<HTMLInputElement>("search");
  const sortSel = $<HTMLSelectElement>("sort");
  const isMac = /Mac/.test(navigator.platform);

  // ───────── State ─────────
  let store = M.loadStore(localStorage);
  let peers: M.Peer[] | null = null;
  /** "loading" until list_peers first answers; "none" on devices without discovery. */
  let peersState: "loading" | "ok" | "failed" | "none" = d.discovery ? "loading" : "none";
  let machines: M.Machine[] = [];
  const probes = new Map<string, M.Probe>();
  let focusKey: string | null = null;
  let q = "";
  let compact = false;
  let last: M.Computed | null = null;
  let refreshing: Promise<void> | null = null;

  const probeOf = (m: M.Machine): M.Probe => probes.get(M.probeKey(m.host, m.port));
  const queue = M.probeQueue(d.probe, (key, ok) => {
    probes.set(key, ok);
    schedule();
  });
  const ctx = (): M.Ctx => ({ probe: probeOf, recent: M.recentKeys(machines), groups: store.groups });
  const view = (): M.View => (compact ? store.prefs.viewPhone : store.prefs.viewDesktop);
  const tagsKnown = () => (peersState === "loading" ? null : M.allTags(machines));
  const targetOf = (m: M.Machine): Target => ({
    host: m.host,
    port: m.port,
    label: m.name,
    os: m.os || undefined,
    peerName: m.kind === "peer" ? m.peerName : undefined,
  });
  const groupName = (id: string) => store.groups.find((g) => g.id === id)?.name;

  function remerge() {
    machines = M.merge(peersState === "ok" ? peers : null, store.hosts);
    // Until the tailnet answers, saved tailnet machines aren't shown as added by address (R-5).
    if (peersState === "loading") machines = machines.filter((m) => m.kind === "peer" || !M.isTailnetIp(m.host));
  }
  function savePrefs() {
    localStorage.setItem(M.WORKSPACE_KEY, M.serializeWorkspace(store.prefs));
  }
  function saveGroups(gs: M.Group[]) {
    localStorage.setItem(M.GROUPS_KEY, M.serializeGroups(gs));
    store.groups = gs;
  }
  /** Fresh from storage, then a write: never from a stale copy (other windows). */
  function freshGroups() {
    return M.parseGroups(localStorage.getItem(M.GROUPS_KEY));
  }
  function reread() {
    store = { ...M.loadStore(localStorage), prefs: store.prefs };
    remerge();
  }

  /**
   * Probes machines whose status matters: online peers and every address machine. Nothing until
   * the tailnet has answered (R-5). `onlyNew`: just the machines with no result yet (R-3, R-4).
   */
  function probeAll(clear: boolean, onlyNew = false) {
    if (peersState === "loading") return;
    if (clear) {
      queue.reset();
      probes.clear();
    }
    for (const m of machines) {
      if (m.kind === "peer" && !m.online) continue;
      const k = M.probeKey(m.host, m.port);
      if (!clear && probes.get(k) === "checking") continue;
      if (onlyNew && probes.has(k)) continue;
      if (!probes.has(k)) probes.set(k, "checking");
      queue.request(m.host, m.port);
    }
  }

  async function loadPeers() {
    if (!d.discovery) return;
    try {
      peers = M.readPeers(await d.listPeers());
      peersState = "ok";
      showBanner(null);
    } catch (e) {
      peers = null;
      peersState = "failed";
      showBanner(String(e));
    }
    remerge();
  }

  function showBanner(msg: string | null) {
    // Never on phones: list_peers failing there is expected (UX-8).
    const b = $("ws-banner");
    b.classList.toggle("hidden", msg === null || d.mobile);
    setText($("ws-banner-text"), msg === null ? "" : `${msg.trim()} Your tailnet can't be listed. Machines added by address still work.`);
  }

  // ───────── Rendering ─────────

  let frame = 0;
  function schedule() {
    if (!frame) frame = requestAnimationFrame(() => render());
  }

  /** Count announcements (UX-9): at once after scope or filter changes, 500 ms after search. */
  let countBefore: number | null = null;
  let searchTimer = 0;
  function noteChange() {
    if (countBefore === null) countBefore = last?.shown.length ?? 0;
  }
  function announceCount() {
    const n = last?.shown.length ?? 0;
    if (countBefore !== null && n !== countBefore) d.announce(`${n} machine${n === 1 ? "" : "s"} shown`);
    countBefore = null;
  }

  function render() {
    if (frame) cancelAnimationFrame(frame);
    frame = 0;
    const c = ctx();
    const tags = tagsKnown();
    const comp = M.compute(machines, store.prefs, q, c, tags);
    last = comp;
    renderSide(c, tags, comp.scope);
    renderToolbar(comp);
    renderList(comp);
  }

  // ── Sidebar ──
  type SideEl = { scope: string; wrap: HTMLElement; btn: HTMLButtonElement; lb: HTMLElement; n: HTMLElement; dot?: HTMLElement; more?: HTMLButtonElement };
  const sideEls = new Map<string, SideEl>();
  const sideFixed = el("div", "side-sec");
  const groupsHead = el("div", "eyebrow");
  const groupsBox = el("div", "side-sec");
  const groupsHint = el("p", "hint side-hint", "No groups yet. Use + or ⋯ › Groups on a machine.");
  const tagsHead = el("div", "eyebrow");
  const tagsBox = el("div", "side-sec");
  {
    groupsHead.append(el("span", "", "Groups"));
    const add = iconButton("ib sm", "plus", "new-group");
    add.id = "g-new";
    add.tabIndex = 0;
    add.setAttribute("aria-label", "New group");
    add.title = "New group";
    groupsHead.append(add);
    tagsHead.title = "Read-only, from Tailscale";
    tagsHead.append(el("span", "", "Tags"), el("small", "", "from Tailscale"));
    side.replaceChildren(sideFixed, groupsHead, groupsBox, groupsHint, tagsHead, tagsBox);
  }

  function sideEntry(scope: string, icon: IconName | null): SideEl {
    let s = sideEls.get(scope);
    if (s) return s;
    const wrap = el("div", "scw");
    const btn = el("button", "sc");
    btn.type = "button";
    btn.tabIndex = -1;
    let dot: HTMLElement | undefined;
    if (icon) btn.append(iconSpan("sc-ic", icon));
    else {
      dot = el("i", "gdot");
      btn.append(dot);
    }
    const lb = el("span", "lb");
    const n = el("span", "n");
    btn.append(lb, n);
    wrap.append(btn);
    s = { scope, wrap, btn, lb, n, dot };
    if (scope.startsWith("g:")) {
      const more = iconButton("ib sm gm", "more", "group-menu");
      more.setAttribute("aria-haspopup", "menu");
      more.setAttribute("aria-expanded", "false");
      wrap.append(more);
      s.more = more;
    }
    sideEls.set(scope, s);
    return s;
  }

  /** Puts `wanted` into `box` in order, moving only nodes out of place. */
  function reconcile(box: HTMLElement, wanted: HTMLElement[]) {
    const keep = new Set(wanted);
    for (const c of [...box.children]) if (!keep.has(c as HTMLElement)) c.remove();
    let ref = box.firstElementChild;
    for (const w of wanted) {
      if (w === ref) ref = ref.nextElementSibling;
      else box.insertBefore(w, ref);
    }
  }

  function renderSide(c: M.Ctx, tags: string[] | null, scope: string) {
    const loading = peersState === "loading";
    const fill = (s: SideEl, label: string, count: number | null) => {
      setText(s.lb, label);
      setText(s.n, count === null ? "" : String(count));
      const cur = s.scope === scope;
      setAttr(s.btn, "aria-current", cur ? "true" : null);
      setAttr(s.btn, "aria-label", count === null ? label : `${label}, ${count}`);
      if (s.more) setAttr(s.more, "aria-label", `More for group ${label}`);
    };
    const fixed: [string, string, IconName][] = [
      ["all", "All", "all"],
      ["fav", "Favorites", "star"],
      ["recent", "Recent", "clock"],
      ["online", "Online", "online"],
    ];
    const used = new Set<string>();
    reconcile(
      sideFixed,
      fixed.map(([sc, label, icon]) => {
        const s = sideEntry(sc, icon);
        used.add(sc);
        // Online isn't counted until the tailnet has answered (UX-7).
        fill(s, label, sc === "online" && loading ? null : M.scopeCount(machines, sc, c));
        return s.wrap;
      }),
    );
    reconcile(
      groupsBox,
      store.groups.map((g) => {
        const sc = `g:${g.id}`;
        const s = sideEntry(sc, null);
        used.add(sc);
        setClass(s.dot!, `gdot g${g.color % 4}`);
        fill(s, g.name, M.scopeCount(machines, sc, c));
        return s.wrap;
      }),
    );
    groupsHint.classList.toggle("hidden", store.groups.length > 0);
    const tagList = tags ?? [];
    tagsHead.classList.toggle("hidden", tagList.length === 0);
    reconcile(
      tagsBox,
      tagList.map((t) => {
        const sc = `t:${t}`;
        const s = sideEntry(sc, "tag");
        used.add(sc);
        fill(s, t, M.scopeCount(machines, sc, c));
        return s.wrap;
      }),
    );
    for (const k of [...sideEls.keys()]) if (!used.has(k)) sideEls.delete(k);
    // One tab stop: the current scope (roving tabindex).
    const hadFocus = side.contains(document.activeElement) && (document.activeElement as HTMLElement).classList.contains("sc");
    for (const s of sideEls.values()) s.btn.tabIndex = s.scope === scope ? 0 : -1;
    if (hadFocus && !side.contains(document.activeElement)) sideEls.get(scope)?.btn.focus({ preventScroll: true });
  }

  // ── Toolbar and chips ──
  function renderToolbar(comp: M.Computed) {
    const title = M.scopeName(comp.scope, store.groups);
    const n = comp.shown.length;
    const total = comp.scoped.length;
    setText($("ws-title"), title);
    setText($("ws-count"), M.countText(n, total));
    // Phone scope button: "{scope} ▾ {count}" (UX-1).
    setText($("scope-lb"), M.scopeName(comp.scope, store.groups, true));
    setText($("scope-n"), n === total ? String(n) : `${n} of ${total}`);
    const fc = (store.prefs.stat ? 1 : 0) + store.prefs.os.length;
    const badge = $("filt-badge");
    setText(badge, fc ? String(fc) : "");
    badge.classList.toggle("hidden", !fc);
    setAttr($("filt-btn"), "aria-label", fc ? `Filter and sort, ${fc} on` : "Filter and sort");
    if (sortSel.value !== store.prefs.sort) sortSel.value = store.prefs.sort;
    setAttr($("v-grid"), "aria-pressed", String(view() === "grid"));
    setAttr($("v-list"), "aria-pressed", String(view() === "list"));
    for (const b of document.querySelectorAll<HTMLButtonElement>("[data-chip]")) {
      const k = b.dataset.chip!;
      let on: boolean | null = null;
      if (k === "stat:") on = !store.prefs.stat;
      else if (k.startsWith("stat:")) on = store.prefs.stat === k.slice(5);
      else if (k.startsWith("os:")) on = store.prefs.os.includes(k.slice(3) as M.OsCat);
      if (on !== null) setAttr(b, "aria-pressed", String(on));
    }
    $("chips-clear").classList.toggle("hidden", !fc);
    $("chips").classList.toggle("hidden", comp.all.length === 0);
  }

  // ── The list ──
  const maps: Record<M.View, Map<string, ItemEl>> = { grid: new Map(), list: new Map() };
  const gridBox = el("div", "grid");
  gridBox.setAttribute("role", "list");
  const rowsWrap = el("div", "rows");
  const rowsHead = el("div", "row hdr");
  rowsHead.setAttribute("aria-hidden", "true");
  for (const [cls, t] of [["", ""], ["", "Status"], ["", "Name"], ["", "Address"], ["c-os", "OS"], ["c-gp", "Groups and tags"], ["c-used", "Last used"], ["", ""]])
    rowsHead.append(el("span", cls, t));
  const rowsBox = el("div", "rows-list");
  rowsBox.setAttribute("role", "list");
  rowsWrap.append(rowsHead, rowsBox);
  const emptyBox = el("div", "empty");
  let shownMode: M.View | "empty" | "loading" | null = null;

  function makeItem(m: M.Machine, mode: M.View): ItemEl {
    const root = el("div", "item");
    root.setAttribute("role", "listitem");
    root.tabIndex = -1;
    const ic = el("span", "ic");
    const name = el("span", "name");
    const st = el("span", "st");
    const stWord = el("span", "st-w");
    st.append(el("i", "dot"), stWord);
    const badge = el("span", "tag badge-tab hidden");
    const addrTag = el("span", "tag dim hidden", "Address");
    const gp = el("span", mode === "grid" ? "gps" : "c-gp");
    const star = iconButton("ib star", "star", "fav");
    const more = iconButton("ib more", "more", "menu");
    more.setAttribute("aria-haspopup", "menu");
    more.setAttribute("aria-expanded", "false");
    more.title = "More (Shift+F10)";
    const it: ItemEl = { key: m.key, root, ic, name, sub: null, st, stWord, badge, addrTag, wake: null, gp, star, more, ad: null, phAd: null, os: null, used: null, last: {} };
    if (mode === "grid") {
      root.classList.add("card");
      const sub = el("span", "sub");
      const tagsRow = el("div", "tags");
      const wake = el("button", "tag wake hidden", "Wake");
      wake.type = "button";
      wake.tabIndex = -1;
      wake.dataset.act = "wake";
      wake.title = "Send a Wake-on-LAN signal";
      tagsRow.append(st, badge, addrTag, wake, gp);
      const acts = el("div", "acts");
      acts.append(star, more);
      root.append(ic, name, sub, tagsRow, acts);
      Object.assign(it, { sub, wake });
    } else {
      root.classList.add("row");
      const cStar = el("span", "c-star");
      cStar.append(star);
      const cSt = el("span", "c-st");
      const phAd = el("span", "ph-ad mono");
      cSt.append(st, phAd);
      const cNm = el("span", "c-nm");
      cNm.append(ic, name, badge, addrTag);
      const ad = el("span", "c-ad mono");
      const os = el("span", "c-os");
      const used = el("span", "c-used");
      const cMore = el("span", "c-more");
      cMore.append(more);
      root.append(cStar, cSt, cNm, ad, os, gp, used, cMore);
      Object.assign(it, { ad, os, used, phAd });
    }
    return it;
  }

  /** Writes one machine into its item, touching only what changed (NFR-1). */
  function updateItem(it: ItemEl, m: M.Machine, now: number) {
    const s = M.statusOf(m, probeOf(m));
    const tab = d.tabState(m.host, m.port);
    const gNames = m.groups.map(groupName).filter((x): x is string => !!x);
    const L = it.last;
    const put = (k: string, v: string, fn: () => void) => {
      if (L[k] !== v) {
        L[k] = v;
        fn();
      }
    };
    const dim = m.kind === "peer" ? !m.online : s.cls === "off";
    put("cls", `${dim}`, () => it.root.classList.toggle("off", dim));
    put("os", m.os, () => {
      it.ic.innerHTML = iconFor(m.os);
    });
    setText(it.name, m.name);
    const live = M.liveNameDiffers(m) ? `Tailscale name: ${m.peerName}` : null;
    if (it.sub) {
      setText(it.sub, M.subText(m));
      setAttr(it.sub, "title", live ?? (m.dnsName || null));
    }
    setAttr(it.name, "title", live);
    setAttr(it.root, "aria-label", M.itemLabel(m, s, tab, gNames));
    setClass(it.st, `st ${s.cls}`);
    setText(it.stWord, s.word);
    put("tab", tab ?? "", () => {
      it.badge.replaceChildren();
      if (!tab) {
        it.badge.className = "tag badge-tab hidden";
        return;
      }
      const b = TAB_BADGE[tab];
      it.badge.className = b.cls;
      if (b.icon) it.badge.append(iconSpan("bi", b.icon));
      it.badge.append(el("span", "", b.word));
    });
    it.addrTag.classList.toggle("hidden", m.kind !== "address");
    it.wake?.classList.toggle("hidden", !(m.kind === "peer" && !m.online));
    put("gp", JSON.stringify([m.groups.map((g) => [g, groupName(g), store.groups.find((x) => x.id === g)?.color]), m.tags]), () => {
      const parts: HTMLElement[] = [];
      for (const id of m.groups) {
        const g = store.groups.find((x) => x.id === id);
        if (!g) continue;
        const p = el("span", "gp");
        p.append(el("i", `gdot g${g.color % 4}`), el("span", "", g.name));
        parts.push(p);
      }
      for (const t of m.tags) {
        const p = el("span", "tg");
        p.title = "Tailscale tag";
        p.append(iconSpan("tg-ic", "tag"), el("span", "", t));
        parts.push(p);
      }
      it.gp.replaceChildren(...parts);
    });
    put("pin", `${m.pinned}|${m.name}`, () => {
      it.star.classList.toggle("on", m.pinned);
      it.star.setAttribute("aria-pressed", String(m.pinned));
      it.star.setAttribute("aria-label", `Favorite ${m.name}`);
      it.star.title = m.pinned ? "Remove from Favorites" : "Add to Favorites";
      it.more.setAttribute("aria-label", `More for ${m.name}`);
    });
    if (it.ad) setText(it.ad, M.addressOf(m));
    if (it.phAd) setText(it.phAd, `· ${M.addressOf(m)}`);
    if (it.os) setText(it.os, m.kind === "address" ? "—" : M.osLabel(m.os) || "—");
    if (it.used) setText(it.used, M.ago(m.used, now));
  }

  function setEmpty(comp: M.Computed) {
    // Rebuilt only when its words change (they hold no focusable state but their buttons).
    const scope = comp.scope;
    let key: string;
    let build: () => HTMLElement[];
    const btn = (label: string, act: string, primary = false, icon: IconName | null = null) => {
      const b = el("button", primary ? "btn primary" : "btn");
      b.type = "button";
      b.dataset.act = act;
      if (icon) b.append(iconSpan("btn-ic", icon));
      b.append(el("span", "", label));
      return b;
    };
    const p = (t: string) => el("p", "", t);
    if (comp.all.length === 0) {
      key = `none|${d.discovery}`;
      build = () => {
        const icon = iconSpan("ic", "desktop");
        const h = el("h3", "", "No machines yet");
        const acts = el("div", "empty-acts");
        acts.append(btn("Add machine…", "add", true, "plus"));
        if (d.discovery) acts.append(btn("Tailscale setup guide", "guide"));
        const text = d.discovery
          ? "Add a machine by its address, or set up Tailscale to see every machine on your tailnet here."
          : "Add machines by address. Glance on a phone can't list your tailnet by itself.";
        return [icon, h, p(text), acts];
      };
    } else if (q.trim()) {
      const scopeWords = M.scopeName(scope, store.groups);
      key = `q|${q.trim()}|${scopeWords}`;
      build = () => [p(`No machines match ‘${q.trim()}’ in ${scopeWords}.`), btn("Clear search", "clearq")];
    } else if (comp.scoped.length && (store.prefs.stat || store.prefs.os.length)) {
      key = "filters";
      build = () => [p("No machines match these filters."), btn("Clear all filters", "clearf")];
    } else {
      const msg =
        scope === "fav"
          ? "No favorites yet. Use ⋯ › Add to Favorites, or the star on a machine."
          : scope === "recent"
            ? "Nothing here yet. Machines you connect to appear here, newest first."
            : scope === "online"
              ? "No machines are online right now. Offline machines are under All, with Wake."
              : `No machines in ${M.scopeName(scope, store.groups, true)} yet. Use ⋯ › Groups on a machine to add it.`;
      key = `scope|${msg}`;
      build = () => [p(msg)];
    }
    if (emptyBox.dataset.k !== key) {
      emptyBox.dataset.k = key;
      emptyBox.replaceChildren(...build());
    }
  }

  function renderList(comp: M.Computed) {
    const mode = view();
    const loading = peersState === "loading";
    setAttr(list, "aria-busy", loading ? "true" : null);
    const active = document.activeElement as HTMLElement | null;
    // Focus on an item or inside it (its star or ⋯): an item that goes away hands it on (R-8).
    const owner = active && list.contains(active) ? active.closest<HTMLElement>(".item") : null;
    const hadFocus = !!owner;
    const focusedKey = owner?.dataset.key ?? null;
    const focusedAt = owner ? [...owner.parentElement!.children].filter((x) => x.classList.contains("item")).indexOf(owner) : -1;
    if (!comp.shown.length) {
      // No "No machines yet" before the tailnet has answered (UX-7).
      if (loading && comp.all.length === 0) {
        if (shownMode !== "loading") {
          const l = el("p", "ws-loading", "Looking for machines on your tailnet…");
          list.replaceChildren(l);
          shownMode = "loading";
        }
      } else {
        setEmpty(comp);
        if (shownMode !== "empty") {
          list.replaceChildren(emptyBox);
          shownMode = "empty";
        }
        if (hadFocus) (emptyBox.querySelector("button") as HTMLElement | null)?.focus();
      }
      return;
    }
    const map = maps[mode];
    const box = mode === "grid" ? gridBox : rowsBox;
    if (shownMode !== mode) {
      list.replaceChildren(mode === "grid" ? gridBox : rowsWrap);
      shownMode = mode;
    }
    setAttr(box, "aria-label", M.scopeName(comp.scope, store.groups));
    const now = Date.now();
    const wanted: HTMLElement[] = [];
    const keep = new Set<string>();
    for (const m of comp.shown) {
      let it = map.get(m.key);
      if (!it) {
        it = makeItem(m, mode);
        it.root.dataset.key = m.key;
        map.set(m.key, it);
      }
      keep.add(m.key);
      updateItem(it, m, now);
      wanted.push(it.root);
    }
    for (const [k, it] of map) {
      if (!keep.has(k)) {
        it.root.remove();
        if (!machines.some((m) => m.key === k)) map.delete(k);
      }
    }
    reconcile(box, wanted);
    // Exactly one tab stop: the remembered item, else the first (FR-11).
    if (!focusKey || !keep.has(focusKey)) focusKey = comp.shown[0].key;
    for (const m of comp.shown) {
      const it = map.get(m.key)!;
      const ti = m.key === focusKey ? 0 : -1;
      if (it.root.tabIndex !== ti) it.root.tabIndex = ti;
    }
    // Focus stays on the same machine through a re-render (probe result, reorder).
    if (hadFocus && document.activeElement !== active) {
      const next = comp.shown[Math.min(Math.max(focusedAt, 0), comp.shown.length - 1)].key;
      const back = focusedKey && keep.has(focusedKey) ? map.get(focusedKey)!.root : map.get(next)!.root;
      if (!(focusedKey && keep.has(focusedKey))) {
        focusKey = next;
        for (const it of map.values()) if (it.root.tabIndex !== -1 && it.root !== back) it.root.tabIndex = -1;
        back.tabIndex = 0;
      }
      back.focus({ preventScroll: true });
    }
  }

  // ───────── Actions ─────────

  const machineOf = (key: string | undefined) => machines.find((m) => m.key === key);
  const itemEl = (m: M.Machine) => maps[view()].get(m.key)?.root ?? null;

  function focusItem(key: string, scroll = true) {
    const it = maps[view()].get(key);
    if (!it || !it.root.isConnected) return;
    focusKey = key;
    for (const x of maps[view()].values()) if (x.root.tabIndex !== -1 && x !== it) x.root.tabIndex = -1;
    it.root.tabIndex = 0;
    it.root.focus({ preventScroll: !scroll });
    if (scroll) it.root.scrollIntoView({ block: "nearest" });
  }

  /** Focuses a scope in the sidebar, or the scope button where the sidebar is hidden (phones, < 720 px). */
  function focusScope(scope: string) {
    const b = sideEls.get(scope)?.btn;
    if (b && b.offsetParent) b.focus();
    else $("scope-btn").focus();
  }

  function setScope(scope: string, focusSide = false) {
    noteChange();
    store.prefs.scope = scope;
    focusKey = null;
    savePrefs();
    render();
    announceCount();
    if (focusSide) focusScope(M.effectiveScope(scope, store.groups, tagsKnown()));
  }

  function patch(m: M.Machine, p: Record<string, unknown>) {
    d.patch(m.host, p);
    reread();
  }

  function toggleFav(m: M.Machine) {
    const on = !m.pinned;
    patch(m, M.pinPatch(on));
    render();
    d.toast(on ? `${m.name} added to Favorites.` : `${m.name} removed from Favorites.`);
  }

  function toggleGroup(m: M.Machine, g: M.Group) {
    const on = !m.groups.includes(g.id);
    // From storage as it is now, not this window's copy (R-7).
    patch(m, { groups: M.groupPatch(M.parseHosts(localStorage.getItem(M.HOSTS_KEY)).get(m.host)?.groups, g.id, on) });
    render();
    d.toast(on ? `${m.name} added to ${g.name}.` : `${m.name} removed from ${g.name}.`);
  }

  function copyAddress(m: M.Machine) {
    const a = M.addressOf(m);
    navigator.clipboard.writeText(a).then(
      () => d.toast(`Copied ${a}.`),
      () => d.toast("Couldn't copy the address.", "err"),
    );
  }

  function machineMenu(m: M.Machine, anchor: HTMLElement, fromKeyboard: boolean, at?: { x: number; y: number }) {
    const tab = d.tabState(m.host, m.port);
    const t = targetOf(m);
    const back = itemEl(m) ?? anchor;
    const offline = !M.statusOf(m, probeOf(m)).online;
    const inRecent = M.recentKeys(machines).includes(m.key);
    const items: Item[] = [
      { label: tab ? "Show its tab" : "Connect", def: true, hint: "Enter", act: () => d.connect(t, false) },
      !d.mobile && { label: "Connect in a new window", hint: isMac ? "⌘+Enter" : "Ctrl+Enter", act: () => d.connect(t, true) },
      // Not while that machine is connected here (WI-004).
      tab !== "open" && { label: "Check connection", act: () => d.check(t, back) },
      "-",
      { label: m.pinned ? "Remove from Favorites" : "Add to Favorites", act: () => toggleFav(m) },
      {
        label: "Groups",
        sub: () => [
          ...store.groups.map((g): Item => ({ label: g.name, checked: m.groups.includes(g.id), act: () => toggleGroup(m, g) })),
          store.groups.length ? "-" : null,
          { label: "New group…", act: () => newGroupDialog(m) },
        ],
      },
      { label: "Rename…", act: () => renameDialog(m) },
      { label: "Copy address", act: () => copyAddress(m) },
      "-",
      { label: offline ? "Wake" : "Wake (if it goes to sleep)", act: () => d.wake(t) },
      { label: "Machine settings…", act: () => d.settings(t) },
      inRecent && { label: "Clear from Recent", act: () => clearRecent(m) },
      m.kind === "address" && { label: "Remove machine…", danger: true, act: () => removeDialog(m) },
    ];
    openMenu(anchor, items, { label: m.name, fromKeyboard, back, at });
  }

  function clearRecent(m: M.Machine) {
    noteChange();
    patch(m, M.clearRecentPatch());
    render();
    d.toast(`${m.name} cleared from Recent.`);
  }

  function groupMenu(g: M.Group, anchor: HTMLElement, fromKeyboard: boolean) {
    const entry = sideEls.get(`g:${g.id}`)?.btn ?? anchor;
    openMenu(
      anchor,
      [
        { label: "Rename group…", act: () => renameGroupDialog(g) },
        { label: "Delete group…", danger: true, act: () => deleteGroupDialog(g) },
      ],
      { label: g.name, fromKeyboard, back: entry },
    );
  }

  function scopeMenu(fromKeyboard: boolean) {
    const c = ctx();
    const it = (sc: string, dot?: number): Item => ({
      label: M.scopeName(sc, store.groups, true),
      hint: String(M.scopeCount(machines, sc, c)),
      checked: last?.scope === sc,
      dot,
      act: () => setScope(sc),
    });
    const tags = tagsKnown() ?? [];
    openMenu(
      $("scope-btn"),
      [
        it("all"),
        it("fav"),
        it("recent"),
        it("online"),
        "-",
        ...store.groups.map((g) => it(`g:${g.id}`, g.color)),
        "-",
        ...tags.map((t) => it(`t:${t}`)),
      ],
      { label: "Show", fromKeyboard },
    );
  }

  // ── The #ask dialog: one or two fields, or a confirm (UX-1, UX-2) ──
  type Field = { label: string; value?: string; placeholder?: string; hint?: string; maxLength?: number };
  type AskOpts = {
    title: string;
    text?: string;
    fields?: Field[];
    ok: string;
    danger?: boolean;
    /** Cancel has the focus (destructive confirmations). */
    safe?: boolean;
    /** Field 0 empty disables OK. */
    needsFirst?: boolean;
    /** Returns an error for field 0 (shown inline, focus stays) or "" to go on. */
    check?: (values: string[]) => string;
    /** Runs after the dialog has closed, so it can move the focus (UX-6). */
    act: (values: string[]) => void;
    /** Focus after closing without an action, else the item the dialog came from. */
    back?: HTMLElement | null;
  };
  const ask = $<HTMLDialogElement>("ask");
  const askForm = $<HTMLFormElement>("ask-form");
  const askOk = $<HTMLButtonElement>("ask-ok");
  const askInputs = [$<HTMLInputElement>("ask-i1"), $<HTMLInputElement>("ask-i2")];
  let asking: AskOpts | null = null;
  let askBack: HTMLElement | null = null;

  function openAsk(o: AskOpts) {
    asking = o;
    askBack = o.back ?? (document.activeElement as HTMLElement | null);
    setText($("ask-title"), o.title);
    setText($("ask-text"), o.text ?? "");
    $("ask-text").classList.toggle("hidden", !o.text);
    setAttr(ask, "aria-describedby", o.text ? "ask-text" : null);
    const fields = o.fields ?? [];
    askInputs.forEach((inp, i) => {
      const f = fields[i];
      $(`ask-f${i + 1}`).classList.toggle("hidden", !f);
      setText($(`ask-l${i + 1}`), f?.label ?? "");
      inp.value = f?.value ?? "";
      inp.placeholder = f?.placeholder ?? "";
      if (f?.maxLength) inp.maxLength = f.maxLength;
      else inp.removeAttribute("maxlength");
      setText($(`ask-h${i + 1}`), f?.hint ?? "");
      $(`ask-h${i + 1}`).classList.toggle("hidden", !f?.hint);
    });
    askError("");
    setText(askOk, o.ok);
    askOk.className = `btn ${o.danger ? "danger" : "primary"}`;
    syncAskOk();
    ask.showModal();
    if (fields.length) {
      askInputs[0].focus();
      askInputs[0].select();
    } else (o.safe ? $("ask-cancel") : askOk).focus();
  }
  function askError(msg: string) {
    setText($("ask-e1"), msg);
    $("ask-e1").classList.toggle("hidden", !msg);
    setAttr(askInputs[0], "aria-invalid", msg ? "true" : null);
  }
  function syncAskOk() {
    askOk.disabled = !!asking?.needsFirst && !askInputs[0].value.trim();
  }
  askInputs[0].addEventListener("input", () => {
    askError("");
    syncAskOk();
  });
  askForm.addEventListener("submit", (e) => {
    e.preventDefault();
    if (!asking || askOk.disabled) return;
    const o = asking;
    const values = askInputs.map((i) => i.value);
    const err = o.check?.(values) ?? "";
    if (err) {
      askError(err);
      askInputs[0].focus();
      return;
    }
    asking = null;
    askBack = null; // the action decides where focus goes
    ask.close();
    o.act(values);
  });
  $("ask-cancel").addEventListener("click", () => ask.close());
  ask.addEventListener("close", () => {
    asking = null;
    if (askBack?.isConnected) askBack.focus();
    askBack = null;
  });

  function itemOrFallback(m: M.Machine) {
    return itemEl(m);
  }

  function newGroupDialog(m?: M.Machine) {
    const back = m ? itemOrFallback(m) : $("g-new");
    openAsk({
      title: "New group",
      text: m ? `${m.name} will be added to it.` : undefined,
      fields: [{ label: "Name", placeholder: "e.g. Office", maxLength: M.GROUP_NAME_MAX }],
      ok: "Create",
      needsFirst: true,
      back,
      check: ([name]) => {
        const g = M.newGroup(freshGroups(), name);
        return typeof g === "string" ? g : "";
      },
      act: ([name]) => {
        const gs = freshGroups();
        const g = M.newGroup(gs, name);
        if (typeof g === "string") return;
        saveGroups([...gs, g]);
        if (m) d.patch(m.host, { groups: M.groupPatch(M.parseHosts(localStorage.getItem(M.HOSTS_KEY)).get(m.host)?.groups, g.id, true) });
        reread();
        render();
        d.toast(`Created the group ${g.name}.`);
        if (m) focusItem(m.key, false);
        else focusScope(`g:${g.id}`);
      },
    });
  }

  function renameDialog(m: M.Machine) {
    const fallback = m.kind === "peer" ? m.peerName : M.addressOf(m);
    openAsk({
      title: `Rename ${m.name}`,
      fields: [{ label: "Name", value: m.label || m.name, hint: `Leave empty to use ${fallback}.`, maxLength: M.TEXT_MAX }],
      ok: "Save",
      back: itemEl(m),
      act: ([name]) => {
        patch(m, M.renamePatch(name));
        render();
        focusItem(m.key, false);
      },
    });
  }

  function removeDialog(m: M.Machine) {
    const kept = d.savePasswords ? ` Any password saved for it stays in ${d.secretStore}.` : "";
    openAsk({
      title: `Remove ${m.name}?`,
      text: `It leaves your machine list. Its name, username and settings stay on this device, so adding ${M.addressOf(m)} again brings them back.${kept}`,
      ok: "Remove",
      danger: true,
      safe: true,
      back: itemEl(m),
      act: () => {
        // Next item, else the previous, else the empty state's first button (UX-6).
        const shown = last?.shown ?? [];
        const i = shown.findIndex((x) => x.key === m.key);
        const next = shown[i + 1] ?? shown[i - 1];
        d.forget(m.host);
        reread();
        render();
        // Only the toast is spoken: a count here would be replaced by it at once (UX verify 5).
        d.toast(`Removed ${m.name}.`);
        if (next) focusItem(next.key, false);
        else (list.querySelector("button") as HTMLElement | null)?.focus();
      },
    });
  }

  function renameGroupDialog(g: M.Group) {
    openAsk({
      title: "Rename group",
      fields: [{ label: "Name", value: g.name, maxLength: M.GROUP_NAME_MAX }],
      ok: "Save",
      needsFirst: true,
      back: sideEls.get(`g:${g.id}`)?.btn,
      check: ([name]) => M.groupNameError(freshGroups(), name, g.id),
      act: ([name]) => {
        const gs = freshGroups();
        saveGroups(gs.map((x) => (x.id === g.id ? { ...x, name: name.trim() } : x)));
        reread();
        render();
        focusScope(`g:${g.id}`);
      },
    });
  }

  function deleteGroupDialog(g: M.Group) {
    const k = machines.filter((m) => m.groups.includes(g.id)).length;
    openAsk({
      title: `Delete the group ${g.name}?`,
      text: k
        ? k === 1
          ? "Its 1 machine stays in your list; only the group goes."
          : `Its ${k} machines stay in your list; only the group goes.`
        : "No machines are in it; only the group goes.",
      ok: "Delete group",
      danger: true,
      safe: true,
      back: sideEls.get(`g:${g.id}`)?.btn,
      act: () => {
        for (const [host, p] of M.removeGroupPatches(M.parseHosts(localStorage.getItem(M.HOSTS_KEY)), g.id)) d.patch(host, p);
        saveGroups(freshGroups().filter((x) => x.id !== g.id));
        reread();
        const wasScope = store.prefs.scope === `g:${g.id}`;
        if (wasScope) setScope("all", true);
        else {
          render();
          focusScope(store.prefs.scope);
        }
        d.toast(`Deleted the group ${g.name}.`);
      },
    });
  }

  /** Add machine (D1, UX-2): adds to the list and probes it; never connects. */
  function addMachine() {
    openAsk({
      title: "Add machine",
      text: "Glance checks the address and adds the machine to your list.",
      fields: [
        { label: "Address", placeholder: "hostname, MagicDNS name or IP (optionally :port)", maxLength: 300 },
        { label: "Name (optional)", placeholder: "Shown instead of the address", maxLength: M.TEXT_MAX },
      ],
      ok: "Add",
      needsFirst: true,
      check: ([addr]) => {
        const a = M.parseAddress(addr);
        if (!a) return "Enter a hostname, MagicDNS name or IP address, optionally with :port.";
        return M.addError(machines, a.host, a.port);
      },
      act: ([addr, name]) => {
        const a = M.parseAddress(addr);
        if (!a) return;
        const existing = M.findExisting(machines, a.host);
        if (existing) {
          reveal(existing.key);
          d.toast(`${existing.name} is already in your list.`);
          return;
        }
        // A machine removed earlier comes back with its label, username and settings (UX-2).
        const p: Record<string, unknown> = { saved: true, port: a.port };
        if (name.trim()) p.label = name.trim();
        d.patch(a.host, p);
        reread();
        const m = machines.find((x) => x.key === a.host);
        if (m) {
          probes.set(M.probeKey(m.host, m.port), "checking");
          queue.request(m.host, m.port);
          reveal(m.key);
          d.toast(`Added ${m.name}.`);
        }
      },
    });
  }

  /** Shows `key` (switching to All and clearing search and filters if it's hidden) and focuses it. */
  function reveal(key: string) {
    render();
    if (!last?.shown.some((m) => m.key === key)) {
      noteChange();
      store.prefs.scope = "all";
      store.prefs.stat = "";
      store.prefs.os = [];
      q = "";
      search.value = "";
      savePrefs();
      render();
      announceCount();
    }
    focusItem(key);
  }

  // ── Filters ──
  function chip(k: string) {
    noteChange();
    const p = store.prefs;
    if (k === "clear") {
      p.stat = "";
      p.os = [];
    } else if (k.startsWith("stat:")) {
      const v = k.slice(5) as M.Stat;
      p.stat = v === "" || p.stat === v ? "" : v;
    } else if (k.startsWith("os:")) {
      const o = k.slice(3) as M.OsCat;
      p.os = p.os.includes(o) ? p.os.filter((x) => x !== o) : M.OS_CATS.filter((x) => x === o || p.os.includes(x));
    }
    savePrefs();
    render();
    announceCount();
  }

  function setView(v: M.View) {
    if (compact) store.prefs.viewPhone = v;
    else store.prefs.viewDesktop = v;
    savePrefs();
    render();
  }

  // ───────── Events ─────────

  // The list: one listener per event, never per item.
  list.addEventListener("click", (e) => {
    const t = e.target as HTMLElement;
    const a = t.closest<HTMLElement>("[data-act]");
    const itemRoot = t.closest<HTMLElement>(".item");
    if (!itemRoot) {
      if (a?.dataset.act === "add") addMachine();
      else if (a?.dataset.act === "clearq") {
        noteChange();
        q = search.value = "";
        render();
        announceCount();
        search.focus();
      } else if (a?.dataset.act === "clearf") {
        chip("clear");
        // The button is gone with the empty state: focus goes to the first machine (UX verify 4).
        const first = last?.shown[0];
        if (first) focusItem(first.key, false);
        else (list.querySelector("button") as HTMLElement | null)?.focus();
      }
      // "guide" is a data-guide button handled by main.ts.
      return;
    }
    const m = machineOf(itemRoot.dataset.key);
    if (!m) return;
    focusKey = m.key;
    if (!a) {
      d.connect(targetOf(m), (e.ctrlKey || e.metaKey) && !d.mobile);
      return;
    }
    if (a.dataset.act === "fav") toggleFav(m);
    else if (a.dataset.act === "menu") machineMenu(m, a, e.detail === 0);
    else if (a.dataset.act === "wake") d.wake(targetOf(m));
  });
  list.addEventListener("auxclick", (e) => {
    const itemRoot = (e.target as HTMLElement).closest<HTMLElement>(".item");
    if (!itemRoot || e.button !== 1 || d.mobile || (e.target as HTMLElement).closest("[data-act]")) return;
    e.preventDefault();
    const m = machineOf(itemRoot.dataset.key);
    if (m) d.connect(targetOf(m), true);
  });
  list.addEventListener("mousedown", (e) => {
    // No autoscroll on middle-click.
    if (e.button === 1 && (e.target as HTMLElement).closest(".item")) e.preventDefault();
  });
  list.addEventListener("contextmenu", (e) => {
    const itemRoot = (e.target as HTMLElement).closest<HTMLElement>(".item");
    if (!itemRoot) return;
    e.preventDefault();
    if (anyMenuOpen()) return; // the Menu key's keydown already opened it
    const m = machineOf(itemRoot.dataset.key);
    if (!m) return;
    focusItem(m.key, false);
    const more = maps[view()].get(m.key)!.more;
    // A pointer: at the pointer (UX-6); a keyboard's Menu key: at ⋯.
    if (e.button === 2 && (e.clientX || e.clientY)) machineMenu(m, more, false, { x: e.clientX, y: e.clientY });
    else machineMenu(m, more, true);
  });
  list.addEventListener("focusin", (e) => {
    const itemRoot = (e.target as HTMLElement).closest<HTMLElement>(".item");
    if (!itemRoot?.dataset.key) return;
    if (focusKey !== itemRoot.dataset.key) {
      const old = focusKey ? maps[view()].get(focusKey) : null;
      if (old) old.root.tabIndex = -1;
      focusKey = itemRoot.dataset.key;
    }
    itemRoot.tabIndex = 0;
  });
  list.addEventListener("keydown", (e) => {
    const itemRoot = e.target as HTMLElement;
    if (!itemRoot.classList.contains("item")) return;
    const m = machineOf(itemRoot.dataset.key);
    const shown = last?.shown ?? [];
    const i = shown.findIndex((x) => x.key === itemRoot.dataset.key);
    if (!m || i < 0) return;
    const n = shown.length;
    const grid = view() === "grid";
    let j: number | null = null;
    if (e.key === "Enter") {
      e.preventDefault();
      d.connect(targetOf(m), (e.ctrlKey || e.metaKey) && !d.mobile);
      return;
    }
    if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
      e.preventDefault();
      machineMenu(m, maps[view()].get(m.key)!.more, true);
      return;
    }
    if (e.key === "Home") j = 0;
    else if (e.key === "End") j = n - 1;
    else if (grid && (e.key === "ArrowRight" || e.key === "ArrowLeft")) j = Math.max(0, Math.min(n - 1, i + (e.key === "ArrowRight" ? 1 : -1)));
    else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      const down = e.key === "ArrowDown";
      if (!grid) j = Math.max(0, Math.min(n - 1, i + (down ? 1 : -1)));
      else {
        // Columns, measured once per key press from the first row (UX-6: partial last row).
        const roots = shown.map((x) => maps.grid.get(x.key)!.root);
        const top = roots[0].offsetTop;
        let cols = 1;
        while (cols < roots.length && roots[cols].offsetTop === top) cols++;
        const row = Math.floor(i / cols);
        const lastRow = Math.floor((n - 1) / cols);
        if (down) j = row === lastRow ? i : Math.min(i + cols, n - 1);
        else j = row === 0 ? i : i - cols;
      }
    } else return;
    e.preventDefault();
    if (j !== null && j !== i) focusItem(shown[j].key);
  });

  // The sidebar: scopes, group ⋯ and +.
  side.addEventListener("click", (e) => {
    const t = e.target as HTMLElement;
    const a = t.closest<HTMLElement>("[data-act]");
    if (a?.dataset.act === "new-group") return newGroupDialog();
    const entry = [...sideEls.values()].find((s) => s.wrap.contains(t));
    if (!entry) return;
    if (a?.dataset.act === "group-menu") {
      const g = store.groups.find((x) => `g:${x.id}` === entry.scope);
      if (g) groupMenu(g, a, e.detail === 0);
      return;
    }
    if (entry.btn.contains(t)) setScope(entry.scope);
  });
  side.addEventListener("keydown", (e) => {
    const t = e.target as HTMLElement;
    if (!t.classList.contains("sc")) return;
    const all = [...side.querySelectorAll<HTMLButtonElement>(".sc")];
    const i = all.indexOf(t as HTMLButtonElement);
    let j: number | null = null;
    if (e.key === "ArrowDown") j = Math.min(i + 1, all.length - 1);
    else if (e.key === "ArrowUp") j = Math.max(i - 1, 0);
    else if (e.key === "Home") j = 0;
    else if (e.key === "End") j = all.length - 1;
    else if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
      const entry = [...sideEls.values()].find((s) => s.btn === t);
      const g = entry && store.groups.find((x) => `g:${x.id}` === entry.scope);
      if (g && entry?.more) {
        e.preventDefault();
        groupMenu(g, entry.more, true);
      }
      return;
    } else return;
    e.preventDefault();
    for (const b of all) b.tabIndex = -1;
    all[j].tabIndex = 0;
    all[j].focus();
  });

  // Toolbar.
  sortSel.addEventListener("change", () => {
    store.prefs.sort = sortSel.value as M.Sort;
    savePrefs();
    render();
  });
  $("v-grid").addEventListener("click", () => setView("grid"));
  $("v-list").addEventListener("click", () => setView("list"));
  $("add-btn").addEventListener("click", addMachine);
  $("scope-btn").addEventListener("click", (e) => scopeMenu(e.detail === 0));
  document.addEventListener("click", (e) => {
    const c = (e.target as HTMLElement).closest<HTMLElement>("[data-chip]");
    if (c && !c.closest("#filters")) chip(c.dataset.chip!);
  });

  // Phone filters sheet (FR-14).
  const sheet = $<HTMLDialogElement>("filters");
  const shSort = $<HTMLSelectElement>("sh-sort");
  $("filt-btn").addEventListener("click", () => {
    shSort.value = store.prefs.sort;
    sheet.showModal();
    sheet.querySelector<HTMLElement>("[data-chip]")?.focus();
  });
  sheet.addEventListener("click", (e) => {
    const c = (e.target as HTMLElement).closest<HTMLElement>("[data-chip]");
    if (c) chip(c.dataset.chip!);
    if (e.target === sheet) sheet.close();
  });
  shSort.addEventListener("change", () => {
    store.prefs.sort = shSort.value as M.Sort;
    savePrefs();
    render();
  });
  $("sh-clear").addEventListener("click", () => chip("clear"));
  $("sh-done").addEventListener("click", () => sheet.close());
  sheet.addEventListener("close", () => $("filt-btn").focus());

  // Search (FR-9): renders on the next frame; announced 500 ms after the last key (UX-9).
  search.addEventListener("input", () => {
    noteChange();
    q = search.value;
    schedule();
    clearTimeout(searchTimer);
    searchTimer = window.setTimeout(announceCount, 500);
  });
  search.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && search.value) {
      e.preventDefault();
      e.stopPropagation();
      noteChange();
      q = search.value = "";
      render();
      announceCount();
    } else if (e.key === "ArrowDown" && last?.shown.length) {
      e.preventDefault();
      render();
      focusItem(focusKey ?? last.shown[0].key);
    }
  });
  // `/` (outside fields) and Ctrl/⌘+F focus search, only while the machine list shows.
  document.addEventListener("keydown", (e) => {
    if (!d.homeShown() || document.querySelector("dialog[open]") || anyMenuOpen()) return;
    const tag = (document.activeElement as HTMLElement | null)?.tagName ?? "";
    const inField = /^(INPUT|SELECT|TEXTAREA)$/.test(tag);
    const ctrlF = (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "f";
    if ((e.key === "/" && !inField && !e.ctrlKey && !e.metaKey && !e.altKey) || ctrlF) {
      e.preventDefault();
      search.focus();
      search.select();
    }
  });

  // App menu (static markup, UX-4).
  initAppMenu($("app-menu-btn"), $("app-menu"));
  $("app-menu").addEventListener("click", (e) => {
    const a = (e.target as HTMLElement).closest<HTMLElement>("[data-app]")?.dataset.app;
    if (a === "add") addMachine();
    else if (a === "refresh") void refresh(true);
    else if (a === "window") d.newWindow();
    else if (a === "shortcuts") d.shortcuts();
  });

  // Other windows (FR-17): any of the three keys reloads the model.
  window.addEventListener("storage", (e) => {
    // This window keeps its own scope, filters, sort and view (R-3); only new machines are probed.
    if (e.key === null || e.key === M.HOSTS_KEY || e.key === M.GROUPS_KEY) {
      reread();
      probeAll(false, true);
      render();
    }
  });

  // Phone layout below 720 px or on a phone (FR-14).
  const narrow = matchMedia("(max-width: 719px)");
  const syncCompact = () => {
    const c = d.mobile || narrow.matches;
    if (c === compact) return;
    compact = c;
    document.documentElement.classList.toggle("compact", c);
    closeMenus(false);
    render();
  };
  narrow.addEventListener("change", syncCompact);
  window.addEventListener("resize", syncCompact); // also when a "change" isn't delivered (emulated sizes)
  compact = !(d.mobile || narrow.matches);
  syncCompact();

  // Status refresh every 60 s while the list is on show (FR-16); nothing announced.
  window.setInterval(() => {
    if (refreshing || !d.homeShown() || document.visibilityState !== "visible") return;
    void refresh(false);
  }, 60_000);

  async function refresh(byPerson: boolean) {
    if (refreshing) return refreshing;
    if (byPerson) {
      // Every probed machine reads "Checking…" until it answers again (UX-7).
      queue.reset();
      for (const k of probes.keys()) probes.set(k, "checking");
      render();
    }
    refreshing = (async () => {
      await loadPeers();
      probeAll(byPerson);
      render();
      if (byPerson) d.announce("Machines refreshed.");
    })().finally(() => (refreshing = null));
    return refreshing;
  }

  // ───────── Boot ─────────
  remerge();
  render(); // address machines at once; the tailnet follows (UX-7)
  probeAll(false);
  void refresh(false);

  return {
    peers: () => peers ?? [],
    reload() {
      reread();
      probeAll(false, true); // a port changed in Machine settings is checked at once (R-4)
      render();
    },
    render: schedule,
    refresh,
    shown() {
      render();
      if (!refreshing) probeAll(false);
    },
    itemFor(host, port) {
      const m = machines.find((x) => x.host === host && x.port === port);
      return m ? itemEl(m) : null;
    },
    addMachine,
  };
}
