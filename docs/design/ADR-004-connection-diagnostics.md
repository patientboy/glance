# ADR-004: Connection diagnostics: a credential-free probe and an export safe by type

Status: proposed (WI-004)  
Date: 2026-12-16

## Context

CORE-04 shows which step of a failed connection broke and lets the person copy details for
support. The check talks to the same server a failed login just reached, reads Tailscale's full
status (names, tailnet, peers' endpoints) and produces text meant to leave the machine. Two things
must hold by construction rather than by care: the check can never send a credential or approve an
identity, and the exported text can never carry a name, address or secret.

## Decision

- A separate command, `diagnose`, with its own probe (`rfb/probe.rs`), not a mode of `connect`.
  Its input has no username or password field (only "username set"). The probe writes only the
  12-byte client version, reads the hello and the security-type list (or the 3.3 server-chosen
  type and any refusal reason) with fixed bounds, and closes. It never chooses a security type.
- Identity is read with `trust::pinned` only; nothing in the check writes the trust or
  acknowledgement files or reaches `check_login`.
- One `tailscale status --json` process from a fixed install path, fixed arguments; one name
  lookup and one TCP connection to the first resolved address and the given port. Unreachable
  causes are a check-only typed enum from the failing step and `io::ErrorKind`; `FailKind` stays.
- The result is a typed `Report` (enums, numbers, a validated relay-region code, and `ServerText`
  that only a cleaner can build). Names and addresses are used inside the run for matching and
  cleaning, then dropped; they never enter the `Report` or reach the webview. The export text is
  rendered in Rust from the `Report`.
- Runs live in their own registry beside `Tabs`, so diagnostics can't move WI-003's records or
  caps.

## Consequences

- Two new commands (`diagnose`, `diagnose_cancel`), no new capability, plugin or stored data.
- The export can't include the server's reason for an earlier login failure (not re-readable
  without credentials); it includes refusal reasons the check reads itself.
- Path (direct or relayed) comes from one status snapshot and may read "not known yet".
- Rejected: building the export in the page with a string scrubber (needs the raw names in the
  webview, fails open); reusing `rfb::start` with a stop flag (threads through the login path);
  `tailscale ping` or a second CLI call (traffic and time, NFR-3, FR-8).
