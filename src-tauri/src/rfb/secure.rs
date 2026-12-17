//! Encrypted logins.
//!
//! * **RSA-AES** (security types 5 and 129, "RA2" / "RA2_256"): what TigerVNC 1.13+ and
//!   wayvnc (Raspberry Pi OS) offer. RSA key exchange, then every byte of the session is
//!   encrypted with AES-EAX. Logs in with a username + password or a password.
//! * **VeNCrypt** (type 19) with the X.509 subtypes: TLS, then no auth, a VNC password, or
//!   username + password.
//!
//! Home servers make their own certificates and keys, so both are checked by trust on first
//! use (see `trust.rs`): the server's identity is checked before anything that depends on the
//! password is sent, and a new or changed identity stops the login until the person approves it.
//!   The anonymous-TLS subtypes need cipher suites rustls doesn't have, so they're refused.

use std::sync::{Arc, OnceLock};

use aes::{Aes128, Aes256};
use anyhow::{anyhow, bail, Context, Result};
use eax::aead::generic_array::GenericArray;
use eax::aead::{AeadInPlace, KeyInit};
use eax::Eax;
use rand::rngs::OsRng;
use rand::RngCore;
use rsa::traits::PublicKeyParts;
use rsa::{BigUint, Pkcs1v15Encrypt, RsaPrivateKey, RsaPublicKey};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::task::AbortHandle;

use super::io::Rd;
use super::trust::{self, Kind};
use super::{auth, fail, BoxR, BoxW, FailKind, Phase};

/// Who the app expects to be talking to: the endpoint (`host:port`) the identity is remembered
/// under, and the fingerprint the person has just approved, if any.
pub struct Expect<'a> {
    /// How far the login got (password sent, stream tampered with).
    pub phase: Arc<Phase>,
    pub endpoint: &'a str,
    pub approved: Option<&'a str>,
}

pub const RA2: u8 = 5;
pub const RA2_256: u8 = 129;
pub const VENCRYPT: u8 = 19;

const X509_NONE: u32 = 260;
const X509_VNC: u32 = 261;
const X509_PLAIN: u32 = 262;

/// A connection after an encrypted login: the plaintext side, plus the tasks doing the crypto.
pub struct Upgraded {
    pub rd: Rd<BoxR>,
    pub w: BoxW,
    pub tasks: Vec<AbortHandle>,
}

fn chain(rd: Rd<BoxR>) -> (BoxR, u64) {
    let (buffered, raw, total) = rd.into_parts();
    (Box::new(std::io::Cursor::new(buffered).chain(raw)), total)
}

// ───────────── RSA-AES ─────────────

/// The client's RSA key. Generating one takes a moment, so it's made once per run.
fn client_key() -> &'static RsaPrivateKey {
    static KEY: OnceLock<RsaPrivateKey> = OnceLock::new();
    KEY.get_or_init(|| RsaPrivateKey::new(&mut OsRng, 2048).expect("RSA key generation"))
}

/// `[bits u32][n][e]`, with n and e left-padded to the key's byte length.
fn key_message(bits: u32, n: &[u8], e: &[u8]) -> Vec<u8> {
    let size = (bits as usize).div_ceil(8);
    let mut m = bits.to_be_bytes().to_vec();
    for part in [n, e] {
        m.extend(std::iter::repeat(0).take(size.saturating_sub(part.len())));
        m.extend(part);
    }
    m
}

#[derive(Clone)]
enum Cipher {
    A128(Eax<Aes128>),
    A256(Eax<Aes256>),
}

impl Cipher {
    fn new(key: &[u8]) -> Self {
        if key.len() == 16 {
            Cipher::A128(Eax::new(GenericArray::from_slice(key)))
        } else {
            Cipher::A256(Eax::new(GenericArray::from_slice(key)))
        }
    }
    fn seal(&self, nonce: &[u8; 16], aad: &[u8], buf: &mut [u8]) -> Result<[u8; 16]> {
        let n = GenericArray::from_slice(nonce);
        let tag = match self {
            Cipher::A128(c) => c.encrypt_in_place_detached(n, aad, buf),
            Cipher::A256(c) => c.encrypt_in_place_detached(n, aad, buf),
        }
        .map_err(|_| anyhow!("encryption failed"))?;
        Ok(tag.into())
    }
    fn open(&self, nonce: &[u8; 16], aad: &[u8], buf: &mut [u8], tag: &[u8; 16]) -> Result<()> {
        let n = GenericArray::from_slice(nonce);
        let t = GenericArray::from_slice(tag);
        match self {
            Cipher::A128(c) => c.decrypt_in_place_detached(n, aad, buf, t),
            Cipher::A256(c) => c.decrypt_in_place_detached(n, aad, buf, t),
        }
        .map_err(|_| anyhow!("The encrypted connection was tampered with or got out of step."))
    }
}

/// Little-endian 128-bit counter, as TigerVNC uses for EAX nonces.
fn bump(nonce: &mut [u8; 16]) {
    for b in nonce.iter_mut() {
        *b = b.wrapping_add(1);
        if *b != 0 {
            break;
        }
    }
}

/// Encrypted messages are `[len u16][ciphertext][tag 16]`, with the length as associated data.
async fn decrypt_pump(raw: BoxR, mut out: tokio::io::WriteHalf<tokio::io::DuplexStream>, c: Cipher, phase: Arc<Phase>) -> Result<()> {
    let mut raw = BufReader::with_capacity(1 << 17, raw);
    let mut nonce = [0u8; 16];
    let res: Result<()> = async {
        loop {
            // A close between messages is a clean end; any other failure of the socket is
            // recorded (before the plaintext side closes), so the end reads as a lost connection.
            let lost = |e: std::io::Error| {
                phase.mark_lost();
                e
            };
            let len = match raw.read_u16().await {
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
                Err(e) => return Err(lost(e).into()),
            };
            let mut buf = vec![0u8; len as usize];
            raw.read_exact(&mut buf).await.map_err(lost)?;
            let mut tag = [0u8; 16];
            raw.read_exact(&mut tag).await.map_err(lost)?;
            if let Err(e) = c.open(&nonce, &len.to_be_bytes(), &mut buf, &tag) {
                // Recorded before the plaintext side closes, so the end reads as tampering.
                phase.mark_tampered();
                return Err(e);
            }
            bump(&mut nonce);
            out.write_all(&buf).await?;
        }
    }
    .await;
    // Always closes the plaintext side, so the reader sees the end (it used to wait forever
    // after a bad tag or a broken frame).
    let _ = out.shutdown().await;
    res
}

async fn encrypt_pump(mut input: tokio::io::ReadHalf<tokio::io::DuplexStream>, mut raw: BoxW, c: Cipher) -> Result<()> {
    let mut nonce = [0u8; 16];
    let mut buf = vec![0u8; 8192];
    loop {
        let n = input.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        let len = (n as u16).to_be_bytes();
        let mut msg = buf[..n].to_vec();
        let tag = c.seal(&nonce, &len, &mut msg)?;
        bump(&mut nonce);
        let mut frame = Vec::with_capacity(n + 18);
        frame.extend(len);
        frame.extend(msg);
        frame.extend(tag);
        raw.write_all(&frame).await?;
        raw.flush().await?;
    }
    let _ = raw.shutdown().await;
    Ok(())
}

/// Runs the AES-EAX framing in two background tasks and hands back plain streams.
fn aes_pipe(rd: Rd<BoxR>, w: BoxW, in_key: &[u8], out_key: &[u8], phase: Arc<Phase>) -> Upgraded {
    let (raw_r, total) = chain(rd);
    let (app, pump) = tokio::io::duplex(1 << 20);
    let (app_r, app_w) = tokio::io::split(app);
    let (pump_r, pump_w) = tokio::io::split(pump);
    let (ci, co) = (Cipher::new(in_key), Cipher::new(out_key));
    let t1 = tokio::spawn(async move {
        let _ = decrypt_pump(raw_r, pump_w, ci, phase).await;
    });
    let t2 = tokio::spawn(async move {
        let _ = encrypt_pump(pump_r, w, co).await;
    });
    let mut rd = Rd::new(Box::new(app_r) as BoxR);
    rd.total = total;
    Upgraded { rd, w: Box::new(app_w), tasks: vec![t1.abort_handle(), t2.abort_handle()] }
}

fn hash(wide: bool, parts: &[&[u8]]) -> Vec<u8> {
    if wide {
        let mut h = Sha256::new();
        parts.iter().for_each(|p| h.update(p));
        h.finalize().to_vec()
    } else {
        let mut h = Sha1::new();
        parts.iter().for_each(|p| h.update(p));
        h.finalize().to_vec()
    }
}

/// RSA-AES login (type 5 = AES-128/SHA-1, 129 = AES-256/SHA-256). Returns the encrypted
/// connection, ready for the SecurityResult.
pub async fn rsa_aes(mut rd: Rd<BoxR>, mut w: BoxW, kind: u8, user: &str, pass: &str, expect: &Expect<'_>) -> Result<Upgraded> {
    let wide = kind == RA2_256;
    let key_bytes = if wide { 32 } else { 16 };

    // Server's public key.
    let bits = rd.u32().await?;
    if !(1024..=8192).contains(&bits) {
        bail!("The server's RSA key has an unsupported size ({bits} bits)");
    }
    let size = (bits as usize).div_ceil(8);
    let n = rd.bytes(size).await?;
    let e = rd.bytes(size).await?;
    let server_msg = key_message(bits, &n, &e);
    let server_pub = RsaPublicKey::new(BigUint::from_bytes_be(&n), BigUint::from_bytes_be(&e))
        .context("The server sent an invalid RSA key")?;
    // Is this the server we trusted before? Checked before we send anything at all.
    trust::check(expect.endpoint, Kind::Rsa, &trust::fingerprint(&server_msg), expect.approved)?;

    // Ours, and our half of the session key.
    let ours = tokio::task::spawn_blocking(client_key).await?;
    let our_pub = RsaPublicKey::from(ours);
    let our_bits = (our_pub.size() * 8) as u32;
    let client_msg = key_message(our_bits, &our_pub.n().to_bytes_be(), &our_pub.e().to_bytes_be());
    let mut client_random = vec![0u8; key_bytes];
    OsRng.fill_bytes(&mut client_random);
    let sealed = server_pub.encrypt(&mut OsRng, Pkcs1v15Encrypt, &client_random)?;
    let mut msg = client_msg.clone();
    msg.extend((sealed.len() as u16).to_be_bytes());
    msg.extend(&sealed);
    w.write_all(&msg).await?;
    w.flush().await?;

    // Server's half, encrypted to our key.
    let len = rd.u16().await? as usize;
    let sealed = rd.bytes(len).await?;
    let server_random = ours
        .decrypt(Pkcs1v15Encrypt, &sealed)
        .map_err(|_| anyhow!("Couldn't decrypt the server's session key"))?;
    if server_random.len() != key_bytes {
        bail!("The server's session key has the wrong length");
    }

    let in_key = hash(wide, &[&client_random, &server_random]);
    let out_key = hash(wide, &[&server_random, &client_random]);
    let mut up = aes_pipe(rd, w, &in_key[..key_bytes], &out_key[..key_bytes], expect.phase.clone());

    // Both sides prove they saw the same two public keys.
    up.w.write_all(&hash(wide, &[&client_msg, &server_msg])).await?;
    up.w.flush().await?;
    let want = hash(wide, &[&server_msg, &client_msg]);
    let got = up.rd.bytes(want.len()).await?;
    if got != want {
        return Err(fail(FailKind::Tampered, "The server's key check failed. Someone may be intercepting the connection."));
    }

    // 1 = username + password, 2 = password only.
    let subtype = up.rd.u8().await?;
    let mut creds = Vec::new();
    match subtype {
        1 => {
            let u = &user.as_bytes()[..user.len().min(255)];
            creds.push(u.len() as u8);
            creds.extend(u);
        }
        2 => creds.push(0),
        t => bail!("Unknown RSA-AES login subtype {t}"),
    }
    let p = &pass.as_bytes()[..pass.len().min(255)];
    creds.push(p.len() as u8);
    creds.extend(p);
    expect.phase.mark_sent();
    up.w.write_all(&creds).await?;
    up.w.flush().await?;
    Ok(up)
}

// ───────────── VeNCrypt (X.509 TLS) ─────────────

/// Home VNC servers use self-signed certificates, which no authority vouches for, so the TLS
/// layer lets any certificate through (still checking the server holds its key), and the
/// certificate is then checked against the one trusted before (`trust::check`) before any
/// login is sent. See `vencrypt`.
#[derive(Debug)]
struct CheckedAfterHandshake(Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for CheckedAfterHandshake {
    fn verify_server_cert(
        &self,
        _: &rustls::pki_types::CertificateDer<'_>,
        _: &[rustls::pki_types::CertificateDer<'_>],
        _: &rustls::pki_types::ServerName<'_>,
        _: &[u8],
        _: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

#[allow(deprecated)] // the PQ-capable default needs aws-lc, which is hard to cross-compile for phones
fn tls_connector() -> Result<tokio_rustls::TlsConnector> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(CheckedAfterHandshake(provider)))
        .with_no_client_auth();
    Ok(tokio_rustls::TlsConnector::from(Arc::new(config)))
}

pub async fn vencrypt(mut rd: Rd<BoxR>, mut w: BoxW, host: &str, user: &str, pass: &str, expect: &Expect<'_>) -> Result<Upgraded> {
    let major = rd.u8().await?;
    let minor = rd.u8().await?;
    if (major, minor) < (0, 2) {
        bail!("The server's VeNCrypt version {major}.{minor} is too old");
    }
    w.write_all(&[0, 2]).await?;
    w.flush().await?;
    if rd.u8().await? != 0 {
        bail!("The server rejected VeNCrypt 0.2");
    }
    let n = rd.u8().await? as usize;
    let mut subtypes = Vec::with_capacity(n);
    for _ in 0..n {
        subtypes.push(rd.u32().await?);
    }
    let has = |t: u32| subtypes.contains(&t);
    let chosen = if has(X509_PLAIN) && (!user.is_empty() || !has(X509_VNC)) {
        X509_PLAIN
    } else if has(X509_VNC) && !pass.is_empty() {
        X509_VNC
    } else if has(X509_NONE) {
        X509_NONE
    } else if has(X509_VNC) || has(X509_PLAIN) {
        return Err(fail(FailKind::NeedsLogin, "This server needs a password."));
    } else {
        bail!(
            "This server only offers encrypted logins Glance doesn't support yet (VeNCrypt {subtypes:?}). \
             Turn on VncAuth, RSA-AES or an X.509 certificate on the server."
        )
    };
    w.write_all(&chosen.to_be_bytes()).await?;
    w.flush().await?;
    if rd.u8().await? != 1 {
        bail!("The server couldn't start TLS");
    }

    let (raw_r, total) = chain(rd);
    let stream = tokio::io::join(raw_r, w);
    let name = rustls::pki_types::ServerName::try_from(host.to_string())
        .unwrap_or_else(|_| rustls::pki_types::ServerName::try_from("vnc").unwrap().to_owned());
    let tls = tls_connector()?.connect(name, stream).await.context("TLS handshake failed")?;
    // Is this the certificate we trusted before? Checked before any login is sent.
    let cert = tls
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|c| c.first())
        .ok_or_else(|| anyhow!("The server didn't present a certificate"))?;
    trust::check(expect.endpoint, Kind::Tls, &trust::fingerprint(cert.as_ref()), expect.approved)?;
    let (r, tw) = tokio::io::split(tls);
    let mut rd = Rd::new(Box::new(r) as BoxR);
    rd.total = total;
    let mut w: BoxW = Box::new(tw);

    match chosen {
        X509_VNC => {
            let mut challenge = [0u8; 16];
            rd.fill(&mut challenge).await?;
            expect.phase.mark_sent();
            w.write_all(&auth::vnc_response(pass, &challenge)).await?;
        }
        X509_PLAIN => {
            let mut m = (user.len() as u32).to_be_bytes().to_vec();
            m.extend((pass.len() as u32).to_be_bytes());
            m.extend(user.as_bytes());
            m.extend(pass.as_bytes());
            expect.phase.mark_sent();
            w.write_all(&m).await?;
        }
        _ => {}
    }
    w.flush().await?;
    Ok(Upgraded { rd, w, tasks: vec![] })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server_msg(key: &RsaPrivateKey) -> Vec<u8> {
        let pubk = RsaPublicKey::from(key);
        key_message(1024, &pubk.n().to_bytes_be(), &pubk.e().to_bytes_be())
    }

    /// A fake RSA-AES server speaking TigerVNC's side of the exchange. Logs the client in,
    /// or, when the client refuses its key, checks that the client sent nothing at all.
    async fn login(key: RsaPrivateKey, ep: &str, approved: Option<&str>) -> Result<()> {
        let (client, server) = tokio::io::duplex(1 << 16);
        let (cr, cw) = tokio::io::split(client);
        let (sr, sw) = tokio::io::split(server);

        let srv = tokio::spawn(async move {
            let up = serve_rsa(key, Rd::new(Box::new(sr) as BoxR), Box::new(sw), None).await?;
            Some(up)
        });

        let rd = Rd::new(Box::new(cr) as BoxR);
        let expect = Expect { endpoint: ep, approved, phase: Arc::default() };
        let result = rsa_aes(rd, Box::new(cw), RA2, "pi", "raspberry", &expect).await;
        match result {
            Ok(mut up) => {
                assert_eq!(up.rd.u32().await.unwrap(), 0);
                assert!(srv.await.unwrap().is_some());
                Ok(())
            }
            Err(e) => {
                // Dropping the client's halves closes the pipe: the server must have read nothing.
                assert!(srv.await.unwrap().is_none(), "the client sent data to an untrusted server");
                Err(e)
            }
        }
    }

    /// TigerVNC's side of an RSA-AES login (type 5), from its key message on. Checks the
    /// credentials are pi / raspberry, then accepts them, or refuses with `refuse` as the reason.
    /// None when the client hung up without sending anything.
    async fn serve_rsa(key: RsaPrivateKey, mut rd: Rd<BoxR>, mut sw: BoxW, refuse: Option<&str>) -> Option<Upgraded> {
        {
            let server_msg = server_msg(&key);
            sw.write_all(&server_msg).await.unwrap();
            let Ok(cbits) = rd.u32().await else {
                return None; // the client hung up without sending a byte
            };
            let size = (cbits as usize).div_ceil(8);
            let cn = rd.bytes(size).await.unwrap();
            let ce = rd.bytes(size).await.unwrap();
            let client_msg = key_message(cbits, &cn, &ce);
            let cpub = RsaPublicKey::new(BigUint::from_bytes_be(&cn), BigUint::from_bytes_be(&ce)).unwrap();
            let len = rd.u16().await.unwrap() as usize;
            let client_random = key.decrypt(Pkcs1v15Encrypt, &rd.bytes(len).await.unwrap()).unwrap();

            let mut server_random = vec![0u8; 16];
            OsRng.fill_bytes(&mut server_random);
            let sealed = cpub.encrypt(&mut OsRng, Pkcs1v15Encrypt, &server_random).unwrap();
            let mut m = (sealed.len() as u16).to_be_bytes().to_vec();
            m.extend(sealed);
            sw.write_all(&m).await.unwrap();

            // Server's keys are the mirror image of the client's.
            let in_key = hash(false, &[&server_random, &client_random]);
            let out_key = hash(false, &[&client_random, &server_random]);
            let mut up = aes_pipe(rd, Box::new(sw), &in_key[..16], &out_key[..16], Arc::default());
            up.w.write_all(&hash(false, &[&server_msg, &client_msg])).await.unwrap();
            up.w.write_all(&[1]).await.unwrap(); // username + password
            up.w.flush().await.unwrap();

            let got = up.rd.bytes(20).await.unwrap();
            assert_eq!(got, hash(false, &[&client_msg, &server_msg]));
            let ul = up.rd.u8().await.unwrap() as usize;
            let user = up.rd.bytes(ul).await.unwrap();
            let pl = up.rd.u8().await.unwrap() as usize;
            let pass = up.rd.bytes(pl).await.unwrap();
            assert_eq!((user.as_slice(), pass.as_slice()), (&b"pi"[..], &b"raspberry"[..]));
            if let Some(how @ (HANG_UP | NO_ANSWER)) = refuse {
                if how == NO_ANSWER {
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                }
                for t in &up.tasks {
                    t.abort(); // the connection closes without a SecurityResult
                }
                return None;
            }
            match refuse {
                None => up.w.write_all(&0u32.to_be_bytes()).await.unwrap(), // SecurityResult OK, encrypted
                Some(reason) => {
                    let mut m = 1u32.to_be_bytes().to_vec();
                    m.extend((reason.len() as u32).to_be_bytes());
                    m.extend(reason.as_bytes());
                    up.w.write_all(&m).await.unwrap();
                }
            }
            up.w.flush().await.unwrap();
            Some(up)
        }
    }

    /// `serve_rsa` reasons that mean: close after reading the credentials / never answer.
    const HANG_UP: &str = "\0hang up";
    const NO_ANSWER: &str = "\0no answer";

    /// SEC-2 (RSA-AES): a server that closes, or never answers, after the credentials doesn't
    /// get them again: the failure isn't retryable.
    #[tokio::test]
    async fn nothing_after_credentials_is_retryable_rsa_aes() {
        use super::super::{kind_of, start_on_with, ConnectOptions, Limits, Quality};
        let key = RsaPrivateKey::new(&mut OsRng, 1024).unwrap();
        let ep = trust::endpoint("rsa-after-creds", 5900);
        trust::pin_for_test(&ep, Kind::Rsa, &trust::fingerprint(&server_msg(&key)));
        for how in [HANG_UP, NO_ANSWER] {
            let key = key.clone();
            let (client, server) = tokio::io::duplex(1 << 16);
            let (cr, cw) = tokio::io::split(client);
            let (sr, mut sw) = tokio::io::split(server);
            let srv = tokio::spawn(async move {
                sw.write_all(b"RFB 003.008\n").await.unwrap();
                let mut rd = Rd::new(Box::new(sr) as BoxR);
                rd.bytes(12).await.unwrap();
                sw.write_all(&[1, RA2]).await.unwrap();
                assert_eq!(rd.u8().await.unwrap(), RA2);
                serve_rsa(key, rd, Box::new(sw), Some(how)).await.is_none()
            });
            let opts = ConnectOptions {
                host: "rsa-after-creds".into(),
                port: 5900,
                username: "pi".into(),
                password: "raspberry".into(),
                quality: Quality::Balanced,
                trust: None,
                unverified: None,
                automatic: false,
                tailnet: true,
                resume: None,
            };
            let phase: Arc<Phase> = Arc::default();
            let limits = Limits { handshake: std::time::Duration::from_millis(500), ..Limits::default() };
            let res = start_on_with(Box::new(cr), Box::new(cw), opts, Arc::new(|_| {}), Arc::new(|_| {}), Arc::new(|_| {}), phase.clone(), limits).await;
            let e = res.err().expect("no session");
            assert!(phase.sent() && !phase.accepted(), "{how:?}");
            assert_eq!(kind_of(&e), FailKind::LoginFailed, "{how:?}: {e:#}");
            assert!(srv.await.unwrap(), "the server read the credentials");
        }
    }

    /// A server offering RSA-AES and Apple's login gets RSA-AES; when that login fails, the
    /// client reports it and never falls back to Apple's (which would send the password
    /// without any check of the server).
    #[tokio::test]
    async fn failed_rsa_aes_login_never_falls_back_to_ard() {
        use super::super::{start_on, ClipSink, ConnectOptions, Quality, Sink};
        let key = RsaPrivateKey::new(&mut OsRng, 1024).unwrap();
        let fp = trust::fingerprint(&server_msg(&key));
        let attempt = |trust: Option<String>| {
            let key = key.clone();
            async move {
                let (client, server) = tokio::io::duplex(1 << 16);
                let (cr, cw) = tokio::io::split(client);
                let (sr, mut sw) = tokio::io::split(server);
                let srv = tokio::spawn(async move {
                    sw.write_all(b"RFB 003.008\n").await.unwrap();
                    let mut rd = Rd::new(Box::new(sr) as BoxR);
                    let version = rd.bytes(12).await.unwrap();
                    sw.write_all(&[2, 30, RA2]).await.unwrap();
                    let chosen = rd.u8().await.unwrap();
                    let up = if chosen == RA2 { serve_rsa(key, rd, Box::new(sw), Some("Authentication failed")).await } else { None };
                    (version, chosen, up.is_some())
                });
                let opts = ConnectOptions {
                    host: "rsa-fallback".into(),
                    port: 5900,
                    username: "pi".into(),
                    password: "raspberry".into(),
                    quality: Quality::Balanced,
                    trust,
                    unverified: None,
                    automatic: false,
                    tailnet: true,
                    resume: None,
                };
                let sink: Sink = Arc::new(|_| {});
                let clip: ClipSink = Arc::new(|_| {});
                let err = match start_on(Box::new(cr), Box::new(cw), opts, sink, clip).await {
                    Ok(_) => panic!("the login should have failed"),
                    Err(e) => format!("{e:#}"),
                };
                (err, srv.await.unwrap())
            }
        };
        // First time: the key is new, so the person is asked (nothing sent past the choice).
        let (err, (_, chosen, _)) = attempt(None).await;
        assert!(err.starts_with(trust::MARKER), "{err}");
        assert_eq!(chosen, RA2);
        // Approved, and the server refuses the password: a login failure, not a question, and
        // the only login the client chose was RSA-AES.
        let (err, (version, chosen, logged_in)) = attempt(Some(fp)).await;
        assert_eq!(version, b"RFB 003.008\n");
        assert_eq!(chosen, RA2);
        assert!(logged_in, "the RSA-AES exchange completed");
        assert_eq!(err, "Login failed: Authentication failed");
    }

/// A fake VeNCrypt X509Plain server with the given certificate. Returns the login it
    /// received, or None when the client hung up without sending one.
    async fn tls_login(cert: &rcgen::CertifiedKey, ep: &str, approved: Option<&str>) -> Result<()> {
        let (client, mut server) = tokio::io::duplex(1 << 16);
        let cert_der = cert.cert.der().clone();
        let key_der = rustls::pki_types::PrivateKeyDer::Pkcs8(cert.key_pair.serialize_der().into());
        let srv = tokio::spawn(async move {
            server.write_all(&[0, 2]).await.unwrap();
            let mut v = [0u8; 2];
            server.read_exact(&mut v).await.unwrap();
            server.write_all(&[0, 1]).await.unwrap(); // version OK; one subtype:
            server.write_all(&X509_PLAIN.to_be_bytes()).await.unwrap();
            let mut chosen = [0u8; 4];
            server.read_exact(&mut chosen).await.unwrap();
            server.write_all(&[1]).await.unwrap();
            #[allow(deprecated)] // ring, as in the client (see tls_config)
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let config = rustls::ServerConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(vec![cert_der], key_der)
                .unwrap();
            let Ok(mut tls) = tokio_rustls::TlsAcceptor::from(Arc::new(config)).accept(server).await else {
                return None;
            };
            let mut lens = [0u8; 8];
            tls.read_exact(&mut lens).await.ok()?;
            let ul = u32::from_be_bytes(lens[..4].try_into().unwrap()) as usize;
            let pl = u32::from_be_bytes(lens[4..].try_into().unwrap()) as usize;
            let mut login = vec![0u8; ul + pl];
            tls.read_exact(&mut login).await.ok()?;
            Some(login)
        });
        let (cr, cw) = tokio::io::split(client);
        let expect = Expect { endpoint: ep, approved, phase: Arc::default() };
        let result = vencrypt(Rd::new(Box::new(cr) as BoxR), Box::new(cw), "vnc", "pi", "raspberry", &expect).await;
        match result {
            Ok(up) => {
                // Keep our end open until the server has read everything.
                let got = srv.await.unwrap();
                drop(up);
                assert_eq!(got.as_deref(), Some(&b"piraspberry"[..]));
                Ok(())
            }
            Err(e) => {
                assert!(srv.await.unwrap().is_none(), "the login was sent to an untrusted server");
                Err(e)
            }
        }
    }

    #[tokio::test]
    async fn vencrypt_trust_on_first_use() {
        let ep = "vencrypt-test:5900";
        let cert = rcgen::generate_simple_self_signed(vec!["vnc".into()]).unwrap();
        let fp = trust::fingerprint(cert.cert.der());

        // Unknown certificate: refused after TLS, before the login, with its fingerprint.
        let err = tls_login(&cert, ep, None).await.unwrap_err().to_string();
        assert!(err.starts_with(trust::MARKER) && err.contains(&fp), "{err}");
        // Approved: the login goes through, and the certificate is remembered.
        tls_login(&cert, ep, Some(&fp)).await.expect("login after approval");
        tls_login(&cert, ep, None).await.expect("login with the remembered certificate");

        // A new certificate at the same address is refused, naming the old one; an approval of
        // the old fingerprint doesn't let the new one through.
        let other = rcgen::generate_simple_self_signed(vec!["vnc".into()]).unwrap();
        let err = tls_login(&other, ep, Some(&fp)).await.unwrap_err().to_string();
        assert!(err.contains(&format!("\"previous\":\"{fp}\"")), "{err}");
        // Approving the new one replaces the old.
        let new_fp = trust::fingerprint(other.cert.der());
        tls_login(&other, ep, Some(&new_fp)).await.expect("login after approving the new certificate");
        assert!(tls_login(&cert, ep, None).await.is_err(), "the old certificate is no longer trusted");
    }

    #[tokio::test]
    async fn rsa_aes_trust_on_first_use() {
        let ep = "rsa-aes-test:5900";
        let key = RsaPrivateKey::new(&mut OsRng, 1024).unwrap();
        let fp = trust::fingerprint(&server_msg(&key));

        // First time: refused before anything is sent, with the key's fingerprint.
        let err = login(key.clone(), ep, None).await.unwrap_err().to_string();
        assert!(err.starts_with(trust::MARKER) && err.contains(&fp), "{err}");
        // Approved: logs in, and remembers it.
        login(key.clone(), ep, Some(&fp)).await.expect("login after approval");
        login(key, ep, None).await.expect("login with the remembered key");

        // A different key at the same address is refused, naming the old one.
        let other = RsaPrivateKey::new(&mut OsRng, 1024).unwrap();
        let err = login(other, ep, None).await.unwrap_err().to_string();
        assert!(err.contains(&format!("\"previous\":\"{fp}\"")), "{err}");
    }

    /// A message that fails its integrity check ends the stream as `tampered` (not retried),
    /// not as an ordinary close.
    #[tokio::test]
    async fn tampered_stream_is_not_retried() {
        let (client, server) = tokio::io::duplex(1 << 16);
        let (cr, cw) = tokio::io::split(client);
        let (_sr, mut sw) = tokio::io::split(server);
        let phase: Arc<Phase> = Arc::default();
        let key = [7u8; 16];
        let mut up = aes_pipe(Rd::new(Box::new(cr) as BoxR), Box::new(cw), &key, &key, phase.clone());
        // One good message, then one whose tag is wrong.
        let c = Cipher::new(&key);
        let mut nonce = [0u8; 16];
        for (i, bad) in [(0u8, false), (1, true)] {
            let mut body = [i; 4];
            let len = (body.len() as u16).to_be_bytes();
            let mut tag = c.seal(&nonce, &len, &mut body).unwrap();
            bump(&mut nonce);
            if bad {
                tag[0] ^= 1;
            }
            sw.write_all(&[&len[..], &body, &tag].concat()).await.unwrap();
        }
        assert_eq!(up.rd.bytes(4).await.unwrap(), [0; 4]);
        let err = up.rd.u8().await.unwrap_err();
        assert!(phase.tampered());
        let (kind, _) = super::super::end_kind(&Err(err.into()), &phase);
        assert_eq!(kind, FailKind::Tampered);
        assert!(!kind.retryable());
        // During a login the same holds (unless the password was already sent: then it's a
        // failed login, which isn't retried either).
        let e = super::super::attempt_failure(anyhow!("eof"), &phase);
        assert_eq!(super::super::kind_of(&e), FailKind::Tampered);
    }

    /// R-2: the socket under an RSA-AES session failing (a reset, not a close between
    /// messages) ends the session as dropped, like plain VNC; a clean close stays `closed`.
    #[tokio::test]
    async fn rsa_aes_socket_failure_is_dropped() {
        for (fail, want) in [(true, FailKind::Dropped), (false, FailKind::Closed)] {
            let (client, server) = tokio::io::duplex(1 << 16);
            let (cr, cw) = tokio::io::split(client);
            let (_sr, mut sw) = tokio::io::split(server);
            let raw: BoxR = if fail { Box::new(ResetAtEof(cr)) } else { Box::new(cr) };
            let phase: Arc<Phase> = Arc::default();
            let key = [7u8; 16];
            let mut up = aes_pipe(Rd::new(raw), Box::new(cw), &key, &key, phase.clone());
            let _ = sw.shutdown().await;
            // The plaintext side ends cleanly either way; only the phase tells them apart.
            assert!(up.rd.u8().await.is_err());
            let (kind, reason) = super::super::end_kind(&Ok(()), &phase);
            assert_eq!((kind, phase.lost()), (want, fail));
            assert!(kind.retryable());
            if fail {
                assert_eq!(reason, "The machine closed the connection.");
            }
        }
    }

    /// Reads like the inner reader, but its end comes as a connection reset.
    struct ResetAtEof<R>(R);

    impl<R: tokio::io::AsyncRead + Unpin> tokio::io::AsyncRead for ResetAtEof<R> {
        fn poll_read(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
            buf: &mut tokio::io::ReadBuf<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            let before = buf.filled().len();
            match std::pin::Pin::new(&mut self.0).poll_read(cx, buf) {
                std::task::Poll::Ready(Ok(())) if buf.filled().len() == before && buf.remaining() > 0 => {
                    std::task::Poll::Ready(Err(std::io::ErrorKind::ConnectionReset.into()))
                }
                other => other,
            }
        }
    }

    /// C-2: a TLS record changed on the way fails rustls's integrity check, and that is told
    /// apart from a plain socket error by its type (no words are matched): `tampered`, not
    /// retried, during a login or a session. A plain I/O error carrying the same words isn't.
    #[tokio::test]
    async fn tls_record_tampering_is_told_apart() {
        let cert = rcgen::generate_simple_self_signed(vec!["vnc".into()]).unwrap();
        let cert_der = cert.cert.der().clone();
        let key_der = rustls::pki_types::PrivateKeyDer::Pkcs8(cert.key_pair.serialize_der().into());
        #[allow(deprecated)] // ring, as in the client (see tls_config)
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let mut config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert_der], key_der)
            .unwrap();
        config.send_tls13_tickets = 0; // nothing goes to the client after the handshake
        // client <-> relay <-> server; once `flip` is set, the relay changes the last byte of
        // the next chunk from the server (the record's integrity tag).
        let (client, relay_c) = tokio::io::duplex(1 << 16);
        let (relay_s, server) = tokio::io::duplex(1 << 16);
        let flip = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (mut rc_r, mut rc_w) = tokio::io::split(relay_c);
        let (mut rs_r, mut rs_w) = tokio::io::split(relay_s);
        let up = tokio::spawn(async move { tokio::io::copy(&mut rc_r, &mut rs_w).await });
        let f = flip.clone();
        let down = tokio::spawn(async move {
            let mut buf = vec![0u8; 1 << 16];
            loop {
                let n = rs_r.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    break;
                }
                if f.swap(false, std::sync::atomic::Ordering::SeqCst) {
                    buf[n - 1] ^= 1;
                }
                if rc_w.write_all(&buf[..n]).await.is_err() {
                    break;
                }
            }
        });
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let srv = tokio::spawn(async move { acceptor.accept(server).await.unwrap() });
        let name = rustls::pki_types::ServerName::try_from("vnc").unwrap().to_owned();
        let mut tls = tls_connector().unwrap().connect(name, client).await.unwrap();
        let mut srv_tls = srv.await.unwrap();
        flip.store(true, std::sync::atomic::Ordering::SeqCst);
        srv_tls.write_all(b"framebuffer update").await.unwrap();
        srv_tls.flush().await.unwrap();
        let mut got = [0u8; 18];
        let err = tls.read_exact(&mut got).await.unwrap_err();
        let err = anyhow::Error::from(err).context("Couldn't read");
        assert_eq!(super::super::kind_of(&err), FailKind::Tampered);
        let phase = Phase::default();
        let (kind, _) = super::super::end_kind(&Err(err), &phase);
        assert_eq!(kind, FailKind::Tampered);
        assert!(!kind.retryable());
        // The same words from a plain socket error don't make it tampering.
        let words = std::io::Error::new(std::io::ErrorKind::InvalidData, "decryption failed or bad record mac");
        assert_eq!(super::super::kind_of(&anyhow::Error::from(words)), FailKind::Other);
        // The server answering with a bad_record_mac alert means it saw tampering.
        let alert = rustls::Error::AlertReceived(rustls::AlertDescription::BadRecordMac);
        let alert = anyhow::Error::from(std::io::Error::new(std::io::ErrorKind::InvalidData, alert));
        assert_eq!(super::super::kind_of(&alert), FailKind::Tampered);
        drop((tls, srv_tls));
        let _ = tokio::time::timeout(std::time::Duration::from_secs(2), async { (up.await, down.await) }).await;
    }
}
