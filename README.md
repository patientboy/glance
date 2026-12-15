# Glance

**A VNC client built for Tailscale.** Open it and your tailnet is already there: every
machine, whether it's online, and whether it's running a VNC server. Pick one and you're on
its screen. You don't type IPs, open ports or set up port forwarding.

Free, open source, and available for Windows, macOS, Android and iOS.

## Why

VNC and Tailscale fit together well. Tailscale gives every device a stable, private,
encrypted address, and VNC gives you its screen. But most VNC clients predate Tailscale and
treat it as just another network, so you copy `100.x.y.z` addresses around by hand. Glance
starts from your tailnet instead.

## Features

- **Tailnet discovery.** Reads your machines from the local Tailscale client
  (`tailscale status`). It shows who's online and probes each one for a VNC server, so you can
  see at a glance which machines you can reach.
- **Any VNC server on your tailnet.** Works with any standard RFB/VNC server on any OS.
  - **macOS Screen Sharing:** log in with your macOS username and password (Apple Remote
    Desktop auth, RFB security type 30).
  - **TigerVNC, TightVNC, RealVNC, x11vnc, UltraVNC, etc.:** a classic VNC password or no
    password.
- **Saved machines.** Anything you've connected to by Tailscale IP or MagicDNS name stays
  one tap away. That's also how the phone versions work, where discovery isn't possible.
- **Fast decoding in Rust:** Tight (with JPEG), ZRLE, Hextile, CopyRect and Raw. The remote
  pointer is drawn locally, and screen updates are batched to the UI as binary.
- **Quality presets:** Sharp (lossless) for fast links, Balanced, and Smooth for slow links
  or mobile data.
- **Clipboard sync** both ways (text, desktop). **Fit or 1:1 pixel** scaling, full screen,
  and passwords saved in the OS keychain (Windows Credential Manager / Apple Keychain).
- **Keyboard mapping for Windows → Mac.** Optionally, left Ctrl acts as ⌘ Command, so
  Ctrl+C/V/Z/Tab behave the way your hands expect.
- **Touch controls** on phones and tablets (see below).

## Downloads

Every push to `main` builds all platforms in GitHub Actions. Open the latest run under the
repo's **Actions** tab and download from **Artifacts** (you need to be signed in to GitHub).

| Platform | File | Install |
| --- | --- | --- |
| Windows | `npm run tauri build` locally → NSIS installer | Run the installer |
| macOS (Apple Silicon + Intel) | `Glance-macOS` → `.dmg` | Drag to Applications. The app isn't notarized, so the first launch is **right-click → Open** (or System Settings → Privacy & Security → *Open Anyway*). |
| Android | `Glance-Android` → `Glance-android.apk` | Copy to the phone and open it (allow "install unknown apps"). Each CI build uses a fresh signing key, so uninstall the old version before installing a new one. |
| iPhone / iPad | `Glance-iOS-unsigned` → `.ipa` | Unsigned: install with [AltStore](https://altstore.io) or [Sideloadly](https://sideloadly.io) using your Apple ID. With a free Apple ID the install lasts 7 days. |

## Getting started

New to Tailscale? The **[Tailscale setup guide](docs/tailscale.md)** walks through creating
your private network (tailnet), adding devices, keeping machines reachable, access controls
and troubleshooting. The same guide is built into the app: **Tailscale setup guide** in the
footer.

1. Install [Tailscale](https://tailscale.com) on this device and on the machine you want to
   reach, signed in to the same tailnet.
2. Turn on a VNC server on the remote machine:
   - **macOS:** System Settings → General → Sharing → **Screen Sharing**. Log in with your
     macOS short username and password.
   - **Linux:** e.g. TigerVNC (`vncserver`), x11vnc, or your desktop's built-in remote
     desktop with VNC enabled.
   - **Windows:** a VNC server such as TightVNC, UltraVNC or RealVNC Server.
3. Open Glance. The machine shows up with a green **Screen Sharing** badge when its VNC port
   (5900) is reachable. Click it and log in.

Use **Connect to an address** for a VNC server on another port (`host:5901`) or on a
machine outside discovery.

### On phones

Phones can't run the Tailscale CLI, so there's no automatic machine list. With the Tailscale
app connected, add a machine once by its Tailscale IP or MagicDNS name and it's saved.

Touch works like a trackpad:
- drag to move the pointer, tap to click, and tap then hold to drag
- two-finger tap to right-click, two fingers to scroll, and pinch to zoom

The keyboard button opens the on-screen keyboard plus a bar with Esc, Tab, arrows and sticky
⌘ ⌥ ⌃ ⇧.

## Develop

```powershell
npm install
npm run tauri dev      # run
npm run tauri build    # installer → <target>/release/bundle/nsis
cd src-tauri; cargo test
```

Tip: if the project lives in OneDrive or Dropbox, point Rust's build output elsewhere so it
doesn't sync gigabytes of build files. Create `src-tauri/.cargo/config.toml` (git-ignored)
with:

```toml
[build]
target-dir = "C:/somewhere/outside/onedrive/glance"
```

## Layout

- `src-tauri/src/tailscale.rs`: tailnet discovery
- `src-tauri/src/rfb/`: RFB/VNC protocol (`mod.rs` session/handshake/update loop, `auth.rs`
  VNC + Apple auth, `decode.rs` ZRLE/Tight/JPEG, `batch.rs` binary UI event format)
- `src/main.ts`: UI, canvas rendering, mouse/keyboard; `src/keys.ts`: keysym mapping;
  `src/touch.ts` and `src/softkbd.ts`: phone controls
