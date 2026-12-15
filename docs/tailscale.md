# Using Glance with Tailscale

Glance is a VNC client that uses [Tailscale](https://tailscale.com) as its network. This guide
covers setting up your private network from scratch, getting a machine ready to be
controlled, and fixing the usual problems.

- [How it fits together](#how-it-fits-together)
- [1. Create your private network (tailnet)](#1-create-your-private-network-tailnet)
- [2. Add your devices](#2-add-your-devices)
- [3. Turn on a VNC server](#3-turn-on-a-vnc-server)
- [4. Connect with Glance](#4-connect-with-glance)
- [Keep machines reachable](#keep-machines-reachable)
- [Lock it down (optional)](#lock-it-down-optional)
- [Troubleshooting](#troubleshooting)

## How it fits together

Tailscale joins your devices into one private network, called a **tailnet**. It works
like a personal VPC or VPN, but without a server to run or ports to open on your router.
Each device gets:

- a stable private address in the `100.x.y.z` range, and
- a name (with **MagicDNS**), such as `studio-mac` or `studio-mac.your-tailnet.ts.net`.

Traffic between devices is encrypted end to end with WireGuard, and it works across home
Wi-Fi, mobile data, offices and hotels.

Glance asks the Tailscale app on your computer for the list of devices in your tailnet. It
then checks which ones are answering on the VNC port (5900), so you can click one and see
its screen. The VNC connection runs inside the tailnet, so the VNC server never has to be
exposed to the internet.

```
 Glance ──VNC──▶ 100.x.y.z:5900 ─── encrypted tailnet ─── VNC server (Mac, Linux, Windows)
```

## 1. Create your private network (tailnet)

1. Go to [tailscale.com](https://tailscale.com) and choose **Get started**. Tailscale is free
   for personal use.
2. Sign in with an identity provider (Google, Microsoft, GitHub, Apple, or another). Your
   tailnet is created on first sign-in, and that account is its owner.
3. That's it: there's no server or network range to configure. You manage the tailnet in the
   [admin console](https://login.tailscale.com/admin/machines).

MagicDNS is on by default for new tailnets. To check, open the admin console → **DNS** and
make sure **MagicDNS** is enabled. It lets you use machine names instead of IPs.

> To share the tailnet with family or teammates, invite them from **Users** in the admin
> console. Each person signs in with their own account.

## 2. Add your devices

Install Tailscale on **both** ends: the computer or phone you run Glance on, and every
machine you want to control. Sign in to the same account on each one.

| Device | How |
| --- | --- |
| Windows | Download the installer from [tailscale.com/download](https://tailscale.com/download), run it, then **Log in** from the tray icon. |
| macOS | Install Tailscale from the Mac App Store or [tailscale.com/download](https://tailscale.com/download), open it from the menu bar and **Log in**. |
| Linux | `curl -fsSL https://tailscale.com/install.sh \| sh`, then `sudo tailscale up` and open the link it prints. |
| iPhone / iPad | Install **Tailscale** from the App Store, sign in, and allow the VPN configuration. |
| Android | Install **Tailscale** from Google Play, sign in, and allow the VPN connection. |

Each device appears in the [admin console](https://login.tailscale.com/admin/machines) with
its name and `100.x.y.z` address. Rename a machine there (**⋯ → Edit machine name**) to give
it a friendlier MagicDNS name.

## 3. Turn on a VNC server

Glance speaks standard VNC (RFB), so it works with the VNC server built into macOS and with
the common servers on Linux and Windows. Glance looks for servers on port 5900.

**macOS**
1. System Settings → General → **Sharing** → turn on **Screen Sharing**.
2. Click the **ⓘ** next to it and choose who may connect (for example *Only these users*:
   you).
3. In Glance, log in with that Mac account's **short username** and password.

**Linux**
- Most desktops have one built in: GNOME → Settings → Sharing → **Remote Desktop** (turn on
  VNC); KDE → **Krfb**.
- Or install a standalone server: `x11vnc` (shares the current X session) or TigerVNC
  (`vncserver`, which starts a separate virtual desktop on 5901 and up).
- Set a VNC password; Glance asks for it when you connect.

**Windows**
- Install a VNC server such as TightVNC, UltraVNC or RealVNC Server, set a VNC password, and
  allow it through Windows Firewall on **private** networks. Tailscale counts as a private
  network.

## 4. Connect with Glance

**Windows and macOS**

1. Make sure Tailscale is running and logged in on this computer.
2. Open Glance. **Your tailnet** lists every machine with online/offline status. Machines
   with a reachable VNC server get a green **Screen Sharing** badge and sort to the top.
3. Click a machine, log in, pick a picture quality, and you're in.
4. To reach a server on a different port, type it under **Connect to an address**, e.g.
   `linux-box:5901` or `100.101.102.103:5901`.

**iPhone, iPad and Android**

Phones can't hand an app the tailnet's device list, so you add machines once yourself:

1. Open the Tailscale app and make sure it's **connected** (the VPN switch is on).
2. In Glance, type the machine's MagicDNS name or `100.x.y.z` address under **Add a
   machine**. The Tailscale app shows both: tap a machine there to copy its address.
3. After the first connection it stays under **Saved machines**.

## Keep machines reachable

A machine you want to control from far away needs to stay awake and stay in the tailnet.

- **Turn off key expiry.** By default each device has to sign in to Tailscale again every
  180 days. For always-on machines, open the admin console → **Machines** → **⋯** →
  **Disable key expiry**.
- **Stop it sleeping.**
  - macOS: System Settings → Energy (or Battery → Options): turn on *Prevent automatic
    sleeping when the display is off* and *Wake for network access*.
  - Windows: Settings → System → Power: set sleep to *Never* when plugged in.
- **Start Tailscale at login.** macOS: in Tailscale's menu → Settings, turn on *Launch at
  login*. Windows and Linux run Tailscale as a service, so it starts automatically.
- **Let it recover from power cuts.** On a Mac mini or similar, turn on *Start up
  automatically after a power failure* in the Energy settings.

## Wake sleeping machines

A sleeping machine drops off the tailnet, and Wake-on-LAN signals only travel within one
local network. Glance works around this with a **wake relay**: another computer on the
sleeping machine's network that stays on and runs Glance (an always-on desktop, a mini PC,
a home server).

1. **Allow Wake-on-LAN on the machine that sleeps.**
   - macOS: System Settings → Energy (or Battery → Options): turn on *Wake for network
     access*. Macs on Wi-Fi may only wake for Apple's own services; wired Ethernet works best.
   - Windows: Device Manager → your network adapter → **Power Management**: tick *Allow this
     device to wake the computer* and *Only allow a magic packet*. Some PCs also need
     Wake-on-LAN turned on in the BIOS/UEFI.
   - Linux: `sudo ethtool -s <interface> wol g` (make it permanent with your network manager).
2. **Turn on the relay.** On the always-on computer, open Glance → **Settings** → tick
   **Wake relay**. Glance must keep running there: closing its window keeps it running in
   the tray, and **Start at sign-in** starts it again after a restart. It listens only on its
   Tailscale address (port 5959) and only answers devices on your tailnet.
3. **Point the machine at the relay.** On any device, open the sleeping machine's card menu
   **⋯** → **Machine settings**, and pick the relay under *Wake-on-LAN*. The MAC address is
   optional: the relay learns it by itself while the machine is online.
4. **Wake it.** Sleeping machines show a **Wake** button on their card. Give them up to a
   minute to come back online.

If your access rules restrict traffic, allow your devices to reach the relay on port 5959.

## Lock it down (optional)

By default, every device you own in a tailnet can reach every other one. That's fine for a
personal tailnet. If you share the tailnet with other people, use
[access controls](https://tailscale.com/kb/1018/acls) (admin console → **Access controls**)
so that only you can reach your screens. For example:

```json
{
  "acls": [
    // Everyone can reach their own devices on any port (including VNC).
    { "action": "accept", "src": ["autogroup:member"], "dst": ["autogroup:self:*"] }
  ]
}
```

If you later tighten the rules, make sure your own devices can still reach `tcp:5900` on the
machines you control.

Other good habits:
- Never forward port 5900 on your router. With Tailscale you don't need to, and a VNC server
  open to the internet gets attacked quickly.
- On macOS, use *Only these users* for Screen Sharing rather than *All users*.

## Troubleshooting

| What you see | What to check |
| --- | --- |
| "Tailscale isn't installed" or no tailnet list | Install Tailscale on this computer and log in. On macOS, open the Tailscale app once so its command-line tool is available. |
| The machine is listed but **offline** | It's asleep, shut down, or logged out of Tailscale. Wake it, or check its key hasn't expired in the admin console. |
| Online, but no **Screen Sharing** badge | The VNC server is off, it's on a port other than 5900 (use *Connect to an address* with `host:port`), or an access-control rule blocks the port. |
| "Authentication failed" | On a Mac, use the account's **short** username (the name of its home folder) and make sure that user is allowed under Screen Sharing → ⓘ. Elsewhere, use the VNC password set in the server. |
| Connects, then a black or frozen screen | The Mac may be at the login window with the display asleep. Move the pointer or press a key. Some Linux servers need a running desktop session. |
| Slow or blurry | Choose **Smooth** on slow links or mobile data, **Sharp** on fast ones. If Tailscale shows the connection as *relayed* (DERP) instead of *direct*, speed is limited. Run `tailscale ping <machine>` to see which. |
| Phone can't connect | Make sure the Tailscale app's VPN is on, and that you typed the MagicDNS name or `100.x.y.z` address, not the machine's home-network IP. |

More help: [Tailscale docs](https://tailscale.com/kb) ·
[MagicDNS](https://tailscale.com/kb/1081/magicdns) ·
[Key expiry](https://tailscale.com/kb/1028/key-expiry)
