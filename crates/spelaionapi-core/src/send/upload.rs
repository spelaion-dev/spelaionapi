//! A request's body on its way, in pieces, and when the last one was handed over.

use std::convert::Infallible;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::task::{Context, Poll};
use std::time::Instant;

use bytes::Bytes;
use hyper::body::{Body, Frame, SizeHint};

/// hyper asks for a piece only when it has room for it. In one piece a body of any size would
/// count as sent at once, and its time as the server's.
const PIECE: usize = 64 * 1024;

pub(super) struct Upload {
    left: Bytes,
    ended: Arc<OnceLock<Instant>>,
}

/// When the last piece was handed over, once it was.
#[derive(Clone)]
pub(super) struct Sent(Arc<OnceLock<Instant>>);

impl Sent {
    pub fn at(&self) -> Option<Instant> {
        self.0.get().copied()
    }
}

impl Upload {
    pub fn new(body: Bytes) -> (Self, Sent) {
        let ended = Arc::new(OnceLock::new());
        // hyper asks an empty body for nothing: it has been sent already.
        if body.is_empty() {
            let _ = ended.set(Instant::now());
        }
        let upload = Self {
            left: body,
            ended: ended.clone(),
        };
        (upload, Sent(ended))
    }
}

impl Body for Upload {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        if self.left.is_empty() {
            return Poll::Ready(None);
        }
        let piece = PIECE.min(self.left.len());
        let piece = self.left.split_to(piece);
        if self.left.is_empty() {
            let _ = self.ended.set(Instant::now());
        }
        Poll::Ready(Some(Ok(Frame::data(piece))))
    }

    fn is_end_stream(&self) -> bool {
        self.left.is_empty()
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.left.len() as u64)
    }
}
