# WI-004 Design: Connection diagnostics

Gate: READY
Architecture change: YES (a new command pair `diagnose` / `diagnose_cancel` and module `diag.rs`;
a credential-free RFB probe in `rfb/probe.rs`; a second fixed-path `tailscale status --json` call
(full, with peers); `FailKind` gains `Deserialize`. No new capability, plugin or stored data.
`connect`, `Tabs`, trust files untouched. ADR-004.)

## Summary of the design

One Rust command runs the nine stages for a host and port and streams each stage's result to the
page as it is decided. **It cannot receive a credential**: its input has no username or password
field, only `usernameSet: bool`. Evidence comes from exactly three sources, each bounded:

1. **One CLI process** (desktop): `tailscale status --json` from a fixed install path → S1–S4.
2. **One name lookup and one TCP connection** to the first resolved address → S5, and S2 from the
   socket's local address (`trust::carriage`).
3. **The RFB hello and the security-type list** on that socket, then close → S6, S7; S8 from
   `trust::pinned` (read only) plus the offered types; S8/S9 also from the page's original
   `FailKind`.

Rust evaluates everything into a **typed `Report`** whose fields are enums, numbers, a validated
relay-region code and one `ServerText` newtype that can only be built by the cleaner. The screen
gets stage codes (the page words them); the export text is rendered **in Rust from the same
`Report`**. Names, tailnet name, `CurAddr` and LAN addresses never enter the `Report` and never
cross to the webview.

**For the owner (not blocking; recommended defaults assumed).** D1: the server's reason for an
earlier *login* failure is not exported (only its kind); re-reading it needs credentials, and
carrying it would change `connect`'s error. Refusal reasons the check reads itself are exported
(Q4). D2: S4 comes from the one CLI snapshot taken at the start, not after S5 (A2 vs FR-8's one
process). D3: one TCP attempt to the first resolved address, where `connect` tries each in turn.
D4: an S1-S3 failure (e.g. peer reported offline) means no TCP connection is made (FR-3 rule).

## Alternatives considered

- **Export built in the page with a string scrubber.** Rejected: the page would need the raw names
  and addresses, and a scrubber fails open on any format it didn't foresee. Typed-at-source fails
  closed: a value that isn't modelled can't be printed.
- **Reuse `rfb::start` with a "stop before login" flag.** Rejected: it threads through the login
  path, trust checks and `Phase`; a separate 60-line reader cannot reach a credential write.
- **Two CLI calls (before and after S5) so S4 sees fresh `CurAddr` (A2).** Rejected for FR-8's one
  process. S4 uses the snapshot taken at start and says "not known yet" when neither `CurAddr` nor
  `Relay` is set; after a failure that just happened, traffic is recent.

## Components and files

| Component | File (file:line) | Change |
|---|---|---|
| Orchestration, evaluation, report, export, redaction | `src-tauri/src/diag.rs` (new) | `run(input, env, limits, emit) -> Report`; pure `evaluate(Evidence, prior) -> [Stage; 9]`; `Report::export_text()`; `ServerText::clean(raw, &Known)`. Takes a `DiagEnv` trait (status, lookup, connect) so tests fake each source. |
| RFB probe | `src-tauri/src/rfb/probe.rs` (new) | `probe(r, w, limits) -> Probe` (below). Uses `io::Rd`, the markers from `trust`. |
| Version mapping | `rfb/mod.rs:518-525` | Extract pure `client_version(&[u8; 12]) -> Option<(u32, u32, [u8; 12])>` used by both `handshake` and the probe (no behaviour change; existing handshake tests guard it). |
| `FailKind` | `rfb/mod.rs:98` | Add `Deserialize` (same camelCase) for the `prior` input. |
| Tailscale | `src-tauri/src/tailscale.rs` | `status_full() -> CliOutcome {NoCli, Failed, TimedOut, Ok(String)}`: `tailscale_exe_fixed()` (`:37`), args const `["status", "--json"]`, `TAILSCALE_BE_CLI=1`, stdin/stderr null, `CREATE_NO_WINDOW`, `kill_on_drop`, 5 s, stdout read through `take(8 MiB)`. `peers()` and its `PATH` fallback (R-1) are not used or changed. |
| Status parsing | `diag.rs` | `parse_status(&str) -> Option<DiagStatus>` (pure): see Interfaces. |
| Commands, run registry | `src-tauri/src/lib.rs` (`AppState` :20, handler list :770, `Destroyed` :767) | `diags: Mutex<HashMap<String, DiagRun>>` beside `tabs`, never touching it; `diagnose`, `diagnose_cancel`; window `Destroyed` drops that window's runs. |
| Page logic | `src/diagnose.ts` (new, no DOM in the wording table) | Code → words table typed `Record<Code, …>` (typecheck proves every code has words); `runCheck(target, prior)`; render into a container. |
| Page wiring | `src/main.ts`: `cardMenu` :250, login submit catch :444, `cardFor` end states :1382-1405, `setPhase` :1457, `overlay-retry` catch :1577 | Triggers (FR-1, FR-2), FR-7 wait, Cancel on close. |
| Markup, styles | `index.html` (after `#login-error` :412; in `.overlay-card` after `#overlay-detail` :538; new `<dialog id="diag">`), `src/style.css` | Stage list, export view. Tokens only; inline SVG glyphs. |
| Docs | `docs/design/ADR-004-connection-diagnostics.md`; THREAT-MODEL B1/B4 rows (security reviewer) | Decision record. |

## Interfaces and data

**`diagnose`** (async). Input: `run: u32`, `host: String`, `port: u16`, `usernameSet: bool`,
`prior: Option<FailKind>`, `onStage: Channel<StageEvent>`. Validation in Rust: host trimmed, 1-255
chars, no control or whitespace (as `forget_server_identity`, `lib.rs:713`); port 1-65535; at most
one live run per (window, endpoint) (a new one cancels the old); at most 4 live runs in the app
(else error `busy`). Output: `Report` (JSON) or error `{code: "invalid" | "busy" | "cancelled"}`.

**`diagnose_cancel(run: u32)`**: drops that window's run. Unknown run: no-op.

**`StageEvent`** `{ stage: 1..9, result: "running" | "passed" | "failed" | "cantCheck" |
"notChecked" | "info", code: Code, data?: {...} }`. `data` holds only: `port`, `rfb {major,
minor}`, `types: u8[]`, `pinned: "tls" | "rsa" | null`, `relay: RegionCode | null`, `addr:
"tailscale" | "private" | "public"`, `io: "<ErrorKind name>"`, `reason: ServerText`.

**`Report`**: `stages: [StageEvent; 9]`, `earlier: { kind, stage } | null` (FR-4), `export: string`.

**Evidence per stage**

| Stage | Source and exact evidence |
|---|---|
| S1 | `BackendState`: `Running` → passed; `Stopped` → failed `stopped`; `NeedsLogin` / `NeedsMachineAuth` → failed `needsLogin`; `Starting` / `NoState` / other → cantCheck `starting`. No CLI at a fixed path, non-zero exit, 5 s, unparsable → cantCheck (`noCli` / `cliError`). Phones: cantCheck `device`. Resolved address outside both ranges → info `notTailnetTarget` (FR-6). |
| S2 | `Self.TailscaleIPs` non-empty is a precondition only; the result is `trust::carriage(peer, local, status, false)` after S5: `Confirmed` → passed, `NotCarried` → failed `notCarried`, `Unknown` → cantCheck. Never passed from the 100.x range alone (FR-5, E-2). |
| S3 | A peer whose `TailscaleIPs` holds the resolved address (compared as parsed `IpAddr`, canonical); if the name didn't resolve, a peer whose `DNSName` (trailing dot dropped) or `HostName` equals the host, case-insensitive. `Online` false → failed `offline`; `Expired: true` → failed `keyExpired`; no match but address in range → info `notAPeer`; field missing → cantCheck. |
| S4 | Matched peer: `CurAddr` non-empty → info `direct`; else `Relay` non-empty → info `relayed` (+ region); else info `unknown`. `CurAddr`'s value is dropped at parse; only "non-empty" survives. Region kept only if it matches `^[a-z0-9]{1,8}$` (Q3). |
| S5 | `tokio::net::lookup_host((host, port))`, ≤ 3 s: error, empty or timeout → failed `unresolved`. Then **one** `TcpStream::connect(first_addr)`, ≤ 7 s, typed by `io::ErrorKind`: `ConnectionRefused` → `refused`; `TimedOut` or our timeout → `timedOut`; `HostUnreachable` / `NetworkUnreachable` → `noRoute`; else `other` (+ the kind's name). No text is read. |
| S6 | Read exactly 12 bytes. EOF before 12 → failed `closedBeforeHello`; not `RFB ddd.ddd\n` → failed `notVnc`; else passed with the version. |
| S7 | Write the 12-byte client version (`client_version`). 3.7/3.8: read `n: u8`; `n = 0` → read a `u32` length and at most 1 KiB of reason → failed `refused` + `ServerText`; else read `n` type bytes. 3.3: read the `u32` type the server picked; `0` → reason as above. Passed when one of 1, 2, 5, 19, 30, 129 is offered; else failed `noneSupported` + types. |
| S8 | `trust::pinned(&endpoint)` (read only). Pinned and no offered type matches it → failed `downgrade` (reproduced). `prior` `untrusted` / `tampered` / `downgrade` → failed with that code. Not pinned and only 1, 2, 30 offered → info `cannotProve`. Pinned and matching → passed `remembered` + kind. Not pinned, encrypted offered → info `notRemembered`. |
| S9 | `prior` `loginFailed` / `needsLogin` → failed; `loginTimeout` → failed `slow`; otherwise info `notTested` ("the check never sends your password"). |

**Where the probe stops (NFR-1).** Bytes Glance writes: exactly `RFB 003.00x\n` (12 bytes). It
never writes a security-type choice, ClientInit, username, password or anything derived. It stops
after the security-type list (3.7/3.8) or the server-chosen type (3.3), including any reason, and
never reads the VNC challenge, ARD DH parameters or RSA key. Close: `shutdown()` of the write half
(FIN), bounded 500 ms, then drop. On cancel or timeout the socket is dropped at once.

**Unreachable sub-reasons** are a check-only enum `Reach { Unresolved, Refused, TimedOut, NoRoute,
NotCarried, Other(io::ErrorKind) }`, decided by which step failed and the `io::ErrorKind`, never by
message text. `FailKind` is unchanged.

**Redaction model (FR-9).** `Report` has no `String` field except `ServerText` (private inner;
only `ServerText::clean` builds it) and the export text it renders. The host, resolved
addresses, `Self.DNSName`, `Self.HostName`, `MagicDNSSuffix`, `CurrentTailnet.Name` and the
matched peer's `DNSName` / `HostName` are held only in a `Known` value inside `run`, used for
matching and for `ServerText::clean`, then dropped. Target → `AddrClass` (`tailscale` / `private`
/ `public`) and `NameKind` (`address` / `magicDns` / `other`). Username → `set` / `not set`.

`ServerText::clean(raw, &Known)`: decode lossily; drop control characters and bidi controls
(U+202A-202E, U+2066-2069); remove the two trust markers (as `read_reason`, `mod.rs:677`); replace,
case-insensitively and longest first, every `Known` name with `machine` / `this device` /
`tailnet`; replace every token that parses as an IP address (with or without `:port`) with its
class; replace any token ending in `.ts.net` with `machine`; collapse whitespace; cut to 200
characters on a char boundary with `…`. The same cleaned text is shown on screen and exported. The
login reason from an earlier `loginFailed` is not re-readable without credentials and is not
exported (owner item 1).

**Export text** (plain text; the page shows it read-only in `#diag`, then copies it on "Copy" with
`navigator.clipboard.writeText`; if that rejects, the text stays selected for manual copy; no
file, no new permission):

```
Glance connection check
Glance 0.x.y · windows · 2026-12-16T10:22:03Z
Target: Tailscale address (MagicDNS name), port 5900 · username set
Earlier failure: unreachable (S5)
S1 Tailscale on this device: passed (running)
S2 This device on the tailnet: passed (carried)
S3 Machine on the tailnet: passed (online)
S4 Path: info (relayed, fra)
S5 Port: failed (refused)
S6-S9: not checked
RFB: - · security types: - · identity: rsa, remembered
```

Version from `app.package_info()`, OS from `std::env::consts::OS`, UTC from a small pure
days-to-date function (no new crate).

**Stored data:** none. Results never logged (no `eprintln!` in `diag.rs`).

## Failure, limits and recovery

Timeline: t0 start CLI (≤ 5 s) and lookup (≤ 3 s) together → if S1-S3 haven't failed, connect
(≤ 7 s; S5 total ≤ 10 s) → probe (≤ 5 s, including close). Worst case 5 + 7 + 5 = 17 s; the whole
run is also wrapped in a 20 s `timeout`, and any stage still open then reads cantCheck `tookTooLong`.
Display order is S1-S9; the first Failed stage makes every later stage `notChecked` and nothing
after it runs (an S1-S3 failure means no TCP connection at all; S2 `notCarried` closes the socket
before S6).

Cancel (`diagnose_cancel`, Cancel button, dialog closed, tab closed, window `Destroyed`): the run's
future is dropped through a `oneshot` in `select!` (as `connect`, `lib.rs:571`): the socket and the
CLI child (`kill_on_drop`) go with it. A late `onStage` send after cancel is ignored by the page
(run id check). `lookup_host`'s blocking thread may finish later; its result is discarded.

Garbage from the server: fixed reads only (12 bytes, 1 byte, ≤ 255 bytes, ≤ 1 KiB reason).
Huge CLI output: capped at 8 MiB → cantCheck.

**WI-003 (FR-7).** `diag` has no access to `Tabs`; `diagnose` reads `AppState.diags` only. The
page: no automatic run between tries (only on `gaveUp`, `failed`, `stopped` and a failed manual
connect); "Check connection" during `waiting`/`offline` runs at once without touching `t.retry`;
during `trying` it awaits that try's promise first. A scheduled try may still start during a check
(the schedule is not moved): two connections for a few seconds, accepted.

## Platforms

Desktop (Windows, macOS, Linux): all stages; Windows testable here. Android, iOS:
`cfg(any(target_os = "android", target_os = "ios"))` skips the CLI; S1-S4 cantCheck `device`
("Make sure the Tailscale app is on and logged in"); S5-S9 run. `navigator.clipboard` works in the
Tauri webviews from a click; untested on phones unless a device is named. CI runs the Rust and TS
tests on Linux and Windows.

## Test plan

| Test (file :: name) | Proves | Acceptance |
|---|---|---|
| `diag.rs :: evaluate_rows` (one case per row of the stage table) | Result, code, next stage `notChecked` | FR-3 |
| `diag.rs :: prior_kind_marks_stage` (every `FailKind`) | FR-4 mapping and the "was connected" note | FR-4 |
| `diag.rs :: parse_status_*` (synthetic JSON: running, stopped, needs login, peer offline, expired, relayed, direct, fields missing, old CLI, junk) | S1-S4 parsing; missing → cantCheck | FR-3, A1 |
| `diag.rs :: phone_and_no_cli` | S1-S4 cantCheck; 100.x local never passes S2 | FR-5 |
| `diag.rs :: outside_tailnet` (192.0.2.x, 198.51.100.x) | S1 info, S2-S4 `notTailnetTarget`, extra step | FR-6 |
| `diag.rs :: reach_kinds` (fake connector returning each `io::ErrorKind`, lookup failing/empty) | Typed sub-reasons, no text | S5 |
| `probe.rs :: bytes_sent_are_only_the_version` (fake server, 3.3 / 3.7 / 3.8 / 3.889; records all received bytes until EOF) | Received == exactly `RFB 003.00x\n`, then EOF | NFR-1 |
| `probe.rs :: refusal_reason_cleaned` / `not_vnc` / `closed_before_hello` / `huge_reason_capped` | S6/S7 rows; reads bounded | FR-3 |
| `diag.rs :: never_answers` (`tokio::time::pause`; CLI, lookup, connect, hello each hang) | Stage limits 5/3/7/5 s, whole < 20 s | FR-8 |
| `diag.rs :: cancel_drops_socket` | Fake stream sees drop on cancel | FR-8 |
| `diag.rs :: one_connection` (counting fake connector, two addresses resolved) | Exactly one connect, to the first address and given port | NFR-3 |
| `tailscale.rs :: status_args_fixed` | Args constant, fixed path only | NFR-3 |
| `diag.rs :: trust_files_unchanged` (temp pin and ack files, pinned endpoint with downgrade, prior `untrusted`) | Bytes and mtime unchanged | NFR-2 |
| `lib.rs :: diagnose_leaves_tabs` | `Tabs` gens, records, `sends`, `in_flight` unchanged | FR-7 |
| `diag.rs :: export_has_no_secrets` (planted: host `secret-host.example-tail.ts.net`, tailnet name, self name, `CurAddr` 203.0.113.7:41641, LAN 192.168.1.20, peer `HostName`, a 500-char reason holding all of them, control and bidi characters and a marker) | None appear; reason ≤ 200 chars; port kept | FR-9 |
| `diag.rs :: export_format` | Every FR-9 field present | FR-9 |
| `npm run typecheck` | Every `Code` has wording | FR-3 |

Fixtures use documentation ranges and made-up names only (CLAUDE.md).

Browser preview (mocked `connect` and `diagnose`): login failure shows stages; overlay `gaveUp` /
`failed` / `stopped` show them; `cancelled`, `notResumable`, `unverified` and waiting do not; card
menu entry and "Check again"; Cancel; export view; `platform.mobile`; count `connect` calls during
a check (FR-7); Light and Dark. Real machine: one Windows run against a Mac with Screen Sharing on,
then off, and Tailscale stopped here; check macOS's log doesn't show a failed login (A3).

## Implementation plan

1. **`rfb/probe.rs` and its NFR-1 tests first (riskiest: the only code that talks to the server).**
2. `client_version` extraction; full existing test suite green.
3. `tailscale::status_full`, `parse_status`, fixtures.
4. `diag.rs`: `DiagEnv`, `Reach`, `evaluate`, `Report`, `ServerText`, export; tests.
5. `lib.rs` commands and registry; `diagnose_leaves_tabs`.
6. `src/diagnose.ts`, markup, styles, `main.ts` triggers; preview.

## Traceability

| Requirement | Satisfied by |
|---|---|
| FR-1 | `main.ts` triggers on failed manual connect and `gaveUp` / `failed` / `stopped` |
| FR-2 | `cardMenu` "Check connection", "Check again"; hidden while that tab is connected |
| FR-3 | Evidence table, `evaluate`, `diagnose.ts` wording |
| FR-4 | `Report.earlier`, `evaluate(prior)` |
| FR-5 | `cfg` mobile and `NoCli` paths |
| FR-6 | `AddrClass`, S1 info, extra next step |
| FR-7 | Separate `diags` registry; page wait rules |
| FR-8 | Timeline, `select!` cancel, per-target run rule |
| FR-9 | Typed `Report`, `ServerText`, export in Rust, shown before copy |
| NFR-1 | `probe.rs` stops after types; no credential input exists |
| NFR-2 | Only `trust::pinned` read |
| NFR-3 | One lookup, one connect, fixed CLI path and args |
| NFR-4 | Validation in `diagnose`; no capability change |
| NFR-5 | No logging, no storage |

## For the security review

New boundary crossings: webview → `diagnose` (B4: host, port, bool, a `FailKind`); Rust → server
(B1: 12 bytes out; bounded reads in); Rust → CLI (B4: fixed path and args, 8 MiB cap). Look first
at `probe.rs` (where it stops), `ServerText::clean`, and that `Report` has no other `String`. The
`prior` kind is page-supplied and only changes wording, never trust. Host goes to `lookup_host`
only (never to the CLI). macOS fixed-path fallbacks in user-writable dirs: same standing as WI-003.

## For the UX review

- **Login dialog:** below `#login-error`, a compact block: the first Failed stage's name, evidence
  and next step, a "Show all steps" disclosure (the nine rows), "Check again", "Copy details".
  While running: "Checking the connection…" with a spinner and Cancel.
- **Session overlay** (`gaveUp`, `failed`, `stopped`, non-retryable drop): the same block under
  `#overlay-detail`; the card widens to `min(440px, calc(100vw - 24px))` when the list is open.
- **Card menu:** "Check connection" after "Connect" (saved and tailnet cards; not while that tab
  is connected) opens `<dialog id="diag">`: title "Connection to {machine}", the nine rows, buttons
  Cancel (running) / Check again, Copy details, Close.
- **Rows:** glyph + word + evidence, never colour alone: ✓ Passed (`--ok`), ✕ Failed (`--err`),
  ! Can't check (`--muted`), – Not checked (`--faint`), i Info (`--muted`), spinner Checking.
- **Copy details:** shows the export text read-only in a `<pre>` with "Copy" (focused) and "Back";
  after copying, toast "Copied. Passwords, names and addresses are left out."
- Next-step wording as in 01-requirements S1-S9; extra: cantCheck `starting` "Tailscale is
  starting. Wait a moment and check again"; S4 `unknown` "Not known yet (no recent traffic)";
  S5 `noRoute` "This computer has no route to it: check your network or VPN"; `tookTooLong` "Took
  too long to check". Server text labelled "The server said:" in quotes.
- Announce once via `#toast-live`: "Check finished: {stage} failed" or "Check finished: no problem
  found".
