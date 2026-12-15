//! Encrypted logins.
//!
//! * **RSA-AES** (security types 5 and 129, "RA2" / "RA2_256"): what TigerVNC 1.13+ and
//!   wayvnc (Raspberry Pi OS) offer. RSA key exchange, then every byte of the session is
//!   encrypted with AES-EAX. Logs in with a username + password or a password.
//! * **VeNCrypt** (type 19) with the X.509 subtypes: TLS (any certificate accepted, since
//!   home servers use self-signed ones), then no auth, a VNC password, or username + password.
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
use super::{auth, BoxR, BoxW};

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
async fn decrypt_pump(raw: BoxR, mut out: tokio::io::WriteHalf<tokio::io::DuplexStream>, c: Cipher) -> Result<()> {
    let mut raw = BufReader::with_capacity(1 << 17, raw);
    let mut nonce = [0u8; 16];
    loop {
        let len = match raw.read_u16().await {
            Ok(n) => n,
            Err(_) => break,
        };
        let mut buf = vec![0u8; len as usize];
        raw.read_exact(&mut buf).await?;
        let mut tag = [0u8; 16];
        raw.read_exact(&mut tag).await?;
        c.open(&nonce, &len.to_be_bytes(), &mut buf, &tag)?;
        bump(&mut nonce);
        out.write_all(&buf).await?;
    }
    let _ = out.shutdown().await;
    Ok(())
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
fn aes_pipe(rd: Rd<BoxR>, w: BoxW, in_key: &[u8], out_key: &[u8]) -> Upgraded {
    let (raw_r, total) = chain(rd);
    let (app, pump) = tokio::io::duplex(1 << 20);
    let (app_r, app_w) = tokio::io::split(app);
    let (pump_r, pump_w) = tokio::io::split(pump);
    let (ci, co) = (Cipher::new(in_key), Cipher::new(out_key));
    let t1 = tokio::spawn(async move {
        let _ = decrypt_pump(raw_r, pump_w, ci).await;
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
pub async fn rsa_aes(mut rd: Rd<BoxR>, mut w: BoxW, kind: u8, user: &str, pass: &str) -> Result<Upgraded> {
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
    let mut up = aes_pipe(rd, w, &in_key[..key_bytes], &out_key[..key_bytes]);

    // Both sides prove they saw the same two public keys.
    up.w.write_all(&hash(wide, &[&client_msg, &server_msg])).await?;
    up.w.flush().await?;
    let expect = hash(wide, &[&server_msg, &client_msg]);
    let got = up.rd.bytes(expect.len()).await?;
    if got != expect {
        bail!("The server's key check failed. Someone may be intercepting the connection.");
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
    up.w.write_all(&creds).await?;
    up.w.flush().await?;
    Ok(up)
}

// ───────────── VeNCrypt (X.509 TLS) ─────────────

/// Home VNC servers use self-signed certificates, so any certificate is accepted. The
/// connection is still encrypted, and it runs inside Tailscale's own encryption anyway.
#[derive(Debug)]
struct AnyCert(Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for AnyCert {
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
        .with_custom_certificate_verifier(Arc::new(AnyCert(provider)))
        .with_no_client_auth();
    Ok(tokio_rustls::TlsConnector::from(Arc::new(config)))
}

pub async fn vencrypt(mut rd: Rd<BoxR>, mut w: BoxW, host: &str, user: &str, pass: &str) -> Result<Upgraded> {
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
        bail!("This server needs a password.")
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
    let (r, tw) = tokio::io::split(tls);
    let mut rd = Rd::new(Box::new(r) as BoxR);
    rd.total = total;
    let mut w: BoxW = Box::new(tw);

    match chosen {
        X509_VNC => {
            let mut challenge = [0u8; 16];
            rd.fill(&mut challenge).await?;
            w.write_all(&auth::vnc_response(pass, &challenge)).await?;
        }
        X509_PLAIN => {
            let mut m = (user.len() as u32).to_be_bytes().to_vec();
            m.extend((pass.len() as u32).to_be_bytes());
            m.extend(user.as_bytes());
            m.extend(pass.as_bytes());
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

    /// A fake RSA-AES server speaking TigerVNC's side of the exchange.
    #[tokio::test]
    async fn rsa_aes_roundtrip() {
        let (client, server) = tokio::io::duplex(1 << 16);
        let (cr, cw) = tokio::io::split(client);
        let (sr, mut sw) = tokio::io::split(server);

        let srv = tokio::spawn(async move {
            let key = RsaPrivateKey::new(&mut OsRng, 1024).unwrap();
            let pubk = RsaPublicKey::from(&key);
            let server_msg = key_message(1024, &pubk.n().to_bytes_be(), &pubk.e().to_bytes_be());
            sw.write_all(&server_msg).await.unwrap();

            let mut rd = Rd::new(Box::new(sr) as BoxR);
            let cbits = rd.u32().await.unwrap();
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
            let mut up = aes_pipe(rd, Box::new(sw), &in_key[..16], &out_key[..16]);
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
            up.w.write_all(&0u32.to_be_bytes()).await.unwrap(); // SecurityResult OK, encrypted
            up.w.flush().await.unwrap();
            up
        });

        let rd = Rd::new(Box::new(cr) as BoxR);
        let mut up = rsa_aes(rd, Box::new(cw), RA2, "pi", "raspberry").await.expect("login");
        assert_eq!(up.rd.u32().await.unwrap(), 0);
        let _srv = srv.await.unwrap();
    }
}
