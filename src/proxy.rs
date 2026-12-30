use std::io::IoSlice;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;
use std::time::Instant;

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

#[derive(Debug, Clone, Copy)]
pub struct Config {
    pub handshake_timeout: Duration,
    pub connect_timeout: Duration,
    pub response_timeout: Duration,
    pub max_connections: usize,
    pub idle_timeout: Option<Duration>,
}

// One-byte acknowledgement sent by the tunnel server after attempting to
// connect to the requested target and before raw TCP forwarding starts.
pub const TUNNEL_STATUS_SUCCESS: u8 = 0x00;
pub const TUNNEL_STATUS_FAILURE: u8 = 0x01;

/// Copy data bidirectionally and optionally abort if neither direction
/// transfers any data for `idle_timeout`.
pub async fn copy_bidirectional_with_idle_timeout<A, B>(
    a: &mut A,
    b: &mut B,
    idle_timeout: Option<Duration>,
) -> std::io::Result<(u64, u64)>
where
    A: AsyncRead + AsyncWrite + Unpin,
    B: AsyncRead + AsyncWrite + Unpin,
{
    let Some(idle_timeout) = idle_timeout else {
        return tokio::io::copy_bidirectional(a, b).await;
    };

    let activity = Arc::new(Activity::new());
    let mut a = ActivityIo {
        inner: a,
        activity: activity.clone(),
    };
    let mut b = ActivityIo {
        inner: b,
        activity: activity.clone(),
    };

    let copy = tokio::io::copy_bidirectional(&mut a, &mut b);
    tokio::pin!(copy);

    let idle = async move {
        loop {
            let idle_for = activity.idle_for();
            if idle_for >= idle_timeout {
                return;
            }
            tokio::time::sleep(idle_timeout - idle_for).await;
        }
    };
    tokio::pin!(idle);

    tokio::select! {
        result = &mut copy => result,
        _ = &mut idle => Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "proxy connection idle timeout",
        )),
    }
}

struct Activity {
    last: Mutex<Instant>,
}

impl Activity {
    fn new() -> Self {
        Self {
            last: Mutex::new(Instant::now()),
        }
    }

    fn touch(&self) {
        if let Ok(mut last) = self.last.lock() {
            *last = Instant::now();
        }
    }

    fn idle_for(&self) -> Duration {
        self.last
            .lock()
            .map(|last| last.elapsed())
            .unwrap_or_default()
    }
}

struct ActivityIo<'a, T> {
    inner: &'a mut T,
    activity: Arc<Activity>,
}

impl<T> AsyncRead for ActivityIo<'_, T>
where
    T: AsyncRead + Unpin,
{
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let filled_before = buf.filled().len();
        let poll = Pin::new(&mut *this.inner).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = &poll
            && buf.filled().len() > filled_before
        {
            this.activity.touch();
        }
        poll
    }
}

impl<T> AsyncWrite for ActivityIo<'_, T>
where
    T: AsyncWrite + Unpin,
{
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let this = self.get_mut();
        let poll = Pin::new(&mut *this.inner).poll_write(cx, buf);
        if let Poll::Ready(Ok(written)) = &poll
            && *written > 0
        {
            this.activity.touch();
        }
        poll
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        Pin::new(&mut *this.inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        Pin::new(&mut *this.inner).poll_shutdown(cx)
    }

    fn poll_write_vectored(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[IoSlice<'_>],
    ) -> Poll<std::io::Result<usize>> {
        let this = self.get_mut();
        let poll = Pin::new(&mut *this.inner).poll_write_vectored(cx, bufs);
        if let Poll::Ready(Ok(written)) = &poll
            && *written > 0
        {
            this.activity.touch();
        }
        poll
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }
}

pub mod http;
pub mod socks5;
pub mod tunnel;

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::duplex;

    #[tokio::test]
    async fn idle_timeout_closes_quiet_connection() {
        let (mut a, _a_peer) = duplex(64);
        let (mut b, _b_peer) = duplex(64);

        let err =
            copy_bidirectional_with_idle_timeout(&mut a, &mut b, Some(Duration::from_millis(50)))
                .await
                .unwrap_err();

        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
    }
}
