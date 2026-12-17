//! Buffered big-endian reader over the RFB socket, counting bytes for stats.

use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Instant;
use tokio::io::{AsyncRead, AsyncReadExt, BufReader, ReadBuf};

/// Wraps the socket's read half and notes (ms since `epoch`, in `seen`) every read that
/// returned bytes: the session's watchdog compares it with the clock.
pub struct Activity<R> {
    inner: R,
    epoch: Instant,
    seen: Arc<AtomicU64>,
}

impl<R> Activity<R> {
    pub fn new(inner: R, epoch: Instant, seen: Arc<AtomicU64>) -> Self {
        seen.store(epoch.elapsed().as_millis() as u64, Ordering::SeqCst);
        Self { inner, epoch, seen }
    }
}

impl<R: AsyncRead + Unpin> AsyncRead for Activity<R> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let res = Pin::new(&mut self.inner).poll_read(cx, buf);
        if matches!(res, Poll::Ready(Ok(()))) && buf.filled().len() > before {
            let now = self.epoch.elapsed().as_millis() as u64;
            self.seen.store(now, Ordering::SeqCst);
        }
        res
    }
}

pub struct Rd<R> {
    inner: BufReader<R>,
    pub total: u64,
}

impl<R: AsyncRead + Unpin> Rd<R> {
    pub fn new(r: R) -> Self {
        Self { inner: BufReader::with_capacity(1 << 18, r), total: 0 }
    }

    /// Unwraps the reader, returning bytes already buffered but not yet consumed.
    pub fn into_parts(self) -> (Vec<u8>, R, u64) {
        let buffered = self.inner.buffer().to_vec();
        (buffered, self.inner.into_inner(), self.total)
    }

    pub async fn u8(&mut self) -> io::Result<u8> {
        self.total += 1;
        self.inner.read_u8().await
    }

    pub async fn u16(&mut self) -> io::Result<u16> {
        self.total += 2;
        self.inner.read_u16().await
    }

    pub async fn u32(&mut self) -> io::Result<u32> {
        self.total += 4;
        self.inner.read_u32().await
    }

    pub async fn i32(&mut self) -> io::Result<i32> {
        self.total += 4;
        self.inner.read_i32().await
    }

    pub async fn fill(&mut self, buf: &mut [u8]) -> io::Result<()> {
        self.total += buf.len() as u64;
        self.inner.read_exact(buf).await.map(|_| ())
    }

    pub async fn bytes(&mut self, n: usize) -> io::Result<Vec<u8>> {
        let mut v = vec![0; n];
        self.fill(&mut v).await?;
        Ok(v)
    }

    pub async fn skip(&mut self, mut n: usize) -> io::Result<()> {
        let mut tmp = [0u8; 4096];
        while n > 0 {
            let k = n.min(tmp.len());
            self.fill(&mut tmp[..k]).await?;
            n -= k;
        }
        Ok(())
    }

    /// Tight's 1–3 byte "compact length".
    pub async fn compact_len(&mut self) -> io::Result<usize> {
        let b0 = self.u8().await? as usize;
        let mut n = b0 & 0x7f;
        if b0 & 0x80 != 0 {
            let b1 = self.u8().await? as usize;
            n |= (b1 & 0x7f) << 7;
            if b1 & 0x80 != 0 {
                let b2 = self.u8().await? as usize;
                n |= b2 << 14;
            }
        }
        Ok(n)
    }

    /// One pixel in our negotiated format (32bpp, R G B X in memory) as RGBA.
    pub async fn pixel(&mut self) -> io::Result<[u8; 4]> {
        let mut p = [0u8; 4];
        self.fill(&mut p).await?;
        p[3] = 255;
        Ok(p)
    }
}
