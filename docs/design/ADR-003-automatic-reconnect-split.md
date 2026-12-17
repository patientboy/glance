# ADR-003: Automatic reconnect: schedule in the page, kinds, Q1 and limits enforced in Rust

Status: proposed (WI-003, revision 2 after the design security review)  
Date: 2026-12-16

## Context

CORE-05 retries a dropped session by itself, sending the in-memory password with nobody at the
keyboard. Whether to retry needs a failure kind that server text can't influence; today errors are
strings. The owner decided (Q1) that an automatic try may reuse a tab's one-time "Connect anyway"
for an ARD / VNC-password login only when Rust confirms on that try that the address is a Tailscale
machine. ADR-001 had said an automatic reconnect must never pass `unverified`. The security review
(F-1) showed that the 100.64/10 peer range alone is answered by whoever runs the network while
Tailscale is down, which is exactly when automatic tries run.

## Decision

- The schedule, countdown, Stop / Reconnect now, offline and mobile-background pauses live in
  `src/main.ts` (rules in `src/reconnect.ts`). The password stays in webview memory (SEC-04).
- Rust sets `FailKind` where a failure happens and decides `retryable`. Once password-derived bytes
  are written, nothing is retryable until the server accepts the login.
- An automatic try is `connect` with `automatic: true`. Rust drops any page approval, requires a
  live per-tab record for the same endpoint, and counts a one-time "Connect anyway" or a remembered
  "don't warn again" only when **Tailscale is confirmed to carry the socket**: on desktop,
  `tailscale status` says `Running` and the socket's local address is one of its own Tailscale IPs.
  If Tailscale demonstrably doesn't carry it, the try ends `unreachable` (retryable) before a byte
  is exchanged. If it can't be told (no CLI, error, phones), ARD / VNC-password stops for the person.
  This amends ADR-001's last point.
- Rust backstops the page: records cleared on non-retryable results (endpoint-wide after a failed
  login or an identity problem), at most 8 password-sending automatic tries per endpoint between
  working sessions, and a per-tab generation so cancelled tries are never installed.
- A silent connection is found with an RFB probe (1×1 update request) after 12 s idle, ended at 25 s.

## Consequences

- No new command, capability or stored data; one boolean on `connect`'s input; a CLI call per
  automatic try to a tailnet address on desktop.
- Phones never reuse an ARD / VNC-password approval automatically (no way to confirm); the owner
  may relax this to "both ends in range" with a recorded residual.
- Manual connects keep the range rule (E-2); the same check there is a follow-up.
- The page can still mark a try manual (B4, as today); the automatic path itself carries no approval.
- Rejected: a Rust-owned loop (second copy of the password, more IPC); range-only or
  interface-listing evidence; TCP keepalive as the only liveness check.
