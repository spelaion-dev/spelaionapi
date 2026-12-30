//! A send that an agent asked for, with nobody to look at it: what would be asked stops it, and so
//! does taking too long or bringing too much. What is told of its answer is what the history would
//! keep, without its secrets, and shorter.

use std::fmt;

use serde::Serialize;
use tokio::time::{Instant, timeout_at};

use super::{AgentLimits, Refused, blocking, shortened};
use crate::body::AWS_CHUNKED;
use crate::environments::Ready;
use crate::history::{BodyKept, Trace};
use crate::secrets::keys::{keys_in, keys_in_header, without_keys, without_keys_in_header};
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
    /// The person does not let agents use it any more.
    TakenBack,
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
            Self::TakenBack => {
                "it was stopped: the person does not let agents use it any more. The server may \
                 have received the request"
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
    /// It came in an encoding that is not taken off, or in too many: its headers say which. A
    /// secret could not be found in it.
    Encoded,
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
    let told = blocking(move || told(trace, &state, unverified, stopped, limits));
    once_sent(told.await.ok().flatten())
}

/// What is told of a send that was made. `None`: something of this program failed after it. It is
/// never told as refused, which says that nothing was sent.
fn once_sent(told: Option<Result<Answered, Refused>>) -> Result<Answered, Refused> {
    told.unwrap_or(Err(Refused::NotTold))
}

/// `None`: it cannot be told.
fn told(
    mut trace: Trace,
    state: &SendState,
    unverified: bool,
    stopped: Option<Stopped>,
    limits: AgentLimits,
) -> Option<Result<Answered, Refused>> {
    // The history does not keep why a stream was cut.
    let stopped = stopped.or_else(|| is_too_long(state).then_some(Stopped::TooBig));
    // An answer that points somewhere gives keys too, and the last one repeats them.
    for key in keys_of_the_way(state) {
        trace.also_hides("path", &key);
    }
    let is_encoded = matches!(state, SendState::Done(answer)
        if answer.head.is_still_encoded() || is_in_pieces(answer, limits.body));
    let (state, kept) = trace.told(state).ok()??;
    let refused = match state {
        SendState::Done(answer) => {
            let (body, body_told) = if is_encoded {
                (None, BodyTold::Encoded)
            } else {
                body_of(&answer, kept, limits.body)?
            };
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
            return Some(Ok(Answered {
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
            }));
        }
        SendState::Failed(failure) => match stopped {
            Some(why) => Refused::Stopped(why),
            None => Refused::Failed(Box::new(failure.error.clone())),
        },
        SendState::Cancelled => Refused::Stopped(stopped?),
        SendState::Preparing
        | SendState::Connecting { .. }
        | SendState::Asking(_)
        | SendState::Waiting
        | SendState::Downloading { .. } => return None,
    };
    Some(Err(refused))
}

/// Whether the start of its body, up to `most` bytes, still has the pieces of `aws-chunked`, each
/// after a line with how long it is. A secret can be cut between two, also when they come badly made
/// or from the middle: any such line is enough. Only when the answer says that it is so: a server
/// that wants to cut one can do it in any other way, and says nothing.
pub(crate) fn is_in_pieces(answer: &Answer, most: usize) -> bool {
    let mut headers = answer.head.headers.iter();
    if !headers.any(|(name, value)| {
        name.eq_ignore_ascii_case("content-encoding")
            && value.to_ascii_lowercase().contains(AWS_CHUNKED)
    }) {
        return false;
    }
    let Ok(start) = answer.body.bytes(0, most) else {
        return true;
    };
    start.split(|byte| *byte == b'\n').any(says_how_long)
}

/// `5`, or `5;chunk-signature=…`, alone in its line.
fn says_how_long(line: &[u8]) -> bool {
    let length = line.split(|byte| *byte == b';').next();
    let length = length.unwrap_or_default().trim_ascii();
    !length.is_empty() && length.iter().all(u8::is_ascii_hexdigit)
}

fn is_address(header: &str) -> bool {
    ["location", "content-location"]
        .iter()
        .any(|one| header.eq_ignore_ascii_case(one))
}

/// One that says an address can have a key of the server's own.
fn header_without_keys(name: &str, value: &str) -> String {
    if is_address(name) {
        without_keys_in_header(value)
    } else {
        value.to_owned()
    }
}

/// The keys in the addresses that the answers pointed to, followed or not.
fn keys_of_the_way(state: &SendState) -> Vec<String> {
    let (hops, headers) = match state {
        SendState::Done(answer) => (&answer.hops, &*answer.head.headers),
        SendState::Failed(failure) => (&failure.hops, [].as_slice()),
        SendState::Preparing
        | SendState::Connecting { .. }
        | SendState::Asking(_)
        | SendState::Waiting
        | SendState::Downloading { .. }
        | SendState::Cancelled => return Vec::new(),
    };
    let headers = headers.iter().filter(|(name, _)| is_address(name));
    let followed = hops.iter().flat_map(|hop| keys_in(&hop.address));
    followed
        .chain(headers.flat_map(|(_, value)| keys_in_header(value)))
        .collect()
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

/// The start of the body that the history would keep, up to `most` bytes. `None`: it cannot be read.
fn body_of(answer: &Answer, kept: BodyKept, most: usize) -> Option<(Option<String>, BodyTold)> {
    let told = match kept {
        BodyKept::Whole => BodyTold::Whole,
        BodyKept::Start => BodyTold::Start,
        // It was asked for with its responses, and nothing makes room here.
        BodyKept::NotText | BodyKept::TurnedOff | BodyKept::MadeRoom => {
            return Some((None, BodyTold::NotText));
        }
        BodyKept::MayHaveSecret => return Some((None, BodyTold::MayHaveSecret)),
    };
    let mut bytes = answer.body.bytes(0, most).ok()?;
    let is_cut = answer.body.len() > bytes.len() as u64;
    // The end can be in the middle of a character.
    if let Err(error) = std::str::from_utf8(&bytes) {
        bytes.truncate(error.valid_up_to());
    }
    let text = String::from_utf8(bytes).ok()?;
    Some((Some(text), if is_cut { BodyTold::Start } else { told }))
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

#[cfg(test)]
mod tests {
    use spelaion_files::secret_reading::SecretSources;

    use super::*;
    use crate::agents::CallEnd;
    use crate::environments::{RequestOf, Step, Unsent};
    use crate::proxy::PersonsProxy;
    use crate::send::Draft;

    #[test]
    fn a_send_that_cannot_be_told_is_not_said_to_be_refused() {
        for state in [SendState::Waiting, SendState::Cancelled] {
            let unsent = Unsent {
                draft: Draft {
                    method: "GET".into(),
                    address: "http://a".into(),
                    ..Draft::default()
                },
                given: None,
                environment: None,
                request: RequestOf::New,
                proxy: PersonsProxy::directly(),
                trusted: None,
            };
            let trace = match unsent.prepare(&SecretSources::system()).unwrap() {
                Step::Ready(ready) => ready.into_trace(),
                other => panic!("{other:?}"),
            };
            let told = told(trace, &state, false, None, AgentLimits::default());
            assert!(told.is_none(), "{told:?}");
            // Refused says that nothing was sent.
            let end = once_sent(told).unwrap_err().end();
            assert!(matches!(end, CallEnd::Failed { .. }), "{end:?}");
        }
    }
}
