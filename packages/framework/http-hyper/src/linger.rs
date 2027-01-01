//! A connection that stays readable for a while after its last answer.
//!
//! A server may answer before it has read the whole request: a wrong content type, a refused origin,
//! a body over the limit. Closing the socket while bytes of that request are unread, or still on
//! their way, makes the kernel send a reset, and a reset throws away what the other end has received
//! and not read yet. The caller then sees a broken connection instead of the answer.
//!
//! So closing takes two steps (RFC 9112, section 9.6): say that no more will be written, then read and drop what
//! still comes until the other end closes too.

use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, ready};
use core::time::Duration;
use std::io;

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::watch;
use tokio::time::{Instant, Sleep};

/// How long the other end may send nothing before the connection is closed anyway.
const QUIET: Duration = Duration::from_secs(5);

/// How long it may go on sending at all.
const LONGEST: Duration = Duration::from_secs(30);

/// Reads and drops what comes after the last answer, for at most [`LONGEST`], and not at all once
/// the server stops.
pub(crate) struct Lingering<S> {
    stream: S,
    stopping: watch::Receiver<bool>,
    closing: Option<Closing>,
}

struct Closing {
    /// The end of the quiet time, or of the whole if that is nearer.
    limit: Pin<Box<Sleep>>,
    end: Instant,
    stopped: Pin<Box<dyn Future<Output = ()> + Send>>,
}

impl<S> Lingering<S> {
    /// `stopping` turns true when the server ends.
    pub(crate) fn new(stream: S, stopping: watch::Receiver<bool>) -> Self {
        Self {
            stream,
            stopping,
            closing: None,
        }
    }
}

impl Closing {
    fn begin(mut stopping: watch::Receiver<bool>) -> Self {
        let now = Instant::now();
        Self {
            limit: Box::pin(tokio::time::sleep_until(now + QUIET)),
            end: now + LONGEST,
            stopped: Box::pin(async move {
                // An error means that the server is gone.
                let _ = stopping.wait_for(|stopping| *stopping).await;
            }),
        }
    }

    fn poll_over(&mut self, cx: &mut Context<'_>) -> bool {
        self.stopped.as_mut().poll(cx).is_ready() || self.limit.as_mut().poll(cx).is_ready()
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Lingering<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncWrite for Lingering<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if this.closing.is_none() {
            ready!(Pin::new(&mut this.stream).poll_shutdown(cx))?;
        }
        let stopping = &this.stopping;
        let closing = this
            .closing
            .get_or_insert_with(|| Closing::begin(stopping.clone()));
        let mut dropped = [0_u8; 4096];
        loop {
            // First: a fast sender always has something to read.
            if closing.poll_over(cx) {
                return Poll::Ready(Ok(()));
            }
            let mut buf = ReadBuf::new(&mut dropped);
            match ready!(Pin::new(&mut this.stream).poll_read(cx, &mut buf)) {
                Ok(()) if !buf.filled().is_empty() => {
                    let quiet = Instant::now() + QUIET;
                    closing.limit.as_mut().reset(quiet.min(closing.end));
                }
                // The other end has closed, or is gone: nothing is left to protect.
                Ok(()) | Err(_) => return Poll::Ready(Ok(())),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, duplex};

    /// The time `shutdown` takes while `other` does what it does with its end.
    async fn closed_after<F: Future<Output = ()> + Send + 'static>(
        stopping: watch::Receiver<bool>,
        other: impl FnOnce(tokio::io::DuplexStream) -> F,
    ) -> Duration {
        let (ours, theirs) = duplex(64);
        let other = tokio::spawn(other(theirs));
        let begun = Instant::now();
        Lingering::new(ours, stopping)
            .shutdown()
            .await
            .expect("closed");
        let took = begun.elapsed();
        other.abort();
        took
    }

    #[tokio::test(start_paused = true)]
    async fn it_closes_as_soon_as_the_other_end_does() {
        let (_running, stopping) = watch::channel(false);
        let took = closed_after(stopping, |mut theirs| async move {
            theirs.write_all(&[7; 1000]).await.expect("read and dropped");
            tokio::time::sleep(Duration::from_secs(4)).await;
            theirs.write_all(&[7; 1000]).await.expect("read and dropped");
            assert_eq!(theirs.read(&mut [0; 8]).await.expect("read"), 0, "no more is written");
        })
        .await;
        assert_eq!(took.as_secs(), 4);
    }

    #[tokio::test(start_paused = true)]
    async fn a_silent_end_does_not_keep_it() {
        let (_running, stopping) = watch::channel(false);
        let took = closed_after(stopping, |theirs| async move {
            tokio::time::sleep(Duration::from_secs(3600)).await;
            drop(theirs);
        })
        .await;
        assert_eq!(took.as_secs(), QUIET.as_secs());
    }

    #[tokio::test(start_paused = true)]
    async fn an_end_that_never_stops_sending_does_not_keep_it() {
        let (_running, stopping) = watch::channel(false);
        let took = closed_after(stopping, |mut theirs| async move {
            while theirs.write_all(&[7; 10]).await.is_ok() {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        })
        .await;
        assert_eq!(took.as_secs(), LONGEST.as_secs());
    }

    #[tokio::test(start_paused = true)]
    async fn a_server_that_stops_waits_for_nobody() {
        for already in [true, false] {
            let (stop, stopping) = watch::channel(already);
            let took = closed_after(stopping, |theirs| async move {
                tokio::time::sleep(Duration::from_secs(1)).await;
                let _ = stop.send(true);
                tokio::time::sleep(Duration::from_secs(3600)).await;
                drop(theirs);
            })
            .await;
            assert_eq!(took.as_secs(), u64::from(!already));
        }
    }
}
