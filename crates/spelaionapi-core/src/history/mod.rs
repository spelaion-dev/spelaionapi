//! What was sent, kept in this person's folder: each request, its environment, how it ended, how long
//! it took and, unless they say no, some of what came back. Opening one again sends nothing.
//!
//! - `redacted`: what is kept of a send, without its secrets.
//! - `store`: the database, `api/history.db`.

mod redacted;
mod store;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use crate::body::Body;
use crate::send::{Answer, Failure, SendState};
use redacted::{End, KeptBody};

pub use redacted::{BodyKept, KeptRequest, Trace};
pub(crate) use store::make_private;
pub use store::{Beside, History, HistoryError, Listed, MOST_ENTRIES, OldSends, Outcome, Sought};

/// A send of the history, as it can be seen again.
pub struct Past {
    /// In milliseconds since 1970.
    pub at: i64,
    /// The environment's name.
    pub environment: Option<String>,
    /// Whether its server was not verified.
    pub unverified: bool,
    /// The folder that the request was in, if it was in one.
    pub folder: Option<String>,
    pub request: KeptRequest,
    /// How it ended, with what was kept of its answer.
    pub state: SendState,
    /// How much of the body that is.
    pub body: BodyKept,
}

impl Trace {
    /// How the send ended, as `state` says, with what the history would keep of it: nothing that
    /// was secret. `None`: it has not ended. It reads and writes files.
    pub(crate) fn told(&self, state: &SendState) -> std::io::Result<Option<(SendState, BodyKept)>> {
        let Some((end, body)) = self.end(state, true) else {
            return Ok(None);
        };
        let kept = body.kept;
        Ok(Some((state_of(end, body)?, kept)))
    }

    /// What was asked for, with no secret: as it was written, after its folder's `base_url`.
    pub(crate) fn address(&self) -> &str {
        &self.address
    }
}

fn state_of(end: End, body: KeptBody) -> std::io::Result<SendState> {
    Ok(match end {
        End::Done {
            head,
            received,
            timings,
            hops,
            not_followed,
            way,
        } => {
            let body = Body::of(body.text.unwrap_or_default().as_bytes())?;
            let answer = Answer::new(Arc::new(head), body, received, timings);
            let answer = answer
                .after(hops, not_followed)
                .by(way)
                .with_past_events()?;
            SendState::Done(Arc::new(answer))
        }
        End::Failed {
            error,
            timings,
            hops,
            way,
        } => SendState::Failed(Arc::new(Failure {
            error,
            timings,
            hops,
            way,
        })),
        End::Cancelled => SendState::Cancelled,
    })
}
