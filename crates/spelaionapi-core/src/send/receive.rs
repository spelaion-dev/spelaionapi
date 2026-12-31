//! What came back: its status and headers at once, and its body to the end.

use std::fmt;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use bytes::Bytes;
use hyper::Response;
use hyper::body::{Body as _, Incoming};
use hyper::ext::ReasonPhrase;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;

use super::Deadline;
use super::error::{SendError, SendProblem, chain};
use super::lifecycle::{Lifecycle, PROGRESS, Phase, Timings};
use super::redirects::{Hop, NotFollowed};
use super::way::Way;
use crate::body::{
    Body, Coding, Drawing, Events, Kind, Look, Media, NotFormatted, NotShown, StoreError,
    extension, store, store_events,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HttpVersion {
    Http1_0,
    Http1_1,
    Http2,
}

/// An answer's status and headers.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Head {
    pub status: u16,
    /// As the server wrote it, or the usual one of that status: HTTP/2 sends none.
    pub reason: String,
    pub version: HttpVersion,
    /// In lower case, and one row for each time a name came.
    pub headers: Vec<(String, String)>,
}

impl Head {
    fn content_type(&self) -> &str {
        let mut headers = self.headers.iter();
        headers
            .find(|(name, _)| name == "content-type")
            .map_or("", |(_, value)| value)
    }

    /// The events that its body is, if it is a stream.
    pub(super) fn events(&self) -> Option<Events> {
        Kind::of(self.content_type()).map(Events::new)
    }
}

/// Why a stream has only what had come: its server had not ended it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cut {
    /// The person stopped it.
    Stopped,
    Failed(SendError),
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
#[derive(Debug, Clone)]
pub struct Answer {
    pub head: Arc<Head>,
    /// Out of the encoding it came in. One that this client does not know is left on.
    pub body: Body,
    /// Bytes of the body as they came.
    pub received: u64,
    pub timings: Timings,
    /// The answers that pointed somewhere else and were followed until this one, in order.
    pub hops: Vec<Hop>,
    /// Why it was not followed, if it points somewhere else and would have been.
    pub not_followed: Option<NotFollowed>,
    /// The body as the events that it is, if it came as a stream.
    pub events: Option<Events>,
    pub cut: Option<Cut>,
    /// Which way its request went. `None`: it was not kept.
    pub way: Option<Way>,
    /// The body laid out to be read, once somebody has asked for it.
    formatted: OnceLock<Result<Body, NotFormatted>>,
}

impl Answer {
    pub(crate) fn new(head: Arc<Head>, body: Body, received: u64, timings: Timings) -> Self {
        Self {
            head,
            body,
            received,
            timings,
            hops: Vec::new(),
            not_followed: None,
            events: None,
            cut: None,
            way: None,
            formatted: OnceLock::new(),
        }
    }

    /// After the ones that were followed, and why this one was not.
    pub(crate) fn after(self, hops: Vec<Hop>, not_followed: Option<NotFollowed>) -> Self {
        Self {
            hops,
            not_followed,
            ..self
        }
    }

    pub(crate) fn by(self, way: Option<Way>) -> Self {
        Self { way, ..self }
    }

    /// One that came as a stream, and `cut` if it was not to its end.
    pub(super) fn of_stream(self, events: Events, cut: Option<Cut>) -> Self {
        Self {
            events: Some(events),
            cut,
            ..self
        }
    }

    /// One that came some other time, whose body may be events. It reads all of it.
    pub(crate) fn with_past_events(self) -> std::io::Result<Self> {
        let events = Kind::of(self.head.content_type())
            .map(|kind| Events::past(kind, &self.body))
            .transpose()?;
        Ok(Self { events, ..self })
    }

    /// What its body can be shown as.
    pub fn look(&self) -> Look {
        self.body.look(self.head.content_type())
    }

    /// What its body can be drawn as, if it is not a picture.
    pub fn drawing(&self) -> Option<Drawing> {
        self.body.drawing(self.head.content_type())
    }

    /// The whole of its body when it is a sound or a video, and what it is.
    pub fn media(&self) -> Result<(Media, Vec<u8>), NotShown> {
        self.body.media(self.head.content_type())
    }

    /// Its body laid out to be read, as another one. The first time it takes a while: call it
    /// where blocking is allowed. Whoever asks meanwhile waits for the same one.
    pub fn formatted(&self) -> Result<Body, NotFormatted> {
        let make = || match self.look() {
            Look::Formatted(format) => self.body.laid_out(format),
            Look::Text | Look::Csv | Look::Picture(_) => Err(NotFormatted::NotOne),
        };
        self.formatted.get_or_init(make).clone()
    }

    /// A name for a file with its body. Nothing of it is the server's: only its end, among the
    /// ones that are known here.
    pub fn file_name(&self) -> String {
        match self.drawing() {
            Some(Drawing::Media(media)) => format!("response.{}", media.extension()),
            Some(Drawing::Page | Drawing::Svg | Drawing::Pdf) | None => {
                format!(
                    "response{}",
                    extension(self.head.content_type(), self.look())
                )
            }
        }
    }
}

/// What is usually said of the status `status`; empty when it is not a usual one.
pub(crate) fn usual_reason(status: u16) -> String {
    let status = hyper::StatusCode::from_u16(status).ok();
    let reason = status.and_then(|status| status.canonical_reason());
    reason.unwrap_or_default().to_owned()
}

pub(super) fn head_of(response: &Response<Incoming>) -> Head {
    let status = response.status();
    let written = response
        .extensions()
        .get::<ReasonPhrase>()
        .map(|reason| String::from_utf8_lossy(reason.as_bytes()).into_owned());
    Head {
        status: status.as_u16(),
        reason: written.unwrap_or_else(|| usual_reason(status.as_u16())),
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

/// The most that is read of a body that nobody will see, and for how long.
const DROPPED: usize = 64 * 1024;
const DROPPING: Duration = Duration::from_secs(1);

/// Reads the body of an answer that is followed, so that its connection can be used again. Not a
/// long one: another connection takes less.
pub(super) async fn drop_body(mut incoming: Incoming) -> bool {
    let read = async {
        let mut read = 0;
        loop {
            match next(&mut incoming).await {
                None => return true,
                Some(Ok(piece)) => read += piece.len(),
                Some(Err(_)) => return false,
            }
            if read > DROPPED {
                return false;
            }
        }
    };
    tokio::time::timeout(DROPPING, read).await.unwrap_or(false)
}

/// How many pieces wait to be kept before no more are asked for.
const WAITING: usize = 8;

fn failed(problem: SendProblem) -> SendError {
    SendError::new(Phase::Download, problem)
}

fn lost(error: &hyper::Error) -> SendError {
    let detail = chain(error);
    failed(SendProblem::Lost { detail })
}

fn not_stored(error: &StoreError, codings: &[Coding]) -> SendError {
    let encoding = || {
        let names: Vec<&str> = codings.iter().map(|coding| coding.name()).collect();
        names.join(", ")
    };
    failed(match error {
        StoreError::NotDecoded(error) => SendProblem::NotDecoded {
            encoding: encoding(),
            detail: chain(error),
        },
        StoreError::NeedsMemory => SendProblem::NeedsMemory {
            encoding: encoding(),
        },
        StoreError::NotKept(error) => SendProblem::NotKept {
            detail: chain(error),
        },
        StoreError::TooLong => SendProblem::TooLong,
    })
}

/// The body of a stream, to its end: `events` has each one as soon as it comes, and `lifecycle`
/// tells it. No limit cuts it, because it may be quiet for long and be well: the person does. Once
/// it is cut it is over, and nothing asks for what is missing.
pub(super) async fn follow(
    mut incoming: Incoming,
    head: &Head,
    events: &Events,
    lifecycle: &Lifecycle,
    most: Option<u64>,
) -> Result<(), SendError> {
    let codings = codings_of(head);
    let (send, pieces) = mpsc::channel(WAITING);
    let (reply, kept) = oneshot::channel();
    let (came, mut comes) = watch::channel(());
    let (ours, theirs) = (codings.clone(), events.clone());
    tokio::task::spawn_blocking(move || store_events(pieces, &ours, most, &theirs, &came, reply));
    let mut received = 0;
    // The first one is told at once. After it, all that comes in a while is told together, and
    // the last one never waits for another to come.
    let mut soonest = Instant::now();
    let mut untold = false;
    let ended = loop {
        tokio::select! {
            piece = next(&mut incoming) => match piece {
                None => break Ok(()),
                Some(Ok(piece)) => {
                    received += piece.len() as u64;
                    lifecycle.arrived(received);
                    // Whoever keeps it gave up, and says why below.
                    if send.send(piece).await.is_err() {
                        break Ok(());
                    }
                }
                Some(Err(error)) => break Err(lost(&error)),
            },
            Ok(()) = comes.changed(), if !untold => untold = true,
            () = tokio::time::sleep_until(soonest), if untold => {
                untold = false;
                soonest = Instant::now() + PROGRESS;
                lifecycle.shows();
            }
        }
    };
    drop(send);
    // Also after a cut: what had come is still being kept.
    let kept = kept.await;
    ended?;
    match kept {
        Ok(Ok(())) => events
            .end()
            .map_err(|error| not_stored(&StoreError::NotKept(error), &codings)),
        Ok(Err(error)) => Err(not_stored(&error, &codings)),
        // It panicked.
        Err(_) => Err(failed(SendProblem::Internal)),
    }
}

/// The body of an answer, to its end, and how much of it came.
pub(super) async fn receive(
    mut incoming: Incoming,
    head: &Arc<Head>,
    lifecycle: &Lifecycle,
    whole: Option<Deadline>,
    most: Option<u64>,
) -> Result<(Body, u64), SendError> {
    let codings = codings_of(head);
    // Decoding and writing block, so they have a thread of their own. It ends by itself when
    // this is dropped, which is how a send is cancelled.
    let (send, pieces) = mpsc::channel(WAITING);
    let (reply, kept) = oneshot::channel();
    let ours = codings.clone();
    tokio::task::spawn_blocking(move || store(pieces, &ours, most, reply));
    let mut received = 0;
    loop {
        let piece = Deadline::hold(whole, lifecycle, next(&mut incoming))
            .await
            .map_err(|passed| passed.error(Phase::Download))?;
        match piece {
            None => break,
            Some(Ok(piece)) => {
                received += piece.len() as u64;
                lifecycle.received(head, received);
                let taken = Deadline::hold(whole, lifecycle, send.send(piece))
                    .await
                    .map_err(|passed| passed.error(Phase::Download))?;
                // Whoever keeps it gave up, and says why below.
                if taken.is_err() {
                    break;
                }
            }
            Some(Err(error)) => return Err(lost(&error)),
        }
    }
    drop(send);
    match Deadline::hold(whole, lifecycle, kept).await {
        Ok(Ok(Ok(body))) => Ok((body, received)),
        Ok(Ok(Err(error))) => Err(not_stored(&error, &codings)),
        // It panicked.
        Ok(Err(_)) => Err(failed(SendProblem::Internal)),
        Err(passed) => Err(passed.error(Phase::Download)),
    }
}

/// What the body is encoded in. With one that is not known, nothing is taken off.
fn codings_of(head: &Head) -> Vec<Coding> {
    head.codings().unwrap_or_default()
}

impl Head {
    /// Whether the body is left in the encoding that it came in.
    pub(crate) fn is_still_encoded(&self) -> bool {
        self.codings().is_none()
    }

    fn codings(&self) -> Option<Vec<Coding>> {
        let written: Vec<&str> = self
            .headers
            .iter()
            .filter(|(name, _)| name == "content-encoding")
            .map(|(_, value)| &**value)
            .collect();
        Coding::all_of(&written.join(","))
    }
}
