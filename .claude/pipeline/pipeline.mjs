#!/usr/bin/env node
/**
 * Glance's delivery pipeline: work items, stage gates, and two Claude Code hooks.
 *
 *   node .claude/pipeline/pipeline.mjs status              where things stand and what is needed next
 *   node .claude/pipeline/pipeline.mjs start "Title" [--track fast|standard]
 *   node .claude/pipeline/pipeline.mjs advance             next stage, if this one's checks pass
 *   node .claude/pipeline/pipeline.mjs back design "why"   return to an earlier stage (a review failed)
 *   node .claude/pipeline/pipeline.mjs track fast|standard
 *   node .claude/pipeline/pipeline.mjs changed             files changed since the work item opened
 *   node .claude/pipeline/pipeline.mjs list
 *   node .claude/pipeline/pipeline.mjs park | resume WI-003 | cancel "why"
 *   node .claude/pipeline/pipeline.mjs bypass "the owner's words" | bypass off
 *
 * A work item is a folder under docs/delivery holding one document per stage. A stage is left
 * only when its document exists and carries the gate line the next stage relies on:
 * requirements, design, security, ux, implement, verify, release, done.
 *
 * Hooks (wired in .claude/settings.json; both read the hook's JSON on stdin):
 *   hook-prompt  on every message: says whether a work item is open and what comes next
 *   hook-gate    before a file edit: refuses edits to product source until the open work item
 *                has reached the implement stage (or the owner has said to skip the process)
 *
 * Node's standard library only. A hook that hits an error lets the action through rather
 * than blocking work: the hooks are a guard rail, CI and review are the gates.
 */
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
// GLANCE_PIPELINE_DELIVERY points the state somewhere else (the tool's own tests only).
const DELIVERY = process.env.GLANCE_PIPELINE_DELIVERY || path.join(ROOT, "docs", "delivery");
const STATE = path.join(DELIVERY, "pipeline-state.json");
const LOG = path.join(DELIVERY, "LOG.md");
const RUN = "node .claude/pipeline/pipeline.mjs";

export const STAGES = ["requirements", "design", "security", "ux", "implement", "verify", "release", "done"];
const EDIT_STAGES = new Set(["implement", "verify", "release"]);
const ABOUT = {
  requirements: "product-analyst writes 01-requirements.md; the owner answers any blocking question",
  design: "systems-architect writes 02-design.md (and an ADR under docs/design/ when a decision needs one)",
  security: "security-reviewer (mode design) writes 03-security-review.md",
  ux: "ux-designer (mode design) writes 04-ux-review.md",
  implement: "build it to 02-design.md with tests; record it in 05-implementation.md",
  verify: "the check skill passes; code-reviewer, security-reviewer (mode code) and ux-designer (mode verify) sign off",
  release: "release-engineer confirms CI and writes 06-release.md; the owner decides on the tag",
  done: "merged; released when the owner tags a version",
};
// Product source: everything the app is built from. Anything else (docs, .claude, CLAUDE.md,
// README.md, the scratch of tools) is free to edit without a work item.
const SOURCE_TOP = new Set(["src", "src-tauri", "index.html", "public", "package.json", "package-lock.json",
  "vite.config.ts", "tsconfig.json", ".github"]);
const IGNORE_DIRS = new Set(["node_modules", "target", "gen", "dist", ".git"]);
const BYPASS_HOURS = 4;

const now = () => new Date().toISOString().slice(0, 19);
const readJson = (p, d) => { try { return JSON.parse(fs.readFileSync(p, "utf8")); } catch { return d; } };
const writeJson = (p, v) => { fs.mkdirSync(path.dirname(p), { recursive: true }); fs.writeFileSync(p, JSON.stringify(v, null, 2) + "\n"); };
const state = () => readJson(STATE, { active: null, bypass: null, items: {} });
const saveState = (s) => writeJson(STATE, s);
const itemDir = (it) => path.join(DELIVERY, it.folder);
const log = (line) => { fs.mkdirSync(DELIVERY, { recursive: true }); fs.appendFileSync(LOG, `- ${now().replace("T", " ")} ${line}\n`); };

function activeItem(s = state()) {
  const it = s.active && s.items[s.active];
  return it && !["done", "cancelled"].includes(it.stage) ? it : null;
}
function bypass(s = state()) {
  const b = s.bypass;
  return b && new Date(b.until) > new Date() ? b : null;
}

/** The value of the last `Label: VALUE` line in a stage document, upper-cased, markdown removed. */
export function gateValue(text, label) {
  const re = new RegExp(`^[\\s>*_#-]*${label.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\s*[*_]*\\s*:\\s*[*_\`]*\\s*(.+?)\\s*$`, "gim");
  let m, last = null;
  while ((m = re.exec(text))) last = m[1];
  return last === null ? null : last.replace(/[*_`]/g, "").trim().replace(/\.$/, "").toUpperCase();
}
const passes = (v, allowed) => v !== null && allowed.some((a) => v === a || [" ", ",", "("].some((c) => v.startsWith(a + c)));

function needGate(checks, folder, name, label, allowed) {
  const file = path.join(folder, name);
  const text = fs.existsSync(file) ? fs.readFileSync(file, "utf8") : "";
  checks.push([text.length > 200, `${name} is written`]);
  const v = gateValue(text, label);
  checks.push([passes(v, allowed), `${name} has the line "${label}: ${allowed.join(" | ")}" (found: ${v ?? "no such line"})`]);
}

/** What must be true before the work item may leave its current stage. */
export function exitChecks(it, folder = itemDir(it)) {
  const c = [];
  switch (it.stage) {
    case "requirements": {
      const req = path.join(folder, "00-request.md");
      c.push([fs.existsSync(req) && fs.statSync(req).size > 20, "00-request.md holds the owner's request in their words"]);
      needGate(c, folder, "01-requirements.md", "Gate", ["READY"]);
      break;
    }
    case "design": {
      needGate(c, folder, "02-design.md", "Gate", ["READY"]);
      const text = fs.existsSync(path.join(folder, "02-design.md")) ? fs.readFileSync(path.join(folder, "02-design.md"), "utf8") : "";
      const v = gateValue(text, "Architecture change");
      c.push([v !== null && /^(YES|NO)\b/.test(v), `02-design.md has the line "Architecture change: YES | NO" (found: ${v ?? "no such line"})`]);
      break;
    }
    case "security": needGate(c, folder, "03-security-review.md", "Gate", ["PASS WITH CONDITIONS", "PASS"]); break;
    case "ux": needGate(c, folder, "04-ux-review.md", "Gate", ["APPROVED WITH CHANGES", "APPROVED", "NOT APPLICABLE"]); break;
    case "implement": needGate(c, folder, "05-implementation.md", "Gate", ["READY"]); break;
    case "verify":
      needGate(c, folder, "05-implementation.md", "Checks", ["PASS"]);
      needGate(c, folder, "05-code-review.md", "Review gate", ["PASS"]);
      needGate(c, folder, "03-security-review.md", "Code gate", ["PASS", "NOT APPLICABLE"]);
      needGate(c, folder, "04-ux-review.md", "Verification gate", ["PASS", "NOT APPLICABLE"]);
      break;
    case "release": needGate(c, folder, "06-release.md", "Gate", ["READY TO MERGE", "MERGED"]); break;
  }
  return c;
}

// ─────────────────────────────── files changed ───────────────────────────────
function sourceFiles() {
  const out = [];
  const walk = (dir) => {
    for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
      if (IGNORE_DIRS.has(e.name)) continue;
      const p = path.join(dir, e.name);
      if (e.isDirectory()) walk(p);
      else out.push(p);
    }
  };
  for (const top of SOURCE_TOP) {
    const p = path.join(ROOT, top);
    if (!fs.existsSync(p)) continue;
    if (fs.statSync(p).isDirectory()) walk(p);
    else out.push(p);
  }
  return out;
}
const manifest = () => Object.fromEntries(sourceFiles().map((p) => [path.relative(ROOT, p).split(path.sep).join("/"),
  createHash("sha256").update(fs.readFileSync(p)).digest("hex").slice(0, 16)]));

// ─────────────────────────────── commands ───────────────────────────────
function describe(it) {
  const lines = [];
  const b = bypass();
  if (b) lines.push(`Process skipped by the owner until ${b.until.slice(11, 16)}: "${b.reason}".`);
  if (!it) return [...lines, "No work item is open."].join("\n");
  lines.push(`${it.id} "${it.title}" (${it.track} track), stage ${STAGES.indexOf(it.stage) + 1} of ${STAGES.length}: ${it.stage}`);
  lines.push(`Next: ${ABOUT[it.stage]}`);
  for (const [ok, what] of exitChecks(it)) lines.push(`  [${ok ? "x" : " "}] ${what}`);
  lines.push(`Folder: docs/delivery/${it.folder}/`);
  return lines.join("\n");
}

const commands = {
  status() { console.log(describe(activeItem())); return 0; },
  start(args) {
    const s = state();
    if (activeItem(s)) { console.log(`Work item ${s.active} is still open. Finish it, park it, or cancel it first.`); return 1; }
    const ti = args.indexOf("--track");
    const track = ti >= 0 ? args[ti + 1] : "standard";
    const title = args.filter((_, i) => ti < 0 || (i !== ti && i !== ti + 1)).join(" ").trim();
    if (!title || !["fast", "standard"].includes(track)) { console.log('Usage: start "Title" [--track fast|standard]'); return 1; }
    const n = Object.keys(s.items).length + 1;
    const id = `WI-${String(n).padStart(3, "0")}`;
    const slug = title.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "").slice(0, 40);
    const it = { id, title, track, stage: "requirements", folder: `${id}-${slug}`, opened: now(), manifest: manifest(), history: [] };
    fs.mkdirSync(itemDir(it), { recursive: true });
    s.items[id] = it; s.active = id; saveState(s);
    log(`${id} opened: ${title} (${track})`);
    console.log(`Opened ${id}. Write the owner's request, word for word, to docs/delivery/${it.folder}/00-request.md.`);
    return 0;
  },
  advance() {
    const s = state(); const it = activeItem(s);
    if (!it) { console.log("No work item is open."); return 1; }
    const failed = exitChecks(it).filter(([ok]) => !ok);
    if (failed.length) { console.log(`${it.id} stays at "${it.stage}". Missing:\n` + failed.map(([, w]) => `  - ${w}`).join("\n")); return 1; }
    const from = it.stage;
    it.stage = STAGES[STAGES.indexOf(from) + 1];
    it.history.push({ at: now(), from, to: it.stage });
    saveState(s); log(`${it.id} ${from} -> ${it.stage}`);
    console.log(describe(it));
    return 0;
  },
  back(args) {
    const s = state(); const it = activeItem(s); const [to, ...why] = args;
    if (!it || !STAGES.includes(to) || STAGES.indexOf(to) >= STAGES.indexOf(it.stage) || !why.length) {
      console.log('Usage: back <earlier stage> "why"'); return 1;
    }
    it.history.push({ at: now(), from: it.stage, to, why: why.join(" ") });
    log(`${it.id} back from ${it.stage} to ${to}: ${why.join(" ")}`);
    it.stage = to; saveState(s); console.log(describe(it)); return 0;
  },
  track([t]) {
    const s = state(); const it = activeItem(s);
    if (!it || !["fast", "standard"].includes(t)) { console.log("Usage: track fast|standard (with a work item open)"); return 1; }
    it.track = t; saveState(s); log(`${it.id} track ${t}`); console.log(`${it.id} is on the ${t} track.`); return 0;
  },
  changed() {
    const it = activeItem();
    if (!it) { console.log("No work item is open."); return 1; }
    const before = it.manifest || {}; const after = manifest();
    const names = [...new Set([...Object.keys(before), ...Object.keys(after)])].sort()
      .filter((f) => before[f] !== after[f]).map((f) => `${!before[f] ? "added" : !after[f] ? "deleted" : "changed"}  ${f}`);
    console.log(names.length ? names.join("\n") : "No product source has changed since the work item opened.");
    return 0;
  },
  list() {
    for (const it of Object.values(state().items)) console.log(`${it.id}  ${it.stage.padEnd(12)} ${it.track.padEnd(8)} ${it.title}`);
    return 0;
  },
  park() {
    const s = state(); const it = activeItem(s);
    if (!it) { console.log("No work item is open."); return 1; }
    s.active = null; saveState(s); log(`${it.id} parked at ${it.stage}`); console.log(`${it.id} parked. Resume it with: resume ${it.id}`); return 0;
  },
  resume([id]) {
    const s = state();
    if (activeItem(s)) { console.log(`${s.active} is open. Park it first.`); return 1; }
    if (!s.items[id] || ["done", "cancelled"].includes(s.items[id].stage)) { console.log(`No open work item ${id}.`); return 1; }
    s.active = id; saveState(s); log(`${id} resumed`); console.log(describe(s.items[id])); return 0;
  },
  cancel(args) {
    const s = state(); const it = activeItem(s);
    if (!it || !args.length) { console.log('Usage: cancel "why" (with a work item open)'); return 1; }
    it.stage = "cancelled"; it.history.push({ at: now(), to: "cancelled", why: args.join(" ") }); s.active = null;
    saveState(s); log(`${it.id} cancelled: ${args.join(" ")}`); console.log(`${it.id} cancelled. Its documents stay.`); return 0;
  },
  bypass(args) {
    const s = state();
    if (args[0] === "off") { s.bypass = null; saveState(s); log("bypass ended"); console.log("The process applies again."); return 0; }
    if (!args.length) { console.log('Usage: bypass "the owner\'s words" | bypass off'); return 1; }
    const until = new Date(Date.now() + BYPASS_HOURS * 3600e3).toISOString().slice(0, 19);
    s.bypass = { reason: args.join(" "), until }; saveState(s);
    log(`bypass until ${until}: "${args.join(" ")}"`);
    console.log(`Product source edits allowed without a work item until ${until.slice(11, 16)}. Run the check skill before committing, and say afterwards which reviews did not happen.`);
    return 0;
  },
};

// ─────────────────────────────── hooks ───────────────────────────────
function hookPrompt() {
  const it = activeItem(); const b = bypass();
  let text;
  if (it) {
    text = `[Delivery pipeline] Work item ${it.id} "${it.title}" is open (${it.track} track), stage ${STAGES.indexOf(it.stage) + 1} of ${STAGES.length}: ${it.stage}. ` +
      `Next: ${ABOUT[it.stage]}. If this message continues that work, carry on with the deliver skill (\`${RUN} status\` lists what the stage still needs). ` +
      `If it is a separate request, say so and finish or park this one first. Product source edits are ${EDIT_STAGES.has(it.stage) ? "allowed" : "blocked until the implement stage"}.`;
  } else {
    text = "[Delivery pipeline] No work item is open. If this message asks for a change to Glance (a feature, behaviour, look or wording, " +
      "the build or CI, a bug fix), run the deliver skill before touching product source, which stays blocked until a work item reaches implement. " +
      "Questions, diagnosis and changes to docs/ or .claude/ need no work item. Only if the owner says to skip the process: " +
      `\`${RUN} bypass "<their words>"\`.`;
  }
  if (b) text += ` The owner has skipped the process until ${b.until.slice(11, 16)} ("${b.reason}").`;
  process.stdout.write(JSON.stringify({ hookSpecificOutput: { hookEventName: "UserPromptSubmit", additionalContext: text } }));
}

/** Whether a path (relative to the repository, forward slashes) is product source. */
export function isSource(rel) {
  if (!rel || rel.startsWith("..")) return false;
  const top = rel.split("/")[0];
  return SOURCE_TOP.has(top);
}

function hookGate(input) {
  const event = JSON.parse(input.replace(/^﻿/, "").trim() || "{}");
  const t = event.tool_input || {};
  const target = t.file_path || t.notebook_path;
  if (!target) return;
  const abs = path.isAbsolute(target) ? target : path.join(event.cwd || ROOT, target);
  // Windows paths are case-insensitive: SRC\\main.ts is src/main.ts.
  const fold = (p) => (process.platform === "win32" ? p.toLowerCase() : p);
  const rel = path.relative(fold(ROOT), fold(path.resolve(abs))).split(path.sep).join("/");
  if (path.isAbsolute(rel) || !isSource(rel)) return;
  const it = activeItem();
  if (bypass() || (it && EDIT_STAGES.has(it.stage))) return;
  const why = it
    ? `${rel} is product source, and work item ${it.id} is at stage "${it.stage}": source changes start at the implement stage, after the requirements, design, security and UX reviews. Finish this stage (${ABOUT[it.stage]}), then \`${RUN} advance\`. Reviewers write under docs/, never product code.`
    : `${rel} is product source and no work item is open. Start the delivery pipeline for this change (the deliver skill; \`${RUN} start "Title"\`), which opens source edits at its implement stage. If the owner has said in this conversation to skip the process, record their words first: \`${RUN} bypass "<their words>"\`.`;
  process.stdout.write(JSON.stringify({ hookSpecificOutput: { hookEventName: "PreToolUse", permissionDecision: "deny", permissionDecisionReason: why } }));
}

// ─────────────────────────────── main ───────────────────────────────
async function main(argv) {
  const [cmd, ...args] = argv;
  if (cmd === "hook-prompt" || cmd === "hook-gate") {
    try {
      const input = cmd === "hook-gate" ? fs.readFileSync(0, "utf8") : "";
      cmd === "hook-prompt" ? hookPrompt() : hookGate(input);
    } catch { /* a broken hook never blocks work */ }
    return 0;
  }
  if (!commands[cmd]) { console.log(fs.readFileSync(fileURLToPath(import.meta.url), "utf8").split("*/")[0]); return cmd ? 1 : 0; }
  return commands[cmd](args);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exitCode = await main(process.argv.slice(2));
}
