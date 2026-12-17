// The machines workspace's model (WI-005, 02-design.md, ADR-005): no DOM, no imports, only
// erasable TypeScript, so `node --experimental-strip-types --test scripts/machines.test.mjs`
// loads it as is. It merges tailnet peers and `glance.hosts` into one list, works out Recent,
// scopes, filters, search, sort, counts and status words, validates `glance.groups` and
// `glance.workspace`, and runs probes at most 8 at a time.
//
// Stored data is only ever read here; nothing writes on load (FR-17, SEC-3). Every write is a
// patch that `main.ts` hands to `prefs.set`, which reads fresh and spreads.

// ───────── Types ─────────

/** One tailnet peer as `list_peers` replies (tags with their `tag:` prefix). */
export type Peer = { name: string; dnsName: string; ip: string; os: string; online: boolean; tags?: string[] };

/** The fields the workspace reads from one `glance.hosts` entry, each only if well-typed. */
export type HostInfo = {
  label?: string;
  username?: string;
  port?: number;
  os?: string;
  saved?: boolean;
  used?: number;
  pinned?: boolean;
  groups?: string[];
};

export type Kind = "peer" | "address";

export type Machine = {
  /** Peer: its IP. Address machine: its stored host. Also the `glance.hosts` key. */
  key: string;
  /** What a connection uses (never the DNS name or the shown name, SEC-4). */
  host: string;
  port: number;
  kind: Kind;
  /** The stored label, else the peer's live name, else the host. */
  name: string;
  /** The stored label ("" when none). */
  label: string;
  /** A peer's live name from Tailscale ("" for an address machine). */
  peerName: string;
  dnsName: string;
  os: string;
  /** A peer's online flag from Tailscale; false for an address machine (its probe decides). */
  online: boolean;
  /** Tags without the `tag:` prefix (display only, never access). */
  tags: string[];
  pinned: boolean;
  groups: string[];
  used: number | null;
};

export type Group = { id: string; name: string; color: number; order: number };

export type View = "grid" | "list";
export type Sort = "smart" | "name" | "used" | "status";
export type Stat = "" | "online" | "vnc";
export type OsCat = "macOS" | "Windows" | "Linux" | "Other";

export type WsPrefs = {
  viewDesktop: View;
  viewPhone: View;
  sort: Sort;
  /** "all" | "fav" | "recent" | "online" | "g:<id>" | "t:<tag>" */
  scope: string;
  stat: Stat;
  os: OsCat[];
};

/** A probe's answer for one host:port: in flight, true / false, or not asked yet. */
export type Probe = boolean | "checking" | undefined;

/** A machine's tab in this window, as `main.ts` sees it (FR-16). */
export type TabState = "open" | "reconnecting" | "check" | "disconnected" | null;

// ───────── Limits and patterns ─────────

export const RECENT_MAX = 8;
export const GROUPS_MAX = 50;
export const GROUP_NAME_MAX = 40;
export const TEXT_MAX = 255;
export const PROBE_LIMIT = 8;
export const GROUP_ID_RE = /^g[0-9a-z]{1,12}$/;
const TAG_RE = /^tag:[A-Za-z0-9-]{1,63}$/;
const CONTROL_RE = /[\u0000-\u001f\u007f-\u009f]/;
export const OS_CATS: OsCat[] = ["macOS", "Windows", "Linux", "Other"];
const VIEWS: View[] = ["grid", "list"];
const SORTS: Sort[] = ["smart", "name", "used", "status"];
const STATS: Stat[] = ["", "online", "vnc"];

export const DEFAULT_PREFS: WsPrefs = {
  viewDesktop: "grid",
  viewPhone: "list",
  sort: "smart",
  scope: "all",
  stat: "",
  os: [],
};

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);
const str = (v: unknown, max = TEXT_MAX): string | undefined => (typeof v === "string" && v.length <= max ? v : undefined);
export const validPort = (p: unknown): p is number => typeof p === "number" && Number.isInteger(p) && p >= 1 && p <= 65535;

// ───────── Reading glance.hosts (never written here) ─────────

/**
 * `glance.hosts` as the workspace reads it: a non-object root or entry counts as absent, and each
 * field is taken only if well-typed (F-3). Keys go into a Map, so `__proto__` is just a key.
 */
export function readHosts(raw: unknown): Map<string, HostInfo> {
  const out = new Map<string, HostInfo>();
  if (!isObj(raw)) return out;
  for (const host of Object.keys(raw)) {
    const e = raw[host];
    if (!host || host.length > TEXT_MAX || !isObj(e)) continue;
    const h: HostInfo = {};
    const label = str(e.label);
    if (label !== undefined && label.trim()) h.label = label;
    const username = str(e.username);
    if (username !== undefined) h.username = username;
    if (validPort(e.port)) h.port = e.port;
    const os = str(e.os);
    if (os) h.os = os;
    if (e.saved === true) h.saved = true;
    if (typeof e.used === "number" && Number.isFinite(e.used)) h.used = e.used;
    if (e.pinned === true) h.pinned = true;
    if (Array.isArray(e.groups)) {
      const g = e.groups.filter((x): x is string => typeof x === "string" && GROUP_ID_RE.test(x));
      if (g.length) h.groups = [...new Set(g)];
    }
    out.set(host, h);
  }
  return out;
}

/** Parses the stored JSON text; bad JSON is an empty store (and nothing is written). */
export function parseHosts(text: string | null): Map<string, HostInfo> {
  if (!text) return new Map();
  try {
    return readHosts(JSON.parse(text));
  } catch {
    return new Map();
  }
}

/** What the workspace reads from localStorage (only `getItem`: loading never writes). */
/** Storage as the app has it (localStorage): loading may read only, and the tests count writes (R-6). */
export type Store = { getItem(key: string): string | null; setItem(key: string, value: string): void; removeItem(key: string): void };

export const HOSTS_KEY = "glance.hosts";
export const GROUPS_KEY = "glance.groups";
export const WORKSPACE_KEY = "glance.workspace";

export function loadStore(s: Store): { hosts: Map<string, HostInfo>; groups: Group[]; prefs: WsPrefs } {
  return { hosts: parseHosts(s.getItem(HOSTS_KEY)), groups: parseGroups(s.getItem(GROUPS_KEY)), prefs: parseWorkspace(s.getItem(WORKSPACE_KEY)) };
}

/**
 * The `glance.hosts` root as `prefs` writes it: a non-object root counts as empty. Each patch is
 * spread over the entry (unknown fields kept; `undefined` drops a field from the JSON). The host
 * is set as an own property, so even "__proto__" is only a key.
 */
export function rootOf(raw: unknown): Record<string, unknown> {
  return isObj(raw) ? raw : {};
}
export function applyPatch(root: Record<string, unknown>, host: string, patch: Record<string, unknown>): Record<string, unknown> {
  const cur = Object.prototype.hasOwnProperty.call(root, host) && isObj(root[host]) ? (root[host] as Record<string, unknown>) : {};
  Object.defineProperty(root, host, { value: { ...cur, ...patch }, enumerable: true, writable: true, configurable: true });
  return root;
}

/** Per-action patches (FR-3, FR-4, FR-12): each touches only its own field (SEC-4). */
export const pinPatch = (on: boolean) => ({ pinned: on ? true : undefined });
export const renamePatch = (name: string) => ({ label: name.trim() ? name.trim() : undefined });
export const clearRecentPatch = () => ({ used: undefined });
export const removePatch = () => ({ saved: false });

/** A peer reply, defensively: anything malformed is dropped. Tags lose their `tag:` prefix. */
export function readPeers(raw: unknown): Peer[] {
  if (!Array.isArray(raw)) return [];
  const seen = new Set<string>();
  const out: Peer[] = [];
  for (const p of raw) {
    if (!isObj(p)) continue;
    const ip = str(p.ip, 64);
    if (!ip || seen.has(ip)) continue;
    seen.add(ip);
    const tags = Array.isArray(p.tags) ? p.tags.filter((t): t is string => typeof t === "string" && TAG_RE.test(t)) : [];
    out.push({
      ip,
      name: str(p.name) || ip,
      dnsName: str(p.dnsName) ?? "",
      os: str(p.os) ?? "",
      online: p.online === true,
      tags: [...new Set(tags.map((t) => t.slice(4)))].sort(),
    });
  }
  return out;
}

// ───────── Merge (FR-1) ─────────

/**
 * One machine per key. Peers are keyed by IP and take their prefs from the entry with that host;
 * every other saved entry is an address machine. With no peer list (`null`: list_peers failed,
 * or a phone), every saved entry is an address machine.
 */
export function merge(peers: Peer[] | null, hosts: Map<string, HostInfo>): Machine[] {
  const out: Machine[] = [];
  const ips = new Set<string>();
  for (const p of peers ?? []) {
    ips.add(p.ip);
    const h = hosts.get(p.ip) ?? {};
    out.push({
      key: p.ip,
      host: p.ip,
      port: h.port ?? 5900,
      kind: "peer",
      name: h.label || p.name,
      label: h.label ?? "",
      peerName: p.name,
      dnsName: p.dnsName,
      os: p.os,
      online: p.online,
      tags: p.tags ?? [],
      pinned: h.pinned === true,
      groups: h.groups ?? [],
      used: h.used ?? null,
    });
  }
  for (const [host, h] of hosts) {
    if (!h.saved || ips.has(host)) continue;
    out.push({
      key: host,
      host,
      port: h.port ?? 5900,
      kind: "address",
      name: h.label || host,
      label: h.label ?? "",
      peerName: "",
      dnsName: "",
      os: h.os ?? "",
      online: false,
      tags: [],
      pinned: h.pinned === true,
      groups: h.groups ?? [],
      used: h.used ?? null,
    });
  }
  return out;
}

/** A peer whose stored label isn't its live name: the live name must show too (F-5, SEC-5). */
export const liveNameDiffers = (m: Machine) => m.kind === "peer" && m.label !== "" && m.label !== m.peerName;

/** What "Copy address" copies and the item shows: the IP, or the host with `:port` if not 5900. */
export const addressOf = (m: Machine) => (m.port === 5900 ? m.host : m.host.includes(":") ? `[${m.host}]:${m.port}` : `${m.host}:${m.port}`);

/** The probe map's key. */
export const probeKey = (host: string, port: number) => `${host}:${port}`;

// ───────── OS words ─────────

export function osLabel(os: string): string {
  const o = os.toLowerCase();
  if (o === "macos") return "macOS";
  if (o === "windows") return "Windows";
  if (o === "linux") return "Linux";
  if (o === "ios") return "iOS";
  if (o === "android") return "Android";
  if (o === "freebsd") return "FreeBSD";
  return os;
}

export function osCat(m: Machine): OsCat {
  const o = m.os.toLowerCase();
  if (o === "macos") return "macOS";
  if (o === "windows") return "Windows";
  if (o === "linux") return "Linux";
  return "Other";
}

// ───────── Status (decision 2) ─────────

export type Status = { word: string; cls: "on" | "chk" | "off"; online: boolean; vnc: boolean };

export function statusOf(m: Machine, p: Probe): Status {
  if (m.kind === "peer" && !m.online) return { word: "Offline", cls: "off", online: false, vnc: false };
  if (p === true) return { word: "Screen sharing", cls: "on", online: true, vnc: true };
  if (p === false) return m.kind === "peer" ? { word: "No screen sharing", cls: "on", online: true, vnc: false } : { word: "Not answering", cls: "off", online: false, vnc: false };
  // In flight or not asked yet. A peer is known to be online; an address machine isn't yet.
  return { word: "Checking…", cls: "chk", online: m.kind === "peer", vnc: false };
}

/** Sorting rank: 0 online and sharing, 1 online, 2 offline / not answering. */
const rank = (s: Status) => (s.vnc ? 0 : s.online ? 1 : 2);

// ───────── Recent, scopes, filters, search, sort, counts ─────────

/** The 8 most recently used machines, newest first (FR-4). */
export function recentKeys(ms: Machine[]): string[] {
  return ms
    .filter((m) => m.used !== null)
    .sort((a, b) => (b.used as number) - (a.used as number) || byName(a, b))
    .slice(0, RECENT_MAX)
    .map((m) => m.key);
}

export type Ctx = { probe: (m: Machine) => Probe; recent: string[]; groups: Group[] };

export function inScope(m: Machine, scope: string, ctx: Ctx): boolean {
  if (scope === "all") return true;
  if (scope === "fav") return m.pinned;
  if (scope === "recent") return ctx.recent.includes(m.key);
  if (scope === "online") return statusOf(m, ctx.probe(m)).online;
  if (scope.startsWith("g:")) return m.groups.includes(scope.slice(2));
  if (scope.startsWith("t:")) return m.tags.includes(scope.slice(2));
  return false;
}

/** Tags present on any machine, sorted. */
export const allTags = (ms: Machine[]) => [...new Set(ms.flatMap((m) => m.tags))].sort();

/** The scope actually shown: a missing group or tag falls back to All (never written back). */
export function effectiveScope(scope: string, groups: Group[], tags: string[] | null): string {
  if (scope.startsWith("g:")) return groups.some((g) => g.id === scope.slice(2)) ? scope : "all";
  // Before list_peers answers (null) a stored tag scope is kept, so it isn't lost at boot.
  if (scope.startsWith("t:")) return tags === null || tags.includes(scope.slice(2)) ? scope : "all";
  return ["all", "fav", "recent", "online"].includes(scope) ? scope : "all";
}

/** Status and OS filters, ANDed with each other (FR-8). */
export function applyFilters(ms: Machine[], stat: Stat, os: OsCat[], probe: (m: Machine) => Probe): Machine[] {
  return ms.filter((m) => {
    const s = statusOf(m, probe(m));
    if (stat === "online" && !s.online) return false;
    if (stat === "vnc" && !s.vnc) return false;
    if (os.length && !os.includes(osCat(m))) return false;
    return true;
  });
}

/** Search haystack: name, label, live name, address, DNS name, OS, group names, tags (FR-9). */
export function matches(m: Machine, q: string, groups: Group[]): boolean {
  const needle = q.trim().toLowerCase();
  if (!needle) return true;
  const names = m.groups.map((id) => groups.find((g) => g.id === id)?.name ?? "");
  const hay = [m.name, m.label, m.peerName, m.host, addressOf(m), m.dnsName, m.os, osLabel(m.os), m.kind === "address" ? "address" : "", ...names, ...m.tags];
  return hay.some((h) => h.toLowerCase().includes(needle));
}

export const byName = (a: Machine, b: Machine) => a.name.localeCompare(b.name, undefined, { sensitivity: "base" }) || (a.key < b.key ? -1 : a.key > b.key ? 1 : 0);

/** Sort (FR-10). Smart: favorites, sharing, online, offline, then name; in Recent, newest first. */
export function sortMachines(ms: Machine[], sort: Sort, scope: string, probe: (m: Machine) => Probe): Machine[] {
  const v = [...ms];
  const r = (m: Machine) => rank(statusOf(m, probe(m)));
  const used = (a: Machine, b: Machine) => (b.used ?? -Infinity) - (a.used ?? -Infinity) || 0;
  if (sort === "name") v.sort(byName);
  else if (sort === "used" || (sort === "smart" && scope === "recent")) v.sort((a, b) => used(a, b) || byName(a, b));
  else if (sort === "status") v.sort((a, b) => r(a) - r(b) || byName(a, b));
  else v.sort((a, b) => Number(b.pinned) - Number(a.pinned) || r(a) - r(b) || byName(a, b));
  return v;
}

/** How many machines each scope holds (sidebar and phone scope menu). */
export function scopeCount(ms: Machine[], scope: string, ctx: Ctx): number {
  let n = 0;
  for (const m of ms) if (inScope(m, scope, ctx)) n++;
  return n;
}

export type Computed = {
  /** Every machine. */
  all: Machine[];
  scope: string;
  /** In the scope, before filters and search. */
  scoped: Machine[];
  /** Shown, in order. */
  shown: Machine[];
};

/** Everything the view needs for one render. */
export function compute(all: Machine[], prefs: WsPrefs, q: string, ctx: Ctx, tags: string[] | null): Computed {
  const scope = effectiveScope(prefs.scope, ctx.groups, tags);
  const scoped = all.filter((m) => inScope(m, scope, ctx));
  const filtered = applyFilters(scoped, prefs.stat, prefs.os, ctx.probe).filter((m) => matches(m, q, ctx.groups));
  return { all, scope, scoped, shown: sortMachines(filtered, prefs.sort, scope, ctx.probe) };
}

/** "{n} machines", "1 machine", or "{n} of {total}" with filters or search (UX-1). */
export function countText(n: number, total: number): string {
  return n === total ? `${n} machine${n === 1 ? "" : "s"}` : `${n} of ${total}`;
}

/** "Last used": Never, Just now, n min ago, n h ago, Yesterday, n days ago. */
export function ago(used: number | null, now: number): string {
  if (used === null) return "Never";
  const min = (now - used) / 60000;
  if (min < 1) return "Just now";
  if (min < 60) return `${Math.round(min)} min ago`;
  if (min < 1440) return `${Math.round(min / 60)} h ago`;
  if (min < 2880) return "Yesterday";
  return `${Math.round(min / 1440)} days ago`;
}

// ───────── glance.groups and glance.workspace ─────────

/** Validated groups (at most 50), in order; anything malformed gives none (FR-17). */
export function parseGroups(text: string | null): Group[] {
  if (!text) return [];
  let v: unknown;
  try {
    v = JSON.parse(text);
  } catch {
    return [];
  }
  if (!isObj(v) || v.v !== 1 || !Array.isArray(v.groups)) return [];
  const out: Group[] = [];
  const ids = new Set<string>();
  for (const g of v.groups) {
    if (!isObj(g)) continue;
    const id = g.id;
    if (typeof id !== "string" || !GROUP_ID_RE.test(id) || ids.has(id)) continue;
    const name = typeof g.name === "string" ? g.name.trim() : "";
    if (!name || name.length > GROUP_NAME_MAX || CONTROL_RE.test(name)) continue;
    const color = g.color;
    if (typeof color !== "number" || !Number.isInteger(color) || color < 0 || color > 3) continue;
    const order = g.order;
    if (typeof order !== "number" || !Number.isInteger(order)) continue;
    ids.add(id);
    out.push({ id, name, color, order });
    if (out.length >= GROUPS_MAX) break;
  }
  return out.sort((a, b) => a.order - b.order);
}

export const serializeGroups = (gs: Group[]) => JSON.stringify({ v: 1, groups: gs });

/** View, sort, scope and filters; each invalid field falls back to its default (FR-17). */
export function parseWorkspace(text: string | null): WsPrefs {
  const d = { ...DEFAULT_PREFS, os: [] as OsCat[] };
  if (!text) return d;
  let v: unknown;
  try {
    v = JSON.parse(text);
  } catch {
    return d;
  }
  if (!isObj(v) || v.v !== 1) return d;
  const pick = <T>(x: unknown, allowed: T[], def: T): T => (allowed.includes(x as T) ? (x as T) : def);
  const scope = typeof v.scope === "string" && /^(all|fav|recent|online|g:g[0-9a-z]{1,12}|t:[A-Za-z0-9-]{1,63})$/.test(v.scope) ? v.scope : "all";
  const os = Array.isArray(v.os) ? OS_CATS.filter((c) => (v.os as unknown[]).includes(c)) : [];
  return {
    viewDesktop: pick(v.viewDesktop, VIEWS, d.viewDesktop),
    viewPhone: pick(v.viewPhone, VIEWS, d.viewPhone),
    sort: pick(v.sort, SORTS, d.sort),
    scope,
    stat: pick(v.stat, STATS, d.stat),
    os,
  };
}

export const serializeWorkspace = (p: WsPrefs) => JSON.stringify({ v: 1, ...p });

/** A host's groups with `id` turned on or off; undefined when none are left (the field drops). */
export function groupPatch(current: string[] | undefined, id: string, on: boolean): string[] | undefined {
  const g = (current ?? []).filter((x) => x !== id);
  if (on) g.push(id);
  return g.length ? g : undefined;
}

/** Patches that take group `id` off every host holding it (deleting a group keeps machines). */
export function removeGroupPatches(hosts: Map<string, HostInfo>, id: string): [string, { groups: string[] | undefined }][] {
  const out: [string, { groups: string[] | undefined }][] = [];
  for (const [host, h] of hosts) if (h.groups?.includes(id)) out.push([host, { groups: groupPatch(h.groups, id, false) }]);
  return out;
}

/**
 * A new group id, from the clock so a deleted group's id is never given out again: a stale
 * write that still names it can't put a machine into the new group (R-7).
 */
export function nextGroupId(gs: Group[], now = Date.now()): string {
  const taken = new Set(gs.map((g) => g.id));
  for (let n = now; ; n++) {
    const id = `g${n.toString(36)}`;
    if (!taken.has(id)) return id;
  }
}

/** The least used colour, lowest first: the next free one, cycling after four. */
export function nextColor(gs: Group[]): number {
  const uses = [0, 0, 0, 0];
  for (const g of gs) uses[g.color]++;
  return uses.indexOf(Math.min(...uses));
}

/** A new group, or the reason it can't be made. */
export function newGroup(gs: Group[], name: string): Group | string {
  const err = groupNameError(gs, name);
  if (err) return err;
  if (gs.length >= GROUPS_MAX) return `You can have up to ${GROUPS_MAX} groups.`;
  return { id: nextGroupId(gs), name: name.trim(), color: nextColor(gs), order: gs.reduce((a, g) => Math.max(a, g.order + 1), 0) };
}

/** Why a group name can't be used, or "" (UX-1, UX-9: duplicates ignore case). */
export function groupNameError(gs: Group[], name: string, exceptId = ""): string {
  const n = name.trim();
  if (!n) return "Enter a name.";
  if (n.length > GROUP_NAME_MAX) return `Use at most ${GROUP_NAME_MAX} characters.`;
  if (CONTROL_RE.test(n)) return "Use letters, numbers and punctuation only.";
  const dup = gs.find((g) => g.id !== exceptId && g.name.toLowerCase() === n.toLowerCase());
  return dup ? `You already have a group called ${dup.name}.` : "";
}

// ───────── Adding a machine by address (SEC-7, UX-2) ─────────

/**
 * Host rule as in Rust (`lib.rs` forget_server_identity): 1-255 characters, no spaces or
 * controls; also no brackets or slashes, which no host name or address contains.
 */
export function validHost(host: string): boolean {
  return host.length > 0 && host.length <= TEXT_MAX && !/[\s\u0000-\u001f\u007f-\u009f[\]/\\]/.test(host);
}

/** "host", "host:port", "[v6]" or "[v6]:port"; null when the host or port isn't valid. */
export function parseAddress(text: string): { host: string; port: number } | null {
  const s = text.trim();
  if (!s) return null;
  let host = s;
  let port = 5900;
  const v6 = s.match(/^\[([^\]]+)\](?::(\d+))?$/);
  if (v6) {
    host = v6[1];
    if (v6[2] !== undefined) port = Number(v6[2]);
  } else if ((s.match(/:/g) ?? []).length === 1) {
    const [h, p] = s.split(":");
    if (!/^\d{1,5}$/.test(p)) return null;
    host = h;
    port = Number(p);
  }
  if (!validHost(host) || !validPort(port)) return null;
  return { host, port };
}

/** An IPv4 address in Tailscale's 100.64.0.0/10 range (a saved tailnet machine, R-5). */
export function isTailnetIp(host: string): boolean {
  const p = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(host);
  if (!p || p.slice(1).some((x) => Number(x) > 255)) return false;
  return p[1] === "100" && Number(p[2]) >= 64 && Number(p[2]) <= 127;
}

/**
 * The machine an address is already in the list as, if any (UX-2, FR-1): the same host at any
 * port (storage is keyed by host), or a tailnet peer by its IP, MagicDNS name or name (R-9).
 */
export function findExisting(ms: Machine[], host: string): Machine | undefined {
  const h = host.toLowerCase().replace(/\.$/, "");
  return ms.find(
    (m) =>
      m.host.toLowerCase() === h ||
      (m.kind === "peer" && (m.dnsName.toLowerCase().replace(/\.$/, "") === h || m.peerName.toLowerCase() === h)),
  );
}

/**
 * Why an address can't be added, or "": a machine added by address at another port would have
 * its port replaced, since its settings and saved login are kept per host (R-2).
 */
export function addError(ms: Machine[], host: string, port: number): string {
  const m = findExisting(ms, host);
  if (m && m.kind !== "peer" && m.port !== port)
    return `${m.name} is already in your list at port ${m.port}. To use port ${port}, change it in Machine settings.`;
  return "";
}

// ───────── Item words (UX-1, UX-9) ─────────

const TAB_WORDS: Record<Exclude<TabState, null>, string> = {
  open: "open in a tab",
  reconnecting: "reconnecting",
  check: "needs a check",
  disconnected: "tab disconnected",
};

/** "{name}, {OS or 'added by address'}, {status}[, tab][, favorite][, in {groups}]" */
export function itemLabel(m: Machine, status: Status, tab: TabState, groupNames: string[]): string {
  const parts = [m.name];
  if (liveNameDiffers(m)) parts.push(`Tailscale name ${m.peerName}`);
  parts.push(m.kind === "address" ? "added by address" : osLabel(m.os) || "unknown system", status.word);
  if (tab) parts.push(TAB_WORDS[tab]);
  if (m.pinned) parts.push("favorite");
  if (groupNames.length) parts.push(`in ${groupNames.join(", ")}`);
  return parts.join(", ");
}

/** The sub line: [live name ·] address [· OS] (F-5: a peer's live name shows when relabelled). */
export function subText(m: Machine): string {
  const parts: string[] = [];
  if (liveNameDiffers(m)) parts.push(m.peerName);
  parts.push(addressOf(m));
  if (m.kind === "peer" && m.os) parts.push(osLabel(m.os));
  return parts.join(" · ");
}

export function scopeName(scope: string, groups: Group[], short = false): string {
  if (scope === "all") return short ? "All" : "All machines";
  if (scope === "fav") return "Favorites";
  if (scope === "recent") return "Recent";
  if (scope === "online") return "Online";
  if (scope.startsWith("g:")) return groups.find((g) => g.id === scope.slice(2))?.name ?? "";
  if (scope.startsWith("t:")) return (short ? "" : "Tag: ") + scope.slice(2);
  return "";
}

// ───────── Probe queue (NFR-1, SEC-7) ─────────

export type ProbeQueue = {
  /** Asks for a probe of host:port (deduplicated while queued or in flight). */
  request(host: string, port: number): void;
  /** Starts a new generation: queued probes are dropped, older results are ignored. */
  reset(): void;
  /** In flight now (for tests). */
  readonly running: number;
  readonly queued: number;
};

/**
 * At most `limit` probes at once. A probe that rejects counts as false and frees its slot; an
 * invalid port never reaches `run` (F-7). Results from an older generation are dropped.
 */
export function probeQueue(
  run: (host: string, port: number) => Promise<boolean>,
  onResult: (key: string, ok: boolean) => void,
  limit = PROBE_LIMIT,
): ProbeQueue {
  let gen = 0;
  let running = 0;
  const queue: { host: string; port: number; key: string }[] = [];
  const busy = new Set<string>();
  const pump = () => {
    while (running < limit && queue.length) {
      const job = queue.shift()!;
      const my = gen;
      running++;
      let p: Promise<boolean>;
      try {
        p = validPort(job.port) && validHost(job.host) ? Promise.resolve(run(job.host, job.port)) : Promise.resolve(false);
      } catch {
        p = Promise.resolve(false);
      }
      p.then(
        (ok) => ok === true,
        () => false,
      ).then((ok) => {
        running--;
        if (my === gen) {
          busy.delete(job.key);
          onResult(job.key, ok);
        }
        pump();
      });
    }
  };
  return {
    request(host, port) {
      const key = probeKey(host, port);
      if (busy.has(key)) return;
      busy.add(key);
      queue.push({ host, port, key });
      pump();
    },
    reset() {
      gen++;
      queue.length = 0;
      busy.clear();
    },
    get running() {
      return running;
    },
    get queued() {
      return queue.length;
    },
  };
}
