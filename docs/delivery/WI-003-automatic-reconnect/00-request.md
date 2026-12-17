# WI-003 Request

Date: 2026-12-16

## The owner's words

After v0.5.0 was released and the backlog cleaned up, the coordinator proposed CORE-05 as the next
work item ("automatic reconnect: retry with a growing wait between tries, which you can cancel,
and never retry after a wrong password or a refused server identity"). The owner answered:

> Start CORE-05

## The backlog item

CORE-05 (P0, `docs/delivery/BACKLOG.md`): Automatic reconnect: bounded backoff, cancellable, no
retry on bad credentials or a refused identity.

## Context

Today a dropped session shows an overlay with a manual "Reconnect" button
(`overlay-retry` in `src/main.ts`), which reuses the tab's last connection, including a warning
the person already answered (WI-001), but never "remembers" anything new. Server identity checks
(SEC-01) and the unverified-login warning (WI-001, SEC-07) must keep stopping a login before any
credential is sent, on every automatic attempt too.

## The owner's decisions at the checkpoint (2026-12-16)

- Requirements Q1-Q4: Tailscale only; retry after a clean close; no setting; 8 tries (recorded in
  `01-requirements.md`).
- After the reviews (security PASS WITH CONDITIONS after one FAIL round; UX APPROVED WITH CHANGES):
  **Build it** as designed in the revised `02-design.md`.
- Phones (Android/iOS), where Glance can't confirm Tailscale carries the connection: **Stop and
  ask.** Mac (ARD) and VNC-password sessions on a phone never resend the password on their own;
  they show "Check before reconnecting". Encrypted logins still reconnect automatically.
