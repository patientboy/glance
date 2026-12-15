// Tests for the delivery pipeline tool: `node --test .claude/pipeline/` (also run in CI).
import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { gateValue, exitChecks, isSource } from "./pipeline.mjs";

const TOOL = fileURLToPath(new URL("./pipeline.mjs", import.meta.url));
const ROOT = path.resolve(path.dirname(TOOL), "..", "..");
const filler = "\n" + "Body text. ".repeat(30);

test("gate lines are read the way people write them", () => {
  assert.equal(gateValue("Gate: READY" + filler, "Gate"), "READY");
  assert.equal(gateValue("**Gate:** pass with conditions.", "Gate"), "PASS WITH CONDITIONS");
  assert.equal(gateValue("Code gate: FAIL\n...\nCode gate: PASS", "Code gate"), "PASS"); // the last one counts
  assert.equal(gateValue("Gateway: READY", "Gate"), null);
  assert.equal(gateValue("nothing here", "Gate"), null);
});

test("product source is everything the app is built from", () => {
  for (const p of ["src/main.ts", "src-tauri/src/lib.rs", "index.html", ".github/workflows/build.yml", "package.json"]) assert.ok(isSource(p), p);
  for (const p of ["docs/screen-sharing.md", ".claude/agents/x.md", "CLAUDE.md", "README.md", "../elsewhere/x.ts", ""]) assert.ok(!isSource(p), p);
});

test("a stage is left only when its document carries its gate line", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "glance-wi-"));
  const it = { stage: "requirements" };
  assert.ok(exitChecks(it, dir).some(([ok]) => !ok));
  fs.writeFileSync(path.join(dir, "00-request.md"), "Please add a thing to Glance.");
  fs.writeFileSync(path.join(dir, "01-requirements.md"), "# Requirements\n\nGate: BLOCKED" + filler);
  assert.ok(exitChecks(it, dir).some(([ok]) => !ok), "BLOCKED must not pass");
  fs.writeFileSync(path.join(dir, "01-requirements.md"), "# Requirements\n\nGate: READY" + filler);
  assert.ok(exitChecks(it, dir).every(([ok]) => ok));

  const verify = { stage: "verify" };
  fs.writeFileSync(path.join(dir, "05-implementation.md"), "Gate: READY\nChecks: PASS" + filler);
  fs.writeFileSync(path.join(dir, "05-code-review.md"), "Review gate: PASS" + filler);
  fs.writeFileSync(path.join(dir, "03-security-review.md"), "Gate: PASS\nCode gate: FAIL" + filler);
  fs.writeFileSync(path.join(dir, "04-ux-review.md"), "Gate: NOT APPLICABLE\nVerification gate: NOT APPLICABLE" + filler);
  assert.ok(exitChecks(verify, dir).some(([ok]) => !ok), "a failed code review must block");
  fs.appendFileSync(path.join(dir, "03-security-review.md"), "\nCode gate: PASS\n");
  assert.ok(exitChecks(verify, dir).every(([ok]) => ok));
});

// Each run gets its own empty delivery folder, so the repository's real state never matters.
let delivery = fs.mkdtempSync(path.join(os.tmpdir(), "glance-delivery-"));
const hook = (cmd, input) =>
  spawnSync(process.execPath, [TOOL, cmd], { input, encoding: "utf8", env: { ...process.env, GLANCE_PIPELINE_DELIVERY: delivery } }).stdout;
const setState = (st) => fs.writeFileSync(path.join(delivery, "pipeline-state.json"), JSON.stringify(st));
const editMain = () => hook("hook-gate", JSON.stringify({ tool_input: { file_path: path.join(ROOT, "src", "main.ts") } }));
const denied = (out) => out !== "" && JSON.parse(out).hookSpecificOutput.permissionDecision === "deny";

test("the edit gate refuses product source without an open work item, and nothing else", () => {
  const deny = JSON.parse(hook("hook-gate", JSON.stringify({ tool_input: { file_path: path.join(ROOT, "src", "main.ts") } })));
  assert.equal(deny.hookSpecificOutput.permissionDecision, "deny");
  assert.equal(hook("hook-gate", JSON.stringify({ tool_input: { file_path: path.join(ROOT, "docs", "x.md") } })), "");
  assert.equal(hook("hook-gate", JSON.stringify({ tool_input: { file_path: path.join(os.tmpdir(), "elsewhere.ts") } })), "");
  assert.equal(hook("hook-gate", "not json"), "", "a broken hook input lets the action through");
});

test("the prompt hook always answers with context", () => {
  const out = JSON.parse(hook("hook-prompt", ""));
  assert.match(out.hookSpecificOutput.additionalContext, /^\[Delivery pipeline\]/);
});

test("the edit gate opens at implement, verify and release, and under a current bypass", () => {
  delivery = fs.mkdtempSync(path.join(os.tmpdir(), "glance-delivery-"));
  const at = (stage, bypass = null) => setState({ active: "WI-001", bypass, items: { "WI-001": { id: "WI-001", stage } } });
  for (const stage of ["requirements", "design", "security", "ux", "done", "cancelled"]) {
    at(stage);
    assert.ok(denied(editMain()), stage);
  }
  for (const stage of ["implement", "verify", "release"]) {
    at(stage);
    assert.equal(editMain(), "", stage);
  }
  const hour = 3600 * 1000;
  at("design", { reason: "owner said skip", until: new Date(Date.now() + hour).toISOString() });
  assert.equal(editMain(), "", "current bypass");
  at("design", { reason: "owner said skip", until: new Date(Date.now() - hour).toISOString() });
  assert.ok(denied(editMain()), "a lapsed bypass no longer applies");
});

test("on Windows, a different case of the same path is still product source", { skip: process.platform !== "win32" && "Windows only" }, () => {
  delivery = fs.mkdtempSync(path.join(os.tmpdir(), "glance-delivery-"));
  const out = hook("hook-gate", JSON.stringify({ tool_input: { file_path: path.join(ROOT.toUpperCase(), "SRC", "MAIN.TS") } }));
  assert.ok(denied(out));
});

test("start opens a work item with or without a track", () => {
  for (const args of [["Warn before login"], ["Warn before login", "--track", "fast"]]) {
    delivery = fs.mkdtempSync(path.join(os.tmpdir(), "glance-delivery-"));
    const r = spawnSync(process.execPath, [TOOL, "start", ...args], { encoding: "utf8", env: { ...process.env, GLANCE_PIPELINE_DELIVERY: delivery } });
    assert.equal(r.status, 0, r.stdout + r.stderr);
    const st = JSON.parse(fs.readFileSync(path.join(delivery, "pipeline-state.json"), "utf8"));
    assert.equal(st.items["WI-001"].title, "Warn before login");
    assert.equal(st.items["WI-001"].track, args.length > 1 ? "fast" : "standard");
  }
});
