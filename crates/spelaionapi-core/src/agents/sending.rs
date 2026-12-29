//! A send that an agent asked for, with nobody to look at it: what would be asked stops it, and so
//! does taking too long or bringing too much. What is told of its answer is what the history would
//! keep, without its secrets, and shorter.

use std::fmt;

use serde::Serialize;
use tokio::time::{Instant, timeout_at};

use super::{AgentLimits, Refused, blocking, keys_in, shortened, without_keys};
use crate::environments::Ready;
use crate::history::{BodyKept, Trace};
use crate::send::{Answer, Client, Cut, Head, NotFollowed, RouteQuestion, SendProblem, SendState};

/// The bytes of all the headers that are told.
const MOST_HEADERS: usize = 16 * 1024;
/// The letters of an address.
const MOST_ADDRESS: usize = 2000;

/// Why a send was stopped before its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stopped {
    /// An SSH server that nobody has said yes to.
    UnknownHost,
    /// A passphrase, a password or a code of the way to the server.
    RouteSecret,
    TookTooLong,
    TooBig,
}

impl fmt::Display for Stopped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnknownHost => {
                "it was not sent: the person has to accept the key of an SSH server first, by \
                 sending it in SpelaionAPI"
            }
            Self::RouteSecret => {
                "it was not sent: the way to its server asks for a secret that only the person has"
            }
            Self::TookTooLong => {
                "it was stopped: it took too long. The server may have received the request"
            }
            Self::TooBig => {
                "it was stopped: its answer is too big. The server received the request"
            }
        })
    }
}

/// How much of a body is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BodyTold {
    Whole,
    Start,
    /// It is not text, and a secret could not be found in it.
    NotText,
    /// It was sent with a secret that is too short to be found in it. Nor are its headers told.
    MayHaveSecret,
}

/// An answer that pointed somewhere else and was followed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Followed {
    pub method: String,
    pub address: String,
    pub status: u16,
}

/// What an agent is told of an answer. A server wrote it, and no secret that went is in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Answered {
    /// What was sent, as it is written.
    pub address: String,
    pub status: u16,
    pub reason: String,
    pub headers: Vec<(String, String)>,
    /// Whether there were more headers.
    pub headers_cut: bool,
    pub body: Option<String>,
    pub body_told: BodyTold,
    /// Bytes of the body, as they came.
    pub received: u64,
    pub followed: Vec<Followed>,
    /// Why the last answer was not followed, if it points somewhere else.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_followed: Option<&'static str>,
    /// Its environment does not verify who the server is.
    pub server_not_verified: bool,
    /// Why there is only the start of a stream.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stopped: Option<Stopped>,
    pub milliseconds: u64,
}

pub(super) async fn send(ready: Ready, limits: AgentLimits) -> Result<Answered, Refused> {
    // Each with its own: no cookie goes from one call to another.
    let address = ready.address();
    let (mut sending, mut trace) = ready.send(&Client::keeping_at_most(limits.received));
    // A server repeats the address that it was asked for: in a page that says that there is
    // nothing there, or in where it points.
    for key in [&*address, trace.address()]
        .into_iter()
        .flat_map(keys_in)
        .collect::<Vec<_>>()
    {
        trace.also_hides("path", &key);
    }
    let unverified = sending.is_unverified();
    let mut states = sending.states();
    // The send has its own limit, which says what it was doing. This is for a stream.
    let until = Instant::now() + limits.sending + limits.sending / 10;
    let stopped = loop {
        let why = match &*states.borrow_and_update() {
            SendState::Asking(asked) => Some(match asked.question {
                RouteQuestion::UnknownHost { .. } => Stopped::UnknownHost,
                RouteQuestion::Passphrase { .. }
                | RouteQuestion::Password { .. }
                | RouteQuestion::ProxyPassword { .. }
                | RouteQuestion::Challenge { .. } => Stopped::RouteSecret,
            }),
            SendState::Downloading { received, .. } if *received > limits.received => {
                Some(Stopped::TooBig)
            }
            SendState::Preparing
            | SendState::Connecting { .. }
            | SendState::Waiting
            | SendState::Downloading { .. } => None,
            SendState::Done(_) | SendState::Failed(_) | SendState::Cancelled => break None,
        };
        if why.is_some() {
            break why;
        }
        match timeout_at(until, states.changed()).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => break None,
            Err(_) => break Some(Stopped::TookTooLong),
        }
    };
    if stopped.is_some() {
        sending.cancel();
    }
    let state = sending.ended().await;
    blocking(move || told(&trace, &state, unverified, stopped, limits)).await?
}

fn told(
    trace: &Trace,
    state: &SendState,
    unverified: bool,
    stopped: Option<Stopped>,
    limits: AgentLimits,
) -> Result<Answered, Refused> {
    // The history does not keep why a stream was cut.
    let stopped = stopped.or_else(|| is_too_long(state).then_some(Stopped::TooBig));
    let told = trace.told(state).map_err(|_| Refused::Broken)?;
    let (state, kept) = told.ok_or(Refused::Broken)?;
    match state {
        SendState::Done(answer) => {
            let (body, body_told) = body_of(&answer, kept, limits.body)?;
            let Head {
                status,
                reason,
                version: _,
                headers,
            } = &*answer.head;
            let mut left = MOST_HEADERS;
            let mut some = Vec::new();
            for (name, value) in headers {
                let value = header_without_keys(name, value);
                let Some(now) = left.checked_sub(name.len() + value.len()) else {
                    break;
                };
                left = now;
                some.push((name.clone(), value));
            }
            let took = answer.timings.total_after(&answer.hops);
            Ok(Answered {
                address: shortened(&without_keys(trace.address()), MOST_ADDRESS),
                status: *status,
                reason: shortened(reason, MOST_ADDRESS),
                headers_cut: some.len() < headers.len(),
                headers: some,
                body,
                body_told,
                received: answer.received,
                followed: answer
                    .hops
                    .iter()
                    .map(|hop| Followed {
                        method: shortened(&hop.method, MOST_ADDRESS),
                        address: shortened(&without_keys(&hop.address), MOST_ADDRESS),
                        status: hop.status,
                    })
                    .collect(),
                not_followed: answer.not_followed.map(why_not_followed),
                server_not_verified: unverified,
                stopped,
                milliseconds: u64::try_from(took.as_millis()).unwrap_or(u64::MAX),
            })
        }
        SendState::Failed(failure) => Err(match stopped {
            Some(why) => Refused::Stopped(why),
            None => Refused::Failed(Box::new(failure.error.clone())),
        }),
        SendState::Cancelled => Err(stopped.map_or(Refused::Broken, Refused::Stopped)),
        SendState::Preparing
        | SendState::Connecting { .. }
        | SendState::Asking(_)
        | SendState::Waiting
        | SendState::Downloading { .. } => Err(Refused::Broken),
    }
}

/// One that says an address can have a key of the server's own.
fn header_without_keys(name: &str, value: &str) -> String {
    let is_address = ["location", "content-location"]
        .iter()
        .any(|one| name.eq_ignore_ascii_case(one));
    if !is_address {
        value.to_owned()
    } else if value.contains("://") {
        without_keys(value)
    } else {
        // `x/y` is a path here, and its first part no server.
        without_keys(&format!("/{value}"))[1..].to_owned()
    }
}

/// Whether its body took too much once it was decoded.
fn is_too_long(state: &SendState) -> bool {
    let error = match state {
        SendState::Failed(failure) => &failure.error,
        SendState::Done(answer) => match &answer.cut {
            Some(Cut::Failed(error)) => error,
            Some(Cut::Stopped) | None => return false,
        },
        SendState::Preparing
        | SendState::Connecting { .. }
        | SendState::Asking(_)
        | SendState::Waiting
        | SendState::Downloading { .. }
        | SendState::Cancelled => return false,
    };
    error.problem == SendProblem::TooLong
}

/// The start of the body that the history would keep, up to `most` bytes.
fn body_of(
    answer: &Answer,
    kept: BodyKept,
    most: usize,
) -> Result<(Option<String>, BodyTold), Refused> {
    let told = match kept {
        BodyKept::Whole => BodyTold::Whole,
        BodyKept::Start => BodyTold::Start,
        // It was asked for with its responses, and nothing makes room here.
        BodyKept::NotText | BodyKept::TurnedOff | BodyKept::MadeRoom => {
            return Ok((None, BodyTold::NotText));
        }
        BodyKept::MayHaveSecret => return Ok((None, BodyTold::MayHaveSecret)),
    };
    let mut bytes = answer.body.bytes(0, most).map_err(|_| Refused::Broken)?;
    let is_cut = answer.body.len() > bytes.len() as u64;
    // The end can be in the middle of a character.
    if let Err(error) = std::str::from_utf8(&bytes) {
        bytes.truncate(error.valid_up_to());
    }
    let text = String::from_utf8(bytes).map_err(|_| Refused::Broken)?;
    Ok((Some(text), if is_cut { BodyTold::Start } else { told }))
}

fn why_not_followed(why: NotFollowed) -> &'static str {
    match why {
        NotFollowed::NotAddress => "where it points is no address",
        NotFollowed::TooMany => "there were too many before",
        NotFollowed::BodyElsewhere => "the request's body would go to another server",
        NotFollowed::BodyUnfinished => "the request's body had not all been sent",
        NotFollowed::SecretElsewhere => "a secret would go to another server",
        NotFollowed::Asks => "the person would have to be asked",
        NotFollowed::NotInHosts => "its server is not in the environment's `hosts`",
    }
}
