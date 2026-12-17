// Tests for src/reconnect.ts (npm run test:reconnect). Node 22+, no dependency: the module is
// erasable TypeScript, loaded with --experimental-strip-types.
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  MAX_TRIES,
  WAITS_S,
  RESET_AFTER_MS,
  RESUME_GUARD_MS,
  waitBefore,
  triesAfterDrop,
  afterFailure,
  mayResume,
  secondsLeft,
  isLooping,
} from "../src/reconnect.ts";

test("8 tries; waits 1, 2, 4, 8, 15, 30, 30, 30 s, 120 s nominal", () => {
  assert.equal(MAX_TRIES, 8);
  assert.deepEqual(WAITS_S, [1, 2, 4, 8, 15, 30, 30, 30]);
  const mid = () => 0.5;
  assert.deepEqual(
    WAITS_S.map((_, i) => waitBefore(i + 1, mid)),
    WAITS_S.map((s) => s * 1000),
  );
  assert.equal(WAITS_S.reduce((a, b) => a + b, 0), 120);
});

test("jitter stays within 20 %: all waits together 96-144 s", () => {
  const total = (r) => WAITS_S.reduce((sum, _, i) => sum + waitBefore(i + 1, () => r), 0);
  assert.equal(total(0), 96_000);
  assert.ok(Math.abs(total(0.999999) - 144_000) < 5);
  for (let i = 0; i < 200; i++) {
    for (let k = 1; k <= MAX_TRIES; k++) {
      const w = waitBefore(k);
      const base = WAITS_S[k - 1] * 1000;
      assert.ok(w >= base * 0.8 - 1 && w <= base * 1.2 + 1, `try ${k}: ${w}`);
    }
  }
  // Out-of-range tries clamp to the table.
  assert.equal(waitBefore(0, () => 0.5), 1000);
  assert.equal(waitBefore(20, () => 0.5), 30_000);
});

test("gives up after 8 tries; questions and other failures stop at once", () => {
  const drop = { kind: "dropped", retryable: true };
  for (let tries = 0; tries < MAX_TRIES; tries++) assert.equal(afterFailure(tries, drop), "waiting");
  assert.equal(afterFailure(MAX_TRIES, drop), "gaveUp");
  assert.equal(afterFailure(0, { kind: "untrusted", retryable: false }), "check");
  assert.equal(afterFailure(0, { kind: "unverified", retryable: false }), "check");
  for (const kind of ["loginFailed", "refused", "downgrade", "tampered", "protocol", "other", "notResumable", "cancelled"]) {
    assert.equal(afterFailure(0, { kind, retryable: false }), "failed", kind);
  }
  // The page never makes up retryable: a retryable flag decides, not the kind's name.
  assert.equal(afterFailure(0, { kind: "dropped", retryable: false }), "failed");
});

test("the count resets only after 60 s connected (flapping)", () => {
  const t0 = 1_000_000;
  assert.equal(triesAfterDrop(5, t0, t0 + RESET_AFTER_MS - 1), 5, "dropped again within 60 s: carries on");
  assert.equal(triesAfterDrop(5, t0, t0 + RESET_AFTER_MS), 0);
  assert.equal(triesAfterDrop(3, null, t0), 3);
});

test("back online / foreground: at most one immediate try per 5 s", () => {
  assert.equal(mayResume(null, 10), true);
  assert.equal(mayResume(1000, 1000 + RESUME_GUARD_MS - 1), false);
  assert.equal(mayResume(1000, 1000 + RESUME_GUARD_MS), true);
});

test("countdown is whole seconds, rounded up, never 'in 0 s'", () => {
  assert.equal(secondsLeft(10_000, 2_001), 8);
  assert.equal(secondsLeft(10_000, 9_999), 1);
  assert.equal(secondsLeft(10_000, 10_500), 1);
});

test("Stop and Escape apply only while reconnecting", () => {
  for (const p of ["waiting", "trying", "offline"]) assert.equal(isLooping(p), true, p);
  for (const p of ["stopped", "gaveUp", "check", "failed", null, undefined]) assert.equal(isLooping(p), false, String(p));
});
