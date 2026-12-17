// Tests for src/machines.ts (npm run test:machines). Node 22+, no dependency: the module is
// erasable TypeScript, loaded with --experimental-strip-types. Machines, names and addresses are
// made up (100.64.0.x for tailnet peers, 192.0.2.x documentation addresses for the rest).
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  readHosts,
  parseHosts,
  readPeers,
  merge,
  loadStore,
  rootOf,
  applyPatch,
  pinPatch,
  renamePatch,
  clearRecentPatch,
  removePatch,
  recentKeys,
  inScope,
  compute,
  applyFilters,
  matches,
  sortMachines,
  statusOf,
  parseGroups,
  parseWorkspace,
  serializeWorkspace,
  groupPatch,
  removeGroupPatches,
  newGroup,
  groupNameError,
  nextGroupId,
  GROUP_ID_RE,
  nextColor,
  parseAddress,
  findExisting,
  addError,
  isTailnetIp,
  effectiveScope,
  liveNameDiffers,
  subText,
  itemLabel,
  countText,
  addressOf,
  probeQueue,
  DEFAULT_PREFS,
} from "../src/machines.ts";

const peer = (ip, name, os = "linux", online = true, tags = []) => ({ ip, name, dnsName: `${name}.example.ts.net`, os, online, tags });
const PEERS = readPeers([
  peer("100.64.0.11", "studio-mac", "macOS", true, ["tag:desk"]),
  peer("100.64.0.23", "lab-pc", "windows", true),
  peer("100.64.0.5", "nas", "linux", false, ["tag:server"]),
]);

/** A glance.hosts as v0.6.0 wrote it: a tailnet machine used before, manual ones, a removed one. */
const V060 = {
  "100.64.0.11": { username: "ana", quality: "balanced", label: "studio-mac", port: 5900, os: "macOS", saved: true, used: 1700000000000, scale: "fit", ctrlIsCmd: true, viewOnly: false, screen: -1 },
  "192.0.2.24": { username: "", quality: "smooth", label: "garage-pc", port: 5900, saved: true, used: 1700000500000, mac: "3C:22:FB:00:00:01", relay: "100.64.0.23" },
  "192.0.2.51": { label: "shop-display", port: 5901, saved: true, used: 1600000000000 },
  "192.0.2.80": { label: "old-frame", saved: false, used: 1500000000000 },
};

/** A Storage stand-in that counts writes. */
function fakeStorage(init) {
  const data = new Map(Object.entries(init));
  let writes = 0;
  return {
    getItem: (k) => (data.has(k) ? data.get(k) : null),
    setItem: (k, v) => {
      writes++;
      data.set(k, String(v));
    },
    removeItem: (k) => {
      writes++;
      data.delete(k);
    },
    get writes() {
      return writes;
    },
    raw: (k) => data.get(k),
  };
}

const noProbe = () => undefined;
const ctxOf = (ms, extra = {}) => ({ probe: noProbe, recent: recentKeys(ms), groups: [], ...extra });

test("merge one list, address marker, peer IP dedupe (FR-1)", () => {
  const hosts = readHosts({ ...V060, "100.64.0.23": { saved: true, used: 5 } });
  const ms = merge(PEERS, hosts);
  // 3 peers + 2 saved manual addresses; the saved peer IPs are not doubled; removed one absent.
  assert.equal(ms.length, 5);
  assert.deepEqual(ms.filter((m) => m.kind === "address").map((m) => m.host).sort(), ["192.0.2.24", "192.0.2.51"]);
  assert.equal(ms.filter((m) => m.host === "100.64.0.23").length, 1);
  const shop = ms.find((m) => m.host === "192.0.2.51");
  assert.equal(addressOf(shop), "192.0.2.51:5901");
  assert.equal(addressOf(ms.find((m) => m.host === "100.64.0.11")), "100.64.0.11");
});

test("merge keys: peer by IP, address by stored host (SEC-4)", () => {
  const ms = merge(PEERS, readHosts(V060));
  for (const m of ms) assert.equal(m.key, m.host);
  const p = ms.find((m) => m.peerName === "studio-mac");
  assert.equal(p.host, "100.64.0.11");
  assert.notEqual(p.host, p.dnsName);
  assert.equal(ms.find((m) => m.name === "garage-pc").host, "192.0.2.24");
});

test("peers unavailable lists every saved entry (FR-15)", () => {
  const ms = merge(null, readHosts(V060));
  assert.deepEqual(ms.map((m) => m.host).sort(), ["100.64.0.11", "192.0.2.24", "192.0.2.51"]);
  assert.ok(ms.every((m) => m.kind === "address"));
});

test("recent: 8 newest by used, legacy tailnet entry included, cleared one excluded (FR-4)", () => {
  const hosts = { ...V060 };
  for (let i = 0; i < 10; i++) hosts[`192.0.2.${100 + i}`] = { saved: true, used: 1650000000000 + i };
  hosts["192.0.2.99"] = { saved: true }; // cleared from Recent: no `used`
  const ms = merge(PEERS, readHosts(hosts));
  const r = recentKeys(ms);
  assert.equal(r.length, 8);
  assert.deepEqual(r.slice(0, 2), ["192.0.2.24", "100.64.0.11"]); // newest first; the tailnet one is in
  assert.ok(!r.includes("192.0.2.99"));
  // Smart sort in Recent is newest first (decision 7).
  const ctx = ctxOf(ms);
  const c = compute(ms, { ...DEFAULT_PREFS, scope: "recent" }, "", ctx, []);
  assert.deepEqual(c.shown.map((m) => m.key), r);
});

test("group create, rename, delete keeps machines (FR-5)", () => {
  let groups = [];
  const lab = newGroup(groups, "  Lab ");
  assert.equal(typeof lab, "object");
  assert.equal(lab.name, "Lab");
  groups = [lab];
  assert.equal(newGroup(groups, "lab"), "You already have a group called Lab.");
  assert.equal(groupNameError(groups, "LAB", lab.id), "");
  let root = rootOf(structuredClone(V060));
  for (const h of ["100.64.0.11", "192.0.2.24"]) applyPatch(root, h, { groups: groupPatch(readHosts(root).get(h)?.groups, lab.id, true) });
  let ms = merge(PEERS, readHosts(root));
  assert.equal(ms.filter((m) => inScope(m, `g:${lab.id}`, ctxOf(ms, { groups }))).length, 2);
  groups = [{ ...lab, name: "Office" }];
  assert.ok(matches(ms.find((m) => m.host === "192.0.2.24"), "offi", groups));
  for (const [h, patch] of removeGroupPatches(readHosts(root), lab.id)) applyPatch(root, h, patch);
  groups = [];
  ms = merge(PEERS, readHosts(root));
  assert.equal(ms.length, 5); // 3 peers and both manual machines are still listed
  assert.ok(ms.every((m) => m.groups.length === 0));
  assert.ok(!JSON.stringify(root).includes('"groups"'), "the field drops out when empty");
  // A fifth group cycles colours; ids are unique.
  let gs = [];
  for (const n of ["a", "b", "c", "d", "e"]) gs.push(newGroup(gs, n));
  assert.deepEqual(gs.map((g) => g.color), [0, 1, 2, 3, 0]);
  assert.equal(new Set(gs.map((g) => g.id)).size, 5);
  const t = 1700000000000;
  assert.equal(nextGroupId([{ id: "g1" }, { id: "g2" }], t), `g${t.toString(36)}`);
  assert.equal(nextGroupId([{ id: `g${t.toString(36)}` }], t), `g${(t + 1).toString(36)}`);
  assert.notEqual(nextGroupId([], t + 5000), nextGroupId([], t)); // a deleted id isn't reused (R-7)
  assert.ok(GROUP_ID_RE.test(nextGroupId([])));
  assert.equal(nextColor([{ color: 0 }, { color: 2 }]), 1);
  assert.equal(groupNameError([], "x".repeat(41)), "Use at most 40 characters.");
  assert.equal(groupNameError([], "   "), "Enter a name.");
});

test("filters AND with scope; clear all restores scope (FR-8)", () => {
  const hosts = readHosts({ "100.64.0.11": { groups: ["g1"] }, "100.64.0.23": { groups: ["g1"] }, "100.64.0.5": { groups: ["g1"] }, "192.0.2.24": { saved: true, groups: ["g1"], os: "macOS" } });
  const ms = merge(PEERS, hosts);
  const groups = [{ id: "g1", name: "Lab", color: 0, order: 0 }];
  const probes = new Map([["100.64.0.11", true], ["100.64.0.23", false], ["192.0.2.24", false]]);
  const ctx = { probe: (m) => probes.get(m.host), recent: [], groups };
  const on = compute(ms, { ...DEFAULT_PREFS, scope: "g:g1", stat: "online", os: ["macOS"] }, "", ctx, []);
  assert.deepEqual(on.shown.map((m) => m.host), ["100.64.0.11"]); // the not-answering manual Mac is out
  assert.equal(on.scoped.length, 4);
  const vnc = applyFilters(ms, "vnc", [], ctx.probe);
  assert.deepEqual(vnc.map((m) => m.host), ["100.64.0.11"]);
  const cleared = compute(ms, { ...DEFAULT_PREFS, scope: "g:g1" }, "", ctx, []);
  assert.equal(cleared.shown.length, 4);
  assert.deepEqual(applyFilters(ms, "", ["Windows", "Linux"], ctx.probe).map((m) => m.host).sort(), ["100.64.0.23", "100.64.0.5"]);
  assert.equal(countText(1, 4), "1 of 4");
  assert.equal(countText(1, 1), "1 machine");
  assert.equal(countText(5, 5), "5 machines");
});

test("search: name, address, DNS, OS, group name, tag (FR-9)", () => {
  const ms = merge(PEERS, readHosts({ "100.64.0.23": { groups: ["g7"] }, "192.0.2.24": { saved: true, label: "garage-pc" } }));
  const groups = [{ id: "g7", name: "Lab", color: 1, order: 0 }];
  const find = (q) => ms.filter((m) => matches(m, q, groups)).map((m) => m.host).sort();
  assert.deepEqual(find("lab"), ["100.64.0.23"]); // lab-pc's name and the Lab group
  assert.deepEqual(find("GARAGE"), ["192.0.2.24"]);
  assert.deepEqual(find("192.0.2"), ["192.0.2.24"]);
  assert.deepEqual(find("nas.example"), ["100.64.0.5"]);
  assert.deepEqual(find("macos"), ["100.64.0.11"]);
  assert.deepEqual(find("server"), ["100.64.0.5"]); // tag, shown without its prefix
  assert.deepEqual(find("tag:"), []);
  assert.deepEqual(find("<i>"), []);
  assert.equal(find("  ").length, 4);
});

test("sort smart, name (case-insensitive), last used, status (FR-10, decision 7)", () => {
  const ms = merge(
    [peer("100.64.0.1", "bravo"), peer("100.64.0.2", "Alpha"), peer("100.64.0.3", "charlie", "linux", false), peer("100.64.0.4", "delta")],
    readHosts({ "100.64.0.3": { pinned: true, used: 30 }, "100.64.0.1": { used: 20 }, "100.64.0.4": { used: 10 } }),
  );
  const probes = new Map([["100.64.0.4", true], ["100.64.0.2", false]]);
  const probe = (m) => probes.get(m.host);
  const names = (s, scope = "all") => sortMachines(ms, s, scope, probe).map((m) => m.peerName);
  assert.deepEqual(names("name"), ["Alpha", "bravo", "charlie", "delta"]);
  assert.deepEqual(names("smart"), ["charlie", "delta", "Alpha", "bravo"]); // favorite, sharing, online, then name
  assert.deepEqual(names("used"), ["charlie", "bravo", "delta", "Alpha"]);
  assert.deepEqual(names("status"), ["delta", "Alpha", "bravo", "charlie"]);
  assert.deepEqual(names("smart", "recent"), ["charlie", "bravo", "delta", "Alpha"]);
});

test("status words (decision 2)", () => {
  const [p] = merge([peer("100.64.0.1", "a")], new Map());
  const [off] = merge([peer("100.64.0.2", "b", "linux", false)], new Map());
  const [addr] = merge(null, readHosts({ "192.0.2.1": { saved: true } }));
  assert.equal(statusOf(p, "checking").word, "Checking…");
  assert.equal(statusOf(p, undefined).word, "Checking…");
  assert.equal(statusOf(p, true).word, "Screen sharing");
  assert.equal(statusOf(p, false).word, "No screen sharing");
  assert.equal(statusOf(off, true).word, "Offline");
  assert.equal(statusOf(addr, true).word, "Screen sharing");
  assert.equal(statusOf(addr, false).word, "Not answering");
  assert.equal(statusOf(addr, false).online, false);
});

test("v0.6.0 fixture loads intact twice; no storage write on load (FR-17, SEC-3)", () => {
  const text = JSON.stringify(V060);
  const s = fakeStorage({ "glance.hosts": text });
  const a = loadStore(s);
  const b = loadStore(s);
  assert.equal(s.writes, 0);
  assert.equal(s.raw("glance.hosts"), text);
  assert.deepEqual([...a.hosts], [...b.hosts]);
  assert.deepEqual(JSON.parse(text), V060);
  const g = a.hosts.get("192.0.2.24");
  assert.equal(g.label, "garage-pc");
  assert.equal(g.username, "");
  assert.equal(a.hosts.get("192.0.2.51").port, 5901);
  assert.equal(a.hosts.get("100.64.0.11").username, "ana");
  assert.deepEqual(a.groups, []);
  assert.deepEqual(a.prefs, DEFAULT_PREFS);
  // Stored data that a load could be tempted to "repair" is still only read (R-6).
  const messy = fakeStorage({
    "glance.hosts": JSON.stringify({ ...V060, "": 1, "bad entry": [1], "192.0.2.9": { port: "x", label: 7 } }),
    "glance.groups": "{\"v\":1,\"groups\":[{\"id\":\"g1\",\"name\":\"Lab\",\"color\":9}]}",
    "glance.workspace": "{\"v\":1,\"sort\":\"nonsense\",\"scope\":\"g:gone\"}",
  });
  const before = ["glance.hosts", "glance.groups", "glance.workspace"].map(messy.raw);
  const m1 = loadStore(messy);
  const all1 = merge(PEERS, m1.hosts);
  compute(all1, m1.prefs, "", { probe: () => undefined, recent: recentKeys(all1), groups: m1.groups }, []);
  loadStore(messy);
  assert.equal(messy.writes, 0);
  assert.deepEqual(["glance.hosts", "glance.groups", "glance.workspace"].map(messy.raw), before);
  // A write patches only its field: settings v0.6.0 wrote survive a pin (prefs.set spread).
  const root = rootOf(JSON.parse(text));
  applyPatch(root, "100.64.0.11", pinPatch(true));
  assert.deepEqual(root["100.64.0.11"], { ...V060["100.64.0.11"], pinned: true });
  applyPatch(root, "100.64.0.11", pinPatch(false));
  assert.deepEqual(JSON.parse(JSON.stringify(root)), V060);
});

test("hostile glance.hosts shapes load without throwing (SEC-3, F-3)", () => {
  const shapes = [
    "null",
    "[]",
    '"x"',
    "5",
    "{not json",
    "",
    '{"192.0.2.1": null}',
    '{"192.0.2.2": [1]}',
    '{"192.0.2.3": {"saved": true, "label": 5, "groups": "g1", "port": 70000, "used": "x", "os": {"a":1}, "pinned": "yes"}}',
    '{"__proto__": {"saved": true, "label": "p"}, "constructor": {"saved": true}}',
    `{"192.0.2.4": {"saved": true, "label": "${"x".repeat(300)}", "groups": ["g1", 7, "../x", "g1"], "port": 5901.5}}`,
  ];
  for (const text of shapes) {
    const s = fakeStorage({ "glance.hosts": text, "glance.groups": text, "glance.workspace": text });
    const { hosts, groups, prefs } = loadStore(s);
    assert.equal(s.writes, 0, text);
    assert.doesNotThrow(() => merge(PEERS, hosts), text);
    assert.deepEqual(groups, []);
    assert.deepEqual(prefs, DEFAULT_PREFS);
  }
  const bad = parseHosts(shapes[8]).get("192.0.2.3");
  assert.deepEqual(bad, { saved: true });
  const m = merge(null, parseHosts(shapes[8]))[0];
  assert.equal(m.name, "192.0.2.3");
  assert.equal(m.port, 5900);
  assert.equal(m.used, null);
  const proto = merge(null, parseHosts(shapes[9]));
  assert.deepEqual(proto.map((x) => x.host).sort(), ["__proto__", "constructor"]);
  assert.equal({}.saved, undefined, "no prototype was touched");
  const capped = parseHosts(shapes[10]).get("192.0.2.4");
  assert.equal(capped.label, undefined);
  assert.deepEqual(capped.groups, ["g1"]);
  assert.equal(capped.port, undefined);
  // A write to "__proto__" stays an own key.
  const root = applyPatch(rootOf(null), "__proto__", { saved: true });
  assert.equal(Object.getPrototypeOf(root), Object.prototype);
  assert.ok(JSON.stringify(root).includes('"__proto__"'));
});

test("corrupt glance.groups gives no groups, hosts untouched; workspace bad fields give defaults (FR-17)", () => {
  const hosts = JSON.stringify(V060);
  const s = fakeStorage({ "glance.hosts": hosts, "glance.groups": '{"v":2,"groups":[{"id":"g1","name":"Lab","color":0,"order":0}]}' });
  assert.deepEqual(loadStore(s).groups, []);
  assert.equal(s.raw("glance.hosts"), hosts);
  assert.equal(s.writes, 0);
  const gs = parseGroups(
    JSON.stringify({
      v: 1,
      groups: [
        { id: "g2", name: "B", color: 1, order: 2 },
        { id: "g1", name: " A ", color: 0, order: 1 },
        { id: "g1", name: "dup", color: 0, order: 3 },
        { id: "G9", name: "bad id", color: 0, order: 0 },
        { id: "g3", name: "x".repeat(41), color: 0, order: 0 },
        { id: "g4", name: "c", color: 4, order: 0 },
        { id: "g5", name: "d\u0007", color: 0, order: 0 },
        { id: "g6", name: "e", color: 0, order: 1.5 },
        null,
      ],
    }),
  );
  assert.deepEqual(gs, [
    { id: "g1", name: "A", color: 0, order: 1 },
    { id: "g2", name: "B", color: 1, order: 2 },
  ]);
  const many = parseGroups(JSON.stringify({ v: 1, groups: Array.from({ length: 80 }, (_, i) => ({ id: `g${i}`, name: `n${i}`, color: i % 4, order: i })) }));
  assert.equal(many.length, 50);
  const w = parseWorkspace(JSON.stringify({ v: 1, viewDesktop: "list", viewPhone: "tiles", sort: "zzz", scope: "g:<b>", stat: "vnc", os: ["Linux", "BeOS", "macOS"] }));
  assert.deepEqual(w, { viewDesktop: "list", viewPhone: "list", sort: "smart", scope: "all", stat: "vnc", os: ["macOS", "Linux"] });
  const round = { ...DEFAULT_PREFS, scope: "t:server", sort: "name", os: ["Other"] };
  assert.deepEqual(parseWorkspace(serializeWorkspace(round)), round);
  assert.equal(effectiveScope("g:g9", gs, []), "all");
  assert.equal(effectiveScope("g:g1", gs, []), "g:g1");
  assert.equal(effectiveScope("t:server", gs, null), "t:server"); // peers not answered yet: kept
  assert.equal(effectiveScope("t:server", gs, ["db"]), "all");
});

test("remove and clear-from-recent patch only saved / used (SEC-4, F-4)", () => {
  assert.deepEqual(removePatch(), { saved: false });
  assert.deepEqual(clearRecentPatch(), { used: undefined });
  assert.deepEqual(renamePatch("  Office PC "), { label: "Office PC" });
  assert.deepEqual(renamePatch(""), { label: undefined });
  const root = rootOf(structuredClone(V060));
  applyPatch(root, "192.0.2.24", removePatch());
  applyPatch(root, "100.64.0.11", clearRecentPatch());
  const after = JSON.parse(JSON.stringify(root));
  assert.deepEqual(Object.keys(after), Object.keys(V060));
  assert.deepEqual(after["192.0.2.24"], { ...V060["192.0.2.24"], saved: false });
  const { used, ...rest } = V060["100.64.0.11"];
  assert.ok(used);
  assert.deepEqual(after["100.64.0.11"], rest);
  assert.equal(after["192.0.2.24"].username, "");
  assert.equal(after["100.64.0.11"].username, "ana");
  // Removed: out of the list; adding it again (saved: true) brings label, username and settings back.
  assert.ok(!merge(PEERS, readHosts(after)).some((m) => m.host === "192.0.2.24"));
  applyPatch(after, "192.0.2.24", { saved: true });
  assert.equal(merge(PEERS, readHosts(after)).find((m) => m.host === "192.0.2.24").name, "garage-pc");
  assert.equal(after["192.0.2.24"].mac, "3C:22:FB:00:00:01");
});

test("peer label differs from live name: live name exposed (SEC-5, F-5)", () => {
  const ms = merge(PEERS, readHosts({ "100.64.0.23": { label: "old-trusted-name" }, "100.64.0.11": { label: "studio-mac" } }));
  const relabelled = ms.find((m) => m.host === "100.64.0.23");
  assert.equal(relabelled.name, "old-trusted-name");
  assert.equal(relabelled.peerName, "lab-pc");
  assert.ok(liveNameDiffers(relabelled));
  assert.ok(subText(relabelled).includes("lab-pc"));
  assert.ok(itemLabel(relabelled, statusOf(relabelled, true), null, []).includes("Tailscale name lab-pc"));
  const same = ms.find((m) => m.host === "100.64.0.11");
  assert.ok(!liveNameDiffers(same));
  assert.equal(subText(same), "100.64.0.11 · macOS");
  assert.equal(
    itemLabel(same, statusOf(same, true), "reconnecting", ["Lab", "Home"]),
    "studio-mac, macOS, Screen sharing, reconnecting, in Lab, Home",
  );
  const fav = { ...same, pinned: true };
  assert.equal(itemLabel(fav, statusOf(fav, false), "open", ["Lab"]), "studio-mac, macOS, No screen sharing, open in a tab, favorite, in Lab");
});

test("add address: invalid host or port refused (SEC-7, UX-2)", () => {
  assert.deepEqual(parseAddress(" 192.0.2.5 "), { host: "192.0.2.5", port: 5900 });
  assert.deepEqual(parseAddress("box.example.ts.net:5901"), { host: "box.example.ts.net", port: 5901 });
  assert.deepEqual(parseAddress("[2001:db8::1]:5902"), { host: "2001:db8::1", port: 5902 });
  assert.deepEqual(parseAddress("2001:db8::1"), { host: "2001:db8::1", port: 5900 });
  for (const bad of ["", "   ", "a b", "host:0", "host:70000", "host:abc", "host:", ":5900", "x".repeat(256), "tab\there", "nul\u0000", "[]:5900", "[::1]:99999"])
    assert.equal(parseAddress(bad), null, JSON.stringify(bad));
  const ms = merge(PEERS, readHosts(V060));
  assert.equal(findExisting(ms, "100.64.0.23")?.peerName, "lab-pc"); // a peer IP is in the list
  assert.equal(findExisting(ms, "lab-pc.example.ts.net.")?.host, "100.64.0.23"); // and its MagicDNS name (R-9)
  assert.equal(findExisting(ms, "LAB-PC")?.host, "100.64.0.23"); // and its name
  assert.equal(findExisting(ms, "192.0.2.51")?.name, "shop-display");
  assert.equal(findExisting(ms, "192.0.2.99"), undefined);
  // The same host at another port would replace the stored port: refused, said clearly (R-2).
  assert.equal(addError(ms, "192.0.2.51", 5901), "");
  assert.match(addError(ms, "192.0.2.51", 5900), /^shop-display is already in your list at port 5901\. To use port 5900, change it in Machine settings\.$/);
  assert.equal(addError(ms, "100.64.0.23", 5901), ""); // a peer: found, focused, nothing written
  assert.equal(addError(ms, "192.0.2.99", 5900), "");
  // Saved tailnet machines wait for the peer list instead of flashing as added by address (R-5).
  for (const ip of ["100.64.0.1", "100.127.255.254", "100.100.100.100"]) assert.ok(isTailnetIp(ip), ip);
  for (const h of ["100.63.0.1", "100.128.0.1", "192.0.2.1", "100.64.0", "100.64.0.256", "nas", "fd7a:115c::1"]) assert.ok(!isTailnetIp(h), h);
});

test("probe queue: never more than 8 in flight; stale generation dropped (NFR-1)", async () => {
  let inFlight = 0, peak = 0;
  const pending = [];
  const results = [];
  const q = probeQueue(
    () =>
      new Promise((res) => {
        inFlight++;
        peak = Math.max(peak, inFlight);
        pending.push(() => {
          inFlight--;
          res(true);
        });
      }),
    (key, ok) => results.push([key, ok]),
  );
  for (let i = 0; i < 30; i++) q.request(`192.0.2.${i}`, 5900);
  q.request("192.0.2.0", 5900); // deduplicated while in flight
  assert.equal(q.running, 8);
  assert.equal(q.queued, 22);
  const tick = () => new Promise((r) => setTimeout(r, 0));
  // Finish four: four more start.
  for (let i = 0; i < 4; i++) pending.shift()();
  await tick();
  assert.equal(results.length, 4);
  assert.equal(q.running, 8);
  // A new generation: the queue empties and the eight in flight report nothing.
  q.reset();
  assert.equal(q.queued, 0);
  while (pending.length) pending.shift()();
  await tick();
  assert.equal(results.length, 4);
  assert.ok(peak <= 8);
  assert.equal(q.running, 0);
});

test("probe queue: rejected probe frees its slot (SEC-7, F-7)", async () => {
  const results = [];
  let calls = 0;
  const q = probeQueue(
    () => {
      calls++;
      return Promise.reject(new Error("IPC: invalid port"));
    },
    (key, ok) => results.push([key, ok]),
  );
  for (let i = 0; i < 20; i++) q.request(`192.0.2.${i}`, 5900);
  q.request("192.0.2.200", 70000); // never sent: false at once
  q.request("bad host", 5900);
  await new Promise((r) => setTimeout(r, 10));
  assert.equal(results.length, 22);
  assert.ok(results.every(([, ok]) => ok === false));
  assert.equal(calls, 20);
  assert.equal(q.running, 0);
  // A synchronous throw counts as false too.
  const q2 = probeQueue(() => {
    throw new Error("boom");
  }, (k, ok) => results.push([k, ok]));
  q2.request("192.0.2.1", 5900);
  await new Promise((r) => setTimeout(r, 0));
  assert.deepEqual(results.at(-1), ["192.0.2.1:5900", false]);
});

test("model on 100 machines under 10 ms (NFR-1, soft guard)", () => {
  const peers = readPeers(Array.from({ length: 95 }, (_, i) => peer(`100.64.1.${i}`, `machine-${i}`, ["macOS", "windows", "linux", "android"][i % 4], i % 3 !== 0, i % 5 ? [] : ["tag:server"])));
  const hosts = {};
  for (let i = 0; i < 5; i++) hosts[`192.0.2.${i}`] = { saved: true, used: i, groups: ["g1"] };
  for (let i = 0; i < 95; i += 7) hosts[`100.64.1.${i}`] = { pinned: true, used: 100 + i, groups: ["g1", "g2"] };
  const groups = [{ id: "g1", name: "Lab", color: 0, order: 0 }, { id: "g2", name: "Home", color: 1, order: 1 }];
  const ms = merge(peers, readHosts(hosts));
  assert.equal(ms.length, 100);
  const ctx = { probe: (m) => (m.online ? true : undefined), recent: recentKeys(ms), groups };
  compute(ms, DEFAULT_PREFS, "", ctx, []); // warm up
  const t0 = performance.now();
  for (const [scope, q] of [["all", "mach"], ["g:g1", ""], ["online", "server"], ["recent", ""]]) compute(ms, { ...DEFAULT_PREFS, scope, stat: "online" }, q, ctx, ["server"]);
  const ms4 = performance.now() - t0;
  assert.ok(ms4 / 4 < 10, `${(ms4 / 4).toFixed(2)} ms per compute`);
});
