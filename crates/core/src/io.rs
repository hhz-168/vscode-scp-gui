use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio_util::sync::CancellationToken;

pub const COPY_BUF: usize = 256 * 1024;

/// Copy everything from `reader` into `writer`, returns the number of bytes copied.
pub async fn copy<R, W>(reader: &mut R, writer: &mut W) -> io::Result<u64>
where
    R: AsyncRead + Unpin + ?Sized,
    W: AsyncWrite + Unpin + ?Sized,
{
    let mut buf = vec![0u8; COPY_BUF];
    let mut total = 0u64;
    loop {
        let n = reader.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n]).await?;
        total += n as u64;
    }
    Ok(total)
}

/// Wraps a reader: counts bytes into a shared counter and aborts once `cancel` fires.
pub struct ProgressReader<R> {
    inner: R,
    counter: Arc<AtomicU64>,
    cancel: CancellationToken,
}

impl<R> ProgressReader<R> {
    pub fn new(inner: R, counter: Arc<AtomicU64>, cancel: CancellationToken) -> Self {
        Self {
            inner,
            counter,
            cancel,
        }
    }
}

impl<R: AsyncRead + Unpin> AsyncRead for ProgressReader<R> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.cancel.is_cancelled() {
            return Poll::Ready(Err(crate::error::cancelled_io()));
        }
        let before = buf.filled().len();
        let res = Pin::new(&mut self.inner).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = &res {
            let n = buf.filled().len() - before;
            if n > 0 {
                self.counter.fetch_add(n as u64, Ordering::Relaxed);
            }
        }
        res
    }
}
