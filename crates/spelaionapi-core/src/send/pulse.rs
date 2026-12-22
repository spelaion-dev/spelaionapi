//! Whether an HTTP/2 connection still brings anything. What is between here and the server (a
//! VPN, a NAT, a proxy) may stop passing it on and close nothing: every send by it would wait for
//! ever, while a new connection would be answered.

use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// When this long passes and nothing arrives, the server is asked whether it is there (a PING).
pub(super) const ASKED_AFTER: Duration = Duration::from_secs(5);

/// How long the other side has to say anything, whatever it is. A slower one is not lost: only
/// the next send goes by another connection.
const SAYS_WITHIN: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub(super) struct Pulse(Arc<Mutex<Beats>>);

struct Beats {
    /// When something last arrived.
    heard: Instant,
    /// When the first request left since then.
    asked: Option<Instant>,
}

impl Pulse {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(Beats {
            heard: Instant::now(),
            asked: None,
        })))
    }

    fn beats(&self) -> MutexGuard<'_, Beats> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A request leaves by the connection.
    pub fn asks(&self) {
        self.beats().asked.get_or_insert_with(Instant::now);
    }

    fn hears(&self) {
        *self.beats() = Beats {
            heard: Instant::now(),
            asked: None,
        };
    }

    /// Nothing has arrived for so long that no other send should go by it. The ones that are
    /// waiting still are: a server stopped in a debugger says nothing either, and later goes on.
    pub fn is_lost(&self) -> bool {
        let beats = self.beats();
        beats.heard.elapsed() > ASKED_AFTER + SAYS_WITHIN
            || beats.asked.is_some_and(|at| at.elapsed() > SAYS_WITHIN)
    }
}

/// A connection's stream, which tells its pulse when something arrives.
pub(super) struct Heard<S> {
    stream: S,
    pulse: Pulse,
}

impl<S> Heard<S> {
    pub fn new(stream: S) -> (Self, Pulse) {
        let pulse = Pulse::new();
        let heard = Self {
            stream,
            pulse: pulse.clone(),
        };
        (heard, pulse)
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Heard<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let had = buf.filled().len();
        let read = Pin::new(&mut self.stream).poll_read(cx, buf);
        if buf.filled().len() > had {
            self.pulse.hears();
        }
        read
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Heard<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}
