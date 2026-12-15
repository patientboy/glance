# Design: "Share this computer" on Windows

Status: version 1 built (milestones 1–6) · December 2026. Phase 2 (the Windows service) not
started.

**Decisions made while building:**
- The Windows installer isn't code-signed today. CI can sign once a `WINDOWS_SIGN_COMMAND`
  secret is added (see [signing.md](../signing.md)).
- The firewall rule is added by the app when sharing is first turned on (one administrator
  prompt), not by the installer, because the installer runs per user without administrator
  rights.
- The tray icon is part of version 1. It's needed for start at sign-in anyway.

## Summary

Let Glance on Windows share its own screen over the tailnet, so nobody has to install and
configure TightVNC. A switch in Settings, **Share this computer**, starts a small VNC (RFB)
server inside Glance. It listens only on the computer's Tailscale address and uses Tailscale
to check who is connecting. Any Glance can then connect to it, as can other VNC viewers.

macOS needs nothing: its built-in Screen Sharing already works with Glance. Linux is left for
later (see [Linux](#linux-later)).

## Why

Setting up a VNC server is the hardest step for Windows users in
[screen-sharing.md](../screen-sharing.md). They have to download TightVNC, choose a custom
install, register a service, set a password and allow it through the firewall. The server
then listens on every network, not just the tailnet. A built-in server removes all of that
and is private by default.

## Goals (version 1)

- Turn sharing on and off with one switch while Glance is running and the user is logged in.
- **Start Glance automatically at sign-in**, in the background with no window, so a shared
  computer stays reachable without anyone opening Glance. See
  [Start at sign-in](#start-at-sign-in-and-running-in-the-background).
- Listen only on the computer's Tailscale IPv4 address, so it's never reachable from the LAN
  or the internet.
- Check every incoming connection against Tailscale identity:
  - The user's own devices connect without a prompt.
  - Anyone else needs approval from the person at the computer.
- Work well with Glance as the viewer, and acceptably with standard VNC viewers (TigerVNC,
  TightVNC Viewer, RealVNC Viewer in VNC mode).
- Show clearly when someone is viewing, with one click to disconnect them.

## Non-goals (version 1)

- **Unattended access:** the lock screen, the sign-in screen, UAC prompts, and access after
  a reboot before anyone logs in. These need a Windows service ([phase 2](#phase-2-unattended-access-windows-service)).
- **Controlling elevated (administrator) windows.** Windows blocks input from a normal
  process to a higher-integrity one (UIPI).
- macOS and Linux hosts.
- Audio and file transfer. Taildrop already covers files.

## User experience

**Settings → Share this computer** (Windows only for now):

- **Switch:** Off / On. Remembered, so sharing turns back on when Glance starts.
- **Start Glance when I sign in:** on by default when sharing is first turned on (the user can
  turn it off). It's also a general setting on every desktop platform; see
  [Start at sign-in](#start-at-sign-in-and-running-in-the-background).
- **Address:** shows `this-pc.tailXXXX.ts.net` with a Copy button.
- **Who can connect:**
  - *My devices only* (default): devices logged in to the same Tailscale account.
  - *Anyone on my tailnet, after I approve*: others get a prompt on this computer.
- **Password for other VNC viewers** (optional; see [Authentication](#authentication)).

**While someone is connected:**
- A banner appears at the top of the Glance window and the window flashes:
  "alice@ (alice-laptop) is viewing this screen · Disconnect".
- Glance shows a Windows notification when a session starts and ends.
- The tray icon changes to show that the screen is being viewed, and its menu lists who is
  connected.

**Approval prompt** (for anyone who isn't the user's own device): "bob@example.com wants to
view and control this screen from bob-desktop. Allow / Deny". If nobody answers within 30
seconds, the connection is denied.

**Finding shared computers:** the peers list already probes port 5900, so a Windows computer
that's sharing shows up as connectable without any changes on the viewing side.

## Start at sign-in and running in the background

Sharing is only useful if Glance is running, so starting at sign-in is part of version 1, not
an extra. Today Glance quits when its last window closes and keeps its settings in the
webview's `localStorage`. Both need to change.

**Registering with the system:** use `tauri-plugin-autostart`, launched with a `--background`
argument:

| Platform | Mechanism | Notes |
|---|---|---|
| Windows | `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` | Per user, no admin rights; shows in Task Manager → Startup apps, where the user can also turn it off |
| macOS | LaunchAgent (`~/Library/LaunchAgents`) | Useful for the wake relay; sharing isn't needed on macOS |
| Linux | `~/.config/autostart/*.desktop` | Same |

Settings reads the real state back from the system rather than trusting a saved flag, because
the user can turn it off in Task Manager.

**Starting without a window:** with `--background`, Glance creates no main window. It reads its
settings, starts sharing (and the wake relay, if that's on) and puts an icon in the tray. The
listener retries until Tailscale is up, because Tailscale often connects a few seconds after
sign-in ("Sharing paused: waiting for Tailscale").

**Settings in Rust:** the settings a background start needs (sharing on/off, policy, password,
port, monitor, wake relay on/off) move from `localStorage` to `settings.json` in the app data
folder, read and written through Tauri commands. The VNC password goes in Windows Credential
Manager via `keyring`, like saved logins. UI-only settings (theme, scale) can stay in
`localStorage`.

**Tray icon** (Tauri's `tray-icon` feature), required in version 1:
- Icon shows idle, sharing, or being viewed.
- Menu: *Open Glance*, *Sharing: On/Off*, the list of viewers with *Disconnect*, *Quit Glance*.
- Clicking the icon opens the main window.

**Closing the window doesn't quit** while sharing or the wake relay is on: the main window
hides to the tray instead, and the first time this happens a notification says Glance is still
running. *Quit Glance* in the tray quits for real and stops sharing. With sharing and the
relay both off, closing the window quits as it does today.

**One copy at a time:** `tauri-plugin-single-instance`. Opening Glance from the Start menu
while it runs in the background shows the existing window instead of starting a second copy,
which would fail to listen on port 5900.

**Updates:** the in-app updater can download in the background, but it installs only when
nobody is connected. Then it restarts Glance with `--background` if it was started that way,
so an update doesn't take a shared computer offline.

**What this doesn't cover:** Glance starts when the user *signs in*, not when Windows boots.
After a reboot, the computer isn't reachable until someone signs in. Covering that is the
service in [phase 2](#phase-2-unattended-access-windows-service). Until then, the docs can
point people who need it to Windows' automatic sign-in, with its security trade-off explained.

## Security model

The link is already private and encrypted: only tailnet members can reach a Tailscale
address, and WireGuard encrypts the traffic. So the server's job is to decide *who*, not to
encrypt again.

1. **Listen only on the Tailscale IPv4** (from `tailscale ip -4`), the same way the wake
   relay does in `wake.rs`. Never listen on `0.0.0.0`. If the address changes or Tailscale
   stops, close the listener and show "Sharing paused: Tailscale isn't connected".
2. **Identify the peer** with `tailscale whois --json <remote-ip>` (CLI, `TAILSCALE_BE_CLI`
   set as in `tailscale_cmd()`). This gives the peer's `UserProfile.LoginName` and `Node`
   name. Compare the login with this computer's own (from `tailscale status --json` →
   `Self.UserID`). If `whois` fails, refuse the connection.
3. **Apply the policy** before the RFB handshake completes:
   - Same user → accept.
   - Different user → accept only after the approval prompt, if the policy allows others.
   - Tagged nodes (no user) → refuse in version 1.
4. **Tailnet ACLs still apply.** Admins can block port 5900 between users as usual, and the
   docs should say so.

### Authentication

Tailscale identity is the real check. The RFB security types are:

- **None (1)**: offered when no password is set. Safe here because of the checks above.
- **VNC authentication (2)**: offered when the user sets a password. It's there for viewers
  that refuse to connect without one, and as an extra lock. Its DES encryption is weak, but
  WireGuard encrypts the traffic anyway.

Glance as a viewer already supports both. A tailnet-identity check doesn't need a new RFB
security type.

### Abuse and safety

- Allow at most 2 viewers at a time and limit failed password attempts. The approval prompt
  is shown once per connection; repeated requests from a denied peer are auto-denied for 5
  minutes.
- Never accept connections while the switch is off. The listener stops completely, rather
  than staying up and refusing.
- Write each session's start, end, peer and duration to a local log.

## Architecture

A new module `src-tauri/src/host/`, compiled only on Windows (`#[cfg(windows)]`). It reuses
the existing RFB code where it can and the `windows` crate for system APIs.

```
host/
  mod.rs        start/stop, settings, session list, Tauri commands
  listen.rs     Tailscale-only TcpListener, whois check, approval round-trip to the UI
  server.rs     RFB 3.8 server: version, security, ClientInit/ServerInit, message loop
  capture.rs    DXGI Desktop Duplication (+ GDI fallback), dirty rects, cursor
  encode.rs     Raw, ZRLE, Tight (zlib + JPEG); per-client encoder state
  input.rs      KeyEvent → SendInput (keysym → VK/scancode), PointerEvent → SendInput
```

### Screen capture (`capture.rs`)

- **Primary: DXGI Desktop Duplication** (`IDXGIOutputDuplication`). It's fast, runs on the
  GPU, and reports dirty rectangles and move rectangles, so the server only encodes what
  changed.
  - Copy the frame to a CPU-readable staging texture and convert BGRA to the client's pixel
    format. Glance's own viewer asks for 32-bit true colour, which needs no conversion.
  - Handle `DXGI_ERROR_ACCESS_LOST` (resolution change, full-screen apps, desktop switch) by
    recreating the duplication and sending a **DesktopSize** (-223) update.
- **Fallback: GDI `BitBlt`** when Desktop Duplication isn't available (some VMs, Remote
  Desktop sessions, very old drivers). Detect changes by comparing 64×64 tiles against the
  previous frame.
- **Monitors:** version 1 shares the primary monitor, with a choice of monitor in Settings.
  Sharing the whole virtual desktop (all monitors as one framebuffer) can come later.
  Glance's viewer already supports switching monitors, so per-monitor sharing could use the
  same mechanism.
- **Cursor:** send it with the **Cursor** pseudo-encoding (-239), using
  `GetCursorInfo` / `GetIconInfo`, only when its shape changes. Don't draw it into the frame
  for clients that support it, to save bandwidth.

### Encoding (`encode.rs`)

Glance only decodes today, so encoders are new. Honour the client's `SetEncodings` order and
support three:

| Encoding | Use | Notes |
|---|---|---|
| Raw (0) | Fallback; tests | Trivial |
| ZRLE (16) | Text and UI (lossless) | One persistent zlib stream per client (`flate2::Compress`) |
| Tight (7) | Default for Glance | Zlib "basic" for flat areas; JPEG for photo-like areas |

- **Choosing JPEG or lossless per rectangle:** count the distinct colours in a sample. If
  there are few, use lossless; if there are many, use JPEG. The client's existing quality
  setting (`Quality` in `rfb/mod.rs`) maps to the JPEG quality pseudo-encodings (-32…-23),
  which the server reads.
- **JPEG encoder:** the `jpeg-encoder` crate (pure Rust, SIMD) is a new dependency. Encode
  large rectangles in parallel tiles on a blocking thread pool.
- **Tight's four zlib streams** live for the whole connection, matching the decoder
  (`decode.rs` `Decoders`).

### Update loop (`server.rs`)

Updates are driven by client requests, as in RFB:

1. The client sends `FramebufferUpdateRequest` (incremental).
2. The server waits until there are changes (or up to a 1-second keep-alive), merges the
   dirty rectangles collected since the last update, clips them to the requested area, and
   encodes and sends them in one `FramebufferUpdate`.
3. Limit to 30 updates a second, and lower that automatically when the socket's send buffer
   backs up (slow links).

Each client has its own task with its own encoder state; all clients share one capture
loop. The message reader handles `SetPixelFormat`, `SetEncodings`, `KeyEvent`,
`PointerEvent` and `ClientCutText`, and ignores unknown messages it can safely skip.

### Input (`input.rs`)

- **Pointer:** `SendInput` with `MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK`, scaling the
  framebuffer coordinates to the shared monitor's position on the virtual desktop. Map
  button mask changes to down/up events, and buttons 4/5 (and 6/7) to vertical (and
  horizontal) wheel events.
- **Keyboard:** map X11 keysyms to Windows keys:
  - Special keys (arrows, F-keys, modifiers): a fixed table, the reverse of `src/keys.ts`.
    Send scancodes (`KEYEVENTF_SCANCODE`) so games and remote tools see real keys.
  - Printable characters: `VkKeyScanEx` for the current layout. If no key produces the
    character, send it as Unicode (`KEYEVENTF_UNICODE`).
  - Super (0xffeb) → Windows key.
  - Release any keys still held when a client disconnects, so nothing is left stuck down.
- **Ctrl+Alt+Del** can't be injected by a normal process (only by a service calling
  `SendSAS`). That's a phase 2 feature; the viewer should hide its Ctrl+Alt+Del button for
  version 1 hosts.

### Clipboard

Two-way, using `arboard`, which Glance already depends on. Send `ServerCutText` when the
Windows clipboard changes (`AddClipboardFormatListener`), and set the clipboard on
`ClientCutText`. Latin-1 only, as the RFB spec says, unless the client supports Extended
Clipboard. Version 1 converts to Latin-1 where it can and drops other characters.

### Tauri commands and UI

New commands, registered only on Windows:

- `share_set(enabled, policy, password?) -> Result<ShareStatus>`
- `share_status() -> ShareStatus` (address, port, active sessions)
- `share_disconnect(session_id)`
- `share_answer(request_id, allow)` (replies to the approval prompt)
- `autostart_get() -> bool`, `autostart_set(enabled)` (all desktop platforms)
- `settings_get()`, `settings_set(...)` (the Rust-side settings above)

Events to the frontend: `share-request` (approval needed), `share-sessions` (list changed),
`share-paused` / `share-resumed`. The Settings panel and the banner go in `src/settings.ts`
and `src/main.ts`.

### Port

The default is **5900**, so existing viewers and Glance's probe find it. If 5900 is already
in use (for example by TightVNC), say so in Settings and offer 5901. Don't pick a port
silently.

## Packaging and trust

- **Windows Firewall:** the first time Glance listens on a port, Windows shows a firewall
  prompt. Better: the NSIS installer adds an inbound rule for `glance.exe` on TCP 5900,
  limited to the remote range `100.64.0.0/10` (Tailscale's address range), so no prompt
  appears and no other network is opened. Uninstall removes the rule.
- **Microsoft Defender / SmartScreen:** a program that captures the screen and injects input
  can be flagged as a remote-access tool, and unsigned installers already get SmartScreen
  warnings. Code-sign the Windows installer before shipping this feature. If Defender
  still flags it, submit it to Microsoft as a false positive.
- **Clear consent:** sharing is off by default, and the first time it's turned on, explain in
  plain words what it allows.

## Testing

- **Loopback tests in CI (all platforms):** run `server.rs` with a *fake* capture source
  (generated frames) and fake input sink, and connect Glance's own client (`rfb::start_on`)
  over an in-memory pipe, the same way `session_against_fake_ard_server` does today.
  Check that the decoded frames match pixel-for-pixel for Raw, ZRLE and lossless Tight, and
  closely for JPEG. Keep `server.rs` and `encode.rs` platform-independent so these tests
  run on the Linux and macOS CI jobs too.
- **Interoperability (manual, per release):** TigerVNC, TightVNC Viewer, RealVNC Viewer and
  macOS's built-in client (VNC password mode) against a Windows 10 and a Windows 11 host.
- **Capture (manual):** resolution change, monitor unplugged, full-screen game, a video
  playing, a Hyper-V VM (GDI fallback), Windows locked (should pause, not crash).
- **Start at sign-in (manual):** sign out and in → Glance is in the tray with no window and
  is reachable. Turn it off in Task Manager → Settings shows it off. Open Glance from the
  Start menu while it's running in the background → the window shows and no second copy
  starts. Close the window while sharing → still reachable. Update while idle → comes back in
  the background.
- **Security:** connection from a non-Tailscale address is refused; `whois` failure → refused;
  a different user's device → prompt; switch off → port closed (`Test-NetConnection`).

## Phase 2: unattended access (Windows service)

To show the lock and sign-in screens and UAC prompts, and to share after a reboot:

- The installer optionally registers a small **Glance Sharing service** running as
  `LocalSystem`.
- The service watches the active console session (`WTSGetActiveConsoleSessionId`, session
  change notifications) and starts a helper (`glance.exe --share-helper`) in that session
  with a SYSTEM token (`DuplicateTokenEx` + `SetTokenInformation(TokenSessionId)` +
  `CreateProcessAsUser`). It restarts the helper when the session changes.
- The helper follows desktop switches (`OpenInputDesktop` / `SetThreadDesktop`) so it can
  capture and control Winlogon (the lock screen, Ctrl+Alt+Del and UAC prompts).
- Ctrl+Alt+Del is sent with `SendSAS`, which needs a Group Policy setting that the service
  sets.
- The service owns the listener and the Tailscale check. The helper only captures and sends
  input, talking to the service over a named pipe.

This is about as much work as version 1 again, and it's where most of the security risk is.
Build it only after version 1 has shipped and been used.

## Linux (later)

- **X11:** fairly easy to build with XShm (capture), XDamage (dirty rectangles) and XTest
  (input). The same `server.rs` and `encode.rs` would work, with a new `capture` and
  `input` for X11.
- **Wayland** (the default on current Ubuntu and Fedora): must use the system's
  xdg-desktop-portal ScreenCast and RemoteDesktop portals with PipeWire. The user approves
  each session, so unattended access doesn't work well.
- GNOME, KDE and Raspberry Pi already ship servers that work with Glance.

So Linux sharing is less valuable and more work. Revisit after Windows. X11-only support
would be a reasonable first step.

## Milestones

1. **Background running** (all desktop platforms, can ship on its own): start at sign-in,
   `--background`, tray icon, hide-on-close, single instance, Rust-side settings. The wake
   relay benefits right away.
2. **Protocol core** (platform-independent): `server.rs` + Raw/ZRLE encoders + loopback tests
   against Glance's client. No Windows APIs yet.
3. **Windows capture and input:** Desktop Duplication, GDI fallback, SendInput, cursor.
   Shareable from a debug build.
4. **Tight + JPEG, frame pacing:** good enough over a slow connection.
5. **Tailscale-only listener, whois, approval prompt, Settings UI, banner.**
6. **Installer firewall rule, code signing, docs** (update `screen-sharing.md`: "Windows:
   turn on Share this computer in Glance"; keep TightVNC as the unattended option until
   phase 2).
7. **Phase 2: service** (separate project).

## Open questions

- Is the Windows installer code-signed today? If not, get a certificate before milestone 5;
  it decides whether Defender lets this feature through.
- Should *My devices only* also cover shared-in nodes and tagged servers owned by the same
  person? Version 1 says no.
- Do we want view-only sharing (no input) as a policy option? It's cheap to add: just ignore
  `KeyEvent` and `PointerEvent`.
- Should start at sign-in be on by default for everyone, or only once sharing or the wake
  relay is turned on? (Proposed: only then; a viewer-only Glance has no reason to run at
  sign-in.)
- Should the TightVNC instructions stay in the docs as the unattended option until phase 2
  ships? (Proposed: yes.)
