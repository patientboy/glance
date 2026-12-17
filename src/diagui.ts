// Connection check (WI-004): the check block, the "Check connection" dialog and the export
// preview. Every string, the server's words included, reaches the page through `textContent`
// or an attribute; glyphs are built with createElementNS. No HTML is parsed here (SEC-3).
import { invoke, Channel } from "@tauri-apps/api/core";
import * as dx from "./diagnose";

export type Target = { host: string; port: number; label: string; os?: string };

/** offer: only "Check connection" is shown and nothing has run (after Stop, owner's O-1). */
export type CheckState = "offer" | "waiting" | "running" | "done" | "cancelled" | "busy" | "invalid" | "error";

/** One check of one target, owned by a surface or a tab. */
export type Check = {
  target: Target;
  prior: dx.FailKind | null;
  usernameSet: boolean;
  /** This check's current run id (Rust keys runs by window and this). */
  run: number;
  state: CheckState;
  stages: (dx.StageEvent | undefined)[];
  report: dx.Report | null;
  /** A reconnect try to wait for before running (FR-7). */
  waitFor?: () => Promise<unknown> | undefined;
  /** Called on every change, and once more as `done` when a run finishes. */
  changed: () => void;
  done?: () => void;
  /** Others showing this same check (a tab that adopted the dialog's check, R-3). */
  watchers: (() => void)[];
  /** Adopted by a tab: shown by the dialog and the tab at once. */
  shared?: boolean;
  /** How many surfaces still show it; the last to let go cancels it (R-9). */
  holders: number;
};

let nextRun = 1;

export function newCheck(target: Target, prior: string | null, usernameSet: boolean, changed: () => void): Check {
  return { target, prior: dx.priorFor(prior), usernameSet, run: 0, state: "offer", stages: [], report: null, changed, watchers: [], holders: 1 };
}

/** A surface stops showing `c`: the last one cancels it (closing the dialog or the tab stops it, FR-8). */
export function releaseCheck(c: Check | null | undefined) {
  if (!c) return;
  c.holders -= 1;
  if (c.holders <= 0) cancelCheck(c, true);
}

/** Tells the owner and anyone else showing this check. */
function notify(c: Check) {
  c.changed();
  for (const w of c.watchers) w();
}

export const isLive = (c: Check | null | undefined) => !!c && (c.state === "running" || c.state === "waiting");

/** Runs (or re-runs) a check; results stream into `stages`. */
export function runCheck(c: Check) {
  if (isLive(c)) cancelCheck(c, true);
  const my = (c.run = nextRun++);
  const wait = c.waitFor?.();
  c.stages = new Array(9).fill(undefined);
  c.report = null;
  c.state = wait ? "waiting" : "running";
  notify(c);
  const mine = () => c.run === my && c.state === "running";
  void (async () => {
    if (wait) {
      await wait.catch(() => {});
      if (c.run !== my || c.state !== "waiting") return;
      c.state = "running";
      notify(c);
    }
    const channel = new Channel<dx.StageEvent>();
    // A late event after a cancel or a newer run is dropped (run id and state).
    channel.onmessage = (e) => {
      if (!mine() || !dx.isStageEvent(e)) return;
      c.stages[e.stage - 1] = e;
      notify(c);
    };
    try {
      const r = await invoke<dx.Report>("diagnose", {
        run: my,
        host: c.target.host,
        port: c.target.port,
        usernameSet: c.usernameSet,
        prior: c.prior,
        onStage: channel,
      });
      if (!mine()) return;
      c.report = r;
      for (const s of r.stages) if (dx.isStageEvent(s)) c.stages[s.stage - 1] = s;
      c.state = "done";
    } catch (e) {
      if (!mine()) return;
      const code = (e as { code?: unknown } | null)?.code;
      c.state = code === "busy" ? "busy" : code === "invalid" ? "invalid" : code === "cancelled" ? "cancelled" : "error";
    }
    notify(c);
    if (c.state === "done") c.done?.();
  })();
}

/** Stops a run (Rust drops its socket and CLI). `quiet`: the owner is clearing it anyway. */
export function cancelCheck(c: Check | null | undefined, quiet = false) {
  if (!c || !isLive(c)) return;
  const run = c.run;
  c.state = "cancelled";
  invoke("diagnose_cancel", { run }).catch(() => {});
  if (!quiet) notify(c);
}

// ───────── Glyphs (UX-3): inline SVG built node by node ─────────

const SVG_NS = "http://www.w3.org/2000/svg";
type Shape = [string, Record<string, string>];
const SHAPES: Record<"passed" | "failed" | "cantCheck" | "info" | "dash", Shape[]> = {
  passed: [["polyline", { points: "5,12.5 10,17.5 19,7" }]],
  failed: [
    ["line", { x1: "6.5", y1: "6.5", x2: "17.5", y2: "17.5" }],
    ["line", { x1: "17.5", y1: "6.5", x2: "6.5", y2: "17.5" }],
  ],
  cantCheck: [
    ["circle", { cx: "12", cy: "12", r: "8.5" }],
    ["line", { x1: "6", y1: "6", x2: "18", y2: "18" }],
  ],
  info: [
    ["circle", { cx: "12", cy: "12", r: "8.5" }],
    ["line", { x1: "12", y1: "11", x2: "12", y2: "16" }],
    ["path", { d: "M12 7.75h.01" }],
  ],
  dash: [["line", { x1: "7", y1: "12", x2: "17", y2: "12" }]],
};

function svgFor(kind: keyof typeof SHAPES): SVGSVGElement {
  const svg = document.createElementNS(SVG_NS, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("stroke-width", "2.4");
  for (const [tag, attrs] of SHAPES[kind]) {
    const n = document.createElementNS(SVG_NS, tag);
    for (const [k, v] of Object.entries(attrs)) n.setAttribute(k, v);
    svg.append(n);
  }
  return svg;
}

const el = <K extends keyof HTMLElementTagNameMap>(tag: K, cls?: string, text?: string) => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
};

/** Sets a glyph slot: the shape (or spinner) and its hidden result word. */
function setGlyph(slot: HTMLElement, g: dx.Glyph | "none", word: string) {
  if (slot.dataset.g !== g) {
    slot.dataset.g = g;
    slot.className = `diag-glyph ${g}`;
    slot.replaceChildren();
    if (g === "running") slot.append(el("span", "spinner diag-spin"));
    else if (g !== "none" && g !== "pending") slot.append(svgFor(g));
    slot.append(el("span", "sr-only"));
  }
  slot.classList.toggle("hidden", g === "none");
  (slot.lastElementChild as HTMLElement).textContent = word;
}

// ───────── The check block ─────────

export type BlockOpts = {
  surface: dx.Ctx["surface"];
  ctx: (c: Check) => dx.Ctx;
  /** The step list is always shown and the block's own Check again / Copy links aren't (#diag). */
  dialog?: boolean;
  onCopy: (c: Check, from: HTMLElement) => void;
  onWake: (c: Check) => void;
  canWake: (c: Check) => boolean;
  announce: (text: string) => void;
};

export type Block = {
  root: HTMLElement;
  render: (c: Check | null) => void;
  /** Says the finished result once (the owner calls it only while the block is on show). */
  announce: (c: Check) => void;
};

/** Builds the block inside `root` once; `render` then updates it in place (focus stays put). */
export function mountBlock(root: HTMLElement, o: BlockOpts): Block {
  const id = root.id || "diag-block";
  const head = el("div", "diag-head");
  const glyph = el("span", "diag-glyph");
  const title = el("p", "diag-title");
  head.append(glyph, title);
  const note = el("p", "diag-note muted", "The connection worked, then was lost. Checked again now.");
  const step = el("p", "diag-step");
  const step2 = el("p", "diag-step muted");
  const server = el("p", "diag-server");
  const serverText = el("span");
  server.append(el("span", "muted", "The server said:"), " ", serverText);
  const list = el("ol", "diag-steps");
  list.id = `${id}-steps`;
  const rows = Array.from({ length: 9 }, () => {
    const li = el("li");
    const g = el("span", "diag-glyph");
    const name = el("span", "diag-name");
    const ev = el("span", "diag-ev");
    const text = el("span");
    text.append(name, " ", ev);
    li.append(g, text);
    list.append(li);
    return { li, g, name, ev };
  });
  const links = el("div", "diag-links");
  const link = (text: string) => {
    const b = el("button", "link", text);
    b.type = "button";
    links.append(b);
    return b;
  };
  const toggle = link("Show all steps");
  toggle.setAttribute("aria-expanded", "false");
  toggle.setAttribute("aria-controls", list.id);
  const again = link("Check again");
  const copy = link("Copy details");
  const wake = link("Wake");
  root.replaceChildren(head, note, step, step2, server, list, links);

  let current: Check | null = null;
  let open = false;
  toggle.addEventListener("click", () => {
    open = !open;
    render(current);
  });
  again.addEventListener("click", () => {
    if (!current) return;
    if (isLive(current)) cancelCheck(current);
    else runCheck(current);
  });
  copy.addEventListener("click", () => current?.report && o.onCopy(current, copy));
  wake.addEventListener("click", () => current && o.onWake(current));

  const show = (e: HTMLElement, on: boolean) => e.classList.toggle("hidden", !on);

  function render(c: Check | null) {
    if (c !== current) open = false; // the list starts closed for every new check (O-2)
    current = c;
    show(root, !!c);
    if (!c) return;
    const ctx = o.ctx(c);
    const live = isLive(c);
    const ran = c.state === "running" || c.state === "done";
    let s: dx.Summary | null = null;
    let g: dx.Glyph | "none" = "none";
    let word = "";
    let titleText = "";
    let stepText: string | undefined;
    let stepMuted = false;
    switch (c.state) {
      case "running": {
        const k = dx.firstOpen(c.stages);
        g = "running";
        word = "Checking:";
        titleText = "Checking the connection…";
        stepText = `${dx.stageName(k, ctx)} (${k} of 9)`;
        stepMuted = true;
        break;
      }
      case "waiting":
        g = "running";
        word = "Checking:";
        titleText = "Waiting for the current reconnect try to finish…";
        break;
      case "done":
        s = dx.summarize(c.stages, ctx);
        g = s.glyph;
        word = dx.hiddenWord({ stage: 0, result: s.glyph === "passed" ? "passed" : s.glyph === "failed" ? "failed" : "cantCheck", code: "checking" });
        titleText = s.title;
        stepText = s.step;
        break;
      case "cancelled":
        titleText = "Check cancelled.";
        break;
      case "busy":
        titleText = "Too many checks are running.";
        stepText = "Try again in a moment.";
        break;
      case "invalid":
        titleText = "Glance can't check this address.";
        break;
      case "error":
        titleText = "Glance couldn't run the check.";
        stepText = "Try again in a moment.";
        break;
      case "offer":
        break;
    }
    setGlyph(glyph, g, word);
    show(head, c.state !== "offer");
    title.textContent = titleText;
    show(note, ran && dx.wasConnected(c.prior));
    show(step, !!stepText);
    step.textContent = stepText ?? "";
    step.classList.toggle("muted", stepMuted);
    show(step2, !!s?.step2);
    step2.textContent = s?.step2 ?? "";
    // The server's words: text only, in quotes, labelled as theirs; never in the export.
    show(server, !!s?.server);
    serverText.textContent = s?.server ? `“${s.server}”` : "";

    const listOn = ran && (o.dialog || open);
    show(list, listOn);
    list.setAttribute("aria-busy", String(live));
    rows.forEach((r, i) => {
      const e = c.stages[i];
      const w = e ? dx.words(e, ctx) : { evidence: "" };
      setGlyph(r.g, dx.glyphFor(e), dx.hiddenWord(e));
      r.li.className = dx.glyphFor(e);
      r.name.textContent = dx.stageName(i + 1, ctx);
      r.ev.textContent = w.evidence;
    });

    show(toggle, ran && !o.dialog);
    toggle.textContent = open ? "Hide steps" : "Show all steps";
    toggle.setAttribute("aria-expanded", String(open));
    show(again, !o.dialog && c.state !== "invalid");
    again.textContent = live ? "Cancel" : c.state === "offer" ? "Check connection" : "Check again";
    show(copy, !o.dialog && c.state === "done" && !!c.report);
    const canWake = c.state === "done" && !!s?.wake && o.canWake(c);
    show(wake, canWake);
    wake.textContent = `Wake ${c.target.label}`;
    show(links, [toggle, again, copy, wake].some((b) => !b.classList.contains("hidden")));
  }

  return {
    root,
    render,
    announce: (c) => {
      if (c.state === "done") o.announce(dx.announcement(dx.summarize(c.stages, o.ctx(c)), o.ctx(c)));
    },
  };
}

// ───────── The export preview (UX-8) ─────────

export type CopyEnv = { os: () => string; mobile: () => boolean; toast: (msg: string, kind: "ok") => void };

let copyEnv: CopyEnv | null = null;
let copyText = "";
let copyReturn: HTMLElement | null = null;

const $ = (id: string) => document.getElementById(id) as HTMLElement;

/** Shows exactly the report's export text, read-only, before anything is copied. */
export function openCopy(text: string, from: HTMLElement | null) {
  const dlg = $("diag-copy") as HTMLDialogElement;
  copyText = text;
  copyReturn = from;
  $("diag-copy-text").textContent = text;
  $("diag-copy-err").classList.add("hidden");
  // The dialog gives focus back to what had it when it opened: make that the opener.
  from?.focus();
  dlg.showModal();
  $("diag-copy-go").focus();
}

function initCopy(env: CopyEnv) {
  copyEnv = env;
  const dlg = $("diag-copy") as HTMLDialogElement;
  $("diag-copy-back").addEventListener("click", () => dlg.close());
  dlg.addEventListener("close", () => {
    copyReturn?.focus();
    copyReturn = null;
  });
  $("diag-copy-go").addEventListener("click", async () => {
    try {
      // Exactly the report's text: nothing is added by the page (SEC-3).
      await navigator.clipboard.writeText(copyText);
      dlg.close();
      copyEnv?.toast("Copied. Passwords, names and addresses are left out.", "ok");
    } catch {
      const pre = $("diag-copy-text");
      const range = document.createRange();
      range.selectNodeContents(pre);
      const sel = getSelection();
      sel?.removeAllRanges();
      sel?.addRange(range);
      const err = $("diag-copy-err");
      err.textContent = dx.copyFallback(copyEnv?.os() ?? "", copyEnv?.mobile() ?? false);
      err.classList.remove("hidden");
      pre.focus();
    }
  });
}

// ───────── "Check connection" (the card menu's dialog) ─────────

export type DialogEnv = CopyEnv & {
  announce: (text: string) => void;
  setIcon: (el: HTMLElement, os?: string) => void;
  onWake: (t: Target) => void;
  canWake: (t: Target) => boolean;
};

let dialogEnv: DialogEnv | null = null;
let dialogCheck: Check | null = null;
let dialogBlock: Block | null = null;

export function initDiag(env: DialogEnv) {
  dialogEnv = env;
  initCopy(env);
  const dlg = $("diag") as HTMLDialogElement;
  dialogBlock = mountBlock($("diag-block"), {
    surface: "dialog",
    dialog: true,
    ctx: (c) => ({ machine: c.target.label, host: c.target.host, port: c.target.port, mobile: env.mobile(), surface: "dialog" }),
    onCopy: (c, from) => c.report && openCopy(c.report.export, from),
    onWake: (c) => env.onWake(c.target),
    canWake: (c) => env.canWake(c.target),
    announce: env.announce,
  });
  const again = $("diag-again");
  again.addEventListener("click", () => {
    if (!dialogCheck) return;
    if (isLive(dialogCheck)) cancelCheck(dialogCheck);
    else runCheck(dialogCheck);
  });
  $("diag-copy-btn").addEventListener("click", () => dialogCheck?.report && openCopy(dialogCheck.report.export, $("diag-copy-btn")));
  $("diag-close").addEventListener("click", () => dlg.close());
  // Escape or Close: the run is cancelled with the dialog, unless a tab has taken it over.
  // A close event that arrives after the dialog was opened again belongs to nothing (R-7).
  dlg.addEventListener("close", () => {
    if (dlg.open) return;
    releaseCheck(dialogCheck);
    dialogCheck = null;
  });
}

function syncDialog() {
  const c = dialogCheck;
  if (!c) return;
  dialogBlock?.render(c);
  const again = $("diag-again");
  again.textContent = isLive(c) ? "Cancel" : "Check again";
  $("diag-copy-btn").classList.toggle("hidden", !(c.state === "done" && c.report));
}

/** The dialog's check for this machine while it is waiting or running (one check per target, R-3). */
export function liveDialogCheck(t: Target): Check | null {
  const c = dialogCheck;
  return c && isLive(c) && c.target.host === t.host && c.target.port === t.port ? c : null;
}

/**
 * Opens the dialog for `t` and starts at once (or after the try in flight, FR-7). `returnTo`
 * gets focus back when the dialog closes (the machine's card, UX-4). Returns the check.
 */
export function openCheckDialog(
  t: Target,
  usernameSet: boolean,
  waitFor: () => Promise<unknown> | undefined,
  returnTo?: HTMLElement | null,
  prior: string | null = null,
): Check {
  const dlg = $("diag") as HTMLDialogElement;
  if (dlg.open) {
    releaseCheck(dialogCheck);
    dialogCheck = null;
    dlg.close();
  }
  // The dialog gives focus back to what had it when it opened.
  returnTo?.focus();
  $("diag-title").textContent = `Check connection to ${t.label}`;
  $("diag-sub").textContent = t.port === 5900 ? t.host : `${t.host}:${t.port}`;
  dialogEnv?.setIcon($("diag-icon"), t.os);
  const c = newCheck(t, prior, usernameSet, () => dialogCheck === c && syncDialog());
  c.waitFor = waitFor;
  c.done = () => dlg.open && dialogCheck === c && dialogBlock?.announce(c);
  dialogCheck = c;
  dlg.showModal();
  $("diag-close").focus();
  runCheck(c);
  return c;
}
