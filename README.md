# Glance

A free, modern VNC client for Windows that reaches Macs over Tailscale.

- **Tailnet discovery**: lists your machines from `tailscale status`, puts Macs first, and badges the ones with Screen Sharing (port 5900) reachable.
- **Logs in with your macOS account** using Apple Remote Desktop auth (RFB security type 30). Classic VNC passwords also work.
- **Fast decoding in Rust**: Tight (with JPEG), ZRLE, Hextile, CopyRect and Raw. The remote cursor is drawn locally, and frames are batched to the UI as binary.
- **Quality presets**: Sharp (lossless), Balanced, and Smooth (for slow links).
- **Keyboard**: with "Ctrl → ⌘" on, left Ctrl acts as Command, so Ctrl+C/V/Z/Tab behave as on Windows. Right Ctrl stays Control, Alt is Option.
- **Clipboard sync** both ways (text). **Fit / 1:1 pixel** scaling, full screen, and passwords saved in Windows Credential Manager.

## Downloads

Every push to `main` builds all platforms in GitHub Actions. Open the latest run under the
repo's **Actions** tab and download from **Artifacts** (you need to be signed in to GitHub).

| Platform | File | Install |
| --- | --- | --- |
| Windows | `npm run tauri build` locally → NSIS installer | Run the installer |
| macOS (Apple Silicon + Intel) | `Glance-macOS` → `.dmg` | Drag to Applications. The app isn't notarized, so the first launch is **right-click → Open** (or System Settings → Privacy & Security → *Open Anyway*). |
| Android | `Glance-Android` → `Glance-android.apk` | Copy to the phone and open it (allow "install unknown apps"). Each CI build uses a fresh signing key, so uninstall the old version before installing a new one. |
| iPhone / iPad | `Glance-iOS-unsigned` → `.ipa` | Unsigned: install with [AltStore](https://altstore.io) or [Sideloadly](https://sideloadly.io) using your Apple ID. With a free Apple ID the install lasts 7 days. |

On phones there's no tailnet discovery: add your Mac by its Tailscale IP or MagicDNS name
once (with the Tailscale app connected) and it's saved. Touch controls work like a
trackpad: drag to move the pointer, tap to click, tap-then-hold to drag, two-finger tap for
right click, two fingers to scroll, pinch to zoom. The keyboard button opens the on-screen
keyboard plus a bar with Esc, Tab, arrows and sticky ⌘ ⌥ ⌃ ⇧.

## Mac setup

System Settings → General → Sharing → **Screen Sharing** on. Then log in with your macOS short username and password.

## Develop

```powershell
npm install
npm run tauri dev      # run
npm run tauri build    # installer → <target>/release/bundle/nsis
cd src-tauri; cargo test
```

Tip: if the project lives in OneDrive or Dropbox, point Rust's build output elsewhere so it doesn't sync gigabytes of build files. Create `src-tauri/.cargo/config.toml` (git-ignored) with:

```toml
[build]
target-dir = "C:/somewhere/outside/onedrive/glance"
```

## Layout

- `src-tauri/src/rfb/`: RFB protocol (`mod.rs` session/handshake/update loop, `auth.rs` VNC + ARD, `decode.rs` ZRLE/Tight/JPEG, `batch.rs` binary UI event format)
- `src-tauri/src/tailscale.rs`: peer discovery
- `src/main.ts`: UI, canvas rendering, mouse/keyboard; `src/keys.ts`: keysym mapping
