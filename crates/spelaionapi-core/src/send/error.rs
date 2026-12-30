//! Why a send failed: in which phase, and whether the server may have received the request.

use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::connect::{MOST_HEADER_BYTES, MOST_HEADERS};
use super::lifecycle::Phase;
use super::route_error::RouteError;
use crate::body::MOST_WINDOW;
use crate::collections::OnlyHttp;
use crate::proxy::ProxyProblem;

/// A send that failed. It is never tried again: whoever asked for it decides, knowing `arrival`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendError {
    pub phase: Phase,
    pub problem: SendProblem,
    pub arrival: Arrival,
}

/// Whether the request reached the server, as far as this side can know.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Arrival {
    /// Not a byte of it was written.
    No,
    /// Some of it was written, at least, and nothing came back.
    Maybe,
    /// The server had started to answer.
    Yes,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
pub enum SendProblem {
    #[error("no address was found for {host}: {detail}")]
    NameNotFound { host: String, detail: String },
    #[error("could not connect to {host}:{port}: {detail}")]
    NotReached {
        host: String,
        port: u16,
        reason: Unreached,
        detail: String,
    },
    /// On the way there: nothing was asked of the server.
    #[error("{0}")]
    Route(RouteError),
    /// The far end of the way did not get to the server.
    #[error("the network profile's last step could not reach {host}:{port}: {detail}")]
    NotReachedFromRoute {
        host: String,
        port: u16,
        detail: String,
    },
    /// The person's proxy, or whether there is one: nothing was asked of the server.
    #[error("{0}")]
    Proxy(ProxyProblem),
    /// The person's proxy did not get to the server.
    #[error("the proxy {proxy} could not reach {host}:{port}: {detail}")]
    NotReachedFromProxy {
        proxy: String,
        host: String,
        port: u16,
        detail: String,
    },
    #[error("no secure connection with {host}: {reason} ({detail})")]
    Tls {
        host: String,
        reason: TlsProblem,
        detail: String,
    },
    /// Something changed the file while it was being sent.
    #[error("{} has less than it had when it began to be sent", file.display())]
    FileCut { file: PathBuf },
    #[error("the rest of {} could not be read: {detail}", file.display())]
    FileUnread { file: PathBuf, detail: String },
    /// The server would have refused it: the signature was of what the file had before.
    #[error("a file of the body changed after the request was signed")]
    BodyChanged,
    #[error("the connection was lost: {detail}")]
    Lost { detail: String },
    #[error("what answered does not speak HTTP: {detail}")]
    NotHttp { detail: String },
    /// Only this version was to be spoken, and nothing was asked of the server by another.
    #[error("{host} does not speak {version}, and the request says that it goes by no other")]
    OtherHttp { host: String, version: OnlyHttp },
    /// An answer that this client could have read, and does not.
    #[error("the answer has too many headers: more than {MOST_HEADERS}, or than {} KB of them", MOST_HEADER_BYTES / 1024)]
    HeadersTooLarge,
    #[error("the answer says it is in {encoding}, and it could not be decoded: {detail}")]
    NotDecoded { encoding: String, detail: String },
    #[error(
        "the answer is in {encoding}, and needs more than {} MB of memory to be decoded. With the \
         header `Accept-Encoding: gzip`, the server may send it in another encoding",
        MOST_WINDOW / 1024 / 1024
    )]
    NeedsMemory { encoding: String },
    #[error("there was nowhere to keep the answer: {detail}")]
    NotKept { detail: String },
    /// Only for a send that has a limit: an agent's.
    #[error("the answer is too long")]
    TooLong,
    #[error("{} s passed, the limit {limit}", after.as_secs_f64())]
    TimedOut { limit: Limit, after: Duration },
    /// It was asked for the key of the cookies that are kept. Nothing was asked of the server.
    #[error("the system's keychain did not give the key of the kept cookies in {} s", after.as_secs_f64())]
    KeychainSilent { after: Duration },
    /// A bug of ours.
    #[error("an internal error of SpelaionAPI")]
    Internal,
}

/// Why no address of the host could be connected to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Unreached {
    /// The host is there, and nothing listens on that port.
    Refused,
    NoAnswer,
    /// There is no way to it from this network.
    NoRoute,
    Other,
}

/// Why there is no secure connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
pub enum TlsProblem {
    #[error("this system does not trust who issued its certificate")]
    Untrusted,
    #[error("its certificate has expired")]
    Expired,
    #[error("its certificate is not valid yet")]
    NotValidYet,
    #[error("its certificate is for another name")]
    OtherName,
    #[error("its certificate was revoked")]
    Revoked,
    #[error("its certificate is not valid")]
    BadCertificate,
    #[error("it asks for a client certificate")]
    ClientCertificate,
    #[error("it did not accept the client certificate")]
    ClientCertificateRefused,
    #[error("it does not speak TLS on that port")]
    NotTls,
    #[error("it has no version or cipher in common with this client")]
    NothingInCommon,
    #[error("the handshake failed")]
    Other,
}

/// Which time limit ended a send.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Limit {
    Connect,
    Whole,
}

impl fmt::Display for Limit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Connect => "to connect",
            Self::Whole => "of the whole send",
        })
    }
}

impl SendProblem {
    /// Puts `hidden` for who the way to the server goes by: the proxy or the SSH servers, and who
    /// the person is there. Whose server it is stays.
    pub(crate) fn hide_the_way(&mut self, hidden: &str) {
        let mut hide = |text: &mut String| hidden.clone_into(text);
        match self {
            Self::Route(error) => error.each_text(&mut hide),
            Self::Proxy(problem) => problem.each_text(&mut hide),
            Self::NotReachedFromProxy { proxy, detail, .. } => {
                hide(proxy);
                hide(detail);
            }
            Self::NotReachedFromRoute { detail, .. } => hide(detail),
            Self::NameNotFound { .. }
            | Self::NotReached { .. }
            | Self::Tls { .. }
            | Self::FileCut { .. }
            | Self::FileUnread { .. }
            | Self::BodyChanged
            | Self::Lost { .. }
            | Self::NotHttp { .. }
            | Self::OtherHttp { .. }
            | Self::HeadersTooLarge
            | Self::NotDecoded { .. }
            | Self::NeedsMemory { .. }
            | Self::NotKept { .. }
            | Self::TooLong
            | Self::TimedOut { .. }
            | Self::KeychainSilent { .. }
            | Self::Internal => {}
        }
    }

    /// Everything in it that is not ours: a name, or what the system or a library said.
    pub(crate) fn each_text(&mut self, change: &mut dyn FnMut(&mut String)) {
        match self {
            Self::Route(error) => error.each_text(change),
            Self::Proxy(problem) => problem.each_text(change),
            Self::NotReachedFromProxy {
                proxy,
                host,
                detail,
                ..
            } => {
                change(proxy);
                change(host);
                change(detail);
            }
            Self::NameNotFound { host, detail }
            | Self::NotReachedFromRoute { host, detail, .. }
            | Self::NotReached { host, detail, .. }
            | Self::Tls { host, detail, .. } => {
                change(host);
                change(detail);
            }
            Self::FileCut { file } => {
                let mut name = file.display().to_string();
                change(&mut name);
                *file = name.into();
            }
            Self::FileUnread { file, detail } => {
                let mut name = file.display().to_string();
                change(&mut name);
                *file = name.into();
                change(detail);
            }
            Self::Lost { detail } | Self::NotHttp { detail } | Self::NotKept { detail } => {
                change(detail);
            }
            Self::NotDecoded { encoding, detail } => {
                change(encoding);
                change(detail);
            }
            Self::NeedsMemory { encoding } => change(encoding),
            Self::OtherHttp { host, version: _ } => change(host),
            Self::BodyChanged
            | Self::HeadersTooLarge
            | Self::TooLong
            | Self::TimedOut { .. }
            | Self::KeychainSilent { .. }
            | Self::Internal => {}
        }
    }
}

impl SendError {
    pub(super) fn new(phase: Phase, problem: SendProblem) -> Self {
        let arrival = match phase {
            Phase::Route | Phase::Dns | Phase::Tcp | Phase::Tls => Arrival::No,
            Phase::Upload | Phase::Wait => Arrival::Maybe,
            Phase::Download => Arrival::Yes,
        };
        Self {
            phase,
            problem,
            arrival,
        }
    }

    /// The same, when the server had started to answer.
    pub(super) fn answered(self) -> Self {
        Self {
            arrival: Arrival::Yes,
            ..self
        }
    }

    /// The same, when nothing of the request was written.
    pub(super) fn unsent(self) -> Self {
        Self {
            arrival: Arrival::No,
            ..self
        }
    }
}

impl std::error::Error for SendError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let during = match self.phase {
            Phase::Route => "going through the proxy or the network profile",
            Phase::Dns => "looking up the name",
            Phase::Tcp => "connecting",
            Phase::Tls => "securing the connection",
            Phase::Upload => "sending the request",
            Phase::Wait => "waiting for the answer",
            Phase::Download => "receiving the answer",
        };
        write!(f, "{during}: {}", self.problem)?;
        match self.arrival {
            Arrival::No => f.write_str(". The request was not sent"),
            Arrival::Maybe => f.write_str(". The server may have received the request"),
            Arrival::Yes => Ok(()),
        }
    }
}

/// An error and everything under it, in one line: what the system or a library said.
pub(super) fn chain(error: &(dyn std::error::Error + 'static)) -> String {
    let mut text = error.to_string();
    let mut next = error.source();
    while let Some(error) = next {
        let more = error.to_string();
        // Some errors already end with the one under them.
        if !text.ends_with(&more) {
            text = format!("{text}: {more}");
        }
        next = error.source();
    }
    text
}
