//! Why there is no token to send a request with. Nothing here has one, nor what it was asked for
//! with: what a server said goes in without them.

use serde::{Deserialize, Serialize};

use crate::send::error::SendProblem;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
pub enum TokenProblem {
    /// The server of tokens was not reached, or what it said did not arrive.
    #[error("{0}")]
    NotAsked(Box<SendProblem>),
    /// It says no, as OAuth 2.0 says it: `invalid_client`.
    #[error("it says {error}{}", after(description))]
    Refused { error: String, description: String },
    /// A page, another address or anything else that is not a token.
    #[error("what it answers, with {status}, is not a token")]
    NotAnAnswer { status: u16 },
    /// Its token is not sent as `Bearer`, and no other way is known.
    #[error("its token is of the type {kind}, and only Bearer is known")]
    NotBearer { kind: String },
    /// Something else has the port where the browser would come back.
    #[error("nothing could listen at {address}, where the browser comes back: {detail}")]
    NotListening { address: String, detail: String },
    #[error("the browser could not be opened: {detail}")]
    NotOpened { detail: String },
    /// Whoever asks the person says no, or the person does: `access_denied`.
    #[error("{by} says {error}{}", after(description))]
    Denied {
        by: String,
        error: String,
        description: String,
    },
    /// The answer that the browser brings says that it is of another server (RFC 9207).
    #[error("{by} was asked, and the answer says that it is of `{issuer}`")]
    OfAnother { by: String, issuer: String },
    #[error("nobody came back from the browser in {minutes} minutes")]
    NobodyCame { minutes: u32 },
}

fn after(description: &str) -> String {
    if description.is_empty() {
        String::new()
    } else {
        format!(": {description}")
    }
}

impl TokenProblem {
    /// Whether a token that renews others is good no more (RFC 6749, 5.2).
    pub(super) fn is_over(&self) -> bool {
        matches!(self, Self::Refused { error, .. } if error == "invalid_grant")
    }

    /// Whether the same may go well in a while: it says nothing against what it was asked with.
    pub(super) fn is_for_now(&self) -> bool {
        match self {
            Self::NotAsked(_) => true,
            // Too many, or what is before the server does not reach it.
            Self::NotAnAnswer { status } => matches!(status, 429 | 502..=504),
            Self::Refused { error, .. } => {
                matches!(error.as_str(), "temporarily_unavailable" | "slow_down")
            }
            Self::NotBearer { .. }
            | Self::NotListening { .. }
            | Self::NotOpened { .. }
            | Self::Denied { .. }
            | Self::OfAnother { .. }
            | Self::NobodyCame { .. } => false,
        }
    }

    /// Everything in it that is not ours.
    pub(crate) fn each_text(&mut self, change: &mut dyn FnMut(&mut String)) {
        match self {
            Self::NotAsked(problem) => problem.each_text(change),
            Self::Refused { error, description } => {
                change(error);
                change(description);
            }
            Self::NotBearer { kind } => change(kind),
            Self::NotListening { address, detail } => {
                change(address);
                change(detail);
            }
            Self::NotOpened { detail } => change(detail),
            Self::Denied {
                by,
                error,
                description,
            } => {
                change(by);
                change(error);
                change(description);
            }
            Self::OfAnother { by, issuer } => {
                change(by);
                change(issuer);
            }
            Self::NotAnAnswer { .. } | Self::NobodyCame { .. } => {}
        }
    }
}
