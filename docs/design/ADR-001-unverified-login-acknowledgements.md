# ADR-001: Acknowledging unverified logins in a separate store, with a Rust-offered approval

Status: accepted (WI-001)  
Date: 2026-12-15

## Context

Apple ARD (type 30) and VNC-password (type 2) logins can't prove which server answered. WI-001 makes
Glance stop before sending them to an endpoint that isn't pinned, and lets the person continue once
or remember the choice for that endpoint and login kind. Server identities already live in
`trusted-servers.json` (`HashMap<endpoint, Pin>`), and the app is asked through an error that starts
with a marker (`UNTRUSTED_SERVER `) that only Rust can produce.

## Decision

- Acknowledgements live in their own file, `unverified-logins.json`
  (`{ endpoint: { "ard"|"vnc": since } }`), managed by `rfb::trust` with the same atomic write and
  "damaged or unreadable trusts nothing" rules. `trusted-servers.json` is not changed.
- The stop uses its own marker, `UNVERIFIED_LOGIN `, made only by Rust's `Display` and scrubbed
  from every server reason along with the existing one.
- An approval (`ConnectOptions.unverified`) counts only for the endpoint and login kind Rust itself
  last offered, once, exactly like `offered` fingerprints. The decision runs before the security
  type byte is written, so a declined login leaves nothing but the version string on the wire.
- Reconnect in the same tab re-asks Rust and answers with the approval the tab already holds; Rust
  keeps no per-tab grant.
- Forget server identity clears pin, acknowledgement and pending offer together.

## Consequences

- A pin and an acknowledgement can't be confused: a pin still means "must use an encrypted login",
  an acknowledgement only means "don't warn". Older Glance versions ignore the new file.
- A remembered acknowledgement is silent even if a different server later answers there: accepted
  (THREAT-MODEL W-03).
- Any future automatic reconnect (CORE-05) must not pass `unverified` on its own: it must stop and
  show the overlay, so the person's choice is never replayed without them.
