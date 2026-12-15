import { invoke, Channel } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { WebviewWindow } from "@tauri-apps/api/webviewWindow";
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { keysymFor } from "./keys";
import { initTouch } from "./touch";
import { initSoftKeyboard } from "./softkbd";
import { initSettings } from "./settings";
import "./style.css";

type Peer = { name: string; dnsName: string; ip: string; os: string; online: boolean };
type Quality = "sharp" | "balanced" | "smooth";
type Target = { host: string; port: number; label: string; os?: string };
type HostPrefs = {
  username?: string;
  quality?: Quality;
  label?: string;
  port?: number;
  os?: string;
  /** Shown in "Saved machines". */
  saved?: boolean;
  used?: number;
  // Remembered per machine:
  scale?: "fit" | "native";
  ctrlIsCmd?: boolean;
  viewOnly?: boolean;
  /** Which monitor to show (-1 = all). */
  screen?: number;
  /** Wake-on-LAN */
  mac?: string;
  relay?: string;
};
type Platform = {
  os: string;
  mobile: boolean;
  discovery: boolean;
  clipboard: boolean;
  savePasswords: boolean;
  secretStore: string;
};

let plat: Platform = {
  os: "windows",
  mobile: false,
  discovery: true,
  clipboard: true,
  savePasswords: true,
  secretStore: "Windows Credential Manager",
};

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const appWindow = getCurrentWindow();
const isMainWindow = appWindow.label === "main";
/** Windows opened for one machine carry it in the URL; they close when the session ends. */
const windowTarget: Target | null = (() => {
  try {
    const t = new URLSearchParams(location.search).get("session");
    return t ? (JSON.parse(t) as Target) : null;
  } catch {
    return null;
  }
})();

// ───────────────────────── Preferences ─────────────────────────

const prefs = {
  all(): Record<string, HostPrefs> {
    try {
      return JSON.parse(localStorage.getItem("glance.hosts") ?? "{}");
    } catch {
      return {};
    }
  },
  get(host: string): HostPrefs {
    return this.all()[host] ?? {};
  },
  set(host: string, p: HostPrefs) {
    const all = this.all();
    all[host] = { ...all[host], ...p };
    localStorage.setItem("glance.hosts", JSON.stringify(all));
    if (p.username) localStorage.setItem("glance.lastUser", p.username);
  },
  forget(host: string) {
    const all = this.all();
    if (all[host]) all[host].saved = false;
    localStorage.setItem("glance.hosts", JSON.stringify(all));
  },
};

/** Defaults for machines that don't have their own settings yet. */
const settings = {
  ctrlIsCmd: localStorage.getItem("glance.ctrlIsCmd") !== "0",
  scale: (localStorage.getItem("glance.scale") ?? "fit") as "fit" | "native",
};

/** The current session's settings, remembered per machine. */
const view = {
  host: "",
  ctrlIsCmd: settings.ctrlIsCmd,
  scale: settings.scale,
  viewOnly: false,
  screen: -1,
};
function viewFor(host: string): typeof view {
  const p = prefs.get(host);
  return {
    host,
    ctrlIsCmd: p.ctrlIsCmd ?? settings.ctrlIsCmd,
    scale: p.scale ?? settings.scale,
    viewOnly: p.viewOnly ?? false,
    screen: p.screen ?? -1,
  };
}
function saveView() {
  if (!view.host) return;
  prefs.set(view.host, { ctrlIsCmd: view.ctrlIsCmd, scale: view.scale, viewOnly: view.viewOnly, screen: view.screen });
}

// ───────────────────────── Icons ─────────────────────────

const ICONS: Record<string, string> = {
  laptop: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" stroke-width="2"><rect x="4" y="4.5" width="16" height="11" rx="2"/><line x1="2" y1="19.5" x2="22" y2="19.5"/></svg>',
  desktop: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" stroke-width="2"><rect x="3" y="4" width="18" height="12" rx="2"/><line x1="12" y1="16" x2="12" y2="20"/><line x1="8" y1="20" x2="16" y2="20"/></svg>',
  server: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" stroke-width="2"><rect x="4" y="3.5" width="16" height="7.5" rx="2"/><rect x="4" y="13" width="16" height="7.5" rx="2"/><path d="M8 7.25h.01M8 16.75h.01"/></svg>',
  phone: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" stroke-width="2"><rect x="6.5" y="2.5" width="11" height="19" rx="2.5"/><path d="M12 18h.01"/></svg>',
};
const iconFor = (os = "") => {
  const o = os.toLowerCase();
  if (o === "macos") return ICONS.laptop;
  if (o === "windows") return ICONS.desktop;
  if (o === "ios" || o === "android") return ICONS.phone;
  if (o) return ICONS.server;
  return ICONS.desktop;
};
const isMac = (p: Peer) => p.os.toLowerCase() === "macos";

// ───────────────────────── Home ─────────────────────────

let peers: Peer[] = [];
const sharing = new Map<string, boolean | "checking">();

const el = (tag: string, cls?: string, text?: string) => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
};

async function loadPeers() {
  const status = $("tailnet-status");
  status.textContent = "Loading…";
  $("refresh").classList.add("spinning");
  try {
    peers = await invoke<Peer[]>("list_peers");
    const online = peers.filter((p) => p.online).length;
    status.textContent = `${online} online · ${peers.length} total`;
    $("peers-empty").classList.add("hidden");
    renderPeers();
    for (const p of peers) {
      if (!p.online) continue;
      sharing.set(p.ip, "checking");
      invoke<boolean>("probe", { host: p.ip, port: 5900 }).then((ok) => {
        sharing.set(p.ip, ok);
        renderPeers();
      });
    }
    renderPeers();
  } catch (e) {
    peers = [];
    renderPeers();
    status.textContent = "";
    const empty = $("peers-empty");
    empty.textContent = String(e);
    empty.append(document.createElement("br"));
    const help = el("button", "link", "New to Tailscale? Open the setup guide");
    help.setAttribute("type", "button");
    help.dataset.guide = "";
    empty.append(help);
    empty.classList.remove("hidden");
  } finally {
    $("refresh").classList.remove("spinning");
  }
}

function rank(p: Peer) {
  const s = sharing.get(p.ip);
  return (p.online ? 0 : 100) + (s === true ? 0 : 10) + (isMac(p) ? 0 : 1);
}

function renderPeers() {
  const q = $<HTMLInputElement>("search").value.trim().toLowerCase();
  const list = peers
    .filter((p) => !q || p.name.toLowerCase().includes(q) || p.ip.includes(q) || p.dnsName.toLowerCase().includes(q))
    .sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name));

  const grid = $("peers");
  grid.replaceChildren();
  for (const p of list) {
    const s = sharing.get(p.ip);
    const card = makeCard({
      name: p.name,
      sub: p.ip,
      os: p.os,
      online: p.online,
      status: !p.online ? "Offline" : s === true ? "Screen Sharing" : s === "checking" ? "Checking…" : "No VNC",
      ok: p.online && s === true,
    });
    card.title = p.dnsName || p.ip;
    const t: Target = { host: p.ip, port: 5900, label: prefs.get(p.ip).label || p.name, os: p.os };
    wireCard(card, t, !p.online);
    grid.append(card);
  }
  renderSaved();
}

/** Click: connect. Ctrl/⌘-click or middle-click: connect in a new window. ⋯: menu. */
function wireCard(card: HTMLButtonElement, t: Target, asleep: boolean) {
  card.addEventListener("click", (e) => {
    if ((e.ctrlKey || e.metaKey) && !plat.mobile) openInNewWindow(t);
    else openLogin(t);
  });
  card.addEventListener("auxclick", (e) => {
    if (e.button === 1 && !plat.mobile) {
      e.preventDefault();
      openInNewWindow(t);
    }
  });
  const tags = card.querySelector(".card-tags")!;
  if (asleep) {
    const w = el("span", "tag wake", "Wake");
    w.title = "Send a Wake-on-LAN signal";
    w.addEventListener("click", (e) => {
      e.stopPropagation();
      wakeMachine(t);
    });
    tags.append(w);
  }
  const more = el("span", "card-more", "⋯");
  more.title = "More";
  more.addEventListener("click", (e) => {
    e.stopPropagation();
    cardMenu(more, t, asleep);
  });
  card.append(more);
}

function cardMenu(anchor: HTMLElement, t: Target, asleep: boolean) {
  document.querySelector(".menu")?.remove();
  const menu = el("div", "menu");
  const item = (label: string, fn: () => void) => {
    const b = el("button", "menu-item", label) as HTMLButtonElement;
    b.type = "button";
    b.addEventListener("click", (e) => {
      e.stopPropagation();
      menu.remove();
      fn();
    });
    menu.append(b);
  };
  item("Connect", () => openLogin(t));
  if (!plat.mobile) item("Connect in a new window", () => openInNewWindow(t));
  item(asleep ? "Wake" : "Wake (if it goes to sleep)", () => wakeMachine(t));
  item("Machine settings…", () => openMachine(t));
  document.body.append(menu);
  const r = anchor.getBoundingClientRect();
  menu.style.top = `${Math.min(r.bottom + 4, innerHeight - menu.offsetHeight - 8)}px`;
  menu.style.left = `${Math.max(8, Math.min(r.right - menu.offsetWidth, innerWidth - menu.offsetWidth - 8))}px`;
  setTimeout(() => document.addEventListener("click", () => menu.remove(), { once: true }));
}

function makeCard(o: { name: string; sub: string; os?: string; online?: boolean; status?: string; ok?: boolean }) {
  const mac = (o.os ?? "").toLowerCase() === "macos";
  const card = el("button", "card" + (o.online === false ? " offline" : "")) as HTMLButtonElement;
  card.type = "button";
  const icon = el("div", "card-icon" + (mac ? " mac" : ""));
  icon.innerHTML = iconFor(o.os);
  const body = el("div", "card-body");
  body.append(el("div", "card-name", o.name), el("div", "card-sub mono", o.sub));
  const tags = el("div", "card-tags");
  if (o.os) tags.append(el("span", "tag", o.os));
  if (o.status) tags.append(el("span", "tag " + (o.ok ? "ok" : "dim"), o.status));
  card.append(el("span", "dot" + (o.online ? " on" : "")), icon, body, tags);
  return card;
}

/** Machines you've connected to by address (and, on phones, everything you've used). */
function renderSaved() {
  const tailnetIps = new Set(peers.map((p) => p.ip));
  const q = $<HTMLInputElement>("search").value.trim().toLowerCase();
  const entries = Object.entries(prefs.all())
    .filter(([host, p]) => p.saved && !tailnetIps.has(host))
    .filter(([host, p]) => !q || host.toLowerCase().includes(q) || (p.label ?? "").toLowerCase().includes(q))
    .sort(([, a], [, b]) => (b.used ?? 0) - (a.used ?? 0));

  $("saved-section").classList.toggle("hidden", entries.length === 0);
  const grid = $("saved");
  grid.replaceChildren();
  for (const [host, p] of entries) {
    const port = p.port ?? 5900;
    const s = sharing.get(host);
    const card = makeCard({
      name: p.label || host,
      sub: port === 5900 ? host : `${host}:${port}`,
      os: p.os,
      online: s === true ? true : s === false ? false : undefined,
      status: s === true ? "Reachable" : s === false ? "Unreachable" : "Checking…",
      ok: s === true,
    });
    const remove = el("span", "card-remove", "×");
    remove.title = "Remove from saved machines";
    remove.addEventListener("click", (e) => {
      e.stopPropagation();
      prefs.forget(host);
      renderSaved();
    });
    card.append(remove);
    wireCard(card, { host, port, label: p.label || host, os: p.os }, s === false);
    grid.append(card);
    if (s === undefined) {
      sharing.set(host, "checking");
      invoke<boolean>("probe", { host, port }).then((ok) => {
        sharing.set(host, ok);
        renderSaved();
      });
    }
  }
}

function parseAddress(s: string): Target | null {
  s = s.trim();
  if (!s) return null;
  let host = s;
  let port = 5900;
  const v6 = s.match(/^\[(.+)\](?::(\d+))?$/);
  if (v6) {
    host = v6[1];
    if (v6[2]) port = +v6[2];
  } else if ((s.match(/:/g) ?? []).length === 1) {
    const [h, p] = s.split(":");
    host = h;
    port = +p || 5900;
  }
  return { host, port, label: host };
}

// ───────────────────────── Login dialog ─────────────────────────

const login = $<HTMLDialogElement>("login");
let pendingTarget: Target | null = null;
let quality: Quality = "balanced";

function setQuality(q: Quality) {
  quality = q;
  for (const b of $("quality").querySelectorAll<HTMLButtonElement>("button")) {
    b.classList.toggle("active", b.dataset.q === q);
  }
}

async function openLogin(t: Target) {
  // Already open in a tab here: show it.
  const open = tabs.find((x) => x.target.host === t.host && x.target.port === t.port);
  if (open) return switchTo(open);
  pendingTarget = t;
  const p = prefs.get(t.host);
  $("login-title").textContent = `Connect to ${t.label}`;
  $("login-sub").textContent = t.port === 5900 ? t.host : `${t.host}:${t.port}`;
  $("login-icon").innerHTML = iconFor(t.os ?? "macos");
  const user = $<HTMLInputElement>("login-user");
  const pass = $<HTMLInputElement>("login-pass");
  user.value = p.username ?? localStorage.getItem("glance.lastUser") ?? "";
  pass.value = "";
  $<HTMLInputElement>("login-remember").checked = false;
  $("login-remember-row").classList.toggle("hidden", !plat.savePasswords);
  $("login-remember-label").textContent = `Remember password in ${plat.secretStore}`;
  setQuality(p.quality ?? (plat.mobile ? "smooth" : "balanced"));
  showLoginError("");
  setLoginBusy(false);
  login.showModal();
  await fillSavedPassword(t);
  (user.value ? pass : user).focus();
}

/** Fills in the password saved for this machine and username (none for a VNC password). */
let autofilled = false;
async function fillSavedPassword(t: Target) {
  if (!plat.savePasswords) return;
  const pass = $<HTMLInputElement>("login-pass");
  const username = $<HTMLInputElement>("login-user").value.trim();
  const saved = await invoke<string | null>("get_saved_password", { host: t.host, username }).catch(() => null);
  if (pendingTarget !== t) return;
  if (saved) {
    pass.value = saved;
    autofilled = true;
    $<HTMLInputElement>("login-remember").checked = true;
  } else if (autofilled) {
    // The username changed away from one with a saved password: don't keep its password.
    pass.value = "";
    autofilled = false;
    $<HTMLInputElement>("login-remember").checked = false;
  }
}
$("login-user").addEventListener("change", () => pendingTarget && fillSavedPassword(pendingTarget));
$("login-pass").addEventListener("input", () => (autofilled = false));

function showLoginError(msg: string) {
  const e = $("login-error");
  e.textContent = msg;
  e.classList.toggle("hidden", !msg);
}

function setLoginBusy(busy: boolean) {
  const go = $<HTMLButtonElement>("login-go");
  go.disabled = busy;
  go.textContent = busy ? "Connecting…" : "Connect";
}

$("login-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  if (!pendingTarget) return;
  const t = pendingTarget;
  const username = $<HTMLInputElement>("login-user").value.trim();
  const password = $<HTMLInputElement>("login-pass").value;
  const remember = $<HTMLInputElement>("login-remember").checked;
  showLoginError("");
  setLoginBusy(true);
  try {
    await withTrust(t, (answer) => startSession(t, username, password, quality, undefined, answer));
    prefs.set(t.host, { username, quality, label: t.label, port: t.port, os: t.os, saved: true, used: Date.now() });
    if (plat.savePasswords) {
      // An empty username is a VNC password: it's saved too (under the machine alone).
      if (remember && password) {
        invoke("save_password", { host: t.host, username, password }).catch((e) =>
          toast(`Connected, but the password couldn't be saved in ${plat.secretStore}: ${e}`, "err", 9000),
        );
      } else {
        invoke("forget_password", { host: t.host, username }).catch(() => {});
      }
    }
    login.close();
  } catch (err) {
    showLoginError(errText(err));
    setLoginBusy(false); // so the password field can take focus (Connect was disabled)
    $("login-pass").focus();
    return;
  }
  setLoginBusy(false);
});

$("login-cancel").addEventListener("click", () => {
  login.close();
  if (windowTarget) appWindow.close();
});
login.addEventListener("cancel", () => {
  if (windowTarget) setTimeout(() => !tabs.length && appWindow.close());
});
$("quality").addEventListener("click", (e) => {
  const q = (e.target as HTMLElement).closest<HTMLButtonElement>("button")?.dataset.q as Quality | undefined;
  if (q) setQuality(q);
});

// ───────────────────────── Session ─────────────────────────

const canvas = $<HTMLCanvasElement>("screen");
const viewport = $("viewport");
const ctx = canvas.getContext("2d", { alpha: false, desynchronized: true })!;
const stage = $("stage");
let fbW = 0;
let fbH = 0;
/** The remote machine's monitors (from ExtendedDesktopSize), as framebuffer rectangles. */
let screens: { x: number; y: number; w: number; h: number }[] = [];
/** The shown tab is connected (input goes to it). */
let inSession = false;
let currentTarget: Target | null = null;
type CursorRaw = { px: Uint8ClampedArray; hx: number; hy: number; w: number; h: number };
let cursorRaw: CursorRaw | null = null;

/**
 * One open machine. The shown tab draws straight onto the screen canvas and keeps its state in
 * the globals above; a tab in the background draws onto its own canvas (`fb`) and keeps its
 * state here, so switching back is instant.
 */
type Tab = {
  sid: number;
  target: Target;
  /** Bumped on every (re)connect, so events from an old connection are dropped. */
  gen: number;
  gone: boolean;
  connected: boolean;
  /** Why it disconnected, shown when the tab is opened. */
  closed: string | null;
  /** What this tab last connected with; `login` is a warning it answered (reused on Reconnect). */
  lastConnect: { username: string; password: string; quality: Quality; login?: Login } | null;
  fb: HTMLCanvasElement;
  fbW: number;
  fbH: number;
  screens: typeof screens;
  view: typeof view;
  cursor: CursorRaw | null;
  stats: string;
};
const tabs: Tab[] = [];
/** The tab on show, or null while the machine list is shown. */
let active: Tab | null = null;
let nextSid = 1;

function newTab(t: Target): Tab {
  return {
    sid: nextSid++,
    target: t,
    gen: 0,
    gone: false,
    connected: false,
    closed: null,
    lastConnect: null,
    fb: document.createElement("canvas"),
    fbW: 0,
    fbH: 0,
    screens: [],
    view: viewFor(t.host),
    cursor: null,
    stats: "",
  };
}

/** Connects a new tab, or reconnects `tab`. */
async function startSession(t: Target, username: string, password: string, q: Quality, tab?: Tab, answer: Answer = {}) {
  const s = tab ?? newTab(t);
  const my = ++s.gen;
  const channel = new Channel<ArrayBuffer | number[]>();
  channel.onmessage = (m) => {
    if (s.gone || my !== s.gen) return;
    const buf = m instanceof ArrayBuffer ? m : new Uint8Array(m).buffer;
    if (s === active) onEvent(buf);
    else onBackgroundEvent(s, buf);
  };
  await invoke("connect", {
    sid: s.sid,
    opts: { host: t.host, port: t.port, username, password, quality: q, trust: answer.trust ?? null, unverified: answer.unverified ?? null },
    onEvent: channel,
  });
  // Only after it worked: Reconnect may answer the same warning again, never "remember" it.
  s.lastConnect = { username, password, quality: q, login: answer.unverified?.login };
  s.connected = true;
  s.closed = null;
  if (!tab) {
    tabs.push(s);
    switchTo(s);
  } else if (s === active) {
    inSession = true;
    hideOverlay();
    invoke("push_clipboard", { sid: s.sid });
    renderTabs();
  }
}

/** Saves the shown tab's state into it, before another one is shown. */
function stash(t: Tab) {
  releaseAllKeys();
  t.fbW = fbW;
  t.fbH = fbH;
  t.fb.width = fbW;
  t.fb.height = fbH;
  if (fbW && fbH) t.fb.getContext("2d")!.drawImage(canvas, 0, 0);
  t.screens = screens;
  t.view = { ...view };
  t.cursor = cursorRaw;
  t.stats = $("tb-stats").textContent ?? "";
}

/** Shows a tab: its screen, settings, cursor and status. */
function switchTo(t: Tab) {
  const sessionShown = !$("session").classList.contains("hidden");
  if (t === active && sessionShown) return;
  if (active && active !== t) stash(active);
  active = t;
  mask = 0;
  soft.hide();
  touch.reset();
  fbW = t.fbW;
  fbH = t.fbH;
  canvas.width = fbW;
  canvas.height = fbH;
  if (fbW && fbH) ctx.drawImage(t.fb, 0, 0);
  t.fb.width = t.fb.height = 0; // free it while the tab is on show
  screens = t.screens;
  Object.assign(view, t.view);
  currentTarget = t.target;
  inSession = t.connected;
  $("home").classList.add("hidden");
  $("session").classList.remove("hidden");
  $("tb-name").textContent = t.target.label;
  $("tb-stats").textContent = t.stats;
  syncToggles();
  renderTabs();
  if (t.cursor) setCursor(t.cursor.px, t.cursor.hx, t.cursor.hy, t.cursor.w, t.cursor.h);
  else {
    canvas.style.cursor = "default";
    cursorRaw = null;
    lastCursor = null;
  }
  if (t.closed !== null) showOverlay("Disconnected", t.closed, false);
  else hideOverlay();
  appWindow.setTitle(`${t.target.label} · Glance`).catch(() => {});
  if (inSession) invoke("push_clipboard", { sid: t.sid });
  showToolbar();
  canvas.focus();
}

/** Shows the machine list, keeping open tabs connected (the + button). */
async function showHome() {
  if (active) stash(active);
  active = null;
  inSession = false;
  currentTarget = null;
  soft.hide();
  touch.reset();
  hideOverlay();
  $("session").classList.add("hidden");
  $("home").classList.remove("hidden");
  appWindow.setTitle("Glance").catch(() => {});
  renderTabs();
  if (await appWindow.isFullscreen()) appWindow.setFullscreen(false);
}

/** Disconnects a tab and closes it. */
async function closeTab(t: Tab) {
  const i = tabs.indexOf(t);
  if (i < 0) return;
  if (t === active) releaseAllKeys();
  t.gone = true;
  tabs.splice(i, 1);
  invoke("disconnect", { sid: t.sid });
  if (t !== active) {
    renderTabs();
    return;
  }
  active = null;
  inSession = false;
  currentTarget = null;
  lastCursor = null;
  cursorRaw = null;
  canvas.style.cursor = "default";
  const next = tabs[i] ?? tabs[i - 1];
  if (next) switchTo(next);
  else if (windowTarget) appWindow.close();
  else showHome();
}

/** Disconnects the shown tab. */
function endSession() {
  if (active) return closeTab(active);
}

/** Disconnects everything (e.g. when the window hides to the tray). */
function endAll() {
  for (const t of [...tabs]) closeTab(t);
}

function stepTab(dir: number) {
  if (tabs.length < 2 || !active) return;
  const i = tabs.indexOf(active);
  switchTo(tabs[(i + dir + tabs.length) % tabs.length]);
}

const X_ICON = '<svg viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" stroke-width="1.1"><line x1="2" y1="2" x2="10" y2="10"/><line x1="10" y1="2" x2="2" y2="10"/></svg>';
function renderTabs() {
  document.documentElement.classList.toggle("tabbed", !plat.mobile && tabs.length > 0);
  $("tabs").replaceChildren(
    ...tabs.map((t) => {
      const b = document.createElement("div");
      b.className = "tab";
      b.classList.toggle("active", t === active);
      b.classList.toggle("off", !t.connected);
      b.title = t.connected ? `${t.target.label} (${t.target.host})` : `${t.target.label}: disconnected`;
      b.innerHTML = `<span class="tab-icon">${iconFor(t.target.os)}</span><span class="tab-name"></span><button type="button" class="tab-x" title="Disconnect" tabindex="-1">${X_ICON}</button>`;
      b.querySelector(".tab-name")!.textContent = t.target.label;
      b.addEventListener("mousedown", (e) => {
        if (e.button === 0 && !(e.target as HTMLElement).closest(".tab-x")) switchTo(t);
      });
      b.addEventListener("auxclick", (e) => e.button === 1 && closeTab(t));
      b.querySelector(".tab-x")!.addEventListener("click", () => closeTab(t));
      return b;
    }),
  );
  $("tab-new").classList.toggle("active", !active);
}
$("tab-new").addEventListener("click", showHome);
$("tabbar").addEventListener("mousemove", () => active && showToolbar());

const utf8 = new TextDecoder();
const statsText = (w: number, h: number, fps: number, kbps: number) =>
  `${w}×${h} · ${fps} fps · ${kbps >= 1000 ? `${(kbps / 1000).toFixed(1)} Mb/s` : `${kbps} kb/s`}`;

/** A surface that screen updates draw onto: the screen canvas, or a background tab's own. */
type Surface = {
  canvas: HTMLCanvasElement;
  ctx: CanvasRenderingContext2D;
  resize(w: number, h: number): void;
  cursor(px: Uint8ClampedArray, hx: number, hy: number, w: number, h: number): void;
  screens(list: typeof screens): void;
};

function onEvent(buf: ArrayBuffer) {
  const dv = new DataView(buf);
  switch (dv.getUint8(0)) {
    case 1: // INIT
      resizeFb(dv.getUint16(1, true), dv.getUint16(3, true));
      break;
    case 2: // BATCH
      applyBatch(buf, dv, shown);
      break;
    case 3: // STATS
      $("tb-stats").textContent = statsText(fbW, fbH, dv.getUint32(1, true), dv.getUint32(5, true));
      break;
    case 4: // BELL
      stage.classList.remove("bell");
      void stage.offsetWidth;
      stage.classList.add("bell");
      break;
    case 5: // CLOSED
      inSession = false;
      releaseAllKeys();
      if (active) {
        active.connected = false;
        active.closed = utf8.decode(new Uint8Array(buf, 1));
        renderTabs();
      }
      showOverlay("Disconnected", utf8.decode(new Uint8Array(buf, 1)), false);
      break;
  }
}

/** Keeps a tab in the background up to date, so it's current when shown. */
function onBackgroundEvent(t: Tab, buf: ArrayBuffer) {
  const dv = new DataView(buf);
  const resize = (w: number, h: number) => {
    if (w === t.fbW && h === t.fbH) return;
    t.fbW = t.fb.width = w;
    t.fbH = t.fb.height = h;
    const g = t.fb.getContext("2d")!;
    g.fillStyle = "#000";
    g.fillRect(0, 0, w, h);
  };
  switch (dv.getUint8(0)) {
    case 1:
      resize(dv.getUint16(1, true), dv.getUint16(3, true));
      break;
    case 2:
      applyBatch(buf, dv, {
        canvas: t.fb,
        ctx: t.fb.getContext("2d")!,
        resize,
        cursor: (px, hx, hy, w, h) => (t.cursor = { px: new Uint8ClampedArray(px), hx, hy, w, h }),
        screens: (list) => {
          t.screens = list;
          if (t.view.screen >= list.length) t.view.screen = -1;
        },
      });
      break;
    case 3:
      t.stats = statsText(t.fbW, t.fbH, dv.getUint32(1, true), dv.getUint32(5, true));
      break;
    case 5:
      t.connected = false;
      t.closed = utf8.decode(new Uint8Array(buf, 1));
      renderTabs();
      break;
  }
}

function applyBatch(buf: ArrayBuffer, dv: DataView, s: Surface) {
  const count = dv.getUint32(1, true);
  let o = 5;
  for (let i = 0; i < count; i++) {
    const kind = dv.getUint8(o);
    const x = dv.getUint16(o + 1, true);
    const y = dv.getUint16(o + 3, true);
    const w = dv.getUint16(o + 5, true);
    const h = dv.getUint16(o + 7, true);
    o += 9;
    switch (kind) {
      case 0: {
        const len = w * h * 4;
        if (w && h) s.ctx.putImageData(new ImageData(new Uint8ClampedArray(buf, o, len), w, h), x, y);
        o += len;
        break;
      }
      case 1: {
        const sx = dv.getUint16(o, true);
        const sy = dv.getUint16(o + 2, true);
        if (w && h) s.ctx.drawImage(s.canvas, sx, sy, w, h, x, y, w, h);
        o += 4;
        break;
      }
      case 2:
        s.ctx.fillStyle = `rgb(${dv.getUint8(o)},${dv.getUint8(o + 1)},${dv.getUint8(o + 2)})`;
        s.ctx.fillRect(x, y, w, h);
        o += 4;
        break;
      case 3:
        s.resize(w, h);
        break;
      case 4: {
        const len = w * h * 4;
        s.cursor(new Uint8ClampedArray(buf, o, len), x, y, w, h);
        o += len;
        break;
      }
      case 5: {
        // SCREENS: x = count
        const list = [];
        for (let k = 0; k < x; k++, o += 8) {
          list.push({ x: dv.getUint16(o, true), y: dv.getUint16(o + 2, true), w: dv.getUint16(o + 4, true), h: dv.getUint16(o + 6, true) });
        }
        s.screens(list);
        break;
      }
    }
  }
}

function resizeFb(w: number, h: number) {
  if (w === fbW && h === fbH) return;
  fbW = w;
  fbH = h;
  canvas.width = w;
  canvas.height = h;
  ctx.fillStyle = "#000";
  ctx.fillRect(0, 0, w, h);
  layout();
}

const shown: Surface = {
  canvas,
  ctx,
  resize: (w, h) => resizeFb(w, h),
  cursor: (px, hx, hy, w, h) => setCursor(px, hx, hy, w, h),
  screens: (list) => setScreens(list),
};

const cursorCanvas = document.createElement("canvas");
let lastCursor: { url: string; w: number; h: number; hx: number; hy: number } | null = null;
function setCursor(px: Uint8ClampedArray, hx: number, hy: number, w: number, h: number) {
  cursorRaw = { px: new Uint8ClampedArray(px), hx, hy, w, h };
  if (!w || !h) {
    canvas.style.cursor = "none";
    lastCursor = null;
    return;
  }
  // Scale the remote cursor to how big remote pixels appear on screen.
  const scale = canvas.getBoundingClientRect().width / fbW || 1;
  cursorCanvas.width = w;
  cursorCanvas.height = h;
  cursorCanvas.getContext("2d")!.putImageData(new ImageData(new Uint8ClampedArray(px), w, h), 0, 0);
  let url = cursorCanvas.toDataURL();
  lastCursor = { url, w, h, hx, hy };
  touch.placeCursor();
  let [sw, sh, shx, shy] = [w, h, hx, hy];
  if (Math.abs(scale - 1) > 0.05) {
    sw = Math.max(1, Math.round(w * scale));
    sh = Math.max(1, Math.round(h * scale));
    const c2 = document.createElement("canvas");
    c2.width = sw;
    c2.height = sh;
    const g = c2.getContext("2d")!;
    g.imageSmoothingQuality = "high";
    g.drawImage(cursorCanvas, 0, 0, sw, sh);
    url = c2.toDataURL();
    shx = Math.round(hx * scale);
    shy = Math.round(hy * scale);
  }
  canvas.style.cursor = `url(${url}) ${Math.min(shx, sw - 1)} ${Math.min(shy, sh - 1)}, default`;
}

/** The part of the framebuffer on show: one monitor, or all of them. */
function viewRect() {
  const sc = screens[view.screen];
  return sc && screens.length > 1 ? sc : { x: 0, y: 0, w: fbW, h: fbH };
}

function layout() {
  if (!fbW) return;
  const native = view.scale === "native";
  stage.classList.toggle("scroll", native);
  const v = viewRect();
  // Native: one remote pixel per physical screen pixel, razor sharp on high-DPI displays.
  const s = native ? 1 / devicePixelRatio : Math.min(stage.clientWidth / v.w, stage.clientHeight / v.h);
  canvas.style.width = `${fbW * s}px`;
  canvas.style.height = `${fbH * s}px`;
  canvas.style.transform = v.x || v.y ? `translate(${-v.x * s}px, ${-v.y * s}px)` : "";
  viewport.style.width = `${Math.floor(v.w * s)}px`;
  viewport.style.height = `${Math.floor(v.h * s)}px`;
  $("tb-scale-label").textContent = native ? "1:1" : "Fit";
  touch.placeCursor();
}

function setScreens(list: typeof screens) {
  screens = list;
  if (view.screen >= list.length) view.screen = -1;
  syncScreenButton();
  layout();
}

function syncScreenButton() {
  $("tb-screen").classList.toggle("hidden", screens.length < 2);
  const sc = screens[view.screen];
  $("tb-screen-label").textContent = sc ? `Screen ${view.screen + 1}` : "All screens";
}

function nextScreen() {
  if (screens.length < 2) return;
  view.screen = view.screen + 1 >= screens.length ? -1 : view.screen + 1;
  saveView();
  syncScreenButton();
  layout();
  const sc = screens[view.screen];
  toast(sc ? `Screen ${view.screen + 1} · ${sc.w}×${sc.h}` : "All screens");
}
new ResizeObserver(layout).observe(stage);

// ───────────────────────── Mouse ─────────────────────────

let mask = 0;
let pos = { x: 0, y: 0 };
let movePending = false;

const send = {
  pointer: (m: number, x: number, y: number) => active && invoke("pointer", { sid: active.sid, mask: m, x, y }),
  key: (down: boolean, keysym: number) => active && invoke("key", { sid: active.sid, down, keysym }),
};

function fbPos(e: MouseEvent) {
  const r = canvas.getBoundingClientRect();
  const x = Math.floor(((e.clientX - r.left) * fbW) / r.width);
  const y = Math.floor(((e.clientY - r.top) * fbH) / r.height);
  return { x: Math.max(0, Math.min(fbW - 1, x)), y: Math.max(0, Math.min(fbH - 1, y)) };
}

// Browser buttons bitmask (L=1, R=2, M=4) → RFB (L=1, M=2, R=4).
const rfbMask = (b: number) => (b & 1) | (b & 4 ? 2 : 0) | (b & 2 ? 4 : 0);

function onPointer(e: PointerEvent) {
  if (!inSession || view.viewOnly || e.pointerType === "touch") return; // touch.ts handles fingers
  pos = fbPos(e);
  const m = rfbMask(e.buttons);
  if (m !== mask || e.type !== "pointermove") {
    mask = m;
    send.pointer(mask, pos.x, pos.y);
    return;
  }
  // Coalesce plain moves to one per frame.
  if (!movePending) {
    movePending = true;
    requestAnimationFrame(() => {
      movePending = false;
      if (inSession) send.pointer(mask, pos.x, pos.y);
    });
  }
}

canvas.addEventListener("pointermove", onPointer);
canvas.addEventListener("pointerdown", (e) => {
  if (e.pointerType === "touch") return;
  e.preventDefault();
  canvas.focus();
  canvas.setPointerCapture(e.pointerId);
  onPointer(e);
});
canvas.addEventListener("pointerup", onPointer);
canvas.addEventListener("contextmenu", (e) => e.preventDefault());

let wheelY = 0;
let wheelX = 0;
canvas.addEventListener(
  "wheel",
  (e) => {
    e.preventDefault();
    if (!inSession || view.viewOnly) return;
    const unit = e.deltaMode === 1 ? 33 : e.deltaMode === 2 ? 400 : 1;
    wheelY += e.deltaY * unit;
    wheelX += e.deltaX * unit;
    const STEP = 50;
    const click = (bit: number) => {
      send.pointer(mask | bit, pos.x, pos.y);
      send.pointer(mask, pos.x, pos.y);
    };
    while (Math.abs(wheelY) >= STEP) {
      click(wheelY < 0 ? 8 : 16);
      wheelY -= Math.sign(wheelY) * STEP;
    }
    while (Math.abs(wheelX) >= STEP) {
      click(wheelX < 0 ? 32 : 64);
      wheelX -= Math.sign(wheelX) * STEP;
    }
  },
  { passive: false },
);

// ───────────────────────── Keyboard ─────────────────────────

const held = new Map<string, number>();

function releaseAllKeys() {
  for (const ks of held.values()) send.key(false, ks);
  held.clear();
}

window.addEventListener(
  "keydown",
  (e) => {
    if (!inSession || document.querySelector("dialog[open]") || soft.owns(e)) return;
    e.preventDefault();
    e.stopPropagation();
    if (shortcut(e)) return;
    if (view.viewOnly || e.isComposing || e.key === "Dead") return;
    const prev = held.get(e.code);
    if (e.repeat && prev !== undefined) {
      send.key(true, prev);
      return;
    }
    const ks = keysymFor(e, view.ctrlIsCmd);
    if (ks === null) return;
    held.set(e.code, ks);
    send.key(true, ks);
  },
  true,
);

window.addEventListener(
  "keyup",
  (e) => {
    if (!inSession || document.querySelector("dialog[open]") || soft.owns(e)) return;
    e.preventDefault();
    e.stopPropagation();
    const ks = held.get(e.code);
    if (ks === undefined) return;
    held.delete(e.code);
    send.key(false, ks);
  },
  true,
);

window.addEventListener("blur", releaseAllKeys);

// ───────────────────────── Touch & on-screen keyboard ─────────────────────────

const touch = initTouch({
  canvas,
  stage,
  cursorEl: $("touch-cursor"),
  fbSize: () => ({ w: fbW, h: fbH }),
  active: () => inSession,
  getPos: () => pos,
  setPos: (x, y) => (pos = { x, y }),
  sendPointer: (m, x, y) => {
    if (!view.viewOnly) send.pointer(m, x, y);
  },
  cursorImage: () => lastCursor,
});

const soft = initSoftKeyboard({
  input: $<HTMLTextAreaElement>("kbd-input"),
  bar: $("kbd-bar"),
  toggle: $("tb-kbd"),
  sendKey: (down, ks) => {
    if (!view.viewOnly) send.key(down, ks);
  },
  active: () => inSession,
});
window.addEventListener("focus", () => {
  if (inSession && active) invoke("push_clipboard", { sid: active.sid });
});

// ───────────────────────── Toolbar & overlay ─────────────────────────

const toolbar = $("toolbar");
let toolbarTimer = 0;

function showToolbar() {
  toolbar.classList.add("show");
  clearTimeout(toolbarTimer);
  toolbarTimer = window.setTimeout(() => {
    if (!toolbar.matches(":hover")) toolbar.classList.remove("show");
  }, 2500);
}

$("session").addEventListener("mousemove", (e) => {
  if (e.clientY - $("session").getBoundingClientRect().top < 10) showToolbar();
});
toolbar.addEventListener("mouseleave", showToolbar);

function syncToggles() {
  setPressed($("tb-cmd"), view.ctrlIsCmd);
  setPressed($("tb-view"), view.viewOnly);
  $("session").classList.toggle("view-only", view.viewOnly);
  syncScreenButton();
  layout();
}

function toggleViewOnly() {
  releaseAllKeys();
  view.viewOnly = !view.viewOnly;
  saveView();
  syncToggles();
  toast(view.viewOnly ? "View only: your mouse and keyboard aren't sent" : "Control restored");
}

function toggleScale() {
  view.scale = view.scale === "fit" ? "native" : "fit";
  saveView();
  syncToggles();
}

async function toggleFullscreen() {
  await appWindow.setFullscreen(!(await appWindow.isFullscreen()));
  canvas.focus();
}

/** Glance's own shortcuts: Ctrl+Alt+Shift (⌃⌥⇧ on a Mac) plus a key. */
function shortcut(e: KeyboardEvent) {
  if (!(e.ctrlKey && e.altKey && e.shiftKey) || e.metaKey) return false;
  const actions: Record<string, () => void> = {
    KeyF: () => !plat.mobile && toggleFullscreen(),
    KeyS: toggleScale,
    KeyV: toggleViewOnly,
    KeyM: nextScreen,
    KeyQ: endSession,
    KeyN: () => !plat.mobile && openInNewWindow(null),
    KeyT: () => !plat.mobile && showHome(),
    ArrowLeft: () => stepTab(-1),
    ArrowRight: () => stepTab(1),
    Slash: openShortcuts,
  };
  const fn = actions[e.code];
  if (!fn) return false;
  if (!e.repeat) {
    releaseAllKeys();
    fn();
  }
  return true;
}

$("tb-close").addEventListener("click", endSession);
$("tb-cmd").addEventListener("click", () => {
  releaseAllKeys();
  view.ctrlIsCmd = !view.ctrlIsCmd;
  saveView();
  syncToggles();
  canvas.focus();
});
$("tb-scale").addEventListener("click", () => {
  toggleScale();
  canvas.focus();
});
$("tb-full").addEventListener("click", toggleFullscreen);
$("tb-view").addEventListener("click", () => {
  toggleViewOnly();
  canvas.focus();
});
$("tb-screen").addEventListener("click", () => {
  nextScreen();
  canvas.focus();
});
$("tb-help").addEventListener("click", openShortcuts);

function showOverlay(title: string, msg: string, busy: boolean) {
  $("overlay").classList.remove("hidden");
  $("overlay-title").textContent = title;
  $("overlay-msg").textContent = msg;
  $("overlay-spin").classList.toggle("hidden", !busy);
  $("overlay-actions").classList.toggle("hidden", busy);
}
function hideOverlay() {
  $("overlay").classList.add("hidden");
}

$("overlay-back").addEventListener("click", endSession);
$("overlay-retry").addEventListener("click", async () => {
  const tab = active;
  if (!tab?.lastConnect) return;
  const { username, password, quality: q, login } = tab.lastConnect;
  showOverlay("Reconnecting…", tab.target.label, true);
  try {
    await withTrust(tab.target, (answer) => startSession(tab.target, username, password, q, tab, answer), login);
  } catch (err) {
    if (active === tab) showOverlay("Couldn't reconnect", errText(err), false);
  }
});

// ───────────────────────── Server identity ─────────────────────────

/** A server whose encrypted-login identity is new or changed (from the Rust side's `trust.rs`). */
type Untrusted = { endpoint: string; kind: "tls" | "rsa"; fingerprint: string; previous: string | null };
const TRUST_MARKER = "UNTRUSTED_SERVER ";

/** An error as a person should read it (Rust errors arrive as strings, ours as Errors). */
function errText(err: unknown) {
  return err instanceof Error ? err.message : String(err);
}

/**
 * The trust question Rust raised, if this error is one. Only an error that *is* the marker
 * counts: a server's own words (a refusal reason) end up inside other errors and must never be
 * able to pass for the question. Rust also accepts an approval only for the identity it offered.
 */
function untrustedFrom(err: unknown): Untrusted | null {
  const s = errText(err);
  if (!s.startsWith(TRUST_MARKER)) return null;
  try {
    const u = JSON.parse(s.slice(TRUST_MARKER.length)) as Untrusted;
    return typeof u?.fingerprint === "string" && (u.kind === "tls" || u.kind === "rsa") ? u : null;
  } catch {
    return null;
  }
}

/**
 * Connects; when the server shows a new or changed identity, asks the person and, if they
 * approve that exact identity, connects once more with it. Nothing depending on the password
 * has been sent to the server when the question is asked.
 */
async function withTrust(t: Target, connect: (answer: Answer) => Promise<void>, answered?: Login) {
  const answer: Answer = {};
  // A server can show yet another identity or login on the retry: ask again (a few times at most).
  for (let attempt = 0; ; attempt++) {
    try {
      return await connect({ ...answer });
    } catch (err) {
      const u = untrustedFrom(err);
      const w = u ? null : unverifiedFrom(err);
      if (!u && !w) throw err;
      if (attempt >= 2) {
        throw new Error(
          u ? "Not connected: this server keeps showing a different identity." : "Not connected: this server keeps changing how it logs in.",
        );
      }
      if (u) {
        if (!(await askTrust(t, u))) {
          throw new Error(
            u.previous
              ? "Not connected: this server's identity has changed and you didn't approve the new one."
              : "Not connected: you didn't confirm this server's identity.",
          );
        }
        answer.trust = u.fingerprint;
      } else if (w) {
        // Reconnect: this tab already said yes to this login (never "remember" again).
        if (answered === w.login && !answer.unverified) {
          answer.unverified = { login: w.login, remember: false };
          continue;
        }
        const r = await askUnverified(t, w);
        if (!r.go) throw new Error("Not connected: your password wasn't sent.");
        answer.unverified = { login: w.login, remember: r.remember && w.can_remember };
      }
    }
  }
}

// ───────── Logins without server identity (Mac Screen Sharing, VNC password) ─────────

type Login = "ard" | "vnc";
/** A server that wants a login Glance can't check it with (from the Rust side's `trust.rs`). */
type Unverified = { endpoint: string; login: Login; can_remember: boolean };
/** Answers to the questions above, sent back with the next attempt (Rust checks them). */
type Answer = { trust?: string; unverified?: { login: Login; remember: boolean } };
const LOGIN_MARKER = "UNVERIFIED_LOGIN ";

/** As strict as `untrustedFrom`: only an error that *is* the marker counts. */
function unverifiedFrom(err: unknown): Unverified | null {
  const s = errText(err);
  if (!s.startsWith(LOGIN_MARKER)) return null;
  try {
    const u = JSON.parse(s.slice(LOGIN_MARKER.length)) as Unverified;
    return u && typeof u.endpoint === "string" && (u.login === "ard" || u.login === "vnc")
      ? { ...u, can_remember: u.can_remember === true }
      : null;
  } catch {
    return null;
  }
}

const unverifiedDlg = $<HTMLDialogElement>("unverified");
function askUnverified(t: Target, u: Unverified): Promise<{ go: boolean; remember: boolean }> {
  const named = t.label && t.label !== t.host;
  const who = named ? t.label : "This machine";
  const really = named ? `is really ${t.label}` : "is the machine you mean";
  $("unverified-sub").textContent = t.port === 5900 ? t.host : `${t.host}:${t.port}`;
  $("unverified-msg").textContent =
    u.login === "ard"
      ? `${who} uses the Mac Screen Sharing login, so Glance can't check that the server answering ${really}. If you connect, your macOS username and password go to whichever server answers. Nothing has been sent yet.`
      : `${who} uses a VNC password login, so Glance can't check that the server answering ${really}. If you connect, whichever server answers gets enough to work out your VNC password. Nothing has been sent yet.`;
  const box = $<HTMLInputElement>("unverified-remember");
  box.checked = false;
  // Only on a Tailscale address, where Tailscale itself proves which machine answers.
  $("unverified-remember-row").classList.toggle("hidden", !u.can_remember);
  const ok = $("unverified-ok");
  const cancel = $("unverified-cancel");
  return new Promise((resolve) => {
    const done = (go: boolean) => {
      ok.removeEventListener("click", yes);
      cancel.removeEventListener("click", no);
      unverifiedDlg.removeEventListener("cancel", no);
      if (unverifiedDlg.open) unverifiedDlg.close();
      resolve({ go, remember: go && box.checked });
    };
    const yes = () => done(true);
    const no = (e?: Event) => {
      e?.preventDefault();
      done(false);
    };
    ok.addEventListener("click", yes);
    cancel.addEventListener("click", no);
    unverifiedDlg.addEventListener("cancel", no);
    unverifiedDlg.showModal();
    cancel.focus(); // the safe choice
  });
}

const trustDlg = $<HTMLDialogElement>("trust");
function askTrust(t: Target, u: Untrusted): Promise<boolean> {
  const what = u.kind === "tls" ? "certificate" : "server key";
  const changed = !!u.previous;
  trustDlg.classList.toggle("changed", changed);
  $("trust-title").textContent = changed ? "This server's identity has changed" : "Confirm this server's identity";
  $("trust-sub").textContent = t.port === 5900 ? t.host : `${t.host}:${t.port}`;
  $("trust-msg").textContent = changed
    ? `${t.label} showed a different ${what} from the one Glance trusted before. That's expected after reinstalling its VNC server or making a new certificate. Otherwise someone may be intercepting the connection. Your password hasn't been sent.`
    : `This is the first encrypted connection to ${t.label}, and Glance hasn't seen its ${what} before. If you can, check that the fingerprint matches the one on the server. Glance will remember it and warn you if it ever changes.`;
  $("trust-fp-label").textContent = changed ? "New fingerprint (SHA-256)" : "Fingerprint (SHA-256)";
  $("trust-fp").textContent = u.fingerprint;
  $("trust-prev-row").classList.toggle("hidden", !changed);
  $("trust-prev").textContent = u.previous ?? "";
  $("trust-hint").textContent =
    u.kind === "tls"
      ? "On the server, this prints the certificate's fingerprint: openssl x509 -noout -fingerprint -sha256 -in <certificate file>"
      : "RSA-AES servers don't usually display their key's fingerprint. Approve it only if you're sure this is your machine.";
  const ok = $<HTMLButtonElement>("trust-ok");
  ok.textContent = changed ? "Trust the new identity" : "Trust and connect";
  ok.classList.toggle("danger", changed);
  ok.classList.toggle("primary", !changed);
  return new Promise((resolve) => {
    const done = (v: boolean) => {
      ok.removeEventListener("click", yes);
      $("trust-cancel").removeEventListener("click", no);
      trustDlg.removeEventListener("cancel", no);
      if (trustDlg.open) trustDlg.close();
      resolve(v);
    };
    const yes = () => done(true);
    const no = (e?: Event) => {
      e?.preventDefault();
      done(false);
    };
    ok.addEventListener("click", yes);
    $("trust-cancel").addEventListener("click", no);
    trustDlg.addEventListener("cancel", no);
    trustDlg.showModal();
    // A changed identity is a warning: the safe choice has the focus.
    (changed ? $("trust-cancel") : ok).focus();
  });
}

// ───────────────────────── Boot ─────────────────────────

$("search").addEventListener("input", renderPeers);
$("refresh").addEventListener("click", loadPeers);
$("manual-form").addEventListener("submit", (e) => {
  e.preventDefault();
  const t = parseAddress($<HTMLInputElement>("manual-host").value);
  if (t) openLogin(t);
});

// ───────── Links & Tailscale guide ─────────

// External links open in the system browser, never inside the app window.
document.addEventListener("click", (e) => {
  const t = e.target as HTMLElement;
  const a = t.closest<HTMLAnchorElement>("a[data-ext]");
  if (a) {
    e.preventDefault();
    openUrl(a.href).catch(() => window.open(a.href, "_blank"));
    return;
  }
  if (t.closest("[data-guide]")) {
    $<HTMLDialogElement>("guide").showModal();
  }
});
const guide = $<HTMLDialogElement>("guide");
$("guide-close").addEventListener("click", () => guide.close());
// Click on the backdrop closes it.
guide.addEventListener("click", (e) => {
  if (e.target === guide) guide.close();
});

// ───────────────────────── Windows ─────────────────────────

/** Opens another Glance window: for one machine, or (null) a fresh machine list. */
async function openInNewWindow(t: Target | null) {
  const label = `w${Date.now().toString(36)}`;
  const url = t ? `index.html?session=${encodeURIComponent(JSON.stringify(t))}` : "index.html?home=1";
  const opts: Record<string, unknown> = {
    url,
    title: t ? `${t.label} · Glance` : "Glance",
    width: 1280,
    height: 820,
    minWidth: 720,
    minHeight: 480,
  };
  if (plat.os === "windows") Object.assign(opts, { decorations: false, shadow: true });
  if (plat.os === "macos") Object.assign(opts, { titleBarStyle: "overlay", hiddenTitle: true });
  const w = new WebviewWindow(label, opts);
  w.once("tauri://error", (e) => toast(`Couldn't open a window: ${JSON.stringify(e.payload)}`, "err"));
}

function initWindowChrome() {
  document.querySelectorAll<HTMLButtonElement>("[data-win]").forEach((b) =>
    b.addEventListener("click", () => {
      const a = b.dataset.win;
      if (a === "min") appWindow.minimize();
      else if (a === "max") appWindow.toggleMaximize();
      else appWindow.close();
    }),
  );
  const sync = async () => {
    const root = document.documentElement.classList;
    root.toggle("maximized", await appWindow.isMaximized().catch(() => false));
    root.toggle("fullscreen", await appWindow.isFullscreen().catch(() => false));
    layout();
  };
  appWindow.onResized(sync).catch(() => {});
  sync();
}

// ───────────────────────── Toasts ─────────────────────────

let toastTimer = 0;
function setPressed(b: HTMLElement, on: boolean) {
  b.classList.toggle("on", on);
  b.setAttribute("aria-pressed", String(on));
}

function toast(msg: string, kind: "" | "ok" | "err" = "", ms = 3500) {
  const t = $("toast");
  t.textContent = msg;
  t.className = `toast ${kind}`;
  // Screen readers hear it once; cleared when the toast hides so the text doesn't linger.
  // Cleared first so the same message twice is announced twice.
  const live = $("toast-live");
  live.textContent = "";
  requestAnimationFrame(() => (live.textContent = msg));
  clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => {
    t.classList.add("hidden");
    live.textContent = "";
  }, ms);
}

// ───────────────────────── Files (Taildrop) ─────────────────────────

function initFileDrop() {
  if (plat.mobile) return;
  const zone = $("drop-zone");
  getCurrentWebview()
    .onDragDropEvent(async (e) => {
      const p = e.payload;
      if (!inSession || !currentTarget) return;
      if (p.type === "enter" || p.type === "over") {
        $("drop-sub").textContent = `Files arrive in the Downloads folder on ${currentTarget.label}.`;
        zone.classList.remove("hidden");
      } else if (p.type === "leave") {
        zone.classList.add("hidden");
      } else if (p.type === "drop") {
        zone.classList.add("hidden");
        const paths = p.paths;
        if (!paths.length) return;
        const what = paths.length === 1 ? (paths[0].split(/[\\/]/).pop() ?? "1 file") : `${paths.length} files`;
        toast(`Sending ${what} to ${currentTarget.label}…`, "", 60000);
        try {
          await invoke("send_files", { host: currentTarget.host, paths });
          toast(`Sent ${what} to ${currentTarget.label}. It's in their Downloads folder.`, "ok", 6000);
        } catch (err) {
          toast(`Couldn't send: ${err}`, "err", 9000);
        }
      }
    })
    .catch(() => {});
}

// ───────────────────────── Machine settings & Wake-on-LAN ─────────────────────────

const machine = $<HTMLDialogElement>("machine");
let machineTarget: Target | null = null;
let mScale: "fit" | "native" = "fit";

function setMScale(v: "fit" | "native") {
  mScale = v;
  $("m-scale").querySelectorAll<HTMLButtonElement>("button").forEach((b) => b.classList.toggle("active", b.dataset.v === v));
}
$("m-scale").addEventListener("click", (e) => {
  const v = (e.target as HTMLElement).closest<HTMLButtonElement>("button")?.dataset.v;
  if (v === "fit" || v === "native") setMScale(v);
});

function machineMsg(msg: string, kind = "") {
  const m = $("machine-msg");
  m.textContent = msg;
  m.className = `hint ${kind}` + (msg ? "" : " hidden");
}

function openMachine(t: Target) {
  machineTarget = t;
  const p = prefs.get(t.host);
  $("machine-title").textContent = `${t.label} settings`;
  $("machine-sub").textContent = t.port === 5900 ? t.host : `${t.host}:${t.port}`;
  $("machine-icon").innerHTML = iconFor(t.os);
  $<HTMLInputElement>("m-label").value = p.label ?? t.label;
  setMScale(p.scale ?? settings.scale);
  $<HTMLInputElement>("m-cmd").checked = p.ctrlIsCmd ?? settings.ctrlIsCmd;
  $<HTMLInputElement>("m-view").checked = p.viewOnly ?? false;
  $<HTMLInputElement>("m-mac").value = p.mac ?? "";
  $<HTMLInputElement>("m-relay").value = p.relay ?? localStorage.getItem("glance.relay.last") ?? "";
  // Suggest online desktop machines on the tailnet as relays.
  const list = $("relay-list");
  list.replaceChildren();
  for (const peer of peers) {
    if (!peer.online || peer.ip === t.host || ["ios", "android"].includes(peer.os.toLowerCase())) continue;
    const o = document.createElement("option");
    o.value = peer.ip;
    o.label = peer.name;
    list.append(o);
  }
  machineMsg("");
  machine.showModal();
}

function saveMachine() {
  if (!machineTarget) return;
  const t = machineTarget;
  const relay = $<HTMLInputElement>("m-relay").value.trim();
  const label = $<HTMLInputElement>("m-label").value.trim() || t.label;
  prefs.set(t.host, {
    label,
    scale: mScale,
    ctrlIsCmd: $<HTMLInputElement>("m-cmd").checked,
    viewOnly: $<HTMLInputElement>("m-view").checked,
    mac: $<HTMLInputElement>("m-mac").value.trim(),
    relay,
  });
  if (relay) localStorage.setItem("glance.relay.last", relay);
  for (const tab of tabs) if (tab.target.host === t.host) tab.view = viewFor(t.host);
  if (active?.target.host === t.host) {
    Object.assign(view, viewFor(t.host));
    syncToggles();
  }
  renderPeers();
}

$("machine-form").addEventListener("submit", (e) => {
  e.preventDefault();
  saveMachine();
  machine.close();
});
$("m-cancel").addEventListener("click", () => machine.close());
$("m-forget-id").addEventListener("click", async () => {
  if (!machineTarget) return;
  const t = machineTarget;
  try {
    await invoke("forget_server_identity", { host: t.host, port: t.port });
    machineMsg("Forgotten. Next time you connect, Glance will ask you to confirm this server's identity, or warn you if it can't.", "ok");
  } catch (e) {
    machineMsg(`Couldn't forget it: ${e}`, "err");
  }
});
$("m-wake").addEventListener("click", async () => {
  if (!machineTarget) return;
  saveMachine();
  machineMsg("Sending wake signal…");
  const r = await wakeMachine(machineTarget, false);
  machineMsg(r.ok ? `Wake signal sent (${r.mac}). Give it up to a minute.` : (r.error ?? "Couldn't wake it."), r.ok ? "ok" : "err");
});

type WakeReply = { ok: boolean; mac?: string; error?: string };

async function wakeMachine(t: Target, notify = true): Promise<WakeReply> {
  const p = prefs.get(t.host);
  const relay = p.relay || null;
  if (!relay && plat.mobile) {
    const r = { ok: false, error: "Phones can't send wake signals to another network. Set a wake relay in this machine's settings." };
    if (notify) toast(r.error, "err", 8000);
    return r;
  }
  if (notify) toast(`Waking ${t.label}…`, "", 20000);
  const isTailnet = /^100\./.test(t.host);
  const r = await invoke<WakeReply>("wake", { relay, ip: isTailnet ? t.host : null, mac: p.mac || null }).catch(
    (e) => ({ ok: false, error: String(e) }) as WakeReply,
  );
  if (r.ok && r.mac && r.mac !== p.mac) prefs.set(t.host, { mac: r.mac });
  if (notify) {
    if (r.ok) toast(`Wake signal sent to ${t.label}. It can take up to a minute to come online.`, "ok", 7000);
    else toast(r.error ?? "Couldn't wake it.", "err", 9000);
  }
  if (r.ok) {
    // Look again once it has had time to wake.
    for (const ms of [15000, 35000, 60000]) setTimeout(() => (plat.discovery ? loadPeers() : refreshSaved()), ms);
  }
  return r;
}

function refreshSaved() {
  for (const host of Object.keys(prefs.all())) sharing.delete(host);
  renderSaved();
}

type RelayStatus = { enabled: boolean; address?: string | null; error?: string | null };

/**
 * Desktop: the wake relay and start at sign-in. Both live on the Rust side so they work while
 * Glance runs in the background with no window; when either is on, Glance has a tray icon and
 * closing this window hides it there.
 */
async function initBackground() {
  if (plat.mobile || !isMainWindow) return;
  const relayBox = $<HTMLInputElement>("relay-on");
  const relayHint = $("relay-status");
  const autoBox = $<HTMLInputElement>("autostart-on");
  const autoHint = $("autostart-status");

  const showRelay = (s: RelayStatus) => {
    relayBox.checked = s.enabled;
    if (!s.enabled) {
      relayHint.textContent = "Off. Other devices can't wake machines through this computer.";
      relayHint.className = "hint";
    } else if (s.address) {
      relayHint.textContent = `On. Other devices can use ${s.address} as their wake relay while Glance is running here.`;
      relayHint.className = "hint ok";
    } else if (s.error) {
      relayHint.textContent = `Waiting to start: ${s.error} Glance keeps trying.`;
      relayHint.className = "hint err";
    } else {
      relayHint.textContent = "Starting…";
      relayHint.className = "hint";
    }
  };
  const keepsRunning = () => relayBox.checked || autoBox.checked;
  const showAuto = () => {
    autoHint.textContent = autoBox.checked
      ? "Glance starts with no window and waits in the tray. Turn this off here or in your system's startup apps."
      : "Glance only runs when you open it.";
    autoHint.className = "hint";
    if (keepsRunning()) autoHint.textContent += " While the wake relay or this is on, closing the window keeps Glance running in the tray.";
  };

  listen<RelayStatus>("relay-status", (e) => {
    showRelay(e.payload);
    showAuto();
  });
  relayBox.addEventListener("change", async () => {
    showRelay(await invoke<RelayStatus>("relay_set", { enabled: relayBox.checked }));
    showAuto();
  });
  autoBox.addEventListener("change", async () => {
    try {
      autoBox.checked = await invoke<boolean>("autostart_set", { enabled: autoBox.checked });
    } catch (e) {
      autoBox.checked = !autoBox.checked;
      toast(`Couldn't change start at sign-in: ${e}`, "err");
    }
    showAuto();
  });
  // Hidden to the tray: leave any machine this window was showing.
  listen("hidden-to-tray", endAll);

  // The relay setting used to live in localStorage: move it over once.
  if (localStorage.getItem("glance.relay") !== null) {
    if (localStorage.getItem("glance.relay") === "1") await invoke("relay_set", { enabled: true }).catch(() => {});
    localStorage.removeItem("glance.relay");
  }
  showRelay(await invoke<RelayStatus>("relay_status"));
  const readAuto = async () => {
    autoBox.checked = await invoke<boolean>("autostart_get").catch(() => false);
    showAuto();
  };
  // Turning on sharing also turns this on, and it can change in the system's settings.
  document.querySelectorAll("[data-settings]").forEach((b) => b.addEventListener("click", readAuto));
  await readAuto();
}

type ShareSettings = {
  enabled: boolean;
  others: boolean;
  viewOnly: boolean;
  monitor: number;
  port: number;
  hasPassword: boolean;
  autostartOffered: boolean;
};
type ShareViewer = { id: number; login: string; device: string; ip: string; since: number };
type ShareStatus = { available: boolean; enabled: boolean; address?: string | null; error?: string | null; viewers: ShareViewer[] };

/** Windows: share this computer's screen with devices on the tailnet. */
async function initSharing() {
  if (plat.mobile || !isMainWindow) return;
  const status0 = await invoke<ShareStatus>("share_status").catch(() => null);
  if (!status0?.available) return;
  $("share-field").classList.remove("hidden");
  const onBox = $<HTMLInputElement>("share-on");
  const hint = $("share-status");
  const more = $("share-more");
  const whoBtns = [...document.querySelectorAll<HTMLButtonElement>("#share-who button")];
  const monSeg = $("share-monitor");
  const viewOnly = $<HTMLInputElement>("share-viewonly");
  const pass = $<HTMLInputElement>("share-pass");
  const banner = $("share-banner");
  let settings = await invoke<ShareSettings>("share_settings");

  const who = (v: ShareViewer) => `${v.login.split("@")[0] || "Someone"} (${v.device || v.ip})`;
  const showStatus = (st: ShareStatus) => {
    onBox.checked = st.enabled;
    more.classList.toggle("hidden", !st.enabled);
    if (!st.enabled) {
      hint.textContent = "Off. Turn it on to connect to this computer from your other devices with Glance.";
      hint.className = "hint";
    } else if (st.address) {
      const n = st.viewers.length;
      hint.textContent =
        `On at ${st.address}, reachable only through Tailscale. ` +
        (n ? `${n === 1 ? "1 person is" : `${n} people are`} viewing.` : "Nobody is viewing.");
      hint.className = "hint ok";
    } else if (st.error) {
      hint.textContent = `Waiting to start: ${st.error} Glance keeps trying.`;
      hint.className = "hint err";
    } else {
      hint.textContent = "Starting…";
      hint.className = "hint";
    }
    // Banner: who is viewing, with a way to disconnect them.
    if (st.viewers.length) {
      $("share-text").textContent =
        st.viewers.length === 1
          ? `${who(st.viewers[0])} is viewing this screen`
          : `${st.viewers.map(who).join(", ")} are viewing this screen`;
      banner.dataset.ids = st.viewers.map((v) => v.id).join(",");
      banner.classList.remove("hidden");
    } else {
      banner.classList.add("hidden");
    }
  };
  const showSettings = () => {
    whoBtns.forEach((b) => b.classList.toggle("active", (b.dataset.who === "others") === settings.others));
    viewOnly.checked = settings.viewOnly;
    pass.placeholder = settings.hasPassword
      ? "A password is set. Type a new one, or leave empty and Save to remove it"
      : "Password for other VNC viewers (optional)";
    [...monSeg.children].forEach((b) => b.classList.toggle("active", Number((b as HTMLElement).dataset.i) === settings.monitor));
  };
  const save = async (patch: Partial<ShareSettings>) => {
    settings = { ...settings, ...patch };
    showStatus(await invoke<ShareStatus>("share_set", { settings }));
    settings = await invoke<ShareSettings>("share_settings");
    showSettings();
  };

  const monitors = await invoke<{ index: number; label: string }[]>("share_monitors").catch(() => []);
  if (monitors.length > 1) {
    monSeg.classList.remove("hidden");
    for (const m of monitors) {
      const b = document.createElement("button");
      b.type = "button";
      b.dataset.i = String(m.index);
      b.textContent = m.label;
      b.addEventListener("click", () => save({ monitor: m.index }));
      monSeg.append(b);
    }
  }

  onBox.addEventListener("change", () => save({ enabled: onBox.checked }));
  whoBtns.forEach((b) => b.addEventListener("click", () => save({ others: b.dataset.who === "others" })));
  viewOnly.addEventListener("change", () => save({ viewOnly: viewOnly.checked }));
  $("share-pass-save").addEventListener("click", async () => {
    try {
      await invoke("share_set_password", { password: pass.value || null });
      toast(pass.value ? "Password saved." : "Password removed.", "ok");
      pass.value = "";
    } catch (e) {
      toast(`Couldn't save the password: ${e}`, "err");
    }
    settings = await invoke<ShareSettings>("share_settings");
    showSettings();
  });
  $("share-stop").addEventListener("click", () => {
    for (const id of (banner.dataset.ids ?? "").split(",").filter(Boolean)) invoke("share_disconnect", { id: Number(id) });
  });

  // Someone who isn't one of your devices wants in.
  const ask = $<HTMLDialogElement>("share-ask");
  let asking: number | null = null;
  const answer = (allow: boolean) => {
    if (asking !== null) invoke("share_answer", { id: asking, allow });
    asking = null;
    ask.close();
  };
  $("share-allow").addEventListener("click", () => answer(true));
  $("share-deny").addEventListener("click", () => answer(false));
  ask.addEventListener("cancel", () => answer(false));
  listen<{ id: number; login: string; device: string }>("share-request", (e) => {
    if (asking !== null) invoke("share_answer", { id: asking, allow: false });
    asking = e.payload.id;
    $("share-ask-text").textContent = `${e.payload.login} wants to view and control this computer from ${e.payload.device}. If you don't answer within 30 seconds, they're turned away.`;
    if (!ask.open) ask.showModal();
    appWindow.setFocus().catch(() => {});
  });
  listen<number>("share-request-closed", (e) => {
    if (asking === e.payload) {
      asking = null;
      ask.close();
    }
  });

  listen<ShareStatus>("share-status", (e) => showStatus(e.payload));
  listen<ShareSettings>("share-settings", async () => {
    settings = await invoke<ShareSettings>("share_settings");
    showSettings();
  });
  showSettings();
  showStatus(await invoke<ShareStatus>("share_status"));
}

/** macOS: Screen Sharing on this Mac, so other devices can connect to it. */
function initMacSharing() {
  if (plat.os !== "macos" || !isMainWindow) return;
  $("mac-share-field").classList.remove("hidden");
  const hint = $("mac-share-status");
  const onBtn = $<HTMLButtonElement>("mac-share-on");
  const refresh = async () => {
    const on = await invoke<boolean>("mac_sharing_status").catch(() => false);
    onBtn.classList.toggle("hidden", on);
    hint.className = on ? "hint ok" : "hint";
    hint.textContent = on
      ? "On. Devices on your tailnet can connect to this Mac. Choose who can log in, or set a password for other VNC viewers, in Sharing settings."
      : "Off. Turn it on so you can connect to this Mac from your other devices.";
  };
  onBtn.addEventListener("click", async () => {
    onBtn.disabled = true;
    hint.textContent = "Waiting for your administrator password…";
    hint.className = "hint";
    try {
      await invoke("mac_sharing_enable");
    } catch (e) {
      toast(`Couldn't turn on Screen Sharing: ${e}. Turn it on in Sharing settings instead.`, "err", 8000);
    } finally {
      onBtn.disabled = false;
      refresh();
    }
  });
  $("mac-share-open").addEventListener("click", () =>
    invoke("mac_sharing_open").catch((e) => toast(`Couldn't open System Settings: ${e}`, "err")),
  );
  // Check again whenever Settings opens (it may have changed in System Settings).
  document.querySelectorAll("[data-settings]").forEach((b) => b.addEventListener("click", refresh));
  window.addEventListener("focus", () => $<HTMLDialogElement>("settings").open && refresh());
  refresh();
}

// ───────────────────────── Shortcut sheet ─────────────────────────

const shortcutsDlg = $<HTMLDialogElement>("shortcuts");
function openShortcuts() {
  const mac = plat.os === "macos";
  const chord = mac ? "⌃ ⌥ ⇧" : "Ctrl + Alt + Shift";
  const row = (k: string, d: string) => `<tr><td><kbd>${k}</kbd></td><td>${d}</td></tr>`;
  let html = "";
  if (plat.mobile) {
    html += `<h4>Touch</h4><table class="keys">${[
      row("Drag", "Move the pointer"),
      row("Tap", "Click"),
      row("Tap, then hold and drag", "Drag (click and hold)"),
      row("Two-finger tap", "Right-click"),
      row("Two-finger drag", "Scroll"),
      row("Pinch", "Zoom"),
    ].join("")}</table>`;
  } else {
    html += `<h4>Glance</h4><table class="keys">${[
      row(`${chord} + F`, "Full screen"),
      row(`${chord} + S`, "Fit to window / actual pixels"),
      row(`${chord} + V`, "View only on/off"),
      row(`${chord} + M`, "Next monitor (when the machine has several)"),
      row(`${chord} + T`, "Connect another machine in a new tab"),
      row(`${chord} + ← / →`, "Previous / next tab"),
      row(`${chord} + N`, "New window"),
      row(`${chord} + Q`, "Disconnect"),
      row(`${chord} + /`, "This list"),
    ].join("")}</table>
    <p class="hint">Move the mouse to the top edge to show the toolbar. Drop files onto the screen to send them with Taildrop.</p>`;
  }
  if (!mac) {
    html += `<h4>Windows keys on a Mac${plat.mobile ? "" : " (with Ctrl → ⌘ on)"}</h4><table class="keys">${[
      row("Left Ctrl", "⌘ Command, so Ctrl+C / V / X / Z / A / Tab work as on Windows"),
      row("Right Ctrl, or the Windows key", "⌃ Control"),
      row("Alt", "⌥ Option"),
      row("Ctrl + Space", "Spotlight"),
      row("Ctrl + Q / W", "Quit app / close window"),
      row("Ctrl + Shift + 4", "Screenshot of an area"),
    ].join("")}</table>`;
  } else {
    html += `<h4>Keys</h4><p class="hint">⌘, ⌥, ⌃ and ⇧ go to the remote machine as they are. On Windows and Linux machines, ⌘ acts as the Windows / Super key.</p>`;
  }
  $("shortcuts-body").innerHTML = html;
  shortcutsDlg.showModal();
}
$("shortcuts-close").addEventListener("click", () => shortcutsDlg.close());
shortcutsDlg.addEventListener("click", (e) => e.target === shortcutsDlg && shortcutsDlg.close());
shortcutsDlg.addEventListener("close", () => inSession && canvas.focus());

async function boot() {
  try {
    plat = await invoke<Platform>("platform");
  } catch {
    /* keep Windows defaults */
  }
  document.documentElement.dataset.os = plat.os;
  document.documentElement.classList.toggle("mobile", plat.mobile);

  // On a Mac the real ⌘ key already maps to Command, so the Ctrl→⌘ remap is off and hidden.
  if (localStorage.getItem("glance.ctrlIsCmd") === null) settings.ctrlIsCmd = plat.os === "windows";
  view.ctrlIsCmd = settings.ctrlIsCmd;
  $("tb-cmd").classList.toggle("hidden", plat.os === "macos" || plat.mobile);
  $("m-cmd-row").classList.toggle("hidden", plat.os === "macos" || plat.mobile);
  $("tb-full").classList.toggle("hidden", plat.mobile);
  $("tb-kbd").classList.toggle("hidden", !plat.mobile);
  document.querySelectorAll(".desktop-only").forEach((e) => e.classList.toggle("hidden", plat.mobile));

  syncToggles();
  initWindowChrome();
  initFileDrop();
  if (windowTarget) {
    // A window opened for one machine: straight to its login.
    $("home").classList.add("hidden");
    openLogin(windowTarget);
    return;
  }
  initSettings({
    mobile: plat.mobile,
    // Only the main window checks for updates.
    checks: isMainWindow,
    busy: () => tabs.length > 0 || $<HTMLDialogElement>("login").open,
  });
  initBackground();
  initSharing();
  initMacSharing();
  if (plat.discovery) {
    loadPeers();
  } else {
    $("tailnet-section").classList.add("hidden");
    $("refresh").classList.add("hidden");
    $("manual-title").textContent = "Add a machine";
    $<HTMLInputElement>("manual-host").placeholder = "Tailscale IP or MagicDNS name";
    renderSaved();
  }
}

boot();
