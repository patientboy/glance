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
  - **TigerVNC, wayvnc, Raspberry Pi:** encrypted logins with a username and password
    (RSA-AES, and VeNCrypt with a TLS certificate).
  - **TightVNC, UltraVNC, x11vnc, GNOME, KDE, droidVNC-NG, etc.:** a classic VNC
    password, or no password.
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
- **Per-machine settings.** Name, scaling, Ctrl → ⌘ and view-only are remembered for each
  machine (card menu ⋯ → *Machine settings*).
- **Several machines at once, in tabs.** Each machine you connect to opens as a tab at the top
  of the window; **+** connects another, and Ctrl+Alt+Shift+← / → switches between them. The
  tab bar also moves the window. Ctrl-click (or middle-click) a machine to open it in a window
  of its own instead.
- **Multiple monitors.** When the remote machine has several screens, pick one from the
  toolbar or press Ctrl+Alt+Shift+M to step through them.
- **View-only mode** for watching without touching, and a **shortcut sheet**
  (Ctrl+Alt+Shift+/).
- **Drag and drop files** onto the remote screen to send them with
  [Taildrop](https://tailscale.com/kb/1106/taildrop). They land in the other machine's
  Downloads folder. (Images too: drop them as files.)
- **Wake-on-LAN through your tailnet.** A sleeping machine can't be reached over Tailscale,
  and wake signals don't cross networks, so Glance on another always-on computer on the same
  network relays them (Settings → *Wake relay*). The relay learns MAC addresses by itself.
  See [Wake-on-LAN](docs/tailscale.md#wake-sleeping-machines).
- **Share this computer (Windows).** Glance can share its own screen: one switch in Settings,
  reachable only through Tailscale, your own devices get in without a password, and anyone
  else has to be approved at the PC. See
  [Screen sharing setup](docs/screen-sharing.md#share-this-computer-built-into-glance).
- **Runs in the background** when you want it to: start at sign-in, a tray icon, and closing
  the window keeps sharing and the wake relay going.
- **Edge-to-edge window** on Windows and macOS, with no separate title bar.
- **Touch controls** on phones and tablets (see below).
- **Light, dark or system theme**, including the window's title bar.
- **Updates in the app** on Windows and macOS: automatic, ask first, or off, plus *Check
  now*. Phones get a notice with a download link.

## Downloads

Get the latest version from **[Releases](https://github.com/patientboy/glance/releases/latest)**:

| Platform | File | Install |
| --- | --- | --- |
| Windows 10/11 | [`Glance-windows-x64-setup.exe`](https://github.com/patientboy/glance/releases/latest/download/Glance-windows-x64-setup.exe) | Run the installer. Windows SmartScreen may warn because the app isn't code-signed: **More info → Run anyway**. |
| macOS 11+ (Apple Silicon + Intel) | [`Glance-macos-universal.dmg`](https://github.com/patientboy/glance/releases/latest/download/Glance-macos-universal.dmg) | Drag to Applications. The app isn't notarized, so the first launch is **right-click → Open** (or System Settings → Privacy & Security → *Open Anyway*). |
| Android | [`Glance-android.apk`](https://github.com/patientboy/glance/releases/latest/download/Glance-android.apk) | Open it on the phone (allow "install unknown apps"). From 0.3.0 on, new versions install over old ones. Coming from 0.2.x or earlier, uninstall the old version once first. |
| iPhone / iPad | [`Glance-ios-unsigned.ipa`](https://github.com/patientboy/glance/releases/latest/download/Glance-ios-unsigned.ipa) | Unsigned: install with [AltStore](https://altstore.io) or [Sideloadly](https://sideloadly.io) using your Apple ID. With a free Apple ID the install lasts 7 days. |

Windows and macOS update themselves after that. See **Settings (gear icon) → Updates**.

## Getting started

Two guides cover the setup in detail:

- **[Tailscale setup guide](docs/tailscale.md)**: creating your private network (tailnet),
  adding devices, keeping machines reachable, access controls and troubleshooting. It's also
  built into the app: **Tailscale setup guide** in the footer.
- **[Screen sharing setup](docs/screen-sharing.md)**: turning on a VNC server on macOS,
  Windows, Linux (GNOME, KDE, X11, Wayland), Raspberry Pi and Android.

1. Install [Tailscale](https://tailscale.com) on this device and on the machine you want to
   reach, signed in to the same tailnet.
2. Turn on a VNC server on the remote machine:
   - **macOS:** System Settings → General → Sharing → **Screen Sharing**. Log in with your
     macOS short username and password.
   - **Windows:** install TightVNC or UltraVNC and set a VNC password.
   - **Linux:** GNOME Remote Desktop (VNC), KDE Krfb, x11vnc or TigerVNC.
   - **Android:** droidVNC-NG. (iPhones and iPads can't be controlled.)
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

## Releasing

Pushing to `main` builds every platform as Actions artifacts. To publish a release that
installed copies update to:

1. Bump the version in `src-tauri/tauri.conf.json` (CI also takes it from the tag).
2. `git tag v0.3.0 && git push origin v0.3.0`

The workflow builds Windows, macOS, Android and iOS and signs the desktop updates. It then
creates the GitHub Release with `latest.json`, which is what the in-app updater reads.

Signing needs two repository secrets: `TAURI_SIGNING_PRIVATE_KEY` (the contents of the key
made by `npx tauri signer generate`) and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. The matching
public key is in `tauri.conf.json` → `plugins.updater.pubkey`. **Keep a backup of the
private key**: if it's lost, installed copies can't verify new updates and have to be
reinstalled by hand.

Android APKs are signed with a permanent key from two more secrets, `ANDROID_KEYSTORE_B64`
(a base64-encoded PKCS12 keystore with the alias `glance`) and `ANDROID_KEYSTORE_PASSWORD`.
Back that keystore up too: phones only accept updates signed with the same key.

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

- `src-tauri/src/tailscale.rs`: tailnet discovery, Taildrop
- `src-tauri/src/wake.rs`: Wake-on-LAN and the wake relay
- `src-tauri/src/host/`: the sharing server: RFB protocol, Raw/ZRLE/Tight encoders, Windows capture and input
- `src-tauri/src/share.rs`: Share this computer: Tailscale-only listener, `whois` access checks, approvals
- `src-tauri/src/background.rs`: start at sign-in, tray icon, settings kept on the Rust side
- `src-tauri/src/rfb/`: RFB/VNC protocol (`mod.rs` session/handshake/update loop, `auth.rs`
  VNC + Apple auth, `secure.rs` RSA-AES and VeNCrypt, `decode.rs` ZRLE/Tight/JPEG, `batch.rs` binary UI event format)
- `src/main.ts`: UI, canvas rendering, mouse/keyboard; `src/keys.ts`: keysym mapping;
  `src/touch.ts` and `src/softkbd.ts`: phone controls
