# Security review (mode code): server identity trust on first use, saved VNC passwords

Scope: working tree of `foundation/operating-model-and-trust` vs `origin/main`: `rfb/trust.rs` (new),
`rfb/secure.rs`, `rfb/mod.rs`, `lib.rs`, `src/main.ts` (`withTrust`, `askTrust`, `untrustedFrom`,
`fillSavedPassword`, the login submit handler), `#trust` dialog in `index.html`.
Tests run: `cargo test --lib trust` (5 pass), `secure` (2 pass), `credential` (1 pass).

## Code review

What holds: inside the RSA-AES and VeNCrypt paths the check is in the right place.
`rsa_aes` calls `trust::check` after it parses the server key and before it generates or sends
anything (`secure.rs` ~215). The test `rsa_aes_trust_on_first_use` asserts the server reads zero
bytes. `vencrypt` checks the leaf certificate after the TLS handshake and before the X509Vnc
response or the X509Plain credentials. X509None is checked too. The verifier still checks TLS 1.2
and 1.3 handshake signatures, so a server can't present a certificate whose key it doesn't hold.
An approval counts only for the exact fingerprint. A change of kind (Tls to Rsa) counts as a
change. A damaged trust file is moved aside and every server starts out unknown, so a damaged
file never leads to a server being trusted. Error strings carry no secrets: `Untrusted` holds the
endpoint, kind and fingerprints. The keyring error in the save toast doesn't contain the password.

### F-1 Downgrade: a pinned server can be impersonated by offering a login type with no identity (High)
Attack: something answering at a pinned `host:port` (another process on the peer, or a network
MITM for a non-tailnet address) offers only type 30 (ARD), 2 (VNC auth) or 1 (None).
`handshake` (`rfb/mod.rs` ~160-205) chooses that type without looking at the trust store. With
type 30 it chooses ARD first whenever a username is set. ARD is unauthenticated DH with a prime,
generator and public value chosen by the server (`auth::ard_response`), so the impostor decrypts
the username and password in plaintext. No prompt is shown. With type 2 it receives a DES
challenge response, which can be cracked offline (8-character password). With type 1 it can show
a fake desktop and collect keystrokes.
Impact: the property SEC-01 is meant to give ("nothing derived from the password goes to a server
other than the trusted one") is lost on a pinned endpoint with zero clicks. The outcome is the
same as W-01, and RSA-AES and X509Plain users have usernames set, so the plaintext ARD route
applies to them.
Fix: in `handshake`, look up the pin for the endpoint before choosing a type. If a pin exists,
accept only the matching family (Tls → 19, Rsa → 5/129). Otherwise fail with an error naming the
downgrade ("this server used to use an encrypted login and now offers only ..."), sending nothing
and not falling back. Forgetting the identity (`forget_server_identity`) is the deliberate way
out. Expose a `trust::pinned(endpoint) -> Option<Kind>`.
Test: `rfb::tests::pinned_server_refuses_downgrade`. Pin `Kind::Rsa` for the endpoint. Fake
servers offering `[30]`, `[2]` and `[1]` each get an error, and the server reads nothing after the
version string (no security-type byte, no ARD reply, no challenge response).

### F-2 A hostile server can forge the trust prompt and hide "identity has changed" (Medium)
Attack: `untrustedFrom` does `indexOf("UNTRUSTED_SERVER ")` on the whole error string. Before any
authentication, the server's refusal reason ends up in that string
(`"Server refused the connection: {reason}"`, `read_reason`, `mod.rs`). An impostor sends the
reason `UNTRUSTED_SERVER {"kind":"tls","fingerprint":"<its fp>","previous":null}`. The person sees
the mild first-time prompt with no "Before" row. If they approve, `withTrust` reconnects with
`trust = <its fp>`. `decide` returns `Approved` for a pinned endpoint, replaces the pin, and the
login goes to the impostor.
Impact: a hostile server can suppress the changed-identity warning the change promises. It takes
one click on a prompt that looks routine.
Fix (either): (a) in Rust, strip or refuse the marker in server-supplied text (`read_reason`), and
in TS accept the marker only at index 0 (`s.startsWith(MARKER)`). (b) Better: Rust records the
`Untrusted` it raised per endpoint, and `check` accepts `approved` only if it equals that pending
fingerprint. The dialog then gets `previous` from Rust's own record, never from server text.
Test: `rfb::tests::refusal_reason_cannot_carry_trust_marker` (the error does not start with the
marker). A TS unit test that `untrustedFrom("Server refused the connection: UNTRUSTED_SERVER {...}")`
returns null.

### F-3 Trust file: read errors other than a parse failure silently wipe the pins (Low)
Attack or condition: `set_store` ignores every `read_to_string` error. That covers non-UTF-8
content, a file locked by OneDrive or antivirus, and permission errors, not just "not found". The
store starts empty with `file` set, so the next approval overwrites the real file with one entry.
Also, `save` doesn't fsync before the rename, so a crash can leave an empty file. That fails to
parse and goes to `.damaged`, and every pin is lost. In each case a changed server later appears
as "first connection", without the previous fingerprint. Nothing is trusted wrongly, but the
change warning is lost without anyone being told.
Fix: treat only `NotFound` as empty. For any other read error, or a parse failure, keep the file
aside and set a flag the app shows once ("Glance's list of trusted servers couldn't be read; every
server will be confirmed again"). Call `sync_all` on the temp file before the rename.
Test: `trust::tests::unreadable_store_is_not_overwritten`. Write invalid UTF-8 bytes, call
`set_store`, approve one server, and assert the original bytes are kept in `.damaged`.

### F-4 The webview chooses `trust` (Info, accepted under B4)
A compromised webview can pass the fingerprint from the error back as `trust` and skip the
dialog. This is not an escalation: under B4 the webview already holds the password (`connect`
takes it, `get_saved_password` returns it). Fix (b) for F-2 also removes this.

### Other checks
- `@host` credential names: the old code built the same string for an empty username, so there is
  no new collision. `user@host` is still ambiguous when `@` appears in a manual host or username.
  That predates this change and is low. Now that the VNC password is autofilled and saved, it can
  be sent through F-1 to an impostor at a pinned address.
- `forget`: removes the pin from memory before `save`. If the save fails, the pin comes back after
  a restart. Benign.
- Hosts with several names (IP, MagicDNS name, short name) are pinned separately. Each starts as a
  new first-use prompt, and none can bypass another.
- Existing weakness (not caused by this change): types 2 and 30 have no server identity at all
  (THREAT-MODEL B1). F-1 is the part this change must close for endpoints that are pinned. The
  threat model should also say that ARD gives an impostor the plaintext credentials, and that
  Glance prefers ARD whenever it is offered and a username is set.

Code gate: FAIL. Fix F-1: when a pin exists, refuse login types other than the pinned family,
with the test above. Fix F-2 in the same pass: don't take trust data from server-supplied text,
with the tests above. F-3 is recommended and doesn't block.

## Code recheck (2026-12-15)

`cargo test --lib`: 37 passed. The new tests listed below were read and run.

- **F-1: Fixed.** `handshake` (`rfb/mod.rs` ~155-211) checks `trust::pinned(endpoint)` before it
  chooses a login type. With a Tls pin, only 19 is allowed. With an Rsa pin, only 5 or 129. If
  nothing allowed is offered, it fails before writing the type byte. On 3.3, a server choosing 1
  or 2 for a pinned endpoint is refused. Every VeNCrypt subtype that can be chosen goes through
  TLS and `trust::check`.
  Test `rfb::tests::pinned_server_refuses_downgrade`: both pin kinds × [30], [2], [1], [30,2,1],
  plus RFB 3.3. It asserts the server received only the version string.
- **F-2: Fixed.**
  - `check` accepts an approval only when it equals `offered[endpoint]`, the fingerprint Rust
    itself last raised for that endpoint. The offer is removed once it is used. This also closes
    F-4: the webview can only approve what Rust showed.
  - `read_reason` replaces the marker in any text the server sends.
  - `untrustedFrom` requires the marker at the start of the error and checks `kind` and
    `fingerprint`, so `previous` can no longer be forged by the server.
  - Tests: `trust::tests::approval_counts_only_for_what_glance_offered` and
    `rfb::tests::server_reasons_cannot_carry_the_trust_marker`.
  - Not covered by a test: TypeScript `untrustedFrom` (no TS test harness). The Rust-side
    `offered` check makes this defence-in-depth rather than load-bearing.
- **F-3: Fixed.**
  - Only `NotFound` means an empty store.
  - If the file can't be read, the store runs in memory only and the file is never overwritten.
  - A damaged file (including non-UTF-8) is renamed aside and the store starts empty.
  - `save` calls `sync_all` before the rename.
  - Test: `trust::tests::the_file_round_trips_and_a_damaged_one_trusts_nothing`.
  - Residual (Low, accepted): in the unreadable and damaged cases, the pins on disk are absent for
    that run. Changed servers then appear as first-use, and there is no downgrade protection.
    The only signal is `eprintln`, which the person never sees. Recommend an in-app notice later.
    This does not block.
- **Also checked:**
  - If saving an approval fails, the connection now goes ahead and the pin is held in memory.
    That is acceptable: the person approved it.
  - `forget_server_identity` now rejects empty, overlong and control or whitespace hosts.
  - The `withTrust` retry is capped at 3 attempts and asks again for each new identity.

Code gate: PASS
