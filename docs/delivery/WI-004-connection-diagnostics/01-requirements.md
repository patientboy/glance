# WI-004 Requirements: Connection diagnostics

Gate: READY
Track: standard (a new native command that opens a network connection and runs the Tailscale CLI; reads trust state; exports text that can hold private tailnet details)
Risk flags: server identity (read only) | privacy of exported text | native surface

## For the owner (five lines)

1. When a connection fails, Glance runs a short check and shows which step failed: Tailscale here, the machine on the tailnet, direct or relayed, the port, the VNC server, its login and identity.
2. Each step says what Glance saw and one plain next step ("Turn on Screen Sharing on {machine}").
3. The check never sends a password or username, never approves a server identity, and only ever talks to that one machine and port.
4. "Copy details" gives text for support with passwords absent and usernames, machine names, tailnet name and addresses replaced.
5. Nothing needs you before design; six choices are assumed as recommended (questions at the end).

## What is being asked, and why

Today a failed connection is one line of text. The same line covers Tailscale stopped here, the
machine asleep, an access rule, the VNC server off or a wrong port, so people guess, or read the
troubleshooting table in `docs/tailscale.md:179-188`, which asks them to run `tailscale ping`
themselves. The owner wants Glance to say which step failed and what to do (CORE-04), and to make
asking for help safe: what is copied leaves out credentials and anything else private.

What people see today:

- Login dialog: one line, `showLoginError(errText(err))` (`src/main.ts:408-412`, `:444`).
- Session overlay: "Couldn't reconnect" with the message (`main.ts:1577`), or the WI-003 end states with the last reason as detail (`main.ts:1382-1384`).
- The messages: "Couldn't reach {host:port}: {OS error}" and "Timed out reaching {host:port}. Is the machine online and Screen Sharing on?" (`src-tauri/src/rfb/mod.rs:375`, `:385`), both `FailKind::Unreachable`; a name that doesn't resolve, a refused port, a timeout and "Tailscale isn't carrying this socket" (`mod.rs:413`) are one kind, told apart only by text.
- Machine cards: "Offline" / "No VNC" / "Reachable" / "Unreachable" from a 1.5 s TCP `probe` (`lib.rs:685-691`; `main.ts:165`, `:208`, `:309`, `:324`). Tailnet cards always probe port 5900.
- Tailnet list failure: plain text in `#peers-empty` (`main.ts:176`) from `tailscale::peers` (`tailscale.rs:101-129`).
- What Glance knows but doesn't show: `BackendState` and `Self.TailscaleIPs` (`tailscale.rs:57-80`, `trust.rs:336-347`); a peer's `Online` only (`tailscale.rs:8-14`, `:146`); `CurAddr` is read for the wake relay alone (`tailscale.rs:210`); the server's RFB version and offered security types are read in `handshake` (`mod.rs:518-586`) and thrown away; pins via `trust::pinned` (`trust.rs:151`).

Who it's for: someone at home connecting to their own Mac or PC who hits a failure and doesn't know
networking; the owner or a helper they send details to; phone users, who have no Tailscale CLI.

## Impact

### App behaviour
- A credential-free check per target, run on failure and on demand (FR-1, FR-2). Not part of `connect`, the WI-003 `Tabs` records or the 8-send cap.
- Stored data: none (no new localStorage key, app-data file or credential entry). Trust and acknowledgement files are read, never written.

### User experience
- Login dialog error and the session overlay's end states gain a stage list with one next step, and "Copy details".
- Machine card menu (saved and tailnet machines) gains "Check connection".

### Platforms
- Desktop (Windows, macOS, Linux): all stages. Testable here: Windows.
- Android, iOS: no Tailscale CLI (`tailscale.rs:58`, `:102`), so the Tailscale stages read "Can't check on this device"; network stages work. Untested unless a real device is named.

### Trust
- Must not become a way to send a credential, pass an identity check, or probe other machines or ports.
- Exported text can reveal tailnet structure: redacted by default (FR-9).

## Requirements

Stages, in order. Each ends as **Passed**, **Failed**, **Can't check**, **Not checked** (an
earlier stage failed) or **Info** (no pass or fail). Every result shows the evidence in a few words
and, for the first Failed stage, one next step.

| # | Stage | Evidence | Failed → next step |
|---|---|---|---|
| S1 | Tailscale on this device | CLI at a fixed path; `BackendState` | Not installed → "Install Tailscale on this computer"; `NeedsLogin` / `NeedsMachineAuth` → "Log in to Tailscale"; `Stopped` → "Turn Tailscale on" |
| S2 | This device on the tailnet | `Self.TailscaleIPs` non-empty; after S5, the socket's local address is one of them (`trust::carriage`) | "Tailscale is on but this connection isn't using it: check the address, or turn off another VPN" |
| S3 | Machine on the tailnet | Resolved address in a peer's `TailscaleIPs`; peer `Online`; key expired if reported | Not a tailnet machine → Info (FR-6); offline → "{machine} is asleep, off or logged out of Tailscale. Try Wake." (Wake shown only if set up) |
| S4 | Path | Peer `CurAddr` set → direct; else `Relay` region → relayed | Info only: "Relayed (DERP): slower than direct" |
| S5 | Port | Name lookup; one TCP connect to host:port, 10 s | Doesn't resolve → "Check the name; is MagicDNS on?"; refused → "Nothing is listening on port N: turn on Screen Sharing / the VNC server, or check the port"; timed out → "No answer: the machine may be asleep, or an access rule or firewall blocks port N" |
| S6 | VNC server | 12-byte hello `RFB xxx.yyy`; the version | Not VNC → "Port N isn't a VNC server"; closed before hello → "The server closed the connection: it may be busy or limit viewers" |
| S7 | Login methods offered | Security types by name (RSA-AES, VeNCrypt, Apple, VNC password, None); a refusal reason | None Glance speaks → name them; refusal → show the server's reason, quoted and labelled as the server's words |
| S8 | Server identity | Remembered identity (kind) from `trust::pinned`; the original failure if `untrusted` / `downgrade` / `tampered`; for Apple and VNC-password logins, "this login can't prove identity" | Changed → "Connect to review the new identity" (the normal prompt); downgrade → existing wording; tampered → "Someone may be intercepting the connection: don't retry on this network" |
| S9 | Login | The original failure only (`loginFailed`, `needsLogin`, `loginTimeout`); otherwise "Not tested: the check never sends your password" | Wrong password → "Check the username and password" (Mac: short username) |

FR-1 Automatic run on failure.
  - Acceptance: Given a manual connect that fails, or WI-003 retrying that ends in `gaveUp`, `failed` or `stopped`, then the check runs once, in the background, and its stages appear below the existing message. It does not run for `cancelled`, `notResumable`, an `unverified` question, or between automatic tries.
  - Proven with: browser preview with mocked `connect` and the new command.

FR-2 On-demand run.
  - Acceptance: "Check connection" in a machine card's menu and "Check again" on a result run it for that machine's host and port (custom port respected). Not offered while that tab is connected.
  - Proven with: browser preview.

FR-3 Stage results.
  - Acceptance: Given each row of the table, when its evidence is faked, then the result, evidence and next step shown match the row; stages after the first Failed read "Not checked"; S4 never fails.
  - Proven with: Rust tests with fake streams and fake status JSON (one per row); preview for wording.

FR-4 Kind to stage.
  - Acceptance: The original `FailKind` marks its stage when the check can't reproduce it: `loginFailed`, `needsLogin`, `loginTimeout` → S9; `untrusted`, `downgrade`, `tampered` → S8; `refused` → S7; `protocol` → S6; `unreachable` → S1/S2/S5; `dropped`, `closed`, `silent` → "Was connected, then lost" plus S1-S5 now.
  - Proven with: TypeScript or Rust table test.

FR-5 Phones and no CLI.
  - Acceptance: Given Android/iOS, or a desktop with no CLI at a fixed path, then S1-S4 read "Can't check on this device" with "Make sure the Tailscale app is on and logged in"; S5-S9 run. A 100.x local address alone never makes S2 Passed (carrier NAT, THREAT-MODEL E-2).
  - Proven with: Rust test with no probe; preview with `platform.mobile`.

FR-6 Addresses outside the tailnet.
  - Acceptance: Given a host that resolves outside 100.64.0.0/10 and fd7a:115c:a1e0::/48, then S1 shows as Info, S2-S4 read "Not a Tailscale address", and if S5 fails the next step adds "If this is a home-network address, it only works from that network".
  - Proven with: Rust test.

FR-7 Reconnect in progress.
  - Acceptance: While a tab is waiting or offline, "Check connection" runs without counting as a try, resetting or moving the schedule, or touching Rust's per-tab records and send counts; while a try is in flight it waits for that try to finish.
  - Proven with: preview (count `connect` calls); Rust test that the command leaves `Tabs` unchanged.

FR-8 Bounded and cancellable.
  - Acceptance: Stages appear as they finish; S1-S4 at most 5 s (one CLI process); S5 at most 10 s; S6-S7 at most 5 s; whole run under 20 s; Cancel (and closing the dialog or tab) stops it and closes the socket. One run per target at a time.
  - Proven with: Rust tests with fakes that never answer.

FR-9 Safe export ("Copy details").
  - Acceptance: Copies plain text: Glance version, OS family, UTC time, each stage's result and evidence code, the `FailKind`, RFB version, security type numbers, identity kind and whether remembered, direct/relayed. Replaced: usernames → "set" / "not set"; machine names, MagicDNS names and the tailnet name → "machine", "this device", "tailnet"; IP addresses → "Tailscale address", "private address" or "public address"; ports kept. Never present: passwords, anything derived from them, fingerprints, `CurAddr` / endpoint addresses, LAN addresses. Server text (refusal or login reason) is included, truncated to 200 characters, control characters removed, with any address or the target's names replaced. The text is shown before copying.
  - Proven with: Rust (or TS) test: a run whose inputs hold a known password, username, host name, tailnet name and addresses yields export text containing none of them.

NFR-1 Never sends credentials. The check never writes a username, password or anything derived; never chooses a security type; it reads the hello and the security-type list and closes. Proven with: fake-server test asserting the bytes received are exactly the client version.
NFR-2 Never approves an identity. Never writes the trust or acknowledgement files, never opens the trust or unverified prompt, never sets `trust` / `unverified` answers. Proven with: Rust test (files unchanged).
NFR-3 No scanning. One TCP connection per run, to the exact resolved host and port asked for; no other port, host, ping sweep or `tailscale ping`; the CLI runs only from fixed install paths with fixed arguments (as `self_status`, `tailscale.rs:37-51`), nothing from the webview passed to it. Proven with: code review plus a test counting connects.
NFR-4 New command validates host (as `forget_server_identity`, `lib.rs:703`) and port (1-65535) in Rust; no new capability or plugin.
NFR-5 Results and export never logged; no new stored data.

## Must not change

`connect`, its `{kind, retryable, message}` error and messages; WI-003 retrying, its caps and
records; trust prompts and their wording; card probe behaviour (CORE-02 owns ports); saved data.

## Out of scope

- Live-session path info (direct/relayed while connected), speed tests, `tailscale ping`.
- Fetching the server's current certificate or key during the check (S8 uses the pin store and the original failure).
- Fixing anything for the person (turning Tailscale on, changing ACLs).
- Saving to a file or sending to a service; a diagnostics history.
- Applying the stronger Tailscale check to manual connects (SEC-09).

## Assumptions

- A1 `tailscale status --json` (full, with peers) gives `Peer[].Online`, `CurAddr`, `Relay`, `KeyExpiry`/`Expired`; fields missing on older CLIs read "Can't check", not Failed.
- A2 `CurAddr` empty can also mean no recent traffic; S4 is read after S5, and stays Info.
- A3 Sending the client version and closing doesn't count as a failed login on common servers (macOS, TigerVNC, RealVNC).
- A4 Clipboard copy uses what the page already has; no file save.

## Questions for the owner

### Blocking
None. Each choice below has a safe default and can be relaxed later without changing data or trust.

### Not blocking (assumed as stated above)
- Q1 Run automatically on failure? **Recommended: yes, once per failure** (FR-1; credential-free, one connection). Alternatives: only when the person presses "Check connection"; or also between automatic tries (more traffic, noisier).
- Q2 What does "Copy details" keep? **Recommended: replace usernames, machine and tailnet names and all addresses** (FR-9). Alternatives: keep machine names (easier for a helper who knows your setup); or an "Include names" switch, off by default.
- Q3 Include the relay region (for example "fra") in the export? **Recommended: yes**, it's coarse and helps explain slowness. Alternative: "relayed" only.
- Q4 Include the server's own refusal or login reason? **Recommended: yes, cleaned and shortened** (often the real clue). Alternative: leave it out.
- Q5 Use `tailscale ping` to measure direct vs relayed? **Recommended: not now** (NFR-3; it sends traffic and takes seconds). Alternative: on demand only, to the target only.
- Q6 Read the server's current identity during the check (TLS / RSA key, no password)? **Recommended: later**; it would show "identity changed" before connecting, but adds protocol work under SEC-01's rules.

## For the architect

- Kinds: `FailKind` `rfb/mod.rs:98-137`; sites `:375`, `:385`, `:413` (all `Unreachable`; S5 needs `io::ErrorKind` and resolution failure kept apart, a check-only type, not a change to `FailKind`).
- Handshake reading to reuse without the login: `handshake` `mod.rs:517-586` (version `:518-525`, types `:546-586`); `read_reason`.
- Tailscale: `self_status` `tailscale.rs:57-80` (fixed path, 3 s, `kill_on_drop`) is the model; `peers()` `:101-129` uses `tailscale_exe()` with a `PATH` fallback (`:16-34`, R-1) and must not be reused as is; `to_peer` `:131-149`; `carriage` `trust.rs:361`; `is_tailnet` `trust.rs:382`; `MOBILE` `mod.rs:358`.
- Identity: `trust::pinned` `trust.rs:151`; acknowledgement store `trust.rs:443`.
- Commands: `connect` `lib.rs:539-578`, `probe` `:685-691`, host validation `:703-708`; `Tabs` must not be touched (FR-7).
- Page: `showLoginError` `main.ts:408`, login submit `:444`, `setOverlay` `:1312`, end states `:1382-1400`, `overlay-retry` `:1565-1580`, `connectError` / `errText` `:1597-1606`, card menu, `toast` `:1853`.
- Binding: THREAT-MODEL B1, B4 (new CLI call and command go in B4), E-2; WI-001 and SEC-01 rules; ux-guide principles (status never colour alone, plain words: what happened, then what to do) and Session status; CLAUDE.md "no personal data" for fixtures.
