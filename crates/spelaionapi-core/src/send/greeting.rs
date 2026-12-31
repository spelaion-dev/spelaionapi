//! Whether what answers in the clear speaks HTTP/2, before anything is asked of it. Inside TLS both
//! sides agree on it; here the only sign is how the other side starts (RFC 9113, 3.4).

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::oneshot;

/// What every frame starts with: how long it is, its kind, its flags and its stream.
const FRAME_START: usize = 9;
const SETTINGS: u8 = 4;
const IS_ANSWER: u8 = 1;

/// A connection's stream, which tells how the other side starts.
pub(super) struct Greeted<S> {
    stream: S,
    start: Vec<u8>,
    /// Until it is told.
    tells: Option<oneshot::Sender<bool>>,
}

/// How the other side starts, once it does.
pub(super) struct Greeting(oneshot::Receiver<bool>);

impl<S> Greeted<S> {
    pub fn new(stream: S) -> (Self, Greeting) {
        let (tells, told) = oneshot::channel();
        let greeted = Self {
            stream,
            start: Vec::with_capacity(FRAME_START),
            tells: Some(tells),
        };
        (greeted, Greeting(told))
    }

    fn hears(&mut self, bytes: &[u8]) {
        if self.tells.is_none() {
            return;
        }
        let left = FRAME_START - self.start.len();
        self.start.extend(bytes.iter().take(left));
        if self.start.len() == FRAME_START
            && let Some(tells) = self.tells.take()
        {
            // Nobody waits for it when the send was cancelled.
            let _ = tells.send(starts_http2(&self.start));
        }
    }
}

impl Greeting {
    /// `false` too when it closes the connection and says nothing.
    pub async fn says_http2(self) -> bool {
        self.0.await.unwrap_or(false)
    }
}

/// The first that a server says by HTTP/2 is its settings, for the whole connection.
fn starts_http2(start: &[u8]) -> bool {
    matches!(start, [_, _, _, SETTINGS, flags, 0, 0, 0, 0] if flags & IS_ANSWER == 0)
}

impl<S: AsyncRead + Unpin> AsyncRead for Greeted<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let had = buf.filled().len();
        let read = Pin::new(&mut self.stream).poll_read(cx, buf);
        match &read {
            Poll::Ready(Ok(())) if buf.filled().len() > had => self.hears(&buf.filled()[had..]),
            // It ended before it said what it speaks.
            Poll::Ready(Ok(()) | Err(_)) => self.tells = None,
            Poll::Pending => {}
        }
        read
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Greeted<S> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_settings_of_a_connection_start_http2() {
        for start in [[0, 0, 0, 4, 0, 0, 0, 0, 0], [0, 0, 18, 4, 0, 0, 0, 0, 0]] {
            assert!(starts_http2(&start), "{start:?}");
        }
        for start in [
            *b"HTTP/1.1 ",
            // Of a stream, an answer to ours, and another kind.
            [0, 0, 0, 4, 0, 0, 0, 0, 1],
            [0, 0, 0, 4, 1, 0, 0, 0, 0],
            [0, 0, 4, 8, 0, 0, 0, 0, 0],
        ] {
            assert!(!starts_http2(&start), "{start:?}");
        }
    }

    #[tokio::test]
    async fn it_is_told_when_all_of_the_start_is_here() {
        use tokio::io::AsyncReadExt;
        for (pieces, expected) in [
            (vec![&[0, 0, 0][..], &[4, 0, 0, 0, 0, 0, 7]], true),
            (vec![&b"HTTP/1.1 400 Bad Request"[..]], false),
            (vec![&[0, 0, 0, 4][..]], false),
            (vec![], false),
        ] {
            let mut stream = in_pieces(&pieces);
            let (mut greeted, greeting) = Greeted::new(&mut stream);
            let mut all = Vec::new();
            greeted.read_to_end(&mut all).await.unwrap();
            assert_eq!(all, pieces.concat());
            assert_eq!(greeting.says_http2().await, expected, "{pieces:?}");
        }
    }

    /// One that gives each of `pieces` in a reading of its own, and ends.
    fn in_pieces(pieces: &[&[u8]]) -> Pieces {
        Pieces(pieces.iter().rev().map(|piece| piece.to_vec()).collect())
    }

    struct Pieces(Vec<Vec<u8>>);

    impl AsyncRead for Pieces {
        fn poll_read(
            mut self: Pin<&mut Self>,
            _: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            if let Some(piece) = self.0.pop() {
                buf.put_slice(&piece);
            }
            Poll::Ready(Ok(()))
        }
    }
}
