# WI-004 Request

Date: 2026-12-16

## The owner's words

After automatic reconnect (WI-003) was merged, the coordinator named CORE-04 (connection
diagnostics) and SEC-04 as the next P0 items. The owner answered:

> Start CORE-04

## The backlog item

CORE-04 (P0, `docs/delivery/BACKLOG.md`): Connection diagnostics: staged evidence (Tailscale,
peer, direct/relay, port, auth, certificate) and next steps; safe export.

## Context

WI-003 introduced typed failure kinds (`FailKind`) set where each failure happens, and
`tailscale status` checks in Rust. Today a failed connection shows one line of text. CORE-04
should tell the person which step failed and what to try next. "Safe export" means anything
copied or saved for support must leave out credentials and anything else private.

## The owner's decisions at the checkpoint (2026-12-16)

- After the reviews (security PASS WITH CONDITIONS, SEC-1..SEC-10; UX APPROVED WITH CHANGES,
  UX-1..UX-8): **Build it** as designed. Requirements assumptions Q1-Q6 and design choices D1-D4
  stand as recommended.
- Server reason text: **show, don't copy.** It is shown on screen as plain text (`textContent`
  only) and left out of "Copy details"; the copied text has only Glance's own wording. This
  replaces the design's "cleaned and cut to 200 characters" for the export (security F-1).
- After Stop on an automatic reconnect: **no automatic check**; the card offers "Check
  connection" and nothing contacts the machine until the person presses it (UX O-1). The step
  list starts closed (UX O-2).
