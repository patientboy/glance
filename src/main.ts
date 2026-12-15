import { invoke, Channel } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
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

const settings = {
  ctrlIsCmd: localStorage.getItem("glance.ctrlIsCmd") !== "0",
  scale: (localStorage.getItem("glance.scale") ?? "fit") as "fit" | "native",
  save() {
    localStorage.setItem("glance.ctrlIsCmd", this.ctrlIsCmd ? "1" : "0");
    localStorage.setItem("glance.scale", this.scale);
  },
};

// ───────────────────────── Icons ─────────────────────────

const ICONS: Record<string, string> = {
  laptop: '<svg viewBox="0 0 24 24"><rect x="4" y="5" width="16" height="11" rx="1.5"/><path d="M2 19h20"/></svg>',
  desktop: '<svg viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="12" rx="1.5"/><path d="M9 20h6M12 16v4"/></svg>',
  server: '<svg viewBox="0 0 24 24"><rect x="4" y="4" width="16" height="7" rx="1.5"/><rect x="4" y="13" width="16" height="7" rx="1.5"/><path d="M8 7.5h.01M8 16.5h.01"/></svg>',
  phone: '<svg viewBox="0 0 24 24"><rect x="7" y="3" width="10" height="18" rx="2"/><path d="M11 18h2"/></svg>',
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
    card.addEventListener("click", () => openLogin({ host: p.ip, port: 5900, label: p.name, os: p.os }));
    grid.append(card);
  }
  renderSaved();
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
    card.addEventListener("click", () => openLogin({ host, port, label: p.label || host, os: p.os }));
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
  if (user.value && plat.savePasswords) {
    const saved = await invoke<string | null>("get_saved_password", { host: t.host, username: user.value });
    if (saved) {
      pass.value = saved;
      $<HTMLInputElement>("login-remember").checked = true;
    }
  }
  (user.value ? pass : user).focus();
}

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
    await startSession(t, username, password, quality);
    prefs.set(t.host, { username, quality, label: t.label, port: t.port, os: t.os, saved: true, used: Date.now() });
    if (username && plat.savePasswords) {
      if (remember && password) invoke("save_password", { host: t.host, username, password }).catch(() => {});
      else invoke("forget_password", { host: t.host, username }).catch(() => {});
    }
    login.close();
  } catch (err) {
    showLoginError(String(err));
  } finally {
    setLoginBusy(false);
  }
});

$("login-cancel").addEventListener("click", () => login.close());
$("quality").addEventListener("click", (e) => {
  const q = (e.target as HTMLElement).closest<HTMLButtonElement>("button")?.dataset.q as Quality | undefined;
  if (q) setQuality(q);
});

// ───────────────────────── Session ─────────────────────────

const canvas = $<HTMLCanvasElement>("screen");
const ctx = canvas.getContext("2d", { alpha: false, desynchronized: true })!;
const stage = $("stage");
let fbW = 0;
let fbH = 0;
let sessionId = 0;
let inSession = false;
let lastConnect: { t: Target; username: string; password: string; quality: Quality } | null = null;

async function startSession(t: Target, username: string, password: string, q: Quality) {
  const my = ++sessionId;
  const channel = new Channel<ArrayBuffer | number[]>();
  channel.onmessage = (m) => {
    if (my !== sessionId) return;
    onEvent(m instanceof ArrayBuffer ? m : new Uint8Array(m).buffer);
  };
  await invoke("connect", { opts: { host: t.host, port: t.port, username, password, quality: q }, onEvent: channel });
  lastConnect = { t, username, password, quality: q };
  showSession(t);
}

function showSession(t: Target) {
  inSession = true;
  $("home").classList.add("hidden");
  $("session").classList.remove("hidden");
  $("tb-name").textContent = t.label;
  $("tb-stats").textContent = "";
  hideOverlay();
  appWindow.setTitle(`${t.label} · Glance`).catch(() => {});
  invoke("push_clipboard");
  showToolbar();
  canvas.focus();
}

async function endSession() {
  sessionId++;
  inSession = false;
  releaseAllKeys();
  soft.hide();
  touch.reset();
  lastCursor = null;
  await invoke("disconnect");
  canvas.style.cursor = "default";
  $("session").classList.add("hidden");
  $("home").classList.remove("hidden");
  appWindow.setTitle("Glance").catch(() => {});
  if (await appWindow.isFullscreen()) appWindow.setFullscreen(false);
}

const utf8 = new TextDecoder();

function onEvent(buf: ArrayBuffer) {
  const dv = new DataView(buf);
  switch (dv.getUint8(0)) {
    case 1: // INIT
      resizeFb(dv.getUint16(1, true), dv.getUint16(3, true));
      break;
    case 2: // BATCH
      applyBatch(buf, dv);
      break;
    case 3: {
      // STATS
      const fps = dv.getUint32(1, true);
      const kbps = dv.getUint32(5, true);
      const rate = kbps >= 1000 ? `${(kbps / 1000).toFixed(1)} Mb/s` : `${kbps} kb/s`;
      $("tb-stats").textContent = `${fbW}×${fbH} · ${fps} fps · ${rate}`;
      break;
    }
    case 4: // BELL
      stage.classList.remove("bell");
      void stage.offsetWidth;
      stage.classList.add("bell");
      break;
    case 5: // CLOSED
      inSession = false;
      releaseAllKeys();
      showOverlay("Disconnected", utf8.decode(new Uint8Array(buf, 1)), false);
      break;
  }
}

function applyBatch(buf: ArrayBuffer, dv: DataView) {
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
        if (w && h) ctx.putImageData(new ImageData(new Uint8ClampedArray(buf, o, len), w, h), x, y);
        o += len;
        break;
      }
      case 1: {
        const sx = dv.getUint16(o, true);
        const sy = dv.getUint16(o + 2, true);
        if (w && h) ctx.drawImage(canvas, sx, sy, w, h, x, y, w, h);
        o += 4;
        break;
      }
      case 2:
        ctx.fillStyle = `rgb(${dv.getUint8(o)},${dv.getUint8(o + 1)},${dv.getUint8(o + 2)})`;
        ctx.fillRect(x, y, w, h);
        o += 4;
        break;
      case 3:
        resizeFb(w, h);
        break;
      case 4: {
        const len = w * h * 4;
        setCursor(new Uint8ClampedArray(buf, o, len), x, y, w, h);
        o += len;
        break;
      }
    }
  }
}

function resizeFb(w: number, h: number) {
  fbW = w;
  fbH = h;
  canvas.width = w;
  canvas.height = h;
  ctx.fillStyle = "#000";
  ctx.fillRect(0, 0, w, h);
  layout();
}

const cursorCanvas = document.createElement("canvas");
let lastCursor: { url: string; w: number; h: number; hx: number; hy: number } | null = null;
function setCursor(px: Uint8ClampedArray, hx: number, hy: number, w: number, h: number) {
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

function layout() {
  if (!fbW) return;
  const native = settings.scale === "native";
  stage.classList.toggle("scroll", native);
  if (native) {
    // One remote pixel per physical screen pixel: razor sharp on high-DPI Windows displays.
    canvas.style.width = `${fbW / devicePixelRatio}px`;
    canvas.style.height = `${fbH / devicePixelRatio}px`;
  } else {
    const s = Math.min(stage.clientWidth / fbW, stage.clientHeight / fbH);
    canvas.style.width = `${Math.floor(fbW * s)}px`;
    canvas.style.height = `${Math.floor(fbH * s)}px`;
  }
  $("tb-scale-label").textContent = native ? "1:1" : "Fit";
  touch.placeCursor();
}
new ResizeObserver(layout).observe(stage);

// ───────────────────────── Mouse ─────────────────────────

let mask = 0;
let pos = { x: 0, y: 0 };
let movePending = false;

const send = {
  pointer: (m: number, x: number, y: number) => invoke("pointer", { mask: m, x, y }),
  key: (down: boolean, keysym: number) => invoke("key", { down, keysym }),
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
  if (!inSession || e.pointerType === "touch") return; // touch.ts handles fingers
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
    if (!inSession) return;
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
    if (!inSession || login.open || soft.owns(e)) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.isComposing || e.key === "Dead") return;
    const prev = held.get(e.code);
    if (e.repeat && prev !== undefined) {
      send.key(true, prev);
      return;
    }
    const ks = keysymFor(e, settings.ctrlIsCmd);
    if (ks === null) return;
    held.set(e.code, ks);
    send.key(true, ks);
  },
  true,
);

window.addEventListener(
  "keyup",
  (e) => {
    if (!inSession || login.open || soft.owns(e)) return;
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
  sendPointer: (m, x, y) => send.pointer(m, x, y),
  cursorImage: () => lastCursor,
});

const soft = initSoftKeyboard({
  input: $<HTMLTextAreaElement>("kbd-input"),
  bar: $("kbd-bar"),
  toggle: $("tb-kbd"),
  sendKey: (down, ks) => send.key(down, ks),
  active: () => inSession,
});
window.addEventListener("focus", () => {
  if (inSession) invoke("push_clipboard");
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
  if (e.clientY < 10) showToolbar();
});
toolbar.addEventListener("mouseleave", showToolbar);

function syncToggles() {
  $("tb-cmd").classList.toggle("on", settings.ctrlIsCmd);
  layout();
}

$("tb-close").addEventListener("click", endSession);
$("tb-cmd").addEventListener("click", () => {
  releaseAllKeys();
  settings.ctrlIsCmd = !settings.ctrlIsCmd;
  settings.save();
  syncToggles();
  canvas.focus();
});
$("tb-scale").addEventListener("click", () => {
  settings.scale = settings.scale === "fit" ? "native" : "fit";
  settings.save();
  syncToggles();
  canvas.focus();
});
$("tb-full").addEventListener("click", async () => {
  await appWindow.setFullscreen(!(await appWindow.isFullscreen()));
  canvas.focus();
});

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
  if (!lastConnect) return;
  const { t, username, password, quality: q } = lastConnect;
  showOverlay("Reconnecting…", t.label, true);
  try {
    await startSession(t, username, password, q);
  } catch (err) {
    showOverlay("Couldn't reconnect", String(err), false);
  }
});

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
  $("tb-cmd").classList.toggle("hidden", plat.os === "macos" || plat.mobile);
  $("tb-full").classList.toggle("hidden", plat.mobile);
  $("tb-kbd").classList.toggle("hidden", !plat.mobile);

  syncToggles();
  initSettings({
    mobile: plat.mobile,
    busy: () => inSession || $<HTMLDialogElement>("login").open,
  });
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
