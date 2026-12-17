//! The connection check's look at a VNC server (WI-004, ADR-004): no login, nothing secret.
//!
//! Writes exactly one thing, the 12-byte client version, and only after the server's hello is
//! exactly `RFB ddd.ddd\n`. Then reads the security types the server offers (3.7, 3.8) or the
//! one it picked (3.3), with any refusal reason, and closes. It never chooses a security type,
//! never sends ClientInit, a username, a password or anything derived from one, and never reads
//! a challenge, a key or Diffie-Hellman parameters. Every read is bounded in size, and the whole
//! exchange, the close included, by one deadline a trickling server can't renew.

use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::{timeout_at, Instant};

/// At most this much of a refusal reason is read.
pub const REASON_MAX: usize = 1024;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Hello, types, any reason and the close, from the first read.
    pub total: Duration,
    /// The close (FIN) waits at most this long, within `total`.
    pub close: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self { total: Duration::from_secs(5), close: Duration::from_millis(500) }
    }
}

/// How the exchange ended. Nothing here carries bytes from the server except a refusal reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// The connection ended (or failed) before 12 bytes of hello.
    ClosedBeforeHello,
    /// The hello wasn't `RFB ddd.ddd\n`: nothing was written.
    NotVnc,
    /// Security types offered (3.7, 3.8) or the one the server picked (3.3), as numbers.
    Types(Vec<u32>),
    /// The server refused, with at most `REASON_MAX` bytes of its reason (not yet cleaned).
    Refused(Vec<u8>),
    /// The connection ended after the hello, before the types.
    Closed,
    /// The deadline passed (before the hello if `Probe::hello` is `None`).
    TimedOut,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probe {
    /// The server's version (`major`, `minor`), once a valid hello was read.
    pub hello: Option<(u32, u32)>,
    pub end: End,
}

/// Runs the exchange on a connected socket and closes the write half.
pub async fn probe<R, W>(mut r: R, mut w: W, limits: Limits) -> Probe
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let deadline = Instant::now() + limits.total;
    let p = exchange(&mut r, &mut w, deadline).await;
    // FIN, bounded; on a timeout the socket is simply dropped.
    if p.end != End::TimedOut {
        let close_by = deadline.min(Instant::now() + limits.close);
        let _ = timeout_at(close_by, w.shutdown()).await;
    }
    p
}

async fn exchange<R, W>(r: &mut R, w: &mut W, deadline: Instant) -> Probe
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let done = |hello, end| Probe { hello, end };
    let mut hello = [0u8; 12];
    match timeout_at(deadline, r.read_exact(&mut hello)).await {
        Err(_) => return done(None, End::TimedOut),
        Ok(Err(_)) => return done(None, End::ClosedBeforeHello),
        Ok(Ok(_)) => {}
    }
    let Some(v) = super::is_strict_hello(&hello).then(|| super::client_version(&hello)).flatten() else {
        return done(None, End::NotVnc);
    };
    let seen = Some((v.major, v.minor));
    let wrote = timeout_at(deadline, async {
        w.write_all(&v.reply).await?;
        w.flush().await
    })
    .await;
    match wrote {
        Err(_) => return done(seen, End::TimedOut),
        Ok(Err(_)) => return done(seen, End::Closed),
        Ok(Ok(())) => {}
    }

    // A read under the one deadline; a timeout or a closed connection ends the exchange.
    macro_rules! read {
        ($e:expr) => {
            match timeout_at(deadline, $e).await {
                Err(_) => return done(seen, End::TimedOut),
                Ok(Err(_)) => return done(seen, End::Closed),
                Ok(Ok(v)) => v,
            }
        };
    }
    if v.speak >= 7 {
        let n = read!(r.read_u8()) as usize;
        if n == 0 {
            let reason = read_reason(r, deadline).await;
            return done(seen, End::Refused(reason));
        }
        let mut types = vec![0u8; n]; // at most 255
        read!(r.read_exact(&mut types));
        done(seen, End::Types(types.into_iter().map(u32::from).collect()))
    } else {
        // 3.3: the server picks; kept as the full number (286 must never read as 30).
        match read!(r.read_u32()) {
            0 => {
                let reason = read_reason(r, deadline).await;
                done(seen, End::Refused(reason))
            }
            t => done(seen, End::Types(vec![t])),
        }
    }
}

/// A reason: its length as a `u32`, then at most `REASON_MAX` bytes of it, whatever arrives
/// before the end of the stream or the deadline. Never allocates by the length the server sent.
async fn read_reason<R: AsyncRead + Unpin>(r: &mut R, deadline: Instant) -> Vec<u8> {
    let Ok(Ok(len)) = timeout_at(deadline, r.read_u32()).await else { return Vec::new() };
    let want = (len as usize).min(REASON_MAX);
    let mut buf = vec![0u8; want];
    let mut got = 0;
    while got < want {
        match timeout_at(deadline, r.read(&mut buf[got..])).await {
            Ok(Ok(n)) if n > 0 => got += n,
            _ => break,
        }
    }
    buf.truncate(got);
    buf
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake server: sends `script` (each part after its delay), then records everything the
    /// probe sends until it closes. Returns the probe's result and the bytes received.
    async fn against(script: Vec<(u64, Vec<u8>)>, limits: Limits) -> (Probe, Vec<u8>, Duration) {
        let (client, server) = tokio::io::duplex(1 << 16);
        let (cr, cw) = tokio::io::split(client);
        let (mut sr, mut sw) = tokio::io::split(server);
        let writer = tokio::spawn(async move {
            for (ms, bytes) in script {
                tokio::time::sleep(Duration::from_millis(ms)).await;
                if sw.write_all(&bytes).await.is_err() {
                    break;
                }
            }
            // Stay open (silent) until the probe has gone.
            tokio::time::sleep(Duration::from_secs(30)).await;
            drop(sw);
        });
        let reader = tokio::spawn(async move {
            let mut got = Vec::new();
            let _ = tokio::time::timeout(Duration::from_secs(10), sr.read_to_end(&mut got)).await;
            got
        });
        let start = std::time::Instant::now();
        let p = probe(cr, cw, limits).await;
        let took = start.elapsed();
        // The probe has dropped its halves: the server reads to EOF.
        let got = reader.await.unwrap();
        writer.abort();
        (p, got, took)
    }

    fn fast() -> Limits {
        Limits { total: Duration::from_millis(600), close: Duration::from_millis(50) }
    }

    fn reason(text: &[u8]) -> Vec<u8> {
        let mut v = (text.len() as u32).to_be_bytes().to_vec();
        v.extend_from_slice(text);
        v
    }

    /// NFR-1: whatever the server says, Glance sends exactly its 12-byte version and then
    /// closes: no security-type choice, no ClientInit, nothing derived from a password.
    #[tokio::test]
    async fn bytes_sent_are_only_the_version() {
        let cases: [(&[u8], &[u8]); 4] = [
            (b"RFB 003.003\n", b"RFB 003.003\n"),
            (b"RFB 003.007\n", b"RFB 003.007\n"),
            (b"RFB 003.008\n", b"RFB 003.008\n"),
            (b"RFB 003.889\n", b"RFB 003.008\n"),
        ];
        for (hello, reply) in cases {
            let types: Vec<u8> = if hello == b"RFB 003.003\n" { 2u32.to_be_bytes().to_vec() } else { vec![3, 2, 30, 5] };
            let (p, got, _) = against(vec![(0, hello.to_vec()), (0, types)], Limits::default()).await;
            assert_eq!(got, reply, "{}", String::from_utf8_lossy(hello));
            assert!(p.hello.is_some());
            assert!(matches!(p.end, End::Types(_)), "{p:?}");
        }
        let (p, _, _) = against(vec![(0, b"RFB 003.008\n".to_vec()), (0, vec![3, 2, 30, 5])], Limits::default()).await;
        assert_eq!(p, Probe { hello: Some((3, 8)), end: End::Types(vec![2, 30, 5]) });
        // A 3.3 server that also offers a VNC challenge: never read, never answered.
        let mut tail = 2u32.to_be_bytes().to_vec();
        tail.extend([7u8; 16]);
        let (p, got, _) = against(vec![(0, b"RFB 003.003\n".to_vec()), (0, tail)], Limits::default()).await;
        assert_eq!(got, b"RFB 003.003\n");
        assert_eq!(p.end, End::Types(vec![2]));
    }

    /// SEC-6 (F-5): nothing at all is written to something that isn't a VNC server.
    #[tokio::test]
    async fn no_bytes_to_non_rfb() {
        for hello in [&b"SSH-2.0-x\r\nmore"[..], b"RFB 003.00x\n", b"RFB 003.008\r", b"rfb 003.008\n", b"HTTP/1.1 400 "] {
            let (p, got, _) = against(vec![(0, hello.to_vec())], Limits::default()).await;
            assert!(got.is_empty(), "{:?} got {got:?}", String::from_utf8_lossy(hello));
            assert_eq!(p, Probe { hello: None, end: End::NotVnc });
        }
    }

    #[tokio::test]
    async fn not_vnc() {
        let (p, got, _) = against(vec![(0, b"220 smtp.example ESMTP\r\n".to_vec())], fast()).await;
        assert_eq!(p.end, End::NotVnc);
        assert!(got.is_empty());
    }

    #[tokio::test]
    async fn closed_before_hello() {
        // Five bytes, then the server hangs up.
        let (client, server) = tokio::io::duplex(1 << 10);
        let (cr, cw) = tokio::io::split(client);
        let (_sr, mut sw) = tokio::io::split(server);
        sw.write_all(b"RFB 0").await.unwrap();
        drop(sw);
        drop(_sr);
        let p = probe(cr, cw, fast()).await;
        assert_eq!(p, Probe { hello: None, end: End::ClosedBeforeHello });
    }

    #[tokio::test]
    async fn refusal_reason_cleaned() {
        // The probe keeps the raw bytes (bounded); `diag::ServerText` cleans them.
        let (p, got, _) = against(vec![(0, b"RFB 003.008\n".to_vec()), (0, [vec![0], reason(b"Too many viewers")].concat())], fast()).await;
        assert_eq!(got, b"RFB 003.008\n");
        assert_eq!(p.end, End::Refused(b"Too many viewers".to_vec()));
        let (p, _, _) = against(vec![(0, b"RFB 003.003\n".to_vec()), (0, [vec![0, 0, 0, 0], reason(b"No")].concat())], fast()).await;
        assert_eq!(p.end, End::Refused(b"No".to_vec()));
        let cleaned = crate::diag::ServerText::clean(b"Too many\nviewers\x07", &crate::diag::Known::default());
        assert_eq!(cleaned.as_str(), "Too many viewers");
    }

    /// F-5: a 2 KiB reason is read only up to 1 KiB.
    #[tokio::test]
    async fn huge_reason_capped() {
        let long = vec![b'a'; 2048];
        let (p, _, _) = against(vec![(0, b"RFB 003.008\n".to_vec()), (0, [vec![0], reason(&long)].concat())], fast()).await;
        assert_eq!(p.end, End::Refused(vec![b'a'; REASON_MAX]));
    }

    /// F-5: a length of u32::MAX, 10 bytes, then silence: bounded time and allocation.
    #[tokio::test]
    async fn huge_reason_length() {
        let mut msg = vec![0u8];
        msg.extend(u32::MAX.to_be_bytes());
        msg.extend(b"0123456789");
        let (p, _, took) = against(vec![(0, b"RFB 003.008\n".to_vec()), (0, msg)], fast()).await;
        assert_eq!(p.end, End::Refused(b"0123456789".to_vec()));
        assert!(took < Duration::from_millis(1500), "{took:?}");
    }

    /// F-5: a 3.3 type above 255 is kept whole (286 must not read as 30).
    #[tokio::test]
    async fn rfb33_type_over_255() {
        let (p, got, _) = against(vec![(0, b"RFB 003.003\n".to_vec()), (0, 286u32.to_be_bytes().to_vec())], fast()).await;
        assert_eq!(p.end, End::Types(vec![286]));
        assert_eq!(got, b"RFB 003.003\n");
    }

    /// F-5: one deadline for the whole exchange: a server sending a byte every 90 ms can't
    /// renew it (the product's 5 s and 900 ms, scaled down by 10).
    #[tokio::test]
    async fn trickle_hits_deadline() {
        let hello = b"RFB 003.008\n";
        let script: Vec<(u64, Vec<u8>)> = hello.iter().map(|b| (90, vec![*b])).collect();
        let limits = Limits { total: Duration::from_millis(500), close: Duration::from_millis(50) };
        let (p, got, took) = against(script, limits).await;
        assert_eq!(p, Probe { hello: None, end: End::TimedOut });
        assert!(got.is_empty());
        assert!(took < Duration::from_millis(900), "{took:?}");
        // The same after a valid hello: the types trickle in too slowly.
        let mut script = vec![(0, hello.to_vec()), (0, vec![200])];
        script.extend((0..20).map(|_| (90, vec![1u8])));
        let (p, _, took) = against(script, limits).await;
        assert_eq!(p, Probe { hello: Some((3, 8)), end: End::TimedOut });
        assert!(took < Duration::from_millis(900), "{took:?}");
        assert_eq!(Limits::default().total, Duration::from_secs(5));
    }

    #[tokio::test]
    async fn closed_after_hello() {
        let (client, server) = tokio::io::duplex(1 << 10);
        let (cr, cw) = tokio::io::split(client);
        let (mut sr, mut sw) = tokio::io::split(server);
        sw.write_all(b"RFB 003.008\n").await.unwrap();
        let srv = tokio::spawn(async move {
            let mut v = [0u8; 12];
            sr.read_exact(&mut v).await.unwrap();
            drop(sw);
            v
        });
        let p = probe(cr, cw, fast()).await;
        assert_eq!(&srv.await.unwrap(), b"RFB 003.008\n");
        assert_eq!(p, Probe { hello: Some((3, 8)), end: End::Closed });
    }
}
