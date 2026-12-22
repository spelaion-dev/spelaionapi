//! What came back: its status and headers at once, and its body to the end.

use std::fmt;
use std::pin::Pin;
use std::sync::Arc;

use bytes::Bytes;
use hyper::Response;
use hyper::body::{Body as _, Incoming};
use hyper::ext::ReasonPhrase;

use super::Deadline;
use super::error::{SendError, SendProblem, chain};
use super::lifecycle::{Lifecycle, Phase, Timings};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpVersion {
    Http1_0,
    Http1_1,
    Http2,
}

/// An answer's status and headers.
#[derive(Clone, PartialEq, Eq)]
pub struct Head {
    pub status: u16,
    /// As the server wrote it, or the usual one of that status: HTTP/2 sends none.
    pub reason: String,
    pub version: HttpVersion,
    /// In lower case, and one row for each time a name came.
    pub headers: Vec<(String, String)>,
}

/// Headers can carry a session: `Debug` counts them.
impl fmt::Debug for Head {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Head")
            .field("status", &self.status)
            .field("version", &self.version)
            .field("headers", &self.headers.len())
            .finish_non_exhaustive()
    }
}

/// A whole answer.
#[derive(Clone)]
pub struct Answer {
    pub head: Arc<Head>,
    pub body: Bytes,
    pub timings: Timings,
}

impl fmt::Debug for Answer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Answer")
            .field("head", &self.head)
            .field("body", &self.body.len())
            .field("timings", &self.timings)
            .finish()
    }
}

pub(super) fn head_of(response: &Response<Incoming>) -> Head {
    let status = response.status();
    let written = response
        .extensions()
        .get::<ReasonPhrase>()
        .map(|reason| String::from_utf8_lossy(reason.as_bytes()).into_owned());
    let usual = || status.canonical_reason().unwrap_or_default().to_owned();
    Head {
        status: status.as_u16(),
        reason: written.unwrap_or_else(usual),
        version: match response.version() {
            hyper::Version::HTTP_2 => HttpVersion::Http2,
            hyper::Version::HTTP_10 => HttpVersion::Http1_0,
            // The client asks for nothing else.
            _ => HttpVersion::Http1_1,
        },
        headers: response
            .headers()
            .iter()
            .map(|(name, value)| {
                let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
                (name.to_string(), value)
            })
            .collect(),
    }
}

/// The next piece of a body, `None` at its end.
async fn next(incoming: &mut Incoming) -> Option<Result<Bytes, hyper::Error>> {
    loop {
        match std::future::poll_fn(|cx| Pin::new(&mut *incoming).poll_frame(cx)).await? {
            // Trailers are not a part of the body.
            Ok(frame) => match frame.into_data() {
                Ok(piece) => return Some(Ok(piece)),
                Err(_) => continue,
            },
            Err(error) => return Some(Err(error)),
        }
    }
}

/// The body of an answer, to its end.
pub(super) async fn receive(
    mut incoming: Incoming,
    head: &Arc<Head>,
    lifecycle: &Lifecycle,
    whole: Option<Deadline>,
) -> Result<Bytes, SendError> {
    let mut body = Vec::new();
    loop {
        let piece = Deadline::hold(whole, next(&mut incoming))
            .await
            .map_err(|passed| passed.error(Phase::Download))?;
        match piece {
            None => return Ok(body.into()),
            Some(Ok(piece)) => {
                body.extend_from_slice(&piece);
                lifecycle.received(head, body.len() as u64);
            }
            Some(Err(error)) => {
                let detail = chain(&error);
                return Err(SendError::new(
                    Phase::Download,
                    SendProblem::Lost { detail },
                ));
            }
        }
    }
}
