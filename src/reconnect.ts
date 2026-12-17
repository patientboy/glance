// Automatic reconnect: the schedule's rules (WI-003, 02-design.md). No DOM and only erasable
// TypeScript, so `node --experimental-strip-types --test scripts/reconnect.test.mjs` runs it as is.
// Rust decides what is retryable and enforces the limits that matter (Q1, the 8-send cap);
// these rules only pace the page.

/** Tries per drop (Q4). Setting it to 0 turns automatic reconnect off (rollback). */
export const MAX_TRIES = 8;
/** Nominal wait before try k (index k - 1), in seconds: 120 s in all (FR-3). */
export const WAITS_S = [1, 2, 4, 8, 15, 30, 30, 30];
/** Each wait varies by up to this fraction either way. */
export const JITTER = 0.2;
/** Connected this long, a later drop starts counting tries from 0 again (FR-4). */
export const RESET_AFTER_MS = 60_000;
/** Back online or in the foreground: at most one immediate try per tab in this time (FR-10). */
export const RESUME_GUARD_MS = 5_000;
/** Keys are ignored this long after the card appears for a drop (UX-4). */
export const KEY_GRACE_MS = 1_000;

export type Phase = "waiting" | "trying" | "offline" | "stopped" | "gaveUp" | "check" | "failed";

/** The phases in which Glance is still reconnecting by itself (Stop and Escape apply). */
export function isLooping(p: Phase | null | undefined): boolean {
  return p === "waiting" || p === "trying" || p === "offline";
}

/** The wait before try `k` (1-based) in ms, with jitter; `rand` returns [0, 1). */
export function waitBefore(k: number, rand: () => number = Math.random): number {
  const base = WAITS_S[Math.min(Math.max(k, 1), WAITS_S.length) - 1] * 1000;
  return Math.round(base * (1 - JITTER + 2 * JITTER * rand()));
}

/** Tries already made when a session drops: they carry on unless it stayed up for 60 s. */
export function triesAfterDrop(tries: number, connectedAt: number | null, now: number): number {
  return connectedAt !== null && now - connectedAt >= RESET_AFTER_MS ? 0 : tries;
}

/** A failure as Rust reported it. */
export type Outcome = { kind: string; retryable: boolean };

/** What follows a retryable drop or a failed try, given the tries made so far. */
export function afterFailure(tries: number, o: Outcome): Phase {
  // A question (identity or unverified login) stops the loop: no dialog, no further try (F-8).
  if (o.kind === "untrusted" || o.kind === "unverified") return "check";
  if (!o.retryable) return "failed";
  return tries >= MAX_TRIES ? "gaveUp" : "waiting";
}

/** Whether coming back online / to the foreground may try at once. */
export function mayResume(lastResumeAt: number | null, now: number): boolean {
  return lastResumeAt === null || now - lastResumeAt >= RESUME_GUARD_MS;
}

/** Whole seconds shown in "Reconnecting in N s": rounded up, never 0 (it is trying by then). */
export function secondsLeft(dueAt: number, now: number): number {
  return Math.max(1, Math.ceil((dueAt - now) / 1000));
}
