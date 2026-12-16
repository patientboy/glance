# WI-001 Request

Date: 2026-12-15

## The owner's words

After being told that Apple (ARD) and VNC-password logins to servers Glance has never trusted
still have no server identity check, and asked whether Glance should warn or refuse before
sending them:

> Yes, warn, yes switch to the genome pallets but add additional colors that work with the
> palette since it is only three colors today. Update the icons.

This work item is the first part: **warn**. The palette and icons are WI-002.

## Context given to the owner

From the security review of WI-000 (W-03 in `docs/security/THREAT-MODEL.md`, backlog SEC-07):
Apple ARD logins use anonymous Diffie-Hellman, so whatever answers at the address gets the
macOS username and password; VNC-password logins send a DES response that can be cracked
offline. Glance prefers ARD whenever a username is set. Servers that proved an identity with an
encrypted login can no longer be downgraded to these (WI-000), but servers never pinned can.

## The owner's decisions at the checkpoint (2026-12-15)

- Build it as designed (assumptions Q1-Q3 accepted: remember only when ticked; encrypted login
  first when a server offers both; no global off switch).
- "Don't warn me again for this machine" is offered **for Tailscale machines only** (the
  security review's F-6): other addresses warn every time.
- "Don't connect" is the main button.
- Keep the reassurance line.
