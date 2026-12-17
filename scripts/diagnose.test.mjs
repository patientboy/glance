// Tests for src/diagnose.ts (npm run test:diagnose). Node 22+, no dependency: the module is
// erasable TypeScript, loaded with --experimental-strip-types. Names are made up.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  WORDS,
  FAIL_KINDS,
  priorFor,
  autoCheck,
  wasConnected,
  stageName,
  typeNames,
  words,
  summarize,
  announcement,
  firstOpen,
  glyphFor,
  hiddenWord,
  copyFallback,
  isStageEvent,
} from "../src/diagnose.ts";

const ctx = (o = {}) => ({ machine: "Studio Mac", host: "100.101.102.103", port: 5900, mobile: false, surface: "login", ...o });
const ev = (stage, result, code, data, earlier) => ({ stage, result, code, ...(data ? { data } : {}), ...(earlier ? { earlier } : {}) });
const camel = (s) => s.charAt(0).toLowerCase() + s.slice(1);

/** The variants of a Rust enum, as serde's camelCase names. */
function rustEnum(file, name) {
  const src = readFileSync(new URL(`../src-tauri/src/${file}`, import.meta.url), "utf8");
  const body = src.split(`pub enum ${name} {`)[1].split("\n}")[0];
  return [...body.matchAll(/^\s+([A-Z][A-Za-z0-9]*)\s*(?:=\s*\d+\s*)?,/gm)].map((m) => camel(m[1]));
}

test("every code Rust can send has wording, and nothing else", () => {
  const rust = rustEnum("diag.rs", "Code");
  assert.ok(rust.length >= 40, `parsed ${rust.length}`);
  assert.deepEqual([...rust].sort(), Object.keys(WORDS).sort());
  for (const code of rust) {
    for (let stage = 1; stage <= 9; stage++) {
      const w = WORDS[code](stage, {}, ctx());
      assert.equal(typeof w.evidence, "string");
      assert.ok(w.evidence.length > 0, `${code} S${stage}`);
    }
  }
});

test("prior kinds are exactly Rust's FailKind names", () => {
  assert.deepEqual([...rustEnum("rfb/mod.rs", "FailKind")].sort(), [...FAIL_KINDS].sort());
  assert.equal(priorFor("loginFailed"), "loginFailed");
  assert.equal(priorFor("<img>"), null);
  assert.equal(priorFor(undefined), null);
});

test("automatic check: not for cancelled, notResumable or the unverified question (FR-1)", () => {
  for (const k of ["unreachable", "loginFailed", "refused", "protocol", "tampered", "untrusted", "dropped", "other"]) assert.ok(autoCheck(k), k);
  for (const k of ["cancelled", "notResumable", "unverified", "nonsense", null]) assert.ok(!autoCheck(k), String(k));
  assert.ok(wasConnected("dropped") && wasConnected("closed") && wasConnected("silent"));
  assert.ok(!wasConnected("unreachable"));
});

test("stage names", () => {
  assert.equal(stageName(1, ctx()), "Tailscale on this computer");
  assert.equal(stageName(1, ctx({ mobile: true })), "Tailscale on this device");
  assert.equal(stageName(3, ctx()), "Studio Mac on your tailnet");
  assert.equal(stageName(5, ctx({ port: 5901 })), "Port 5901");
  assert.equal(stageName(9, ctx()), "Login");
});

test("security type names", () => {
  assert.equal(typeNames([30, 2]), "Mac login, VNC password");
  assert.equal(typeNames([5, 129, 19]), "RSA-AES, VeNCrypt");
  assert.equal(typeNames([1, 300]), "no password, type 300");
  assert.equal(typeNames([]), "");
});

test("row words: earlier failures and the home-network sentence (FR-4, FR-6)", () => {
  const login = words(ev(9, "failed", "loginFailed", null, true), ctx());
  assert.equal(login.evidence, "When you connected: the username or password was wrong");
  const lan = words(ev(5, "failed", "timedOut", { port: 5900, addr: "private" }), ctx());
  assert.match(lan.next, /a firewall or Tailscale access rule blocks port 5900\. If this is a home-network address, it only works from that network\.$/);
  const ts = words(ev(5, "failed", "timedOut", { port: 5900, addr: "tailscale" }), ctx());
  assert.ok(!ts.next.includes("home-network"));
  assert.equal(words(ev(4, "info", "relayed", { relay: "fra" }), ctx()).evidence, "Relayed through fra: slower than direct");
  assert.equal(words(ev(6, "passed", "rfb", { rfb: { major: 3, minor: 8 } }), ctx()).evidence, "Answered as VNC 3.8");
  assert.equal(words(ev(7, "passed", "offers", { types: [30, 2] }), ctx()).evidence, "Offers Mac login, VNC password");
});

test("a remembered identity is information, never passed (S8)", () => {
  const e = ev(8, "info", "remembered", { pinned: "rsa" });
  assert.equal(glyphFor(e), "info");
  assert.equal(hiddenWord(e), "Info:");
  assert.match(words(e, ctx()).evidence, /doesn't re-check it/);
  assert.match(WORDS.untrusted(8, {}, ctx({ surface: "overlay" })).next, /^Reconnect/);
  assert.match(WORDS.untrusted(8, {}, ctx()).next, /^Connect/);
});

const passedTo = (n) => Array.from({ length: n }, (_, i) => ev(i + 1, "passed", "online"));

test("summary: first failure, its next step and the server's words", () => {
  const stages = [...passedTo(4), ev(5, "failed", "refused", { port: 5900, addr: "tailscale" })];
  const s = summarize(stages, ctx());
  assert.equal(s.glyph, "failed");
  assert.equal(s.title, "Port 5900: nothing is listening");
  assert.match(s.step, /^Turn on Screen Sharing \(Mac\) or the VNC server on Studio Mac/);
  assert.equal(s.failed, 5);
  assert.equal(announcement(s, ctx()), `Connection check: Port 5900 failed. ${s.step}`);

  const refused = summarize([...passedTo(6), ev(7, "failed", "refused", { reason: "Too many viewers" })], ctx());
  assert.equal(refused.title, "Login methods: refused the connection");
  assert.equal(refused.server, "Too many viewers");
});

test("summary: only the earlier login failed", () => {
  const s = summarize([...passedTo(8), ev(9, "failed", "loginFailed", null, true)], ctx());
  assert.equal(s.title, "Login: the username or password was wrong");
  assert.equal(s.step2, "The network, port and server all answered.");
});

test("summary: offline offers Wake; nothing failed; can't check", () => {
  const off = summarize([ev(1, "passed", "running"), ev(2, "passed", "carried"), ev(3, "failed", "offline")], ctx());
  assert.ok(off.wake);
  assert.equal(off.title, "Studio Mac on your tailnet: offline");
  const ok = summarize(passedTo(8), ctx({ surface: "overlay" }));
  assert.equal(ok.title, "No problem found just now");
  assert.equal(ok.step, "It may have been brief. Reconnect to try again.");
  assert.equal(announcement(ok, ctx()), "Connection check: no problem found.");
  assert.equal(summarize(passedTo(8), ctx()).step, "It may have been brief. Connect to try again.");
  const cant = summarize([ev(1, "cantCheck", "device"), ...passedTo(8).slice(1)], ctx({ mobile: true }));
  assert.equal(cant.title, "No problem found in the steps Glance could check");
  assert.equal(cant.step, "Make sure the Tailscale app is on and logged in.");
});

test("progress: the first stage still open", () => {
  assert.equal(firstOpen([]), 1);
  assert.equal(firstOpen([...passedTo(4), ev(5, "running", "checking")]), 5);
  assert.equal(firstOpen(passedTo(9)), 9);
});

test("hidden words for every result", () => {
  assert.equal(hiddenWord(ev(1, "passed", "running")), "Passed:");
  assert.equal(hiddenWord(ev(1, "failed", "stopped")), "Failed:");
  assert.equal(hiddenWord(ev(1, "cantCheck", "device")), "Can't check:");
  assert.equal(hiddenWord(ev(2, "notChecked", "notTailnetTarget")), "Skipped:");
  assert.equal(hiddenWord(ev(2, "notChecked", "notChecked")), "Not checked:");
  assert.equal(hiddenWord(ev(2, "running", "checking")), "Checking:");
  assert.equal(glyphFor(undefined), "pending");
  assert.equal(glyphFor(ev(2, "notChecked", "notChecked")), "dash");
});

test("copy fallback wording per platform (UX-8)", () => {
  assert.equal(copyFallback("windows", false), "Couldn't copy. The text is selected: press Ctrl+C.");
  assert.equal(copyFallback("macos", false), "Couldn't copy. The text is selected: press ⌘C.");
  assert.equal(copyFallback("android", true), "Couldn't copy. Press and hold the text to copy it.");
});

test("only well-formed stage events are taken from the channel", () => {
  assert.ok(isStageEvent(ev(3, "failed", "offline")));
  assert.ok(!isStageEvent(ev(0, "failed", "offline")));
  assert.ok(!isStageEvent(ev(10, "failed", "offline")));
  assert.ok(!isStageEvent(ev(3, "failed", "toString")));
  assert.ok(!isStageEvent(ev(3, "failed", "__proto__")));
  assert.ok(!isStageEvent(null));
  assert.ok(!isStageEvent("<img src=x>"));
});

test("wording never formats markup: server words stay a plain string", () => {
  const reason = '<img src=x onerror="window.__x=1">';
  const s = summarize([...passedTo(6), ev(7, "failed", "refused", { reason })], ctx());
  assert.equal(s.server, reason); // put on the page with textContent only (diagui.ts)
  const src = readFileSync(new URL("../src/diagui.ts", import.meta.url), "utf8");
  assert.ok(!/innerHTML|outerHTML|insertAdjacentHTML|DOMParser|document\.write/.test(src), "diagui.ts never parses HTML");
});
