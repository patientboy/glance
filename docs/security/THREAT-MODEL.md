# Threat model

What an attacker would want from Glance: control of a computer (through a remote session or the
sharing server), the passwords it saves, what's on the screens it shows, and the update channel
that reaches every installed copy. Kept short: replace what is no longer true, and put long
analysis in the work item's security review.

## Trust boundaries

| # | Boundary | What crosses it | Main protections | Open risks |
|---|---|---|---|---|
| B1 | Remote VNC server → Glance client (`src-tauri/src/rfb/`) | Protocol messages, pixel data, clipboard text, refusal reasons | Tailscale encrypts and authenticates the peer machine; encrypted logins check the server's identity by trust on first use before any credential is sent (`trust.rs`); an approval counts only for the identity Rust itself offered; a server that proved its identity can't be downgraded to a login without one; server text can't carry the trust marker; connect and handshake timeouts | Decoders not fuzzed (SEC-05); servers never pinned still get VNC password (type 2: a crackable DES response) and Apple ARD (type 30: anonymous Diffie-Hellman, so whoever answers gets the username and password) with no identity check (W-03) |
| B2 | Network peer → Glance sharing server (`share.rs`, `host/`) | Connections, input events, clipboard | Listens only on the Tailscale IPv4; `tailscale whois` per connection; owner's devices allowed, tagged devices refused, others need approval within 30 s; at most 2 viewers; optional VNC password; Windows firewall rule limited to 100.64.0.0/10 | Real-machine verification of consent, denial, Tailscale loss and stop (SEC-03) |
| B3 | Tailnet → wake relay (`wake.rs`, port 5959) | JSON wake requests | Listens on the Tailscale IPv4 only; accepts only 100.64.0.0/10 and Tailscale IPv6; request size capped; sends only magic packets to the local broadcast | Any tailnet member can make the relay broadcast (by design, limited effect) |
| B4 | Webview → Rust commands (`lib.rs`, `capabilities/`) | Command arguments | Commands take typed arguments; capabilities list the plugin permissions used | Inputs passed to processes (`tailscale file cp` paths and host) rely on argument arrays, not a shell; review each new command |
| B5 | Glance → OS credential store (`lib.rs` `secrets`) | Saved passwords | Windows Credential Manager / Apple Keychain only; never localStorage | Passwords stay in the webview's memory for reconnect during a session (SEC-04) |
| B6 | GitHub Releases → installed copies (updater) | App updates | Minisign-signed updater artifacts checked against the public key in `tauri.conf.json`; signing secrets only on tag builds | Installers aren't code-signed (Windows SmartScreen, macOS Gatekeeper); keys held by the owner |
| B7 | Glance → local system (firewall, start at sign-in, macOS Screen Sharing) | Privileged changes | Each asks the OS for consent (administrator prompt); never silently at sign-in | — |

## Weaknesses known in released versions

| ID | Weakness | Since | Status |
|---|---|---|---|
| W-01 | VeNCrypt X.509 logins accepted any certificate, and RSA-AES any server key: something answering at the server's address could receive the login | 0.3.0 | Fixed by SEC-01 (unreleased) |
| W-02 | VNC passwords without a username were never saved even when "Remember" was ticked | early versions | Fixed by SEC-02 (unreleased) |
| W-03 | Apple ARD and VNC-password logins have no server identity: something answering at the address gets the ARD username and password (anonymous DH), or a VNC response it can crack offline. Glance prefers ARD when a username is set | always | Open (SEC-07). Partly reduced: a server that has proved an identity can no longer be downgraded to these |

## Review log

- Dec 2026: model started; SEC-01 and SEC-02 (branch `foundation/operating-model-and-trust`). Independent security review: FAIL on downgrade (F-1, High) and a forgeable trust prompt (F-2, Medium); both fixed with tests, then rechecked. W-03 recorded.
