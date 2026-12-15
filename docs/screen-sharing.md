# Set up screen sharing on your computers

Glance shows the screen of any machine that runs a **VNC server**. This guide explains how to
turn one on for each operating system. Do it once on every machine you want to reach. Then,
with Tailscale running on both ends (see the [Tailscale guide](tailscale.md)), the machine
shows up in Glance with a green **Screen Sharing** badge.

| Machine to control | VNC server | Difficulty |
| --- | --- | --- |
| [macOS](#macos) | Built in (Screen Sharing) | Easy: one switch |
| [Windows](#windows) | Built into Glance, or TightVNC / UltraVNC (free) | Easy: one switch in Glance |
| [Linux](#linux) | Built into GNOME and KDE, or x11vnc / TigerVNC / wayvnc | Depends on the desktop |
| [Raspberry Pi](#raspberry-pi) | wayvnc (built in) | Easy |
| [Android](#android) | droidVNC-NG (free app) | Easy |
| [iPhone and iPad](#iphone-and-ipad) | Not possible | n/a |

**Which logins work in Glance:**
- **macOS account login** (Apple's Screen Sharing)
- **Encrypted logins with a username and password**: RSA-AES (TigerVNC, wayvnc, Raspberry Pi)
  and VeNCrypt with a TLS certificate (X509Plain / X509Vnc)
- **VNC password**
- **No password**: only use this with access rules that limit who can connect

Not supported: anonymous TLS without a certificate (TLSNone/TLSVnc/TLSPlain) and RealVNC's own
logins. If a server insists on one of those, switch it to *VNC password*. On your tailnet,
Tailscale already encrypts the whole connection, so plain VNC is still private.

For account logins, type the account name in Glance's **Username** field. Leave it empty for a
plain VNC password.

**Keep it private:** Glance connects over Tailscale, so never open or forward port 5900 on
your router. Where a server lets you, limit it to the Tailscale network (`100.64.0.0/10`), as
described for each system below.

---

## macOS

macOS has a VNC server built in, and Glance logs in with your normal Mac account.

If Glance is installed on the Mac, **Settings → Screen sharing on this Mac** shows whether it's
on, can turn it on (macOS asks for an administrator password), and opens the page below.

1. Open **System Settings → General → Sharing**.
2. Turn on **Screen Sharing**.
   - If it's greyed out, **Remote Management** is on. That also works with Glance, so leave
     it as it is. To switch, turn Remote Management off first.
3. Click **ⓘ** next to Screen Sharing:
   - **Allow access for:** choose *Only these users* and add yourself. Administrators are
     allowed by default.
   - You don't need *VNC viewers may control screen with password*. Glance uses your Mac
     login, which is stronger.
4. In Glance, connect and log in with the account's **short username**, the name of its home
   folder (for example `ben`, not "Ben Smith"), and its password.

For a Mac you reach from far away (a Mac mini at home, for example):
- **Energy settings:** in System Settings → **Energy** (laptops: **Battery → Options**), turn
  on *Prevent automatic sleeping when the display is off*, *Wake for network access* and
  *Start up automatically after a power failure*.
- **Tailscale:** set it to *Launch at login*, and turn off key expiry for this machine (see
  the [Tailscale guide](tailscale.md#keep-machines-reachable)).
- **FileVault:** after a restart, a Mac with FileVault waits at a pre-boot unlock screen
  where nothing runs, including Tailscale. Somebody has to unlock it on site before you can
  connect.

## Windows

Windows has no built-in VNC server; Remote Desktop uses a different protocol (RDP). There are
two ways to share a Windows PC.

### Share this computer (built into Glance)

1. Install Glance on the PC and open **Settings → Share this computer**.
2. Turn it on. Windows asks once for administrator permission to add a firewall rule that
   only allows Tailscale addresses (`100.64.0.0/10`). Glance also starts at sign-in from
   now on, so the PC stays reachable. You can turn that off in Settings.
3. Choose who can connect:
   - **My devices only** (default): devices signed in to the same Tailscale account as this
     PC. They connect without a prompt.
   - **Ask me about others**: anyone else on your tailnet can ask. A prompt on the PC shows
     who it is; if nobody answers within 30 seconds, they're turned away.
4. Connect from Glance on another device. No password is needed, because Tailscale already
   checks who is connecting. Other VNC viewers can use the optional **password** in the same
   section.

Glance shows a banner and changes the tray icon's tooltip while someone is viewing, with a
**Disconnect** button. Glance listens only on the PC's Tailscale address, never on your local
network or the internet. Each session is recorded in `share-log.txt` in Glance's app data
folder.

What it can't do yet: show the Windows sign-in screen or UAC (administrator) prompts, work
before someone signs in after a reboot, or control windows running as administrator. If you
need those, use TightVNC as a service (below).

### TightVNC (works at the sign-in screen)

**TightVNC** is the simplest standalone server:

1. Download **TightVNC** from [tightvnc.com](https://www.tightvnc.com/download.php) (the
   64-bit installer).
2. Run it and choose **Custom** setup. Install **TightVNC Server** (you can skip the Viewer).
3. Keep **Register TightVNC Server as a system service** ticked. Then it also works at the
   Windows sign-in screen and on admin (UAC) prompts.
4. Keep **Add exception for TightVNC to Windows Firewall** ticked.
5. When asked, set a **password for remote access** (up to 8 characters; VNC only uses 8).
   Also set an administrative password so nobody else can change the settings.
6. Restrict it to Tailscale (recommended):
   - Open **TightVNC Service – Configuration** from the tray icon → **Access Control** tab.
   - Add a rule *Allow* for `100.64.0.0` – `100.127.255.255`.
   - Add a rule *Deny* for `0.0.0.0` – `255.255.255.255` below it.
7. In Glance, connect and enter the VNC password. Leave the username empty.

**UltraVNC** ([uvnc.com](https://uvnc.com)) works the same way: install it as a service and
set a *VNC Password*. Leave *MS Logon* off.

Keep the PC awake: **Settings → System → Power & battery → Screen and sleep**, set sleep to
*Never* when plugged in.

## Linux

Which server to use depends on your desktop and on whether it runs **X11** or **Wayland**.
To check, run `echo $XDG_SESSION_TYPE`.

### GNOME (Ubuntu, Fedora, …)

GNOME's built-in Remote Desktop speaks RDP by default. Some versions can also serve VNC.

- **GNOME 42–45** (Ubuntu 22.04, Fedora 36–39):
  1. Open **Settings → Sharing → Remote Desktop**.
  2. Turn on **Remote Desktop** and **VNC Desktop Sharing**, also shown as *Enable Legacy VNC
     Protocol*.
  3. Set the authentication to **Require a password** and choose one.
  4. Make sure **Remote Control** is on.
- **Any version with `grdctl`** (from the terminal):
  ```sh
  grdctl vnc enable
  grdctl vnc set-auth-method password
  grdctl vnc set-password            # prompts for the password (8 characters max)
  grdctl vnc disable-view-only
  systemctl --user restart gnome-remote-desktop
  ```
- **Newer GNOME** (46 and later) may have dropped VNC from Settings. If `grdctl vnc` isn't
  available, use x11vnc on an X11 session, or TigerVNC (both below).

### KDE Plasma

1. Install **Krfb** (*Desktop Sharing*) from Discover, or run `sudo apt install krfb` /
   `sudo dnf install krfb`.
2. Open Krfb and tick **Enable unattended access**.
3. Choose **Change unattended password** and set one.
4. Leave Krfb running; close it to the tray. On Wayland, Plasma asks once to allow screen
   sharing.

### Any X11 desktop: x11vnc

Shares the screen you're looking at.

```sh
sudo apt install x11vnc          # or: sudo dnf install x11vnc
x11vnc -storepasswd              # saves a password to ~/.vnc/passwd
x11vnc -usepw -forever -shared -display :0 -listen $(tailscale ip -4)
```

`-listen` makes it answer only on this machine's Tailscale address. To start it
automatically, add that last command to your desktop's *Startup Applications*.

### TigerVNC

- **Share the physical screen** (X11):
  ```sh
  sudo apt install tigervnc-scraping-server     # Fedora: tigervnc-server
  vncpasswd
  x0vncserver -rfbauth ~/.vnc/passwd -display :0 -SecurityTypes VncAuth
  ```
- **A separate virtual desktop** (works even on headless servers): run `vncserver`. It
  starts a new desktop on display `:1`, which is **port 5901**. In Glance, connect to
  `machine:5901` under *Connect to an address*.
- Glance handles TigerVNC's default encrypted logins (RSA-AES and VeNCrypt with a
  certificate). If your setup uses anonymous TLS (`TLSVnc`), add `-SecurityTypes VncAuth`
  (or `SecurityTypes=VncAuth` in `~/.vnc/config`) instead.

### Wayland compositors (Sway, Hyprland, …): wayvnc

```sh
sudo apt install wayvnc          # or your distro's package
wayvnc $(tailscale ip -4) 5900
```

To require a login, set `enable_auth=true` in `~/.config/wayvnc/config`, with a
`username` and `password` (or `enable_pam=true` for system accounts), plus either an
`rsa_private_key_file` (RSA-AES) or a `private_key_file` and `certificate_file` (TLS).
Glance supports both. Put the account name in Glance's **Username** field.

## Raspberry Pi

Raspberry Pi OS (Bookworm and later) includes **wayvnc**:

1. Run `sudo raspi-config` → **Interface Options** → **VNC** → **Yes**. Or use the
   desktop menu → Preferences → **Raspberry Pi Configuration → Interfaces → VNC**.
2. In Glance, connect and log in with the Pi's **username and password** (the account you
   log in to the Pi with). The Pi's wayvnc uses an encrypted login, which Glance supports.
3. If the login is refused, tell us by opening an issue. Meanwhile you can use x11vnc on an
   X11 session (raspi-config → Advanced Options → Wayland → X11) with a VNC password.

## Android

An Android phone or tablet can share its screen with **droidVNC-NG**, a free, open-source
app on Google Play and F-Droid. No root is needed.

1. Install **droidVNC-NG** and open it.
2. Set a **password** and leave the port at **5900**.
3. Grant the permissions it asks for:
   - *Accessibility*, so Glance can tap and swipe
   - *Screen capture*, so it can show the screen
   - *Files*, if you want them
4. Tap **Start**.
5. Make sure the Tailscale app on the phone is connected. The phone then appears in your
   tailnet in Glance like any other machine.

Android stops background apps to save battery. If the server keeps stopping, set
droidVNC-NG's battery usage to **Unrestricted** in the phone's app settings.

## iPhone and iPad

Apple doesn't let apps share or control the iPhone or iPad screen, so they can't be
controlled with VNC. You can use Glance **on** an iPhone or iPad to control your other
machines.

---

## Check it works

1. On the machine you set up, make sure Tailscale is connected.
2. From another device in your tailnet, open Glance. The machine should show a green
   **Screen Sharing** badge.
3. No badge? Run `tailscale ping <machine>` to check the network path. Then check that the
   VNC server is running and listening on port 5900, or connect to `machine:port` if it uses
   another port.

More fixes: [Tailscale guide → Troubleshooting](tailscale.md#troubleshooting).
