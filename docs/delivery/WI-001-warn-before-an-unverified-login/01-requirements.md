# WI-001 Requirements: Warn before an unverified login

Gate: READY
Track: standard (changes when credentials are sent and adds stored per-server state)
Risk flags: credentials | server identity | stored data

## For the owner (five lines)

1. Before Glance sends a Mac (ARD) or VNC password to a server it has never verified, it stops and asks; nothing is sent until you choose "Connect anyway".
2. A tick box lets you stop the question for that one machine; "Forget server identity" brings it back. There is no switch to turn warnings off everywhere.
3. When a server offers both the Apple login and an encrypted one, Glance picks the encrypted one, so it can check the server instead of warning.
4. Logins with no password, and servers already verified, never show the warning.
5. No question needs you before design; the defaults above are assumptions you can overrule.

## What is being asked, and why

Apple Screen Sharing (ARD, type 30) and classic VNC-password (type 2) logins give Glance no way to
check which server it is talking to: whatever answers at the address receives the macOS username
and password, or a response it can crack offline (THREAT-MODEL W-03, backlog SEC-07). The owner
wants people told before that happens, and given the choice; refusing was considered and rejected
because it would stop every Mac connection. The problem behind it: people should never hand a
password to an unverified server without knowing it.

## Impact

### App behaviour
- Login choice (`rfb::handshake`) gains a stop before an ARD or VNC-password response is sent to an
  endpoint that is neither pinned nor acknowledged. Encrypted logins and their trust-on-first-use
  prompt are unchanged.
- Preference order changes: RSA-AES (129, 5) now comes before ARD when a password is entered.
- New stored state in app data: endpoints (and login kind) the person chose not to be warned about
  again. `trusted-servers.json` keeps its shape and stays readable. Forget server identity clears both.
- Sessions, discovery, sharing, wake, transfers, saved machines (`glance.hosts`) and the credential
  store: none.

### User experience
- New warning dialog (or a variant of `#trust`) between pressing Connect and the session starting,
  for unverified Mac/VNC-password logins. Default focus on "Don't connect".
- Declining returns to the login dialog with a plain message; the password is not sent and not saved.
- Mac users see one extra step the first time per machine (or every time, if they don't tick the box).
- Overlay "Reconnect" in the same tab does not ask again.

### Platforms
All five clients run the same Rust handshake and TypeScript UI, so behaviour is identical. Dialog
must work with keyboard and touch (Android, iOS). Real-machine testing possible here: Windows client
against a Mac (ARD) and a VNC-password server; macOS, Linux and mobile clients untested unless named.

### Trust
Reduces W-03 to "the person was told and chose". Does not add identity to ARD/VNC-password (not
possible in those protocols). The acknowledgement must be enforced in Rust, not only in the webview,
and must not be forgeable by server text (existing `read_reason` marker scrubbing). A remembered
acknowledgement means later logins to that address are silent even if a different server answers;
this is the accepted trade-off of the tick box. Tailscale addresses already authenticate the machine,
so the residual risk is mostly non-tailnet addresses (LAN IPs, public hosts).

## Requirements

FR-1 Stop before an unverified password login.
  - Acceptance: Given an endpoint with no pinned identity and no acknowledgement, when the server's
    chosen login is ARD (30) or VNC password (2), including RFB 3.3 servers that impose type 2, then
    Glance sends no ARD reply and no VNC response, closes the connection, and the app shows the warning.
  - Proven with: Rust tests against fake servers (ARD 3.889, VNC-auth 3.8, VNC-auth 3.3) asserting
    no bytes after the version (and, for 3.7+, the type byte at most) reach the server.

FR-2 The warning says what would be sent and to where.
  - Acceptance: Given FR-1, then the dialog names the machine and address, says whether a macOS
    password or a VNC password would be sent, that Glance can't confirm the server is that machine,
    and that nothing has been sent yet. "Don't connect" has focus; Escape equals "Don't connect".
  - Proven with: browser preview with mocked commands (both kinds, light/dark, keyboard).

FR-3 Continuing connects once, for exactly what was warned about.
  - Acceptance: Given the warning, when the person chooses "Connect anyway", then Glance reconnects and
    sends the credentials only if the server again offers the same login kind at the same endpoint;
    an approval Rust didn't offer (made up by the webview, or for another kind) is refused.
  - Proven with: Rust test mirroring `approval_counts_only_for_what_glance_offered`.

FR-4 Declining sends nothing.
  - Acceptance: When the person chooses "Don't connect" (or Escape), then no credential is sent, the
    password is not saved, the machine is not marked saved/used, and the login dialog shows
    "Not connected: your password wasn't sent."
  - Proven with: browser preview with mocked commands.

FR-5 "Don't warn me again for this machine" (unticked by default).
  - Acceptance: Given the box ticked and "Connect anyway", when the person later connects to the same
    endpoint with the same login kind, then no warning appears; a different port, host or login kind
    still warns. The choice survives restarting Glance.
  - Proven with: Rust test (store round trip, per endpoint and kind); browser preview.

FR-6 Forget server identity also forgets the acknowledgement.
  - Acceptance: Given an acknowledged endpoint, when the person uses Forget server identity in machine
    settings, then the next connection warns again.
  - Proven with: Rust test.

FR-7 Prefer an encrypted login when offered.
  - Acceptance: Given a server offering ARD (30) and RSA-AES (129 or 5) and a password entered, then
    Glance chooses RSA-AES (and its identity prompt), not ARD, whether or not a username is set.
  - Proven with: Rust test with a fake server offering [30, 129].

FR-8 No warning when nothing secret is sent or the server is verified.
  - Acceptance: Given the "None" login (type 1), or a pinned server (which already refuses these logins),
    then no warning appears and behaviour is unchanged.
  - Proven with: existing `pinned_server_refuses_downgrade`; new test for type 1.

FR-9 Reconnect follows the same rule.
  - Acceptance: Given a session that started after "Connect anyway", when the person presses Reconnect
    in that tab, then it reconnects without asking again; a new connection from the login dialog
    asks again unless FR-5 applies. Any future automatic reconnect (CORE-05) must stop and show the
    overlay rather than warn or send silently.
  - Proven with: browser preview with mocked commands.

NFR-1 The warning can't be forged or suppressed by a server: server reasons never produce it
  (extend `server_reasons_cannot_carry_the_trust_marker`); a damaged or unreadable acknowledgement
  file acknowledges nothing.
NFR-2 Existing data stays readable: `trusted-servers.json` and `glance.hosts` unchanged in shape; a
  missing acknowledgement file means "warn".
NFR-3 Theme tokens only, inline SVG icon, works in System/Light/Dark, keyboard and touch.

## Must not change

Encrypted-login trust prompt and pinning (SEC-01); downgrade refusal for pinned servers; which login
is chosen when no encrypted type is offered; saved machines and credential names; a Mac can still be
reached (one extra click at most); no password in logs, errors or localStorage.

## Out of scope

Refusing these logins; a global "turn warnings off" setting; reordering VeNCrypt (19) above VNC
password (2) (VeNCrypt anonymous-TLS subtypes are refused by Glance, so this could break servers that
work today: follow-up); SEC-08; palette and icons (WI-002); automatic reconnect itself (CORE-05).

## Assumptions

- A1 Remember per machine only when the person ticks the box (default unticked): habituation is worse
  if Mac users must click through every time, but remembering silently gives no protection later.
- A2 RSA-AES beats ARD when both are offered (FR-7). Risk: an account whose RSA-AES password differs
  from its macOS one would now fail; judged rare (macOS itself doesn't offer RSA-AES).
- A3 Reconnect in the same tab reuses the approval (the password is already in memory, SEC-04).
- A4 Type 1 (None) never warns: no secret leaves the computer.
- A5 No global off switch: it would be a way to weaken a security control for every server.
- A6 The acknowledgement is keyed like pins (`trust::endpoint`, host lower-cased + port) plus login kind.

## Questions for the owner

### Blocking
None.

### Not blocking (assumed as stated above)
- Q1 Remember after continuing? Recommended: only if the box is ticked (A1). Alternatives: always
  remember; never remember (warn every time).
- Q2 Prefer encrypted when offered? Recommended: yes (A2). Alternative: keep ARD first.
- Q3 Setting to turn warnings off? Recommended: no (A5). Alternative: a setting, off by default.

## For the architect

- `src-tauri/src/rfb/mod.rs:152-213` login choice (`pinned`, `allowed`, preference at 184-203; RFB 3.3
  branch at 206-212 where the server imposes 1 or 2); credentials leave at 227-244 (type 2) and
  232-244 (ARD). `ConnectOptions.trust` (54-56) is the only approval channel today.
- `src-tauri/src/rfb/trust.rs`: `Untrusted`/`MARKER` (45-59, `kind` is only `tls|rsa`), `offered`
  binding (99-102, 166-193), `pinned` (145), `forget` (202), `load` damaged/unreadable rules (126-142).
  The store holds one `Pin` per endpoint; `trusted-servers.json` is a `HashMap<String, Pin>`, so a new
  entry type there would break its shape (NFR-2).
- `src-tauri/src/lib.rs:322` forget command, `:352` store path.
- `src/main.ts`: login submit 419-440 (`withTrust` at 429, saves prefs/password only after success);
  overlay Reconnect 1176-1186; `untrustedFrom` 1204-1213 only accepts `tls|rsa`; `withTrust` 1220-1240;
  `askTrust` 1243-1284. `index.html:420-442` `#trust` dialog.
- No automatic reconnect exists today; every connection starts from `openLogin` (main.ts:361).
- Constraints: Rust decides and enforces (CLAUDE.md trust rule); no TypeScript test runner (QA-01),
  so UI behaviour is proven in the browser preview; the fake-server tests in `rfb::tests` (655+) are the
  pattern for FR-1/3/7/8.
