# Glance

A free, modern VNC client for Windows that reaches Macs over Tailscale.

- **Tailnet discovery**: lists your machines from `tailscale status`, puts Macs first, and badges the ones with Screen Sharing (port 5900) reachable.
- **Logs in with your macOS account** using Apple Remote Desktop auth (RFB security type 30). Classic VNC passwords also work.
- **Fast decoding in Rust**: Tight (with JPEG), ZRLE, Hextile, CopyRect and Raw. The remote cursor is drawn locally, and frames are batched to the UI as binary.
- **Quality presets**: Sharp (lossless), Balanced, and Smooth (for slow links).
- **Keyboard**: with "Ctrl → ⌘" on, left Ctrl acts as Command, so Ctrl+C/V/Z/Tab behave as on Windows. Right Ctrl stays Control, Alt is Option.
- **Clipboard sync** both ways (text). **Fit / 1:1 pixel** scaling, full screen, and passwords saved in Windows Credential Manager.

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
