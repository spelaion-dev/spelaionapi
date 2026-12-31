//! An answer that the person keeps as an example of a saved request (ADR-012), and one that is seen
//! again. What would be written is made whole before it is asked about, and what is written is that
//! and nothing else. Nothing here sends.
//!
//! - `redacted`: what of an answer goes in an example, and what is hidden there.
//! - `redacted_cookies`: what of the cookies that it gives is looked for there.
//! - `redacted_inside`: what may be secret inside something that may be secret.
//!
//! The files are `collections::examples`.

mod redacted;
mod redacted_cookies;
mod redacted_inside;
#[cfg(test)]
mod tests;

use std::io;
use std::sync::Arc;

use crate::body::Body;
use crate::collections::Example;
use crate::send::{Answer, Head, HttpVersion, SendState, Timings, usual_reason};

pub(crate) use redacted::MARK;
pub use redacted::{
    Choice, HiddenPlace, HiddenText, NotProposed, Proposed, ProposedHeader, WhyHidden, propose,
};

/// An example that somebody opened.
pub struct Seen {
    /// What people see.
    pub name: String,
    pub description: Option<String>,
    /// What it says, to be read as an answer. It took no time, and came from nowhere.
    pub state: SendState,
}

/// What `example`, whose body is `body`, says as an answer.
pub(crate) fn as_an_answer(example: &Example, body: &[u8]) -> io::Result<SendState> {
    let headers = example.headers.iter().filter(|row| row.enabled);
    let headers = headers.map(|row| {
        let value = row.value.clone().unwrap_or_default();
        (row.name.to_ascii_lowercase(), value)
    });
    let head = Head {
        status: example.status,
        reason: usual_reason(example.status),
        version: HttpVersion::Http1_1,
        headers: headers.collect(),
    };
    let length = body.len() as u64;
    let answer = Answer::new(Arc::new(head), Body::of(body)?, length, Timings::default());
    Ok(SendState::Done(Arc::new(answer)))
}
